// SPDX-License-Identifier: MIT
//! Main-loop coordination primitives: [`Debounce`], [`Latest`], and [`channel`].
//!
//! All three sit on `std` and GLib alone (zero extra crate dependencies) so apps do not reinvent timer-polled
//! `try_recv()` loops, ad-hoc `RefCell<Option<glib::SourceId>>` debouncers, or generation counters.

use std::{
    cell::{Cell, RefCell},
    collections::{HashMap, VecDeque},
    fmt,
    future::poll_fn,
    rc::Rc,
    sync::{
        Arc, Condvar, Mutex,
        atomic::{AtomicU64, Ordering},
    },
    task::{Poll, Waker},
    time::Duration,
};

use gtk::{glib, prelude::*};

// --------------------------------------------------------------------------------------------------------- Debounce --

type PendingTask = Rc<RefCell<Option<(glib::SourceId, Box<dyn FnOnce()>)>>>;
type DestroyHook = Rc<RefCell<Option<(glib::WeakRef<gtk::Widget>, glib::SignalHandlerId)>>>;

fn cancel_pending(pending: &PendingTask) {
    if let Some((id, task)) = pending.borrow_mut().take() {
        id.remove();
        drop(task);
    }
}

fn disconnect_hook(hook: &DestroyHook) {
    if let Some((widget, handler)) = hook.borrow_mut().take()
        && let Some(widget) = widget.upgrade()
    {
        widget.disconnect(handler);
    }
}

/// Runs a callback on the GLib main loop once `delay` has elapsed with no newer [`Debounce::schedule`] call.
///
/// Any pending timer is cancelled automatically when this handle is dropped, and — when created with
/// [`Debounce::for_widget`] — when its anchor widget is destroyed.
pub struct Debounce {
    delay: Duration,
    pending: PendingTask,
    alive: Rc<Cell<bool>>,
    destroy_hook: DestroyHook,
}

impl Debounce {
    /// A debouncer with `delay` that cancels any pending callback when dropped.
    pub fn new(delay: Duration) -> Self {
        Self {
            delay,
            pending: Rc::default(),
            alive: Rc::new(Cell::new(true)),
            destroy_hook: Rc::default(),
        }
    }

    /// A debouncer tied to `widget`: any pending callback is cancelled when `widget` is destroyed (or when this
    /// handle is dropped), and calls to [`Debounce::schedule`] after `widget` is destroyed are ignored.
    pub fn for_widget(delay: Duration, widget: &impl IsA<gtk::Widget>) -> Self {
        let this = Self::new(delay);
        let pending = this.pending.clone();
        let alive = this.alive.clone();
        let destroy_hook = this.destroy_hook.clone();
        let widget = widget.as_ref();
        let handler = widget.connect_destroy(move |_| {
            alive.set(false);
            cancel_pending(&pending);
            destroy_hook.borrow_mut().take();
        });
        this.destroy_hook.replace(Some((widget.downgrade(), handler)));
        this
    }

    /// The configured debounce delay.
    pub fn delay(&self) -> Duration {
        self.delay
    }

    /// Schedules `f` to run after [`Debounce::delay`], replacing any pending callback.
    pub fn schedule(&self, f: impl FnOnce() + 'static) {
        self.schedule_after(self.delay, f);
    }

    /// Schedules `f` to run after `delay`, replacing any pending callback.
    pub fn schedule_after(&self, delay: Duration, f: impl FnOnce() + 'static) {
        if !self.alive.get() {
            return;
        }
        self.cancel();
        let pending = self.pending.clone();
        let alive = self.alive.clone();
        let id = glib::timeout_add_local_once(delay, move || {
            let task = pending.borrow_mut().take().map(|(_, task)| task);
            if alive.get()
                && let Some(task) = task
            {
                task();
            }
        });
        self.pending.borrow_mut().replace((id, Box::new(f)));
    }

    /// Cancels any pending callback without running it.
    pub fn cancel(&self) {
        cancel_pending(&self.pending);
    }

    /// Runs the pending callback immediately and cancels its timer. Returns `true` if one was waiting.
    pub fn flush(&self) -> bool {
        let old = self.pending.borrow_mut().take();
        let Some((id, task)) = old else {
            return false;
        };
        id.remove();
        if self.alive.get() {
            task();
        }
        true
    }

    /// Whether a callback is currently waiting to fire.
    pub fn is_pending(&self) -> bool {
        self.pending.borrow().is_some()
    }
}

impl Drop for Debounce {
    fn drop(&mut self) {
        self.cancel();
        disconnect_hook(&self.destroy_hook);
    }
}

// ----------------------------------------------------------------------------------------------------------- Latest --

/// A lightweight, thread-safe generation guard for discarding stale background results.
///
/// Each [`Latest::next`] advances the generation and returns a [`LatestToken`] that can be cloned into worker
/// threads to check [`LatestToken::is_stale`] mid-work and [`LatestToken::is_current`] when applying results on the
/// main loop. Cloning `Latest` shares the same generation counter.
#[derive(Clone, Debug)]
pub struct Latest {
    generation: Arc<AtomicU64>,
}

impl Default for Latest {
    fn default() -> Self {
        Self::new()
    }
}

impl Latest {
    /// A new generation guard starting at generation 0.
    pub fn new() -> Self {
        Self {
            generation: Arc::new(AtomicU64::new(0)),
        }
    }

    /// A generation guard that calls [`Latest::cancel`] automatically when `widget` is destroyed.
    pub fn for_widget(widget: &impl IsA<gtk::Widget>) -> Self {
        let latest = Self::new();
        let guard = latest.clone();
        widget.as_ref().connect_destroy(move |_| guard.cancel());
        latest
    }

    /// Advances the generation and returns a token valid until the next [`Latest::next`] or [`Latest::cancel`].
    pub fn next(&self) -> LatestToken {
        let id = self.generation.fetch_add(1, Ordering::AcqRel).wrapping_add(1);
        LatestToken {
            generation: self.generation.clone(),
            id,
        }
    }

    /// Invalidates every previously issued [`LatestToken`].
    pub fn cancel(&self) {
        self.generation.fetch_add(1, Ordering::AcqRel);
    }

    /// Whether `token` belongs to this guard and matches its current generation.
    pub fn is_current(&self, token: &LatestToken) -> bool {
        Arc::ptr_eq(&self.generation, &token.generation) && self.generation.load(Ordering::Acquire) == token.id
    }

    /// The current generation number.
    pub fn generation(&self) -> u64 {
        self.generation.load(Ordering::Acquire)
    }
}

/// A token issued by [`Latest::next`]. Safe to clone and send to worker threads.
#[derive(Clone, Debug)]
pub struct LatestToken {
    generation: Arc<AtomicU64>,
    id: u64,
}

impl PartialEq for LatestToken {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.generation, &other.generation) && self.id == other.id
    }
}

impl Eq for LatestToken {}

impl LatestToken {
    /// Whether no newer [`Latest::next`] or [`Latest::cancel`] has superseded this token.
    pub fn is_current(&self) -> bool {
        self.generation.load(Ordering::Acquire) == self.id
    }

    /// Whether a newer [`Latest::next`] or [`Latest::cancel`] has superseded this token.
    pub fn is_stale(&self) -> bool {
        !self.is_current()
    }

    /// The generation number captured by this token.
    pub fn generation(&self) -> u64 {
        self.id
    }
}

// ---------------------------------------------------------------------------------------------------------- channel --

/// Error returned by [`Receiver::try_recv`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TryRecvError {
    /// No message is queued right now, though at least one [`Sender`] is still alive.
    Empty,
    /// All [`Sender`]s have been dropped and the queue is empty.
    Disconnected,
}

impl fmt::Display for TryRecvError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Empty => f.write_str("channel is empty"),
            Self::Disconnected => f.write_str("channel is disconnected"),
        }
    }
}

impl std::error::Error for TryRecvError {}

struct Attached {
    context: glib::MainContext,
    id: u64,
    scheduled: bool,
}

struct ChannelState<T> {
    queue: VecDeque<T>,
    senders: usize,
    receiver_alive: bool,
    waker: Option<Waker>,
    attached: Option<Attached>,
}

impl<T> ChannelState<T> {
    fn take_attach_wake(&mut self) -> Option<(glib::MainContext, u64)> {
        self.attached.as_mut().and_then(|attached| {
            if attached.scheduled {
                None
            } else {
                attached.scheduled = true;
                Some((attached.context.clone(), attached.id))
            }
        })
    }
}

struct ChannelInner<T> {
    state: Mutex<ChannelState<T>>,
    condvar: Condvar,
}

enum DrainOutcome {
    Done,
    Idle,
    More(glib::MainContext),
}

static NEXT_ATTACH_ID: AtomicU64 = AtomicU64::new(1);

thread_local! {
    static ATTACHED: RefCell<HashMap<u64, Box<dyn FnMut() -> DrainOutcome>>> = RefCell::new(HashMap::new());
}

/// Schedules a single deferred drain of `id` on `context` without ever running synchronously inside `send`.
fn schedule_drain(context: &glib::MainContext, id: u64) {
    let source = glib::idle_source_new(None, glib::Priority::DEFAULT, move || {
        drain_attached(id);
        glib::ControlFlow::Break
    });
    source.attach(Some(context));
}

fn drain_attached(id: u64) {
    let entry = ATTACHED
        .try_with(|entries| entries.borrow_mut().remove(&id))
        .ok()
        .flatten();
    let Some(mut runner) = entry else {
        return;
    };
    match runner() {
        DrainOutcome::Done => {}
        DrainOutcome::Idle => {
            let _ = ATTACHED.try_with(|entries| entries.borrow_mut().insert(id, runner));
        }
        DrainOutcome::More(context) => {
            let _ = ATTACHED.try_with(|entries| entries.borrow_mut().insert(id, runner));
            schedule_drain(&context, id);
        }
    }
}

/// Creates a zero-dependency multi-producer, single-consumer channel that wakes the GLib main loop without polling.
///
/// The [`Receiver`] can be awaited from `glib::spawn_future_local` via [`Receiver::recv`], attached directly to the
/// main loop via coalesced wakeups ([`Receiver::attach`], [`Receiver::attach_to`], [`Receiver::attach_batch`]), or
/// read synchronously with [`Receiver::try_recv`] / [`Receiver::recv_blocking`].
pub fn channel<T>() -> (Sender<T>, Receiver<T>) {
    let inner = Arc::new(ChannelInner {
        state: Mutex::new(ChannelState {
            queue: VecDeque::new(),
            senders: 1,
            receiver_alive: true,
            waker: None,
            attached: None,
        }),
        condvar: Condvar::new(),
    });
    (Sender { inner: inner.clone() }, Receiver { inner: Some(inner) })
}

/// The sending half of [`channel`]. Cheaply cloneable and safe to send across threads whenever `T: Send`.
pub struct Sender<T> {
    inner: Arc<ChannelInner<T>>,
}

impl<T> Clone for Sender<T> {
    fn clone(&self) -> Self {
        let mut state = self.inner.state.lock().unwrap_or_else(|e| e.into_inner());
        state.senders += 1;
        Self {
            inner: self.inner.clone(),
        }
    }
}

impl<T> fmt::Debug for Sender<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Sender").finish_non_exhaustive()
    }
}

impl<T> Sender<T> {
    /// Queues `value` and wakes the receiver if needed. Returns `Err(value)` once the receiver has closed.
    ///
    /// When the receiver is attached to a GLib main loop, bursts of sends coalesce into a single main-loop wakeup
    /// until the queued batch is drained.
    pub fn send(&self, value: T) -> Result<(), T> {
        let (waker, wake_attached) = {
            let mut state = self.inner.state.lock().unwrap_or_else(|e| e.into_inner());
            if !state.receiver_alive {
                return Err(value);
            }
            state.queue.push_back(value);
            let waker = state.waker.take();
            self.inner.condvar.notify_one();
            (waker, state.take_attach_wake())
        };
        if let Some(waker) = waker {
            waker.wake();
        }
        if let Some((context, id)) = wake_attached {
            schedule_drain(&context, id);
        }
        Ok(())
    }

    /// Whether the receiving end has been dropped or stopped.
    pub fn is_closed(&self) -> bool {
        !self
            .inner
            .state
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .receiver_alive
    }
}

impl<T> Drop for Sender<T> {
    fn drop(&mut self) {
        let (waker, wake_attached) = {
            let mut state = self.inner.state.lock().unwrap_or_else(|e| e.into_inner());
            state.senders -= 1;
            if state.senders > 0 {
                return;
            }
            let waker = state.waker.take();
            self.inner.condvar.notify_all();
            (waker, state.take_attach_wake())
        };
        if let Some(waker) = waker {
            waker.wake();
        }
        if let Some((context, id)) = wake_attached {
            schedule_drain(&context, id);
        }
    }
}

/// The receiving half of [`channel`].
pub struct Receiver<T> {
    inner: Option<Arc<ChannelInner<T>>>,
}

impl<T> fmt::Debug for Receiver<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Receiver").finish_non_exhaustive()
    }
}

impl<T> Receiver<T> {
    fn inner(&self) -> &Arc<ChannelInner<T>> {
        self.inner.as_ref().expect("receiver is alive while not attached")
    }

    /// Waits asynchronously for the next message, waking via `Waker` with zero polling. Returns `None` once all
    /// [`Sender`]s have dropped and the queue is empty.
    pub async fn recv(&self) -> Option<T> {
        let inner = self.inner();
        poll_fn(|cx| {
            let mut state = inner.state.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(value) = state.queue.pop_front() {
                Poll::Ready(Some(value))
            } else if state.senders == 0 {
                Poll::Ready(None)
            } else {
                match &mut state.waker {
                    Some(existing) if existing.will_wake(cx.waker()) => {}
                    slot => *slot = Some(cx.waker().clone()),
                }
                Poll::Pending
            }
        })
        .await
    }

    /// Pops the next queued message without waiting.
    pub fn try_recv(&self) -> Result<T, TryRecvError> {
        let mut state = self.inner().state.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(value) = state.queue.pop_front() {
            Ok(value)
        } else if state.senders == 0 {
            Err(TryRecvError::Disconnected)
        } else {
            Err(TryRecvError::Empty)
        }
    }

    /// Drains all currently queued messages in FIFO order without waiting.
    pub fn try_drain(&self) -> Vec<T> {
        let mut state = self.inner().state.lock().unwrap_or_else(|e| e.into_inner());
        Vec::from(std::mem::take(&mut state.queue))
    }

    /// Blocks the current thread until a message arrives or all [`Sender`]s drop.
    pub fn recv_blocking(&self) -> Option<T> {
        let inner = self.inner();
        let mut state = inner.state.lock().unwrap_or_else(|e| e.into_inner());
        loop {
            if let Some(value) = state.queue.pop_front() {
                return Some(value);
            }
            if state.senders == 0 {
                return None;
            }
            state = inner.condvar.wait(state).unwrap_or_else(|e| e.into_inner());
        }
    }

    /// Attaches this receiver to the thread-default GLib main context, calling `f` for each message on coalesced
    /// main-loop wakeups until `f` returns [`glib::ControlFlow::Break`] or all [`Sender`]s have dropped.
    pub fn attach(self, mut f: impl FnMut(T) -> glib::ControlFlow + 'static)
    where
        T: 'static,
    {
        self.attach_batch(move |batch| {
            for item in batch {
                if f(item).is_break() {
                    return glib::ControlFlow::Break;
                }
            }
            glib::ControlFlow::Continue
        });
    }

    /// Like [`Receiver::attach`], delivering all messages queued since the previous wakeup together in one `Vec<T>`.
    pub fn attach_batch(self, f: impl FnMut(Vec<T>) -> glib::ControlFlow + 'static)
    where
        T: 'static,
    {
        let id = NEXT_ATTACH_ID.fetch_add(1, Ordering::Relaxed);
        self.attach_with_id(id, f, || {});
    }

    /// Like [`Receiver::attach`], automatically stopping and closing the channel when `widget` is destroyed.
    ///
    /// `f` receives a fresh strong reference to `widget` on each message and should not capture a strong reference
    /// of its own.
    pub fn attach_to<W: IsA<gtk::Widget>>(self, widget: &W, mut f: impl FnMut(&W, T) + 'static)
    where
        T: 'static,
    {
        self.attach_batch_to(widget, move |widget, batch| {
            for item in batch {
                f(widget, item);
            }
        });
    }

    /// Like [`Receiver::attach_to`], delivering each coalesced burst as one `Vec<T>`.
    pub fn attach_batch_to<W: IsA<gtk::Widget>>(self, widget: &W, mut f: impl FnMut(&W, Vec<T>) + 'static)
    where
        T: 'static,
    {
        let inner = match self.inner.as_ref() {
            Some(inner) => inner.clone(),
            None => return,
        };
        let id = NEXT_ATTACH_ID.fetch_add(1, Ordering::Relaxed);
        let destroy_hook: DestroyHook = Rc::default();
        let weak_widget = widget.downgrade();
        let handler = widget.as_ref().connect_destroy({
            let inner = inner.clone();
            let destroy_hook = destroy_hook.clone();
            move |_| {
                destroy_hook.borrow_mut().take();
                let dropped_queue = {
                    let mut state = inner.state.lock().unwrap_or_else(|e| e.into_inner());
                    state.receiver_alive = false;
                    state.attached = None;
                    std::mem::take(&mut state.queue)
                };
                drop(dropped_queue);
                let removed = ATTACHED
                    .try_with(|entries| entries.borrow_mut().remove(&id))
                    .ok()
                    .flatten();
                drop(removed);
            }
        });
        destroy_hook.replace(Some((widget.as_ref().downgrade(), handler)));
        self.attach_with_id(
            id,
            move |batch| {
                let Some(widget) = weak_widget.upgrade() else {
                    return glib::ControlFlow::Break;
                };
                f(&widget, batch);
                glib::ControlFlow::Continue
            },
            move || disconnect_hook(&destroy_hook),
        );
    }

    fn attach_with_id(
        mut self,
        id: u64,
        mut handle: impl FnMut(Vec<T>) -> glib::ControlFlow + 'static,
        cleanup: impl FnOnce() + 'static,
    ) where
        T: 'static,
    {
        let Some(inner) = self.inner.take() else {
            return;
        };
        let context = glib::MainContext::ref_thread_default();
        let mut cleanup = Some(cleanup);
        let (closed, needs_initial_wake) = {
            let mut state = inner.state.lock().unwrap_or_else(|e| e.into_inner());
            if state.queue.is_empty() && state.senders == 0 {
                state.receiver_alive = false;
                (true, false)
            } else {
                let wake_now = !state.queue.is_empty() || state.senders == 0;
                state.attached = Some(Attached {
                    context: context.clone(),
                    id,
                    scheduled: wake_now,
                });
                (false, wake_now)
            }
        };
        if closed {
            if let Some(cleanup) = cleanup.take() {
                cleanup();
            }
            return;
        }
        let drain_context = context.clone();
        let runner: Box<dyn FnMut() -> DrainOutcome> = Box::new(move || {
            let batch = {
                let mut state = inner.state.lock().unwrap_or_else(|e| e.into_inner());
                if !state.receiver_alive {
                    return DrainOutcome::Done;
                }
                std::mem::take(&mut state.queue)
            };
            let keep_going = if batch.is_empty() {
                true
            } else {
                handle(Vec::from(batch)).is_continue()
            };
            let (outcome, dropped_queue) = {
                let mut state = inner.state.lock().unwrap_or_else(|e| e.into_inner());
                if !keep_going || !state.receiver_alive {
                    state.receiver_alive = false;
                    state.attached = None;
                    (DrainOutcome::Done, std::mem::take(&mut state.queue))
                } else if !state.queue.is_empty() {
                    (DrainOutcome::More(drain_context.clone()), VecDeque::new())
                } else if state.senders == 0 {
                    state.receiver_alive = false;
                    state.attached = None;
                    (DrainOutcome::Done, VecDeque::new())
                } else {
                    if let Some(attached) = &mut state.attached {
                        attached.scheduled = false;
                    }
                    (DrainOutcome::Idle, VecDeque::new())
                }
            };
            drop(dropped_queue);
            if matches!(outcome, DrainOutcome::Done)
                && let Some(cleanup) = cleanup.take()
            {
                cleanup();
            }
            outcome
        });
        let _ = ATTACHED.try_with(|entries| entries.borrow_mut().insert(id, runner));
        if needs_initial_wake {
            schedule_drain(&context, id);
        }
    }
}

impl<T> Drop for Receiver<T> {
    fn drop(&mut self) {
        let Some(inner) = self.inner.take() else {
            return;
        };
        let dropped_queue = {
            let mut state = inner.state.lock().unwrap_or_else(|e| e.into_inner());
            state.receiver_alive = false;
            state.waker = None;
            std::mem::take(&mut state.queue)
        };
        drop(dropped_queue);
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::AtomicUsize;

    use super::*;
    use crate::testing;

    #[test]
    fn debounce_coalesces_cancels_flushes_and_drops_cleanly() {
        let _main = testing::main_loop();
        let calls = Rc::new(RefCell::new(Vec::<u32>::new()));

        let debounce = Debounce::new(Duration::from_millis(35));
        assert!(!debounce.is_pending());
        for value in 1..=4 {
            let calls = calls.clone();
            debounce.schedule(move || calls.borrow_mut().push(value));
        }
        assert!(debounce.is_pending());
        assert!(testing::spin_until(2000, || !calls.borrow().is_empty()));
        assert_eq!(*calls.borrow(), [4], "burst coalesced to the last callback");
        assert!(!debounce.is_pending());

        // Cancel suppresses the pending callback.
        debounce.schedule({
            let calls = calls.clone();
            move || calls.borrow_mut().push(99)
        });
        debounce.cancel();
        assert!(!debounce.is_pending());
        testing::spin_for(70);
        assert_eq!(*calls.borrow(), [4]);

        // Flush runs it immediately and cancels the timer so it never runs twice.
        debounce.schedule({
            let calls = calls.clone();
            move || calls.borrow_mut().push(5)
        });
        assert!(debounce.flush());
        assert!(!debounce.flush());
        assert_eq!(*calls.borrow(), [4, 5]);
        testing::spin_for(70);
        assert_eq!(*calls.borrow(), [4, 5]);

        // Dropping cancels any pending timer without firing.
        debounce.schedule({
            let calls = calls.clone();
            move || calls.borrow_mut().push(100)
        });
        drop(debounce);
        testing::spin_for(70);
        assert_eq!(*calls.borrow(), [4, 5]);
    }

    #[test]
    fn latest_tracks_current_generation_across_threads() {
        let latest = Latest::new();
        assert_eq!(latest.generation(), 0);
        let first = latest.next();
        assert!(first.is_current() && !first.is_stale() && latest.is_current(&first));
        let second = latest.next();
        assert!(first.is_stale() && !latest.is_current(&first));
        assert!(second.is_current() && latest.is_current(&second));
        assert_ne!(first, second);
        assert_eq!(second, second.clone());

        // Worker threads observe cancellation immediately.
        let worker_token = second.clone();
        let latest_for_cancel = latest.clone();
        let observed = std::thread::spawn(move || {
            let before = worker_token.is_current();
            latest_for_cancel.cancel();
            (before, worker_token.is_stale())
        })
        .join()
        .unwrap();
        assert_eq!(observed, (true, true));
        assert!(second.is_stale());

        // Tokens from distinct Latest instances never compare equal even at the same generation.
        let other = Latest::new();
        let a = Latest::new().next();
        let b = other.next();
        assert_eq!(a.generation(), b.generation());
        assert_ne!(a, b);
        assert!(!other.is_current(&a));
    }

    #[test]
    fn channel_wakes_async_receiver_without_polling() {
        let _main = testing::main_loop();
        let (tx, rx) = channel::<u32>();
        let received = Rc::new(RefCell::new(Vec::new()));
        let closed = Rc::new(Cell::new(false));
        glib::spawn_future_local({
            let received = received.clone();
            let closed = closed.clone();
            async move {
                while let Some(value) = rx.recv().await {
                    received.borrow_mut().push(value);
                }
                closed.set(true);
            }
        });
        let worker = std::thread::spawn(move || {
            for value in 1..=5 {
                tx.send(value).unwrap();
                std::thread::sleep(Duration::from_millis(5));
            }
        });
        assert!(testing::spin_until(5000, || closed.get()));
        worker.join().unwrap();
        assert_eq!(*received.borrow(), [1, 2, 3, 4, 5]);
    }

    #[test]
    fn channel_attach_coalesces_bursts_and_drops_on_main_thread() {
        let _main = testing::main_loop();
        let (tx, rx) = channel::<u32>();
        let batches = Rc::new(RefCell::new(Vec::<Vec<u32>>::new()));
        let dropped_on_main = Arc::new(AtomicUsize::new(0));
        let main_thread = std::thread::current().id();
        struct DropCheck {
            expected: std::thread::ThreadId,
            flag: Arc<AtomicUsize>,
        }
        impl Drop for DropCheck {
            fn drop(&mut self) {
                assert_eq!(std::thread::current().id(), self.expected, "dropped on main thread");
                self.flag.fetch_add(1, Ordering::Relaxed);
            }
        }
        let guard = DropCheck {
            expected: main_thread,
            flag: dropped_on_main.clone(),
        };
        rx.attach_batch({
            let batches = batches.clone();
            move |batch| {
                let _ = &guard;
                batches.borrow_mut().push(batch);
                glib::ControlFlow::Continue
            }
        });
        // Send a burst before the main loop runs: must coalesce into a single wakeup/batch.
        for i in 0..100 {
            tx.send(i).unwrap();
        }
        assert!(batches.borrow().is_empty(), "send never invokes synchronously");
        assert!(testing::spin_until(2000, || !batches.borrow().is_empty()));
        assert_eq!(batches.borrow().len(), 1, "100 sends coalesced into one wakeup");
        assert_eq!(batches.borrow()[0].len(), 100);

        // Dropping the last sender from a worker thread cleans up and drops the callback on the main thread.
        std::thread::spawn(move || drop(tx)).join().unwrap();
        assert!(testing::spin_until(2000, || dropped_on_main.load(Ordering::Relaxed) == 1));
    }

    #[test]
    fn channel_attach_break_closes_sender_and_try_recv_reports_disconnect() {
        let _main = testing::main_loop();
        let (tx, rx) = channel::<u32>();
        tx.send(10).unwrap();
        tx.send(20).unwrap();
        tx.send(30).unwrap();
        let seen = Rc::new(RefCell::new(Vec::new()));
        rx.attach({
            let seen = seen.clone();
            move |value| {
                seen.borrow_mut().push(value);
                if value == 20 {
                    glib::ControlFlow::Break
                } else {
                    glib::ControlFlow::Continue
                }
            }
        });
        assert!(testing::spin_until(2000, || tx.is_closed()));
        assert_eq!(*seen.borrow(), [10, 20]);
        assert_eq!(tx.send(40), Err(40));

        // Synchronous helpers: try_recv, try_drain, recv_blocking.
        let (tx, rx) = channel::<&'static str>();
        assert_eq!(rx.try_recv(), Err(TryRecvError::Empty));
        tx.send("a").unwrap();
        tx.send("b").unwrap();
        assert_eq!(rx.try_drain(), ["a", "b"]);
        let sender = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(10));
            tx.send("c").unwrap();
        });
        assert_eq!(rx.recv_blocking(), Some("c"));
        assert_eq!(rx.recv_blocking(), None);
        assert_eq!(rx.try_recv(), Err(TryRecvError::Disconnected));
        sender.join().unwrap();
    }

    #[test]
    fn channel_attach_handles_reentrant_send_and_preclosed_senders() {
        let _main = testing::main_loop();
        // Re-entrant send from inside the callback schedules a follow-up drain rather than recursing or deadlocking.
        let (tx, rx) = channel::<u32>();
        let seen = Rc::new(RefCell::new(Vec::new()));
        let tx_reentrant = tx.clone();
        rx.attach({
            let seen = seen.clone();
            move |value| {
                seen.borrow_mut().push(value);
                if value == 1 {
                    tx_reentrant.send(2).unwrap();
                }
                glib::ControlFlow::Continue
            }
        });
        tx.send(1).unwrap();
        assert!(testing::spin_until(2000, || *seen.borrow() == [1, 2]));
        drop(tx);

        // Pre-closed sender with queued items delivers all queued items and then cleans up.
        let (tx, rx) = channel::<u32>();
        tx.send(7).unwrap();
        tx.send(8).unwrap();
        drop(tx);
        let delivered = Rc::new(RefCell::new(Vec::new()));
        let dropped = Rc::new(Cell::new(false));
        struct Flag(Rc<Cell<bool>>);
        impl Drop for Flag {
            fn drop(&mut self) {
                self.0.set(true);
            }
        }
        let flag = Flag(dropped.clone());
        rx.attach({
            let delivered = delivered.clone();
            move |value| {
                let _ = &flag;
                delivered.borrow_mut().push(value);
                glib::ControlFlow::Continue
            }
        });
        assert!(testing::spin_until(2000, || dropped.get()));
        assert_eq!(*delivered.borrow(), [7, 8]);

        // Pre-closed empty channel drops the callback immediately without waiting.
        let (tx, rx) = channel::<u32>();
        drop(tx);
        let empty_dropped = Rc::new(Cell::new(false));
        let flag = Flag(empty_dropped.clone());
        rx.attach(move |_| {
            let _ = &flag;
            panic!("empty pre-closed channel never fires")
        });
        assert!(empty_dropped.get());
    }
}
