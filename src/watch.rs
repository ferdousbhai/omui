// SPDX-License-Identifier: MIT
//! Scoped directory monitors shared by [`crate::theme`] and [`crate::i18n`].
//!
//! Each watch filters `gio::FileMonitor::connect_changed` to a small set of relevant child basenames (plus structural
//! events on the watched directory itself) and reuses existing inotify watches whenever the directory path, inode, and
//! filter have not changed.

use std::{
    cell::Cell,
    ffi::OsString,
    path::{Path, PathBuf},
    rc::Rc,
};

use gtk::{gio, prelude::*};

#[cfg(unix)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct DirId {
    dev: u64,
    ino: u64,
}

#[cfg(not(unix))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct DirId;

/// The identity of an existing directory (following symlinks), so a directory replaced by `mv` or a retargeted symlink
/// at the same spelling is noticed and re-watched.
pub(crate) fn dir_id(path: &Path) -> Option<DirId> {
    let meta = std::fs::metadata(path).ok()?;
    if !meta.is_dir() {
        return None;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        Some(DirId {
            dev: meta.dev(),
            ino: meta.ino(),
        })
    }
    #[cfg(not(unix))]
    {
        Some(DirId)
    }
}

/// The deepest existing ancestor directory of a missing `target_dir`, together with the first missing path component
/// under that ancestor.
pub(crate) fn deepest_existing_ancestor(target_dir: &Path) -> Option<(PathBuf, OsString)> {
    let ancestor = target_dir.ancestors().find(|dir| dir.is_dir())?;
    let next = target_dir
        .strip_prefix(ancestor)
        .ok()?
        .components()
        .next()?
        .as_os_str()
        .to_os_string();
    Some((ancestor.to_path_buf(), next))
}

/// Desired watch for one directory and the child basenames inside it that should wake the caller.
#[derive(Clone, PartialEq, Eq)]
pub(crate) struct WatchSpec {
    pub dir: PathBuf,
    pub id: Option<DirId>,
    pub names: Vec<OsString>,
}

impl WatchSpec {
    pub(crate) fn new(dir: PathBuf, names: impl IntoIterator<Item = OsString>) -> Self {
        let id = dir_id(&dir);
        let mut names: Vec<OsString> = names.into_iter().collect();
        names.sort();
        names.dedup();
        Self { dir, id, names }
    }
}

struct WatchedDir {
    spec: WatchSpec,
    monitor: gio::FileMonitor,
    stale: Rc<Cell<bool>>,
}

/// A set of active directory monitors reconciled incrementally against desired [`WatchSpec`]s.
#[derive(Default)]
pub(crate) struct WatchSet {
    entries: Vec<WatchedDir>,
}

impl WatchSet {
    /// Reconciles active monitors with `desired`. Existing monitors whose directory, inode, and filtered basenames
    /// match (and that have not seen the directory itself removed or moved) are kept untouched.
    pub(crate) fn sync(&mut self, desired: Vec<WatchSpec>, on_change: impl Fn() + Clone + 'static) {
        let mut old = std::mem::take(&mut self.entries);
        let mut next = Vec::with_capacity(desired.len());
        for spec in desired {
            if spec.id.is_none() {
                continue;
            }
            if let Some(index) = old
                .iter()
                .position(|entry| entry.spec == spec && !entry.stale.get() && !entry.monitor.is_cancelled())
            {
                next.push(old.swap_remove(index));
                continue;
            }
            let monitored = gio::File::for_path(&spec.dir);
            let Ok(monitor) = monitored.monitor_directory(gio::FileMonitorFlags::WATCH_MOVES, gio::Cancellable::NONE)
            else {
                continue;
            };
            let stale = Rc::new(Cell::new(false));
            let names = spec.names.clone();
            let on_change = on_change.clone();
            let stale_flag = stale.clone();
            monitor.connect_changed(move |_, file, other_file, event| {
                if file.equal(&monitored) {
                    if is_self_structural_event(event) {
                        stale_flag.set(true);
                        on_change();
                    }
                    return;
                }
                if matches!(event, gio::FileMonitorEvent::Unmounted)
                    || matches_name(file, &names)
                    || other_file.is_some_and(|other| !other.equal(&monitored) && matches_name(other, &names))
                {
                    on_change();
                }
            });
            next.push(WatchedDir { spec, monitor, stale });
        }
        for entry in old {
            entry.monitor.cancel();
        }
        self.entries = next;
    }

    #[cfg(test)]
    pub(crate) fn paths(&self) -> Vec<PathBuf> {
        self.entries.iter().map(|entry| entry.spec.dir.clone()).collect()
    }

    #[cfg(test)]
    pub(crate) fn monitor_ptrs(&self) -> Vec<usize> {
        self.entries
            .iter()
            .map(|entry| entry.monitor.as_ptr() as usize)
            .collect()
    }
}

impl Drop for WatchSet {
    fn drop(&mut self) {
        for entry in self.entries.drain(..) {
            entry.monitor.cancel();
        }
    }
}

fn is_self_structural_event(event: gio::FileMonitorEvent) -> bool {
    matches!(
        event,
        gio::FileMonitorEvent::Deleted
            | gio::FileMonitorEvent::MovedOut
            | gio::FileMonitorEvent::Moved
            | gio::FileMonitorEvent::Renamed
            | gio::FileMonitorEvent::Unmounted
    )
}

fn matches_name(file: &gio::File, names: &[OsString]) -> bool {
    file.basename()
        .is_some_and(|name| names.iter().any(|wanted| wanted == name.as_os_str()))
}
