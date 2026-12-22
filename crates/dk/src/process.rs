// SPDX-License-Identifier: GPL-3.0-or-later
// Additional terms under GPL section 7: see ADDITIONAL-TERMS.md

//! The one way a plugin backend runs another program (`dk_process.py`: `system_env` and `run`).
//!
//! - Children get the system's libraries: `LD_LIBRARY_PATH(_ORIG)`, `LD_PRELOAD`, `LD_AUDIT`, `OPENSSL_CONF`,
//!   `OPENSSL_MODULES`, `PYTHONHOME` and `PYTHONPATH` of Decky's frozen bundle are removed; everything else is passed
//!   on, and a `PATH` exists even when Decky's has none. The plugin's own environment is never changed.
//! - [`run`]: always a timeout (the child is killed, then a [`TIMED_OUT`] error), stdin from
//!   /dev/null unless input is given, never a shell (an argv list), `LC_ALL=C.UTF-8` by default, a non-zero exit
//!   returned (or `CalledProcessError` with `check`), a missing program a `FileNotFoundError`.
//! - Children start only from the thread of the plugin's event loop (dk-plugin runs everything on one thread;
//!   [`run`] feeds input with `spawn_local`). Never call [`run`] from `spawn_blocking` or another thread of your own.
//! - A child lives no longer than its [`run`] call: on the timeout, or when the call's future is dropped (the plugin
//!   stops), it is killed (`kill_on_drop`) and reaped. No parent-death signal is set, so a child of a backend that
//!   is killed outright (SIGKILL) runs on until it ends by itself; the timeout bounds that.
//!
//! - Emulated backend (an x86-64 backend under FEX on an ARM handheld, e.g. Decky on an Odin 3): [`emulated`] tells,
//!   and [`host_path`] turns a system program's path into the host's own native one (`/proc/self/root/...`), past the
//!   emulator's view of `/`.
//!
//! - [`session_env`] (DeckyEQ): for a user plugin talking to the user's session (PipeWire, PulseAudio, D-Bus),
//!   [`system_env`] plus HOME of the running user and `XDG_RUNTIME_DIR=/run/user/<uid>`, set only when that folder is
//!   this user's own; a session that is not up yet leaves it unset, so the caller can build the env again later. An
//!   inherited `XDG_RUNTIME_DIR` that is not a folder of this user (root's, from Decky's service) is removed, never
//!   passed on. `DBUS_SESSION_BUS_ADDRESS=unix:path=<runtime>/bus` is set when that is a socket of this user; an
//!   inherited address that is not a unix:path to this user's own socket is removed.
//! - [`which`]: `shutil.which` with this process's PATH.
//! - Long-lived children (`dk_process.spawn`): [`crate::sys::die_with_plugin`] on the plugin's own
//!   `tokio::process::Command` gives the child SIGTERM when the plugin ends, even when it is killed outright.
//!
//! Deliberately not here yet (each comes with the first plugin that needs it): `run_helper`.

use std::collections::BTreeMap;
use std::ffi::{OsStr, OsString};
use std::path::PathBuf;
use std::process::Stdio;
use std::time::Duration;

use tokio::io::AsyncWriteExt;

use crate::Error;

const BLOCKED: [&str; 8] = [
    "LD_LIBRARY_PATH",
    "LD_LIBRARY_PATH_ORIG",
    "LD_PRELOAD",
    "LD_AUDIT",
    "OPENSSL_CONF",
    "OPENSSL_MODULES",
    "PYTHONHOME",
    "PYTHONPATH",
];

/// The name of the error when a program did not end in time and was killed.
pub const TIMED_OUT: &str = "TimeoutExpired";
/// The name of the error when a program ended with a failure and [`Options::check`] is set.
pub const FAILED: &str = "CalledProcessError";

/// The host's own `/`, past an emulator's (FEX's) view of it.
pub const HOST_ROOT: &str = "/proc/self/root";

/// The ELF machine of the processor this program was built for (`e_machine`).
const OWN_MACHINE: u16 = if cfg!(target_arch = "aarch64") {
    183
} else {
    62
};

/// The ELF machine (`e_machine`, bytes 18-19, little-endian) of a program, or `None` when it is not an ELF program.
fn elf_machine(path: &std::path::Path) -> Option<u16> {
    use std::io::Read;
    let mut header = [0; 20];
    std::fs::File::open(path)
        .ok()?
        .read_exact(&mut header)
        .ok()?;
    (header[..4] == *b"\x7fELF").then(|| u16::from_le_bytes([header[18], header[19]]))
}

/// Whether a host whose python3 is at `host_python` runs this program under an emulator; unreadable means no.
fn emulated_on(host_python: &std::path::Path) -> bool {
    elf_machine(host_python).is_some_and(|host| host != OWN_MACHINE)
}

/// True when this program runs under an emulator for another processor than the host's (`dk_process.emulated`:
/// the host's `/usr/bin/python3` is for another one). Read once.
pub fn emulated() -> bool {
    static EMULATED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *EMULATED.get_or_init(|| {
        emulated_on(std::path::Path::new(&format!(
            "{HOST_ROOT}/usr/bin/python3"
        )))
    })
}

/// The host's own copy of an absolute system program: under emulation the emulator's `/` holds copies for the
/// emulated processor (slow, or missing), so the native one is reached through [`HOST_ROOT`].
pub fn host_path(path: &str) -> String {
    host_path_if(emulated(), path)
}

fn host_path_if(emulated: bool, path: &str) -> String {
    match emulated && path.starts_with('/') {
        true => format!("{HOST_ROOT}{path}"),
        false => path.to_owned(),
    }
}

/// An environment for a child.
pub type Env = BTreeMap<OsString, OsString>;

/// This process's environment without the loader, OpenSSL and Python path variables of Decky's bundle, plus `extra`.
pub fn system_env(extra: &[(&str, &str)]) -> Env {
    let mut env: Env = std::env::vars_os()
        .filter(|(key, _)| !BLOCKED.iter().any(|b| OsStr::new(b) == key))
        .collect();
    env.entry("PATH".into())
        .or_insert_with(|| "/usr/bin:/bin:/usr/sbin:/sbin".into());
    for (key, value) in extra {
        env.insert(key.into(), value.into());
    }
    env
}

/// [`system_env`] with the running user's HOME and, when they are theirs, `XDG_RUNTIME_DIR` and the session D-Bus
/// address (see the module's guarantees), plus `extra` (`dk_process.session_env`).
pub fn session_env(extra: &[(&str, &str)]) -> Env {
    let mut env = system_env(&[]);
    #[cfg(unix)]
    {
        use std::os::unix::fs::{FileTypeExt, MetadataExt};
        let uid = nix::unistd::geteuid();
        // absolute, of this kind and this user's (os.stat follows links, as Python's _owned does)
        let owned = |path: &OsStr, socket: bool| {
            let text = path.to_string_lossy();
            text.starts_with('/')
                && std::fs::metadata(path).is_ok_and(|m| {
                    m.uid() == uid.as_raw()
                        && if socket {
                            m.file_type().is_socket()
                        } else {
                            m.is_dir()
                        }
                })
        };
        if let Ok(Some(user)) = nix::unistd::User::from_uid(uid) {
            env.insert("HOME".into(), user.dir.into_os_string());
        }
        let runtime = format!("/run/user/{uid}");
        if owned(OsStr::new(&runtime), false) {
            env.insert("XDG_RUNTIME_DIR".into(), runtime.into());
        } else if !env
            .get(OsStr::new("XDG_RUNTIME_DIR"))
            .is_some_and(|v| owned(v, false))
        {
            env.remove(OsStr::new("XDG_RUNTIME_DIR")); // not up yet, or another user's (root's)
        }
        let bus_of = |runtime: &OsStr| {
            let mut bus = runtime.to_owned();
            bus.push("/bus");
            bus
        };
        let runtime = env.get(OsStr::new("XDG_RUNTIME_DIR")).cloned();
        let inherited = env
            .get(OsStr::new("DBUS_SESSION_BUS_ADDRESS"))
            .map(|v| v.to_string_lossy().into_owned())
            .unwrap_or_default();
        if let Some(runtime) = runtime.filter(|r| !r.is_empty() && owned(&bus_of(r), true)) {
            let mut address = OsString::from("unix:path=");
            address.push(bus_of(&runtime));
            env.insert("DBUS_SESSION_BUS_ADDRESS".into(), address);
        } else if !inherited
            .strip_prefix("unix:path=")
            .is_some_and(|p| owned(OsStr::new(p), true))
        {
            env.remove(OsStr::new("DBUS_SESSION_BUS_ADDRESS"));
        }
    }
    for (key, value) in extra {
        env.insert(key.into(), value.into());
    }
    env
}

/// `shutil.which(name)`: the first executable file of that name in this process's PATH (`os.defpath` without one),
/// or `name` itself when it holds a `/`.
pub fn which(name: &str) -> Option<PathBuf> {
    let path = std::env::var_os("PATH").unwrap_or_else(|| "/bin:/usr/bin".into());
    which_in(name, &path)
}

fn which_in(name: &str, path: &OsStr) -> Option<PathBuf> {
    let usable = |candidate: &std::path::Path| {
        candidate.is_file() && {
            #[cfg(unix)]
            {
                nix::unistd::access(candidate, nix::unistd::AccessFlags::X_OK).is_ok()
            }
            #[cfg(not(unix))]
            true
        }
    };
    if name.contains('/') {
        let candidate = PathBuf::from(name);
        return usable(&candidate).then_some(candidate);
    }
    let mut seen = std::collections::HashSet::new();
    for folder in std::env::split_paths(path) {
        if !seen.insert(folder.clone()) {
            continue;
        }
        let candidate = folder.join(name);
        if usable(&candidate) {
            return Some(candidate);
        }
    }
    None
}

/// How [`run`] runs a program (`subprocess.run`'s arguments).
#[derive(Clone, Debug, Default)]
pub struct Options {
    /// The child's whole environment; `None`: `system_env` with `LC_ALL=C.UTF-8`.
    pub env: Option<Env>,
    /// Bytes for its stdin (otherwise /dev/null).
    pub input: Option<Vec<u8>>,
    /// Its working folder.
    pub cwd: Option<PathBuf>,
    /// A non-zero exit is a `CalledProcessError`.
    pub check: bool,
}

/// What a finished program left (`CompletedProcess`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Output {
    /// Its exit code; `-N` when signal N ended it, as in Python.
    pub returncode: i32,
    /// Its output.
    pub stdout: Vec<u8>,
    /// Its error output.
    pub stderr: Vec<u8>,
}

impl Output {
    /// stdout as text, undecodable bytes replaced (`errors="replace"`).
    pub fn stdout_text(&self) -> String {
        String::from_utf8_lossy(&self.stdout).into_owned()
    }

    /// stderr as text, undecodable bytes replaced.
    pub fn stderr_text(&self) -> String {
        String::from_utf8_lossy(&self.stderr).into_owned()
    }
}

/// The argv list for the texts of errors: `["prog", "arg"]`.
fn argv_repr<S: AsRef<OsStr>>(argv: &[S]) -> String {
    let parts: Vec<String> = argv
        .iter()
        .map(|a| a.as_ref().to_string_lossy().into_owned())
        .collect();
    format!("{parts:?}")
}

/// A timeout given in seconds, as the messages show it.
pub(crate) fn seconds(timeout: Duration) -> String {
    let secs = timeout.as_secs_f64();
    match secs.fract() == 0.0 {
        true => format!("{secs:.0}"),
        false => format!("{secs}"),
    }
}

/// `subprocess.run(argv, timeout=...)` with no stdin and the system's libraries (see the module's guarantees).
pub async fn run<S: AsRef<OsStr>>(
    argv: &[S],
    timeout: Duration,
    options: Options,
) -> Result<Output, Error> {
    let Some((program, args)) = argv.split_first() else {
        return Err(Error::new(crate::INVALID, "no program to run"));
    };
    let mut command = tokio::process::Command::new(program);
    command
        .args(args)
        .env_clear()
        .envs(
            options
                .env
                .clone()
                .unwrap_or_else(|| system_env(&[("LC_ALL", "C.UTF-8")])),
        )
        .stdin(if options.input.is_some() {
            Stdio::piped()
        } else {
            Stdio::null()
        })
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    if let Some(cwd) = &options.cwd {
        command.current_dir(cwd);
    }
    #[cfg(windows)]
    command.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    let mut child = command.spawn().map_err(|e| {
        let error = Error::from(e);
        let name = program.as_ref().to_string_lossy();
        Error::os(error.errno(), &format!("{name:?}"))
    })?;
    if let (Some(input), Some(mut stdin)) = (options.input, child.stdin.take()) {
        // fed beside the wait: a child that fills its output before reading all input must not block us
        tokio::task::spawn_local(async move {
            let _ = stdin.write_all(&input).await;
        });
    }
    let output = match tokio::time::timeout(timeout, child.wait_with_output()).await {
        Ok(output) => output?,
        // wait_with_output took the child: dropping it kills the program (kill_on_drop) and the runtime reaps it
        Err(_) => {
            let message = format!(
                "Command '{}' timed out after {} seconds",
                argv_repr(argv),
                seconds(timeout)
            );
            return Err(Error::new(TIMED_OUT, message));
        }
    };
    let returncode = code(&output.status);
    if options.check && returncode != 0 {
        let how = match returncode < 0 {
            true => format!(
                "died with <Signals.{}: {}>",
                signal_name(-returncode),
                -returncode
            ),
            false => format!("returned non-zero exit status {returncode}"),
        };
        return Err(Error::new(
            FAILED,
            format!("Command '{}' {how}.", argv_repr(argv)),
        ));
    }
    Ok(Output {
        returncode,
        stdout: output.stdout,
        stderr: output.stderr,
    })
}

fn code(status: &std::process::ExitStatus) -> i32 {
    #[cfg(unix)]
    {
        use std::os::unix::process::ExitStatusExt;
        if let Some(signal) = status.signal() {
            return -signal;
        }
    }
    status.code().unwrap_or(-1)
}

fn signal_name(n: i32) -> &'static str {
    match n {
        1 => "SIGHUP",
        2 => "SIGINT",
        6 => "SIGABRT",
        9 => "SIGKILL",
        11 => "SIGSEGV",
        13 => "SIGPIPE",
        15 => "SIGTERM",
        _ => "SIG?",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn block_on<F: std::future::Future>(f: F) -> F::Output {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        tokio::task::LocalSet::new().block_on(&runtime, f)
    }

    #[test]
    fn children_get_system_libraries_and_everything_else() {
        let name = "process::tests::children_get_system_libraries_and_everything_else";
        let mut decky = BLOCKED.map(|name| (name, OsStr::new("bundle"))).to_vec();
        decky.push(("DK_TEST_OTHER", OsStr::new("kept")));
        if !crate::again_with(name, &decky) {
            return;
        }
        let env = system_env(&[("EXTRA", "1")]);
        for name in BLOCKED {
            assert!(!env.contains_key(OsStr::new(name)), "{name}");
        }
        assert!(env.contains_key(OsStr::new("PATH")));
        assert_eq!(env[OsStr::new("DK_TEST_OTHER")], "kept");
        assert_eq!(env[OsStr::new("EXTRA")], "1");
    }

    #[test]
    fn an_emulated_backend_runs_the_hosts_native_programs() {
        assert_eq!(
            host_path_if(true, "/usr/bin/xprop"),
            "/proc/self/root/usr/bin/xprop"
        );
        assert_eq!(
            host_path_if(true, "xprop"),
            "xprop",
            "only absolute paths are mapped"
        );
        assert_eq!(host_path_if(false, "/usr/bin/xprop"), "/usr/bin/xprop");
        let dir = crate::TempDir::new();
        let elf = |machine: u16| {
            let mut header = b"\x7fELF".to_vec();
            header.resize(18, 0);
            header.extend(machine.to_le_bytes());
            header
        };
        let other = if OWN_MACHINE == 62 { 183 } else { 62 };
        std::fs::write(dir.join("other"), elf(other)).unwrap();
        std::fs::write(dir.join("same"), elf(OWN_MACHINE)).unwrap();
        std::fs::write(dir.join("short"), b"\x7fELF").unwrap();
        std::fs::write(dir.join("text"), b"#!/bin/sh\nexit 0\n").unwrap();
        assert!(emulated_on(&dir.join("other")));
        assert!(!emulated_on(&dir.join("same")));
        for unreadable in ["short", "text", "missing"] {
            assert!(!emulated_on(&dir.join(unreadable)), "{unreadable}");
        }
        #[cfg(target_os = "linux")]
        if std::path::Path::new("/usr/bin/python3").exists() {
            assert!(!emulated(), "the test machine itself is not emulated");
            assert_eq!(host_path("/usr/bin/xprop"), "/usr/bin/xprop");
        }
    }

    #[test]
    #[cfg(unix)]
    fn which_finds_executables_on_the_path_in_order() {
        use std::os::unix::fs::PermissionsExt;
        let dir = crate::TempDir::new();
        for (folder, mode) in [("a", 0o644), ("b", 0o755), ("c", 0o755)] {
            std::fs::create_dir(dir.join(folder)).unwrap();
            let tool = dir.join(folder).join("tool");
            std::fs::write(&tool, b"#!/bin/sh\n").unwrap();
            std::fs::set_permissions(&tool, std::fs::Permissions::from_mode(mode)).unwrap();
        }
        std::fs::create_dir(dir.join("c").join("folder")).unwrap();
        let path = std::env::join_paths(["a", "b", "c"].map(|f| dir.join(f))).unwrap();
        assert_eq!(
            which_in("tool", &path),
            Some(dir.join("b").join("tool")),
            "not executable in a"
        );
        assert_eq!(which_in("folder", &path), None, "a folder is no program");
        assert_eq!(which_in("missing", &path), None);
        let absolute = dir.join("b").join("tool");
        assert_eq!(
            which_in(absolute.to_str().unwrap(), OsStr::new("")),
            Some(absolute)
        );
        let sh = which("sh").expect("in this process's own PATH");
        assert!(sh.is_absolute() && sh.ends_with("sh"), "{sh:?}");
    }

    #[test]
    #[cfg(unix)]
    fn the_session_env_names_only_this_users_own_session() {
        use std::os::unix::fs::{FileTypeExt, MetadataExt};
        let uid = nix::unistd::geteuid();
        let not_ours = if uid.is_root() { "/missing" } else { "/" };
        let inherited = [
            ("XDG_RUNTIME_DIR", OsStr::new(not_ours)),
            (
                "DBUS_SESSION_BUS_ADDRESS",
                OsStr::new("unix:path=/dev/null"),
            ),
        ];
        let name = "process::tests::the_session_env_names_only_this_users_own_session";
        if !crate::again_with(name, &inherited) {
            return;
        }
        let env = session_env(&[("LC_ALL", "C.UTF-8")]);
        let home = nix::unistd::User::from_uid(uid).unwrap().unwrap().dir;
        assert_eq!(env[OsStr::new("HOME")], home.as_os_str());
        assert_eq!(env[OsStr::new("LC_ALL")], "C.UTF-8");
        for name in BLOCKED {
            assert!(!env.contains_key(OsStr::new(name)), "{name}");
        }
        // whether this user's session is up depends on the machine; the test below has both
        let own = |path: &str| std::fs::metadata(path).is_ok_and(|m| m.uid() == uid.as_raw());
        let runtime = format!("/run/user/{uid}");
        let bus = format!("{runtime}/bus");
        let address = format!("unix:path={bus}");
        let is_socket = std::fs::metadata(&bus).is_ok_and(|m| m.file_type().is_socket());
        assert_eq!(
            env.get(OsStr::new("XDG_RUNTIME_DIR")),
            own(&runtime).then_some(&runtime.into())
        );
        assert_eq!(
            env.get(OsStr::new("DBUS_SESSION_BUS_ADDRESS")),
            (own(&bus) && is_socket).then_some(&address.into())
        );
    }

    /// Needs root: `--ignored owners` as root (build/check-rust.sh).
    #[test]
    #[cfg(unix)]
    #[ignore]
    fn owners_as_root_the_session_env_keeps_only_the_users_own_folder_and_socket() {
        use std::os::unix::{fs::chown, net::UnixListener};
        const USER: u32 = 54_321; // nobody has it, so no session of theirs is up
        const NAMES: [(&str, &str); 2] = [
            ("XDG_RUNTIME_DIR", "DK_TEST_RUNTIME"),
            ("DBUS_SESSION_BUS_ADDRESS", "DK_TEST_BUS"),
        ];
        if std::env::var_os("DK_TEST_RUNTIME").is_some() {
            std::env::set_current_dir("/").unwrap();
            nix::unistd::seteuid(USER.into()).unwrap();
            let env = session_env(&[]);
            for (name, expected) in NAMES {
                let value = env.get(OsStr::new(name)).cloned().unwrap_or_default();
                assert_eq!(value, std::env::var_os(expected).unwrap(), "{name}");
            }
            return;
        }
        let becomes = |inherited: [&str; 2], expected: [&str; 2]| {
            let [(runtime, runtime_after), (bus, bus_after)] = NAMES;
            let env = [
                (runtime, inherited[0]),
                (bus, inherited[1]),
                (runtime_after, expected[0]),
                (bus_after, expected[1]),
            ];
            let name = "process::tests::owners_as_root_the_session_env_keeps_only_the_users_own_folder_and_socket";
            crate::again_with(name, &env.map(|(key, value)| (key, OsStr::new(value))));
        };
        let dir = crate::TempDir::new();
        let folder = |name: &str, owner: u32, bus_owner: Option<u32>| {
            let path = dir.join(name);
            std::fs::create_dir(&path).unwrap();
            chown(&path, Some(owner), None).unwrap();
            if let Some(owner) = bus_owner {
                UnixListener::bind(path.join("bus")).unwrap();
                chown(path.join("bus"), Some(owner), None).unwrap();
            }
            path.to_str().unwrap().to_owned()
        };
        let own = folder("own", USER, None);
        let roots = folder("roots", 0, None);
        let with_bus = folder("with-bus", USER, Some(USER));
        let with_roots_bus = folder("with-roots-bus", USER, Some(0));
        let bus = format!("{with_bus}/bus");
        let bus_address = format!("unix:path={bus}");

        becomes([&own, ""], [&own, ""]);
        for other in [&roots, &bus, &own[1..], "/missing"] {
            becomes([other, ""], ["", ""]);
        }
        becomes([&own, &bus_address], [&own, &bus_address]);
        for other in [
            format!("unix:path={with_roots_bus}/bus"),
            format!("unix:path={own}"),
            format!("unix:path={}", &bus[1..]),
            bus.clone(),
        ] {
            becomes([&own, &other], [&own, ""]);
        }
        becomes([&with_bus, ""], [&with_bus, &bus_address]);
        becomes([&with_roots_bus, ""], [&with_roots_bus, ""]);

        let session = crate::TempDir(format!("/run/user/{USER}").into());
        std::fs::create_dir_all(&session.0).unwrap();
        becomes([&own, ""], [&own, ""]);
        chown(&session.0, Some(USER), None).unwrap();
        becomes([&own, ""], [session.0.to_str().unwrap(), ""]);
    }

    #[test]
    fn a_missing_program_is_a_file_not_found_error() {
        let e = block_on(run(
            &["dk-no-such-program"],
            Duration::from_secs(5),
            Options::default(),
        ))
        .unwrap_err();
        assert_eq!(e.errno(), Some(crate::ENOENT));
        assert_eq!(
            e.message(),
            "[Errno 2] No such file or directory: \"dk-no-such-program\""
        );
        assert_eq!(e.shown(), "No such file or directory");
    }

    #[cfg(unix)]
    mod posix {
        use super::*;

        #[test]
        fn run_uses_that_environment_and_a_utf8_locale_without_stdin() {
            let script = "echo \"$LC_ALL|${LD_PRELOAD-unset}\"; cat";
            let out = block_on(run(
                &["/bin/sh", "-c", script],
                Duration::from_secs(5),
                Options::default(),
            ))
            .unwrap();
            assert_eq!(
                (out.returncode, out.stdout_text().as_str()),
                (0, "C.UTF-8|unset\n")
            );
            let env = Some(Env::from([("A".into(), "x".into())]));
            let options = Options {
                env,
                input: Some(b"in".to_vec()),
                ..Default::default()
            };
            let out = block_on(run(
                &["/bin/sh", "-c", "printf \"$A\"; cat"],
                Duration::from_secs(5),
                options,
            ))
            .unwrap();
            assert_eq!(
                out.stdout, b"xin",
                "a given env is used as it is, input reaches the child"
            );
        }

        #[test]
        fn a_hanging_program_is_stopped() {
            let started = std::time::Instant::now();
            let e = block_on(run(
                &["sleep", "10"],
                Duration::from_millis(300),
                Options::default(),
            ))
            .unwrap_err();
            assert_eq!(e.name(), TIMED_OUT);
            assert_eq!(
                e.message(),
                "Command '[\"sleep\", \"10\"]' timed out after 0.3 seconds"
            );
            assert!(started.elapsed() < Duration::from_secs(3));
        }

        #[test]
        fn exit_codes_and_check_are_subprocess_runs() {
            let out = block_on(run(
                &["/bin/sh", "-c", "echo e >&2; exit 3"],
                Duration::from_secs(5),
                Options::default(),
            ));
            let out = out.unwrap();
            assert_eq!((out.returncode, out.stderr_text().as_str()), (3, "e\n"));
            let check = Options {
                check: true,
                ..Default::default()
            };
            let e = block_on(run(
                &["/bin/sh", "-c", "exit 3"],
                Duration::from_secs(5),
                check.clone(),
            ))
            .unwrap_err();
            assert_eq!(
                e.message(),
                "Command '[\"/bin/sh\", \"-c\", \"exit 3\"]' returned non-zero exit status 3."
            );
            let out = block_on(run(
                &["/bin/sh", "-c", "kill -9 $$"],
                Duration::from_secs(5),
                Options::default(),
            ));
            assert_eq!(out.unwrap().returncode, -9);
            let e = block_on(run(
                &["/bin/sh", "-c", "kill -15 $$"],
                Duration::from_secs(5),
                check,
            ))
            .unwrap_err();
            assert_eq!(
                e.message(),
                "Command '[\"/bin/sh\", \"-c\", \"kill -15 $$\"]' died with <Signals.SIGTERM: 15>."
            );
        }

        #[test]
        fn output_is_text_and_undecodable_bytes_do_not_fail() {
            let out = block_on(run(
                &["printf", "a\\377b"],
                Duration::from_secs(5),
                Options::default(),
            ))
            .unwrap();
            assert_eq!(out.stdout_text(), "a\u{fffd}b");
        }
    }
}
