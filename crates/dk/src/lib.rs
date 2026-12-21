// SPDX-License-Identifier: GPL-3.0-or-later
// Additional terms under GPL section 7: see ADDITIONAL-TERMS.md
// Part of DeckyKit-RS (crates/dk).

//! DeckyKit's shared backend code for my plugins whose backend is in Rust: a port of `shared/backend/dk_*.py`,
//! answer for answer, so a plugin ported from Python gives the panel the same answers and leaves the same files.
//!
//! - [`rpc`]: the RPC contract D2 (`dk_rpc`): `ok`/`fail`, calls wait for the plugin's start, errors never reach the
//!   panel except refusals written for users.
//! - [`args`]: a method's arguments with their defaults, refused like Python's `TypeError`.
//! - [`fs`]: atomic writes, JSON stores with `.last-good` and `.corrupt-*` copies (`dk_fs`).
//!   [`fs::record::Record`] is the only way to put files into game folders.
//! - [`mod@json`]: strict JSON reading and writing byte for byte as Python's `json` module writes it.
//! - [`process`]: other programs with the system's libraries and a timeout (`dk_process`).
//! - `net` (feature `net`): HTTPS with verified TLS, bounded in size and time (`dk_net`), and plain requests.
//! - `update` (feature `update`): the plugin's own update from GitHub to the user's Downloads (`dk_update`).
//! - [`sys`]: system calls without a safe interface (an amdgpu query), the only `unsafe` code here.
//! - `steam` (feature `steam`): Steam's files (KeyValues, libraries, installed apps, shortcuts).
//! - [`time`]: UTC ISO dates.
//! - `fs::fault` (feature `testing`, for tests only): failures injected into dk's writes.
//!
//! Every error is an [`Error`] named like the exception Python raises in the same place, so a refusal and an
//! unexpected error read the same in the panel and in the log.

pub mod args;
mod errno;
pub mod fs;
pub mod json;
#[cfg(feature = "net")]
pub mod net;
pub mod process;
pub mod rpc;
#[cfg(feature = "steam")]
pub mod steam;
pub mod sys;
pub mod time;
#[cfg(feature = "update")]
pub mod update;

use std::borrow::Cow;
use std::fmt;

/// The backend runtime ([`dk_plugin`]): a plugin depends on `deckykit` only and reaches it here, so there is one copy.
pub use dk_plugin as plugin;
pub use errno::{python_name, strerror};
pub use serde_json::{Map, Value, json};

/// An error as Python would raise it: its exception class, its text and, for an `OSError`, its errno.
#[derive(Clone, Debug, PartialEq)]
pub struct Error(Box<Inner>);

#[derive(Clone, Debug, PartialEq)]
struct Inner {
    name: Cow<'static, str>,
    message: String,
    errno: Option<i32>,
    refusal: bool,
    extra: Map<String, Value>,
}

impl Error {
    /// An exception of class `name` (`"TypeError"`, `"ValueError"`, the plugin's own) with `str(e)` = `message`.
    pub fn new(name: impl Into<Cow<'static, str>>, message: impl Into<String>) -> Self {
        Self(Box::new(Inner {
            name: name.into(),
            message: message.into(),
            errno: None,
            refusal: false,
            extra: Map::new(),
        }))
    }

    /// A refusal written for users (`dk_rpc.boundary(shown=...)`): the panel shows its text as it is.
    pub fn refusal(message: impl Into<String>) -> Self {
        Self::new("RuntimeError", message).into_refusal()
    }

    /// An `OSError` with this errno, as the system raises it: its class follows the errno (PEP 3151).
    pub fn os(errno: Option<i32>, detail: &str) -> Self {
        let message = match errno {
            Some(n) if detail.is_empty() => format!("[Errno {n}] {}", strerror(n)),
            Some(n) => format!("[Errno {n}] {}: {detail}", strerror(n)),
            None => detail.to_owned(),
        };
        let mut error = Self::new(python_name(errno), message);
        error.0.errno = errno;
        error
    }

    /// This error, answered to the panel as a refusal (its type is among the boundary's `shown` ones).
    pub fn into_refusal(mut self) -> Self {
        self.0.refusal = true;
        self
    }

    /// A field the refusal's answer carries beside `error` (`dk_rpc.boundary(extra=...)`); `ok`, `error` and
    /// `state` are never replaced.
    pub fn with(mut self, key: &str, value: impl Into<Value>) -> Self {
        self.0.extra.insert(key.to_owned(), value.into());
        self
    }

    /// The exception's class, as `type(e).__name__`.
    pub fn name(&self) -> &str {
        &self.0.name
    }

    /// `str(e)`.
    pub fn message(&self) -> &str {
        &self.0.message
    }

    /// An `OSError`'s errno.
    pub fn errno(&self) -> Option<i32> {
        self.0.errno
    }

    /// Whether the panel shows this error's text.
    pub fn is_refusal(&self) -> bool {
        self.0.refusal
    }

    /// The refusal's extra fields.
    pub fn extra(&self) -> &Map<String, Value> {
        &self.0.extra
    }

    /// The text for users (`dk_fs.shown`): an `OSError` names its full path, so only its description (glibc's
    /// strerror, else its class); `UnsafePath` names no folder above its file, so it stays; anything else as it is.
    pub fn shown(&self) -> String {
        if self.is_os() && self.name() != fs::UNSAFE_PATH {
            return match self.errno() {
                Some(n) => strerror(n),
                None => self.name().to_owned(),
            };
        }
        self.message().to_owned()
    }

    /// Whether Python would raise this as an `OSError` (or a subclass: `UnsafePath`, `FileNotFoundError`...).
    pub fn is_os(&self) -> bool {
        let name = self.name();
        self.errno().is_some()
            || name == fs::UNSAFE_PATH
            || name == "OSError"
            || python_name_is_os(name)
    }
}

fn python_name_is_os(name: &str) -> bool {
    (1..=133).any(|n| python_name(Some(n)) == name)
}

impl fmt::Display for Error {
    /// As the last line of Python's traceback: `FileNotFoundError: [Errno 2] No such file or directory`.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.message().is_empty() {
            return f.write_str(self.name());
        }
        write!(f, "{}: {}", self.name(), self.message())
    }
}

impl std::error::Error for Error {}

impl From<std::io::Error> for Error {
    fn from(error: std::io::Error) -> Self {
        // an error of ours wrapped in io::Error (a file object's read) comes back as it was
        if error.get_ref().is_some_and(|inner| inner.is::<Error>()) {
            return *error
                .into_inner()
                .and_then(|inner| inner.downcast::<Error>().ok())
                .expect("checked above");
        }
        match errno::errno_of(&error) {
            Some(n) => Self::os(Some(n), ""),
            None => Self::os(None, &error.to_string()),
        }
    }
}

impl From<Error> for std::io::Error {
    fn from(error: Error) -> Self {
        std::io::Error::other(error)
    }
}

/// A folder of its own for each test, removed afterwards.
#[cfg(test)]
pub(crate) struct TempDir(pub std::path::PathBuf);

#[cfg(test)]
impl TempDir {
    pub(crate) fn new() -> Self {
        use std::sync::atomic::{AtomicUsize, Ordering};
        static COUNT: AtomicUsize = AtomicUsize::new(0);
        let n = COUNT.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!("dk-test-{}-{n}", std::process::id()));
        let _ = std::fs::remove_dir_all(&path);
        std::fs::create_dir_all(&path).unwrap();
        Self(path)
    }

    pub(crate) fn join(&self, name: &str) -> std::path::PathBuf {
        self.0.join(name)
    }
}

#[cfg(test)]
impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// `Result` with an [`Error`].
pub type Result<T, E = Error> = std::result::Result<T, E>;

/// The plugin's version as Decky shows it: `DECKY_PLUGIN_VERSION` (Decky takes it from package.json, so the panel and
/// Decky's list never disagree), else `version` in `<plugin_dir>/plugin.json`, else `built`
/// (`env!("CARGO_PKG_VERSION")` of the plugin).
pub fn plugin_version(plugin_dir: &std::path::Path, built: &str) -> String {
    version_from(
        std::env::var("DECKY_PLUGIN_VERSION").ok(),
        plugin_dir,
        built,
    )
}

fn version_from(decky: Option<String>, plugin_dir: &std::path::Path, built: &str) -> String {
    if let Some(version) = decky.filter(|v| !v.is_empty()) {
        return version;
    }
    std::fs::read(plugin_dir.join("plugin.json"))
        .ok()
        .and_then(|d| serde_json::from_slice::<serde_json::Value>(&d).ok())
        .and_then(|v| {
            v.get("version")?
                .as_str()
                .filter(|v| !v.is_empty())
                .map(str::to_owned)
        })
        .unwrap_or_else(|| built.to_owned())
}

/// The user's home folder: `DECKY_USER_HOME` (the loader runs a root plugin with root's `HOME`), else `HOME`. Never
/// empty or relative: an error then, so no path is ever made from the current folder.
pub fn user_home() -> Result<std::path::PathBuf, Error> {
    home_from(["DECKY_USER_HOME", "HOME"].map(std::env::var_os))
}

fn home_from(vars: [Option<std::ffi::OsString>; 2]) -> Result<std::path::PathBuf, Error> {
    vars.into_iter()
        .flatten()
        .map(std::path::PathBuf::from)
        .find(|p| p.is_absolute())
        .ok_or_else(|| {
            Error::new(
                "EnvironmentError",
                "the user's home folder is not known (DECKY_USER_HOME, HOME)",
            )
        })
}

/// Work off the event loop's thread (file work on a slow card must not stall the plugin's other calls); a panic in
/// it is a `PanicException`.
pub async fn blocking<T: Send + 'static>(
    work: impl FnOnce() -> Result<T, Error> + Send + 'static,
) -> Result<T, Error> {
    tokio::task::spawn_blocking(work)
        .await
        .unwrap_or_else(|_| Err(panicked()))
}

/// The error of a panic. Without its message, which may hold a path or a secret and would get into the plugin's log.
pub(crate) fn panicked() -> Error {
    Error::new("PanicException", "the log has its file and line")
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_panic_off_the_event_loop_keeps_its_message_out_of_the_error() {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .build()
            .unwrap();
        let e = runtime
            .block_on(super::blocking(|| -> Result<(), super::Error> {
                panic!("secret=token123")
            }))
            .unwrap_err();
        assert_eq!(e.name(), "PanicException");
        assert!(!e.message().contains("token123"), "{}", e.message());
    }

    #[test]
    fn the_home_folder_is_never_empty_or_relative() {
        use std::ffi::OsString;
        let abs = if cfg!(windows) {
            "C:\\home"
        } else {
            "/home/deck"
        };
        let some = |v: &str| Some(OsString::from(v));
        assert_eq!(
            super::home_from([some(abs), some("/root")]).unwrap(),
            std::path::PathBuf::from(abs)
        );
        assert_eq!(
            super::home_from([some(""), some(abs)]).unwrap(),
            std::path::PathBuf::from(abs)
        );
        assert_eq!(
            super::home_from([None, some("relative")])
                .unwrap_err()
                .name(),
            "EnvironmentError"
        );
        assert!(super::home_from([None, None]).is_err());
    }

    #[test]
    fn the_version_comes_from_decky_then_plugin_json_then_the_build() {
        let dir = crate::TempDir::new();
        assert_eq!(
            super::version_from(Some("2.0.0".into()), &dir.0, "1.0.0"),
            "2.0.0"
        );
        assert_eq!(
            super::version_from(Some(String::new()), &dir.0, "1.0.0"),
            "1.0.0"
        );
        std::fs::write(dir.join("plugin.json"), br#"{"version": "1.5.0"}"#).unwrap();
        assert_eq!(super::version_from(None, &dir.0, "1.0.0"), "1.5.0");
        std::fs::write(dir.join("plugin.json"), br#"{"version": ""}"#).unwrap();
        assert_eq!(super::version_from(None, &dir.0, "1.0.0"), "1.0.0");
    }

    use super::*;

    #[test]
    fn os_errors_are_named_and_shown_like_pythons() {
        let e = Error::from(std::io::Error::from(std::io::ErrorKind::NotFound));
        assert_eq!(e.name(), "FileNotFoundError");
        assert_eq!(e.shown(), "No such file or directory");
        assert_eq!(
            e.to_string(),
            "FileNotFoundError: [Errno 2] No such file or directory"
        );
        let e = Error::os(Some(5), "'/home/deck/x'");
        assert_eq!(
            (e.name(), e.shown().as_str()),
            ("OSError", "Input/output error")
        );
        assert_eq!(Error::new("ValueError", "bad").shown(), "bad");
        let e = Error::from(std::io::Error::other("odd"));
        assert_eq!((e.name(), e.shown().as_str()), ("OSError", "OSError"));
    }

    #[test]
    fn an_error_survives_a_trip_through_io() {
        let e = Error::new("Damaged", "x");
        assert_eq!(Error::from(std::io::Error::from(e.clone())), e);
    }
}
