// SPDX-License-Identifier: GPL-3.0-or-later
// Additional terms under GPL section 7: see ADDITIONAL-TERMS.md

//! Failures a test makes [`super`]'s writes run into: a full disk, an error at any step, or a kill that leaves
//! everything as it was at that moment (no cleanup). Only with the `testing` feature (and in dk's own tests);
//! without it every check is a no-op the compiler removes.
//!
//! The state is per thread: arm it on the thread that runs the operation under test.
//! shortcut: per-thread, so work a plugin hands to another thread (spawn_blocking) is not covered; add a shared,
//! scoped state when a plugin test needs that.
//!
//! ```
//! use dk::fs::{self, fault, Content, WriteOptions};
//! # let dir = std::env::temp_dir().join(format!("dk-fault-doc-{}", std::process::id()));
//! # std::fs::create_dir_all(&dir).unwrap();
//! let path = dir.join("settings.json");
//! fault::fail_after_bytes(3, fault::ENOSPC);
//! let e = fs::write_atomic(&path, Content::Bytes(b"{\"a\": 1}"), &WriteOptions::default()).unwrap_err();
//! assert_eq!(e.errno(), Some(fault::ENOSPC));
//! fault::clear();
//! assert!(!path.exists());
//! # std::fs::remove_dir_all(&dir).unwrap();
//! ```

use std::cell::RefCell;
use std::fs::File;

use crate::Error;

/// Linux's "No space left on device".
pub const ENOSPC: i32 = 28;
/// Linux's "Permission denied".
pub const EACCES: i32 = 13;
/// Linux's "Input/output error".
pub const EIO: i32 = 5;
/// The class of the error a simulated kill returns.
pub const KILLED: &str = "Killed";

/// A step of a write a test can make fail, in the order a write takes them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    /// Creating a missing folder.
    Folder,
    /// Creating the temp file.
    Open,
    /// Writing the content.
    Write,
    /// fsync of the temp file.
    Sync,
    /// Renaming the temp file over the target.
    Rename,
    /// fsync of the folder.
    SyncFolder,
}

#[derive(Default)]
struct State {
    fail_at: Option<(usize, Option<i32>)>,
    after_bytes: Option<(u64, i32)>,
    seen: Vec<Step>,
    killed: bool,
}

thread_local! {
    static STATE: RefCell<State> = RefCell::default();
}

fn arm(change: impl FnOnce(&mut State)) {
    STATE.with(|s| {
        let mut s = s.borrow_mut();
        *s = State::default();
        change(&mut s);
    });
}

/// Step number `k` (from 0, counted over every write on this thread from now on) fails with `errno`.
pub fn fail_at_step(k: usize, errno: i32) {
    arm(|s| s.fail_at = Some((k, Some(errno))));
}

/// The process "dies" at step `k`: that step and everything after it fails with [`KILLED`], and nothing is cleaned
/// up, so the disk is left as a SIGKILL would leave it. [`clear`] is the restart.
pub fn kill_at_step(k: usize) {
    arm(|s| s.fail_at = Some((k, None)));
}

/// Writes fail with `errno` once `n` bytes of content are on disk (the temp file keeps those `n`).
pub fn fail_after_bytes(n: u64, errno: i32) {
    arm(|s| s.after_bytes = Some((n, errno)));
}

/// Start counting steps without failing any ([`steps`] then says how many an operation takes).
pub fn record() {
    arm(|_| {});
}

/// Disarm and forget everything.
pub fn clear() {
    arm(|_| {});
}

/// The steps taken since the last arm or [`clear`].
pub fn steps() -> Vec<Step> {
    STATE.with(|s| s.borrow().seen.clone())
}

fn killed_error() -> Error {
    Error::new(KILLED, "the process was killed (test)")
}

pub(crate) fn check(step: Step) -> Result<(), Error> {
    STATE.with(|s| {
        let mut s = s.borrow_mut();
        if s.killed {
            return Err(killed_error());
        }
        let index = s.seen.len();
        s.seen.push(step);
        match s.fail_at {
            Some((k, Some(errno))) if k == index => Err(Error::os(Some(errno), "")),
            Some((k, None)) if k == index => {
                s.killed = true;
                Err(killed_error())
            }
            _ => Ok(()),
        }
    })
}

/// After the content is written: cut the file to the byte budget and fail, as a full disk would.
pub(crate) fn limit(file: &File) -> Result<(), Error> {
    let Some((n, errno)) = STATE.with(|s| s.borrow().after_bytes) else {
        return Ok(());
    };
    if file.metadata()?.len() > n {
        file.set_len(n)?;
        return Err(Error::os(Some(errno), ""));
    }
    Ok(())
}

/// False after a simulated kill: a dead process removes nothing.
pub(crate) fn may_clean() -> bool {
    STATE.with(|s| !s.borrow().killed)
}
