// SPDX-License-Identifier: MIT
//! Hyprland's window rounding (`decoration:rounding`), followed live, so an app's corners match its window's.
//!
//! Themes and a user's own config can both set it, so the value in effect is queried directly over Hyprland's
//! `.socket.sock` IPC (falling back to `hyprctl` when no command socket sits beside the event socket, such as in
//! tests) rather than read from a file: once when the event socket connects, and again each time it announces
//! `configreloaded`, which Hyprland sends once the new values are in effect. Nothing polls. A socket that cannot be
//! reached, or that drops, is tried again, less often each time, and the value is asked for anew on every connection,
//! since a reload may have come between. Away from Hyprland nothing is asked and the corners stay square, as Omarchy's
//! own are by default.

use std::{
    cell::{Cell, RefCell},
    ffi::OsStr,
    path::{Path, PathBuf},
    rc::Rc,
    time::Duration,
};

use gtk::{gio, glib, prelude::*};

/// How long `hyprctl` gets to answer. A compositor that is busy or gone must not leave a query behind.
const QUERY_TIMEOUT: Duration = Duration::from_millis(500);
/// The wait before the event socket is tried again, doubled after each failure up to the last.
const FIRST_RETRY: Duration = Duration::from_secs(1);
const LAST_RETRY: Duration = Duration::from_secs(60);

/// Hyprland's rounding in pixels, followed until this is dropped. It needs a main loop but no display.
pub struct Rounding {
    hyprctl: Option<PathBuf>,
    events: Option<PathBuf>,
    command_socket: Option<PathBuf>,
    radius: Cell<i32>,
    /// A query is running, and whether an event came while it was: it may have read the value from before.
    asking: Cell<bool>,
    again: Cell<bool>,
    query_timeout: Duration,
    first_retry: Duration,
    retry: Cell<Duration>,
    /// The query that is running or ran last, and the task that listens: both stopped when this is dropped.
    query: RefCell<Option<glib::JoinHandle<()>>>,
    listener: RefCell<Option<glib::JoinHandle<()>>>,
    changed: Box<dyn Fn(i32)>,
}

impl Rounding {
    /// Where this session's Hyprland is: `hyprctl` on the path and the event socket
    /// `$XDG_RUNTIME_DIR/hypr/$HYPRLAND_INSTANCE_SIGNATURE/.socket2.sock`. Neither when the session is not
    /// Hyprland's.
    pub fn session() -> (Option<PathBuf>, Option<PathBuf>) {
        let set = |name: &str| std::env::var_os(name).filter(|value| !value.is_empty());
        let Some(signature) = set("HYPRLAND_INSTANCE_SIGNATURE") else {
            return (None, None);
        };
        let events = set("XDG_RUNTIME_DIR").map(|runtime| {
            PathBuf::from(runtime)
                .join("hypr")
                .join(signature)
                .join(".socket2.sock")
        });
        let hyprctl = glib::find_program_in_path("hyprctl").or_else(|| {
            events
                .as_ref()
                .map(|path| path.with_file_name(".socket.sock"))
                .filter(|path| is_socket(path))
        });
        (hyprctl, events)
    }

    /// Follows the rounding `hyprctl` reports, asking again when the socket at `events` says the config was
    /// reloaded. `changed` runs on the main loop each time the value differs from the last. With no `hyprctl` the
    /// rounding is 0 and stays so. Tests pass a script and a socket of their own.
    pub fn follow(hyprctl: Option<PathBuf>, events: Option<PathBuf>, changed: impl Fn(i32) + 'static) -> Rc<Self> {
        Self::follow_with(hyprctl, events, QUERY_TIMEOUT, FIRST_RETRY, changed)
    }

    fn follow_with(
        hyprctl: Option<PathBuf>,
        events: Option<PathBuf>,
        query_timeout: Duration,
        first_retry: Duration,
        changed: impl Fn(i32) + 'static,
    ) -> Rc<Self> {
        // Without a hyprctl to ask there is nothing an event could lead to.
        let events = events.filter(|_| hyprctl.is_some());
        let command_socket = events
            .as_ref()
            .filter(|path| path.file_name() == Some(OsStr::new(".socket2.sock")))
            .map(|path| path.with_file_name(".socket.sock"));
        let rounding = Rc::new(Self {
            events,
            command_socket,
            hyprctl,
            radius: Cell::new(0),
            asking: Cell::new(false),
            again: Cell::new(false),
            query_timeout,
            first_retry,
            retry: Cell::new(first_retry),
            query: RefCell::new(None),
            listener: RefCell::new(None),
            changed: Box::new(changed),
        });
        if rounding.events.is_some() {
            rounding.listen();
        } else {
            rounding.ask();
        }
        rounding
    }

    /// The rounding last read, in pixels; 0 until `hyprctl` has answered, and away from Hyprland.
    pub fn radius(&self) -> i32 {
        self.radius.get()
    }

    fn ask(self: &Rc<Self>) {
        let Some(hyprctl) = self.hyprctl.clone() else {
            return;
        };
        if self.asking.replace(true) {
            self.again.set(true);
            return;
        }
        let command_socket = self.command_socket.clone();
        let weak = Rc::downgrade(self);
        let timeout = self.query_timeout;
        let task = glib::spawn_future_local(async move {
            let answer = query(&hyprctl, command_socket.as_deref(), timeout).await;
            let Some(this) = weak.upgrade() else { return };
            this.asking.set(false);
            // No answer leaves the rounding as it was: a compositor mid-reload is not a reason to square the corners.
            if let Some(radius) = answer
                && this.radius.replace(radius) != radius
            {
                (this.changed)(radius);
            }
            if this.again.replace(false) {
                this.ask();
            }
        });
        self.query.replace(Some(task));
    }

    fn listen(self: &Rc<Self>) {
        let Some(path) = self.events.clone() else {
            return;
        };
        let weak = Rc::downgrade(self);
        let task = glib::spawn_future_local(async move {
            let mut asked_initial = false;
            loop {
                let address = gio::UnixSocketAddress::new(&path);
                if let Ok(connection) = gio::SocketClient::new().connect_future(&address).await {
                    match weak.upgrade() {
                        Some(this) => {
                            this.retry.set(this.first_retry);
                            asked_initial = true;
                            this.ask();
                        }
                        None => return,
                    }
                    // Events arrive in pieces; only a whole line is one. Bytes, not text: a window's title is in some
                    // of them, and need not be UTF-8.
                    let lines = gio::DataInputStream::new(&connection.input_stream());
                    while let Ok(Some(line)) = lines.read_line_future(glib::Priority::DEFAULT).await {
                        if line.starts_with(b"configreloaded>>") {
                            match weak.upgrade() {
                                Some(this) => this.ask(),
                                None => return,
                            }
                        }
                    }
                } else if !asked_initial {
                    // The event socket is not listening yet; still ask once now rather than waiting for it.
                    asked_initial = true;
                    match weak.upgrade() {
                        Some(this) => this.ask(),
                        None => return,
                    }
                }
                // Not there yet, or gone: Hyprland restarting, or a session that is ending.
                let wait = match weak.upgrade() {
                    Some(this) => this.retry.replace((this.retry.get() * 2).min(LAST_RETRY)),
                    None => return,
                };
                glib::timeout_future(wait).await;
            }
        });
        self.listener.replace(Some(task));
    }
}

impl Drop for Rounding {
    fn drop(&mut self) {
        for task in [self.query.take(), self.listener.take()].into_iter().flatten() {
            task.abort();
        }
    }
}

/// Queries Hyprland directly over `.socket.sock` when available, avoiding subprocess spawns; falls back to running
/// `hyprctl -j getoption decoration:rounding` otherwise (e.g., when a test supplies a fake `hyprctl` script).
async fn query(hyprctl: &Path, command_socket: Option<&Path>, timeout: Duration) -> Option<i32> {
    if is_socket(hyprctl) {
        return query_socket(hyprctl, timeout).await;
    }
    if let Some(socket) = command_socket
        && is_socket(socket)
    {
        return query_socket(socket, timeout).await;
    }
    query_hyprctl(hyprctl, timeout).await
}

fn is_socket(path: &Path) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::FileTypeExt;
        std::fs::metadata(path).is_ok_and(|meta| meta.file_type().is_socket())
    }
    #[cfg(not(unix))]
    {
        let _ = path;
        false
    }
}

/// Direct Hyprland IPC (`j/getoption decoration:rounding` over `.socket.sock`), with a bounded reply size and timeout.
async fn query_socket(socket: &Path, timeout: Duration) -> Option<i32> {
    glib::future_with_timeout(timeout, async {
        let address = gio::UnixSocketAddress::new(socket);
        let connection = gio::SocketClient::new().connect_future(&address).await.ok()?;
        let output = connection.output_stream();
        output
            .write_all_future(&b"j/getoption decoration:rounding"[..], glib::Priority::DEFAULT)
            .await
            .ok()?;
        let _ = connection.socket().shutdown(false, true);
        let input = connection.input_stream();
        let mut reply = Vec::new();
        while reply.len() < 64 * 1024 {
            let chunk = input.read_bytes_future(4096, glib::Priority::DEFAULT).await.ok()?;
            if chunk.is_empty() {
                break;
            }
            reply.extend_from_slice(&chunk);
        }
        let text = std::str::from_utf8(&reply).ok()?;
        parse_rounding(text)
    })
    .await
    .ok()
    .flatten()
}

/// `hyprctl -j getoption decoration:rounding`, whose answer is `{"option": …, "int": 4, "set": true}`. None when it
/// cannot be run, fails, does not answer in time, or says something else.
async fn query_hyprctl(hyprctl: &Path, timeout: Duration) -> Option<i32> {
    struct KillOnDrop(Option<gio::Subprocess>);
    impl Drop for KillOnDrop {
        fn drop(&mut self) {
            if let Some(process) = self.0.take() {
                process.force_exit();
            }
        }
    }
    let arguments = [
        hyprctl.as_os_str(),
        "-j".as_ref(),
        "getoption".as_ref(),
        "decoration:rounding".as_ref(),
    ];
    let flags = gio::SubprocessFlags::STDOUT_PIPE | gio::SubprocessFlags::STDERR_SILENCE;
    let mut guard = KillOnDrop(Some(gio::Subprocess::newv(&arguments, flags).ok()?));
    let process = guard.0.as_ref()?.clone();
    let Ok(answer) = glib::future_with_timeout(timeout, process.communicate_utf8_future(None)).await else {
        return None;
    };
    guard.0 = None;
    let (output, _) = answer.ok()?;
    if !process.is_successful() {
        return None;
    }
    parse_rounding(&output?)
}

fn parse_rounding(output: &str) -> Option<i32> {
    let radius = crate::json::parse(output).ok()?.get("int")?.as_f64()?;
    (0.0..=1000.0).contains(&radius).then_some(radius as i32)
}

#[cfg(test)]
mod tests {
    use std::{
        io::Write,
        os::unix::{fs::PermissionsExt, net::UnixListener},
    };

    use super::*;
    use crate::testing;

    /// A `hyprctl` that answers with `response.json` beside it and adds a line to `calls` each time it is run.
    fn fake_hyprctl(dir: &Path) -> PathBuf {
        let command = dir.join("hyprctl");
        let script = format!(
            "#!/bin/sh\necho >> '{0}/calls'\ncat '{0}/response.json'\n",
            dir.display()
        );
        std::fs::write(&command, script).unwrap();
        std::fs::set_permissions(&command, std::fs::Permissions::from_mode(0o755)).unwrap();
        command
    }

    fn calls(dir: &Path) -> usize {
        std::fs::read_to_string(dir.join("calls")).map_or(0, |calls| calls.lines().count())
    }

    fn answer(dir: &Path, radius: i32) {
        std::fs::write(dir.join("response.json"), format!("{{\"int\":{radius}}}")).unwrap();
    }

    #[test]
    fn hyprland_is_asked_again_only_when_it_reloads() {
        let _main = testing::main_loop();
        let dir = testing::temp_dir("rounding-reload");
        let hyprctl = fake_hyprctl(&dir);
        answer(&dir, 4);
        let socket = dir.join("events.sock");
        let listener = UnixListener::bind(&socket).unwrap();
        listener.set_nonblocking(true).unwrap();

        let seen = Rc::new(RefCell::new(Vec::new()));
        let rounding = Rounding::follow_with(
            Some(hyprctl),
            Some(socket),
            Duration::from_millis(500),
            Duration::from_millis(40),
            {
                let seen = seen.clone();
                move |radius| seen.borrow_mut().push(radius)
            },
        );
        assert_eq!(rounding.radius(), 0, "square until hyprctl has answered");
        // Asked once as soon as the event socket connects (no duplicate startup query).
        let mut hyprland = None;
        assert!(testing::spin_until(5000, || {
            hyprland = hyprland
                .take()
                .or_else(|| listener.accept().ok().map(|(stream, _)| stream));
            hyprland.is_some() && calls(&dir) == 1 && rounding.radius() == 4 && !rounding.asking.get()
        }));
        let mut hyprland = hyprland.unwrap();

        answer(&dir, 10);
        testing::spin_for(80);
        assert_eq!(calls(&dir), 1, "nothing asks while nothing is announced");
        // Events arrive in pieces; only a whole configreloaded line counts.
        hyprland.write_all(b"activewindow>>kitty,\xff~\nconfigrel").unwrap();
        testing::spin_for(60);
        assert_eq!(calls(&dir), 1);
        hyprland.write_all(b"oaded>>\n").unwrap();
        assert!(testing::spin_until(5000, || rounding.radius() == 10 && !rounding.asking.get()));
        assert_eq!(calls(&dir), 2);
        assert_eq!(*seen.borrow(), [4, 10], "told once for each new value");

        // The socket drops (Hyprland restarted): it is reached again, and asked again.
        answer(&dir, 6);
        drop(hyprland);
        let mut again = None;
        assert!(testing::spin_until(5000, || {
            again = again.take().or_else(|| listener.accept().ok());
            again.is_some() && rounding.radius() == 6 && !rounding.asking.get()
        }));

        // An answer that is not one leaves the rounding as it was.
        std::fs::write(dir.join("response.json"), "unknown request").unwrap();
        again.unwrap().0.write_all(b"configreloaded>>\n").unwrap();
        let asked = calls(&dir);
        assert!(testing::spin_until(5000, || calls(&dir) > asked && !rounding.asking.get()));
        assert_eq!(rounding.radius(), 6);
        drop(rounding);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn hyprland_is_reached_once_it_listens() {
        let _main = testing::main_loop();
        let dir = testing::temp_dir("rounding-late");
        let hyprctl = fake_hyprctl(&dir);
        answer(&dir, 4);
        let socket = dir.join("events.sock");
        let rounding = Rounding::follow_with(
            Some(hyprctl),
            Some(socket.clone()),
            Duration::from_millis(500),
            Duration::from_millis(40),
            |_| {},
        );
        assert!(testing::spin_until(5000, || rounding.radius() == 4));

        answer(&dir, 8);
        let listener = UnixListener::bind(&socket).unwrap();
        listener.set_nonblocking(true).unwrap();
        let mut hyprland = None;
        assert!(testing::spin_until(10_000, || {
            hyprland = hyprland.take().or_else(|| listener.accept().ok());
            rounding.radius() == 8
        }));
        drop(rounding);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn away_from_hyprland_the_corners_are_square_and_nothing_is_asked() {
        let _main = testing::main_loop();
        let dir = testing::temp_dir("rounding-none");
        let rounding = Rounding::follow(None, Some(dir.join("events.sock")), |_| panic!("nothing changes"));
        testing::spin_for(40);
        assert_eq!(rounding.radius(), 0);
        assert!(rounding.events.is_none() && rounding.listener.borrow().is_none());
        // A hyprctl that is not there, or hangs, is no answer either.
        let missing = Rounding::follow(Some(dir.join("no-such-hyprctl")), None, |_| panic!("nothing changes"));
        let hanging = dir.join("hyprctl");
        std::fs::write(&hanging, "#!/bin/sh\nsleep 30\n").unwrap();
        std::fs::set_permissions(&hanging, std::fs::Permissions::from_mode(0o755)).unwrap();
        let slow = Rounding::follow_with(
            Some(hanging.clone()),
            None,
            Duration::from_millis(120),
            Duration::from_millis(40),
            |_| panic!("nothing changes"),
        );
        assert!(testing::spin_until(5000, || !slow.asking.get() && !missing.asking.get()));
        assert_eq!((missing.radius(), slow.radius()), (0, 0));
        // Dropping Rounding while hyprctl is still running kills the subprocess instead of leaking it.
        let pid_file = dir.join("child.pid");
        let pid_tmp = dir.join("child.pid.tmp");
        let tracked = dir.join("hyprctl-drop");
        std::fs::write(
            &tracked,
            format!(
                "#!/bin/sh\necho $$ > '{}' && mv '{}' '{}'\nexec sleep 30\n",
                pid_tmp.display(),
                pid_tmp.display(),
                pid_file.display()
            ),
        )
        .unwrap();
        std::fs::set_permissions(&tracked, std::fs::Permissions::from_mode(0o755)).unwrap();
        let dropped = Rounding::follow_with(
            Some(tracked),
            None,
            Duration::from_secs(5),
            Duration::from_millis(40),
            |_| panic!("nothing changes"),
        );
        let mut pid = None;
        assert!(testing::spin_until(5000, || {
            pid = std::fs::read_to_string(&pid_file)
                .ok()
                .and_then(|text| text.trim().parse::<i32>().ok());
            pid.is_some()
        }));
        let pid = pid.unwrap();
        drop(dropped);
        assert!(
            testing::spin_until(2000, || {
                !std::path::Path::new(&format!("/proc/{pid}")).exists()
                    || std::fs::read_to_string(format!("/proc/{pid}/stat")).is_ok_and(|s| s.contains(") Z "))
            }),
            "dropping Rounding kills its running hyprctl subprocess"
        );
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn direct_socket_ipc_queries_without_spawning_hyprctl() {
        use std::{
            io::Read,
            sync::{
                Arc,
                atomic::{AtomicBool, AtomicI32, AtomicUsize, Ordering},
            },
        };

        let _main = testing::main_loop();
        let dir = testing::temp_dir("rounding-ipc");
        // Trap `hyprctl`: if anything spawns it instead of using `.socket.sock`, `spawned` is created.
        let spawned = dir.join("spawned");
        let trap_hyprctl = dir.join("hyprctl");
        std::fs::write(
            &trap_hyprctl,
            format!("#!/bin/sh\ntouch '{}'\necho '{{\"int\":99}}'\n", spawned.display()),
        )
        .unwrap();
        std::fs::set_permissions(&trap_hyprctl, std::fs::Permissions::from_mode(0o755)).unwrap();

        let cmd_path = dir.join(".socket.sock");
        let evt_path = dir.join(".socket2.sock");
        let cmd_listener = UnixListener::bind(&cmd_path).unwrap();
        cmd_listener.set_nonblocking(true).unwrap();
        let evt_listener = UnixListener::bind(&evt_path).unwrap();
        evt_listener.set_nonblocking(true).unwrap();

        let current_radius = Arc::new(AtomicI32::new(8));
        let ipc_calls = Arc::new(AtomicUsize::new(0));
        let hang = Arc::new(AtomicBool::new(false));
        let stop = Arc::new(AtomicBool::new(false));
        let server = std::thread::spawn({
            let current_radius = current_radius.clone();
            let ipc_calls = ipc_calls.clone();
            let hang = hang.clone();
            let stop = stop.clone();
            move || {
                while !stop.load(Ordering::Relaxed) {
                    match cmd_listener.accept() {
                        Ok((mut stream, _)) => {
                            let mut req = [0u8; 64];
                            let n = stream.read(&mut req).unwrap_or(0);
                            assert_eq!(&req[..n], b"j/getoption decoration:rounding");
                            ipc_calls.fetch_add(1, Ordering::Relaxed);
                            if hang.load(Ordering::Relaxed) {
                                // Hold connection open past timeout, until test stops.
                                while !stop.load(Ordering::Relaxed) {
                                    std::thread::sleep(Duration::from_millis(5));
                                }
                                break;
                            }
                            let r = current_radius.load(Ordering::Relaxed);
                            let _ = write!(
                                stream,
                                "{{\"option\":\"decoration:rounding\",\"int\":{r},\"set\":true}}"
                            );
                        }
                        Err(err) if err.kind() == std::io::ErrorKind::WouldBlock => {
                            std::thread::sleep(Duration::from_millis(2));
                        }
                        Err(_) => break,
                    }
                }
            }
        });

        let seen = Rc::new(RefCell::new(Vec::new()));
        let rounding = Rounding::follow_with(
            Some(trap_hyprctl),
            Some(evt_path),
            Duration::from_millis(120),
            Duration::from_millis(40),
            {
                let seen = seen.clone();
                move |radius| seen.borrow_mut().push(radius)
            },
        );
        let mut events = None;
        assert!(testing::spin_until(5000, || {
            events = events.take().or_else(|| evt_listener.accept().ok().map(|(s, _)| s));
            events.is_some()
                && ipc_calls.load(Ordering::Relaxed) == 1
                && rounding.radius() == 8
                && !rounding.asking.get()
        }));
        assert!(!spawned.exists(), "direct .socket.sock IPC must never spawn hyprctl");

        // `configreloaded>>` triggers a single direct IPC query.
        current_radius.store(12, Ordering::Relaxed);
        events.as_mut().unwrap().write_all(b"configreloaded>>\n").unwrap();
        assert!(testing::spin_until(5000, || {
            rounding.radius() == 12 && !rounding.asking.get()
        }));
        assert_eq!(ipc_calls.load(Ordering::Relaxed), 2);
        assert_eq!(*seen.borrow(), [8, 12]);
        assert!(!spawned.exists());

        // Dropping event stream triggers reconnect and re-query via direct IPC.
        current_radius.store(6, Ordering::Relaxed);
        drop(events);
        let mut events2 = None;
        assert!(testing::spin_until(5000, || {
            events2 = events2.take().or_else(|| evt_listener.accept().ok().map(|(s, _)| s));
            events2.is_some() && rounding.radius() == 6 && !rounding.asking.get()
        }));
        assert_eq!(ipc_calls.load(Ordering::Relaxed), 3);
        assert!(!spawned.exists());

        // A hanging command socket times out cleanly and leaves the previous rounding intact.
        hang.store(true, Ordering::Relaxed);
        events2.as_mut().unwrap().write_all(b"configreloaded>>\n").unwrap();
        assert!(testing::spin_until(5000, || {
            ipc_calls.load(Ordering::Relaxed) == 4 && !rounding.asking.get()
        }));
        assert_eq!(rounding.radius(), 6);
        assert!(!spawned.exists());

        drop(rounding);
        drop(events2);
        stop.store(true, Ordering::Relaxed);
        server.join().unwrap();
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
