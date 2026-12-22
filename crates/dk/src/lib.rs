// SPDX-License-Identifier: GPL-3.0-or-later
// Additional terms under GPL section 7: see ADDITIONAL-TERMS.md
// Part of DeckyKit-RS (crates/dk).

//! DeckyKit's shared backend code for my plugins whose backend is in Rust. It leaves the same files as the shared Python
//! code (`dk_*.py`) before it, so a plugin that moved to Rust reads what its earlier versions wrote.
//!
//! - [`rpc`]: the RPC contract D2 (`dk_rpc`): `ok`/`fail`, calls wait for the plugin's start, errors never reach the
//!   panel except refusals written for users.
//! - [`args`]: a method's arguments as the types it names, with their defaults.
//! - [`fs`]: atomic writes, JSON stores with `.last-good` and `.corrupt-*` copies (`dk_fs`).
//!   [`fs::record::Record`] is the only way to put files into game folders.
//! - [`mod@json`]: strict JSON reading, and writing in the layout of Python's `json` module (numbers as serde_json
//!   writes them).
//! - [`process`]: other programs with the system's libraries and a timeout (`dk_process`).
//! - `net` (feature `net`): HTTPS with verified TLS, bounded in size and time (`dk_net`), and plain requests.
//! - `update` (feature `update`): the plugin's own update from GitHub to the user's Downloads (`dk_update`).
//! - [`sys`]: system calls without a safe interface (an amdgpu query, a signal to a child when the plugin ends), the
//!   only `unsafe` code here.
//! - `steam` (feature `steam`): Steam's files (KeyValues, libraries, installed apps, shortcuts).
//! - [`time`]: UTC ISO dates.
//! - `fs::fault` (feature `testing`, for tests only): failures injected into dk's writes.
//!
//! Every error is an [`Error`]. Code that handles one apart from the others asks for its [`Error::errno`] ([`ENOENT`]) or
//! compares its [`Error::name`] with a constant ([`process::TIMED_OUT`], [`fs::UNSAFE_PATH`], the plugin's own).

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
pub use errno::{ENOENT, python_name, strerror};
pub use serde_json::{Map, Value, json};

/// The name of an error for a value dk was given and does not take: a limit, a file name, an entry of a record.
pub const INVALID: &str = "ValueError"; // this and the other names keep the values plugins compared with as literals

/// An error: its text, a name when code tells it from others, and the errno of a system error.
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
    /// An error that code tells from others by `name`, a constant: `const BUSY: &str = "Busy"`. With nobody asking for
    /// the name it is an [`Error::other`].
    pub fn new(name: impl Into<Cow<'static, str>>, message: impl Into<String>) -> Self {
        Self(Box::new(Inner {
            name: name.into(),
            message: message.into(),
            errno: None,
            refusal: false,
            extra: Map::new(),
        }))
    }

    /// An error nobody handles apart from others: only its text, for the log.
    ///
    /// ```
    /// let error = dk::Error::other("the profile has no name");
    /// assert_eq!((error.name(), error.to_string().as_str()), ("", "the profile has no name"));
    /// ```
    pub fn other(message: impl Into<String>) -> Self {
        Self::new("", message)
    }

    /// A refusal written for users: the panel shows its text as it is.
    pub fn refusal(message: impl Into<String>) -> Self {
        Self::new("RuntimeError", message).into_refusal()
    }

    /// A system error with this errno; its name follows the errno ([`python_name`]).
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

    /// This error, answered to the panel as a refusal.
    pub fn into_refusal(mut self) -> Self {
        self.0.refusal = true;
        self
    }

    /// A field the refusal's answer carries beside `error`; `ok`, `error` and `state` are never replaced.
    pub fn with(mut self, key: &str, value: impl Into<Value>) -> Self {
        self.0.extra.insert(key.to_owned(), value.into());
        self
    }

    /// What tells this error from others; compare it with a constant, a system error by its [`Error::errno`]. Empty for
    /// an [`Error::other`].
    pub fn name(&self) -> &str {
        &self.0.name
    }

    /// The text, without the name.
    pub fn message(&self) -> &str {
        &self.0.message
    }

    /// A system error's errno: `error.errno() == Some(dk::ENOENT)`.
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

    /// The text for users: a system error names its full path, so only its description (glibc's strerror, else its
    /// name); [`fs::UNSAFE_PATH`] names no folder above its file, so it stays; anything else as it is.
    pub fn shown(&self) -> String {
        if self.is_os() && self.name() != fs::UNSAFE_PATH {
            return self.reason();
        }
        self.message().to_owned()
    }

    /// Why the system refused: glibc's text for the errno, else the error's name.
    pub(crate) fn reason(&self) -> String {
        match self.errno() {
            Some(n) => strerror(n),
            None => self.name().to_owned(),
        }
    }

    /// Whether the system refused something: an errno, a system error's name or [`fs::UNSAFE_PATH`].
    pub fn is_os(&self) -> bool {
        let name = self.name();
        self.errno().is_some() || name == fs::UNSAFE_PATH || python_name_is_os(name)
    }
}

fn python_name_is_os(name: &str) -> bool {
    (1..=133).any(|n| python_name(Some(n)) == name)
}

impl fmt::Display for Error {
    /// For the log: `Busy: the fan is held`, or only the name or the text when the other is empty.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match (self.name(), self.message()) {
            (name, "") => f.write_str(name),
            ("", message) => f.write_str(message),
            (name, message) => write!(f, "{name}: {message}"),
        }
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

/// Runs the test `name` (its whole path) once more in a process of its own, with `env` set: `true` there, `false` here
/// once it passed.
#[cfg(test)]
pub(crate) fn again_with(name: &str, env: &[(&str, &std::ffi::OsStr)]) -> bool {
    const AGAIN: &str = "DK_TEST_AGAIN";
    if std::env::var_os(AGAIN).is_some() {
        return true;
    }
    let output = std::process::Command::new(std::env::current_exe().unwrap())
        .args(["--include-ignored", "--exact", name])
        .env(AGAIN, "1")
        .envs(env.iter().copied())
        .output()
        .unwrap();
    let text = String::from_utf8_lossy(&output.stdout);
    assert!(
        output.status.success() && text.contains("1 passed"),
        "{text}"
    );
    false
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
        .ok_or_else(|| Error::other("the user's home folder is not known (DECKY_USER_HOME, HOME)"))
}

/// Work off the event loop's thread (file work on a slow card must not stall the plugin's other calls); a panic in
/// it is the error [`panicked`].
pub async fn blocking<T: Send + 'static>(
    work: impl FnOnce() -> Result<T, Error> + Send + 'static,
) -> Result<T, Error> {
    tokio::task::spawn_blocking(work)
        .await
        .unwrap_or_else(|_| Err(panicked()))
}

/// The error of a task that panicked (`spawn_local`; [`blocking`], [`caught`] and [`caught_async`] give it themselves).
/// Without the panic's message, which may hold a path or a secret and would get into the plugin's log.
pub fn panicked() -> Error {
    Error::new("PanicException", "the log has its file and line")
}

/// `work`, whose panic is the error [`panicked`], for code that has something to put back or go on with after it. `work`
/// may borrow; what it changed until the panic stays changed, so check that the caller can go on with it.
///
/// ```
/// let mut games = vec![70];
/// let result = dk::caught(|| {
///     games.push(80);
///     panic!("a bug")
/// });
/// assert_eq!((games, result), (vec![70, 80], Err::<(), _>(dk::panicked())));
/// ```
pub fn caught<T>(work: impl FnOnce() -> Result<T, Error>) -> Result<T, Error> {
    // deliberate: the caller answers for what it borrowed, as the text above says
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(work)).unwrap_or_else(|_| Err(panicked()))
}

/// [`caught`] for a future. After a panic it is over, with its locks and borrows released, before the caller goes on.
pub async fn caught_async<T>(work: impl Future<Output = Result<T, Error>>) -> Result<T, Error> {
    let mut work = std::pin::pin!(work);
    std::future::poll_fn(|cx| {
        caught(|| Ok(work.as_mut().poll(cx))).unwrap_or_else(|e| std::task::Poll::Ready(Err(e)))
    })
    .await
}

/// The Rust examples of the guide, compiled and run with the doc tests.
#[cfg(doctest)]
#[doc = include_str!("../../../docs/GUIDE.md")]
struct Guide;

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
        assert_eq!(e, super::panicked());
        assert!(!e.message().contains("token123"), "{}", e.message());
    }

    #[test]
    fn a_caught_panic_is_the_same_error_and_leaves_its_place_for_the_log() {
        // the log's line comes from the panic hook (dk_plugin's log_panics)
        thread_local!(static SEEN: std::cell::RefCell<Vec<u32>> = const { std::cell::RefCell::new(vec![]) });
        let before = std::panic::take_hook();
        std::panic::set_hook(Box::new(move |panic| {
            SEEN.with_borrow_mut(|seen| seen.extend(panic.location().map(|at| at.line())));
            before(panic);
        }));
        let mut kept = vec![];
        let result = caught(|| -> Result<(), Error> {
            kept.push(1);
            panic!("secret=token123")
        });
        assert_eq!((result, kept), (Err(panicked()), vec![1]));
        assert_eq!(SEEN.take(), [line!() - 3]);

        assert_eq!(caught(|| Ok(5)), Ok(5));
        assert_eq!(
            caught(|| Err::<(), _>(Error::refusal("no"))),
            Err(Error::refusal("no"))
        );
    }

    #[tokio::test]
    async fn a_panicked_future_is_over_with_its_locks_and_borrows_released() {
        let (lock, data) = (tokio::sync::Mutex::new(()), std::cell::RefCell::new(0));
        let work = async |bug: bool| {
            let _guard = lock.lock().await;
            tokio::task::yield_now().await; // the panic comes in a later poll
            let mut data = data.borrow_mut();
            *data += 1;
            assert!(!bug, "secret=token123");
            Ok(*data)
        };
        assert_eq!(caught_async(work(true)).await, Err(panicked()));
        assert!(lock.try_lock().is_ok() && data.try_borrow_mut().is_ok());
        assert_eq!(caught_async(work(false)).await, Ok(2));
        let refused = async { Err::<(), _>(Error::refusal("no")) };
        assert_eq!(caught_async(refused).await, Err(Error::refusal("no")));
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
        assert!(super::home_from([None, some("relative")]).is_err());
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
    fn system_errors_are_told_apart_by_errno_and_shown_without_their_path() {
        let e = Error::from(std::io::Error::from(std::io::ErrorKind::NotFound));
        assert_eq!(e.errno(), Some(ENOENT));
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
        assert_eq!(Error::other("bad").shown(), "bad");
        let e = Error::from(std::io::Error::other("odd"));
        assert_eq!((e.name(), e.shown().as_str()), ("OSError", "OSError"));
    }

    #[test]
    fn an_error_survives_a_trip_through_io() {
        let e = Error::new("Damaged", "x");
        assert_eq!(Error::from(std::io::Error::from(e.clone())), e);
    }
}
