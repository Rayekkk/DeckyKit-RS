// SPDX-License-Identifier: GPL-3.0-or-later
// Additional terms under GPL section 7: see ADDITIONAL-TERMS.md
//! A backend started by the loader itself, without shim/main.py: the program of examples/contract.rs is run and spoken to
//! as DeckyReloaded does it, over its socket and with signals.
#![cfg(unix)]

use std::io::{BufRead as _, BufReader, Write as _};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitStatus};
use std::time::{Duration, Instant, SystemTime};

use dk_plugin::{Value, json};

const WAIT: Duration = Duration::from_secs(20);

/// The folder of one test, removed at its end.
struct Place(PathBuf);

impl Place {
    fn new(name: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("dk-native-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("data")).unwrap();
        Self(dir)
    }

    fn steps(&self) -> Vec<String> {
        let text = std::fs::read_to_string(self.0.join("data/steps.txt")).unwrap_or_default();
        text.lines()
            .map(|l| l.split(' ').next().unwrap().to_owned())
            .collect()
    }

    fn lock(&self) -> PathBuf {
        self.0.join("data/.drl-backend.lock")
    }
}

impl Drop for Place {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

struct Backend {
    child: Child,
    socket: PathBuf,
}

impl Drop for Backend {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

impl Backend {
    /// Runs the example with Decky's environment and `env` on top.
    fn start(place: &Path, socket: &str, env: &[(&str, &str)]) -> Self {
        let deps = std::env::current_exe().unwrap();
        let program = deps.ancestors().nth(2).unwrap().join("examples/contract");
        let socket = place.join(socket);
        let child = Command::new(program)
            .env_remove("DRL_PLUGIN_LOG")
            .env("DRL_PLUGIN_SOCKET", &socket)
            .env("DECKY_PLUGIN_NAME", "Native Test")
            .env("DECKY_PLUGIN_RUNTIME_DIR", place.join("data"))
            .env("DECKY_PLUGIN_LOG_DIR", place.join("logs"))
            .envs(env.iter().copied())
            .stderr(std::fs::File::create(place.join("stderr.txt")).unwrap())
            .spawn()
            .expect("cargo builds the example with the tests");
        Self { child, socket }
    }

    fn connect(&self) -> Connection {
        let stream = until("the socket", || UnixStream::connect(&self.socket).ok());
        stream.set_read_timeout(Some(WAIT)).unwrap();
        Connection {
            read: BufReader::new(stream.try_clone().unwrap()),
            write: stream,
        }
    }

    fn stop(&self) {
        let pid = self.child.id().to_string();
        let sent = Command::new("kill").args(["-TERM", &pid]).status().unwrap();
        assert!(sent.success());
    }

    fn ended(&mut self) -> ExitStatus {
        until("the end of the backend", || self.child.try_wait().unwrap())
    }

    fn runs(&mut self) -> bool {
        std::thread::sleep(Duration::from_millis(400));
        self.child.try_wait().unwrap().is_none()
    }
}

struct Connection {
    read: BufReader<UnixStream>,
    write: UnixStream,
}

impl Connection {
    fn send(&mut self, line: &Value) {
        writeln!(self.write, "{line}").unwrap();
    }

    fn line(&mut self) -> Value {
        let mut line = String::new();
        self.read.read_line(&mut line).unwrap();
        serde_json::from_str(&line).unwrap()
    }

    fn call(&mut self, method: &str, args: &Value) -> Value {
        self.send(&json!({"id": 1, "method": method, "args": args}));
        self.line()
    }
}

fn until<T>(what: &str, mut check: impl FnMut() -> Option<T>) -> T {
    let end = Instant::now() + WAIT;
    loop {
        if let Some(found) = check() {
            return found;
        }
        assert!(Instant::now() < end, "timed out: {what}");
        std::thread::sleep(Duration::from_millis(20));
    }
}

const LOADER: &[(&str, &str)] = &[
    ("DRL_VERSION", "1.2.3"),
    ("DRL_FEATURES", "updates,,events"),
    ("DECKY_PLUGIN_SETTINGS_DIR", "/s"),
    ("DECKY_PLUGIN_DIR", "/p"),
    ("DECKY_USER_HOME", "/u"),
];

#[test]
fn a_loader_connects_twice_gets_the_events_and_stops_it() {
    let place = Place::new("loader");
    let mut backend = Backend::start(&place.0, "a.sock", LOADER);
    let (mut calls, mut events) = (backend.connect(), backend.connect());
    assert_eq!(
        calls.call("loader", &json!([]))["res"],
        json!({"available": true, "version": "1.2.3", "features": ["updates", "events"],
               "folders": ["/s", "/p", "/u"]})
    );
    events.send(&json!({"events": true}));
    assert_eq!(events.call("echo", &json!([]))["success"], true); // so the line before it was read
    assert_eq!(calls.call("emit", &json!(["x"]))["res"], Value::Null);
    assert_eq!(
        events.line(),
        json!({"type": 2, "event": "contract_event", "args": ["x"]})
    );
    drop(calls);
    assert!(backend.runs(), "a closed connection is no stop");
    let mut calls = backend.connect();
    calls.send(&json!({"uninstall": true, "confirm": true}));
    assert_eq!(calls.line(), json!({}));
    assert!(place.lock().exists());
    backend.stop();
    assert_eq!(backend.ended().code(), Some(0));
    assert_eq!(
        place.steps(),
        ["start", "migration", "main", "unload", "uninstall"]
    );
    assert!(!place.lock().exists(), "the lock goes with the plugin");
    assert!(!backend.socket.exists());
}

#[test]
fn under_the_shim_the_first_connection_is_its_life() {
    let place = Place::new("shim");
    let mut backend = Backend::start(&place.0, "a.sock", &[]);
    let mut shim = backend.connect();
    let mut other = backend.connect();
    assert_eq!(other.call("emit", &json!(["x"]))["success"], true);
    assert_eq!(
        shim.line()["event"],
        "contract_event",
        "events go to the first connection"
    );
    let loader = &shim.call("loader", &json!([]))["res"];
    assert_eq!(
        (
            &loader["available"],
            &loader["version"],
            &loader["features"]
        ),
        (&json!(false), &Value::Null, &json!([]))
    );
    shim.send(&json!({"lifecycle": "unload", "id": "u"}));
    let reply = until("the reply", || Some(shim.line()).filter(|l| l["type"] == 1)); // the step emits too
    assert_eq!(
        reply,
        json!({"type": 1, "id": "u", "res": null, "success": true})
    );
    assert_eq!(place.steps(), ["start", "migration", "main", "unload"]);
    drop(shim);
    assert_eq!(backend.ended().code(), Some(0));
    assert_eq!(
        place.steps(),
        ["start", "migration", "main", "unload"],
        "once"
    );
    assert!(place.lock().exists(), "only an uninstall removes the lock");
}

#[test]
fn a_backend_stopped_while_it_waits_for_the_earlier_one_runs_no_step() {
    let place = Place::new("waits");
    let mut first = Backend::start(&place.0, "a.sock", LOADER);
    first.connect().call("echo", &json!([]));
    let log = place.0.join("second.log");
    let env = [LOADER, &[("DRL_PLUGIN_LOG", log.to_str().unwrap())]].concat();
    let mut second = Backend::start(&place.0, "b.sock", &env);
    second.connect();
    until("the second start", || {
        (place.steps().len() == 4).then_some(())
    });
    assert!(second.runs());
    second.stop();
    assert_eq!(second.ended().code(), Some(0));
    assert_eq!(place.steps(), ["start", "migration", "main", "start"]);
    let text = std::fs::read_to_string(&log).unwrap();
    let waits = text.matches("waiting for the earlier backend of").count();
    assert!(
        (1..3).contains(&waits),
        "every 5 s, not at every try: {text}"
    );
    assert!(first.runs());
}

#[test]
fn a_socket_it_cannot_serve_ends_it_with_an_error() {
    let place = Place::new("socket");
    let mut backend = Backend::start(&place.0, "missing/a.sock", LOADER);
    assert_eq!(backend.ended().code(), Some(1));
    assert_eq!(place.steps(), ["start"]);
}

#[test]
fn it_keeps_a_log_of_its_own_and_the_four_before() {
    let place = Place::new("log");
    let logs = place.0.join("logs");
    std::fs::create_dir_all(&logs).unwrap();
    for (name, hours) in [
        ("5.log", 5),
        ("1.log", 1),
        ("3.log", 3),
        ("2.log", 2),
        ("4.log", 4),
        ("9.txt", 9),
    ] {
        let file = std::fs::File::create(logs.join(name)).unwrap();
        file.set_modified(SystemTime::now() - Duration::from_secs(hours * 3600))
            .unwrap();
    }
    let env = [LOADER, &[("CONTRACT_PANIC", "1")]].concat();
    let backend = Backend::start(&place.0, "a.sock", &env);
    let mut calls = backend.connect();
    assert_eq!(calls.call("fail", &json!([]))["res"], "it failed");
    let mut names: Vec<String> = std::fs::read_dir(&logs)
        .unwrap()
        .map(|e| e.unwrap().file_name().into_string().unwrap())
        .collect();
    names.sort();
    let own: Vec<String> = names.iter().filter(|n| n.len() > 5).cloned().collect();
    names.retain(|n| n.len() == 5);
    assert_eq!(names, ["1.log", "2.log", "3.log", "4.log", "9.txt"]);
    assert_eq!(own.len(), 1, "{own:?}");
    let text = std::fs::read_to_string(logs.join(&own[0])).unwrap();
    assert!(text.contains("method fail failed: it failed"), "{text}");
    assert_eq!(panics(&text), 1, "on_main's: {text}");
    assert!(!text.contains("a mistake in on_main"), "{text}");
}

/// The time now in `zone`, from `date` itself.
fn date(zone: &str) -> String {
    let mut date = Command::new("date");
    let out = date.env("TZ", zone).arg("+%Y-%m-%d %H:%M:%S").output();
    let text = String::from_utf8(out.unwrap().stdout).unwrap();
    text.trim().to_owned()
}

#[test]
fn the_log_has_the_local_time_in_its_name_and_lines() {
    for zone in ["IST-5:30", "NST3:30"] {
        let place = Place::new("time");
        let before = date(zone);
        let env = [LOADER, &[("TZ", zone)]].concat();
        let backend = Backend::start(&place.0, "a.sock", &env);
        let mut calls = backend.connect();
        assert_eq!(calls.call("fail", &json!([]))["res"], "it failed");
        let after = date(zone);
        let mut logs = std::fs::read_dir(place.0.join("logs")).unwrap();
        let log = logs.next().unwrap().unwrap();
        let name = log.file_name().into_string().unwrap();
        let started = name.strip_suffix(".log").unwrap().replace('.', ":");
        assert!(before <= started && started <= after, "{zone}: {name}");
        let text = std::fs::read_to_string(log.path()).unwrap();
        let line = text.lines().find(|l| l.contains("it failed")).unwrap();
        let (time, _) = line[1..].split_once(',').unwrap();
        assert!(*before <= *time && *time <= *after, "{zone}: {line}");
    }
}

/// How many lines of the log give the place of a panic in the example. Built on Windows, its path has backslashes.
fn panics(log: &str) -> usize {
    let log = log.replace('\\', "/");
    let places = log
        .lines()
        .filter_map(|l| l.split_once("][ERROR]: panicked at "));
    places
        .filter_map(|(_, at)| at.split_once("examples/contract.rs:"))
        .filter(|(_, line)| line.parse::<u32>().is_ok())
        .count()
}

#[test]
fn a_panic_in_a_method_keeps_its_message_out_of_the_log_and_the_answer() {
    let place = Place::new("panic-now");
    let log = place.0.join("plugin.log");
    let env = [LOADER, &[("DRL_PLUGIN_LOG", log.to_str().unwrap())]].concat();
    let backend = Backend::start(&place.0, "a.sock", &env);
    let answer = backend.connect().call("panic_now", &json!([]));
    assert_eq!(answer["success"], false);
    assert_eq!(answer["res"], "panic_now panicked");
    let text = std::fs::read_to_string(&log).unwrap();
    assert_eq!(panics(&text), 1, "{text}");
    assert!(!text.contains("token123"), "{text}");
}

#[test]
fn a_panic_in_a_background_task_leaves_its_place_in_the_log_but_not_its_message() {
    let place = Place::new("panic");
    let log = place.0.join("plugin.log");
    let env = [LOADER, &[("DRL_PLUGIN_LOG", log.to_str().unwrap())]].concat();
    let mut backend = Backend::start(&place.0, "a.sock", &env);
    assert_eq!(
        backend.connect().call("panic_later", &json!([]))["success"],
        true
    );
    let text = until("the line in the log", || {
        std::fs::read_to_string(&log)
            .ok()
            .filter(|t| t.contains("panicked at"))
    });
    assert_eq!(panics(&text), 1, "{text}");
    let stderr = until("the handler there was before", || {
        std::fs::read_to_string(place.0.join("stderr.txt"))
            .ok()
            .filter(|t| t.contains("secret=token123"))
    });
    assert!(stderr.contains("panicked at"), "{stderr}");
    let text = std::fs::read_to_string(&log).unwrap();
    assert!(!text.contains("token123"), "{text}");
    assert!(backend.runs(), "the backend goes on");
}

/// Needs root: `--ignored owners` as root (build/check-rust.sh).
#[test]
#[ignore]
fn owners_as_root_the_lock_is_in_roots_folder_and_held() {
    let place = Place::new("root");
    let lock = Path::new("/run/drl-plugin/Native_Test____x.lock");
    let _ = std::fs::remove_file(lock);
    let env = [LOADER, &[("DECKY_PLUGIN_NAME", "Native Test/../x")]].concat();
    let mut first = Backend::start(&place.0, "a.sock", &env);
    first.connect().call("echo", &json!([]));
    assert!(
        lock.exists(),
        "a name from the plugin is only a file name there"
    );
    assert!(
        !place.lock().exists(),
        "never in a folder the user can write to"
    );
    let mut second = Backend::start(&place.0, "b.sock", &env);
    second.connect();
    until("the second start", || {
        (place.steps().len() == 4).then_some(())
    });
    assert!(second.runs(), "it waits for the first");
    assert_eq!(place.steps(), ["start", "migration", "main", "start"]);
    first.stop();
    assert_eq!(first.ended().code(), Some(0));
    until("the second backend", || {
        (place.steps().len() == 7).then_some(())
    });
    second.stop();
    assert_eq!(second.ended().code(), Some(0));
    let _ = std::fs::remove_file(lock);
}
