// SPDX-License-Identifier: GPL-3.0-or-later
// Additional terms under GPL section 7: see ADDITIONAL-TERMS.md
//! The relay as shim/main.py starts it, with this test in Decky's place: what tests/test_shim_contract.py cannot time.
#![cfg(unix)]

use std::io::{BufRead as _, BufReader, Write as _};
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use dk_plugin::{Value, json};

const WAIT: Duration = Duration::from_secs(20);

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

/// The relay of one test and its folder.
struct Relay {
    child: Child,
    dir: PathBuf,
}

impl Relay {
    /// `instead` is a shell script in the backend's place.
    fn start(name: &str, instead: Option<&str>, env: &[(&str, &str)]) -> Self {
        let dir = std::env::temp_dir().join(format!("dk-relay-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        for folder in ["data", "bin", "drl-plugin-x"] {
            std::fs::create_dir_all(dir.join(folder)).unwrap();
        }
        std::fs::write(dir.join("trial"), "tried").unwrap();
        if let Some(script) = instead {
            // written by another process: a file this one has open for writing cannot run ("Text file busy")
            let write = r#"printf '#!/bin/sh\n%s\n' "$1" > "$0" && chmod 755 "$0""#;
            let path = dir.join("bin/instead");
            let mut sh = Command::new("sh");
            sh.args(["-c", write]).arg(path).arg(script);
            assert!(sh.status().unwrap().success());
        }
        let tests = std::env::current_exe().unwrap();
        let program = tests.ancestors().nth(2).unwrap().join("examples/contract");
        let child = Command::new(program)
            .arg("relay")
            .env_remove("DRL_VERSION")
            .env("DK_DECKY_SOCKET", dir.join("decky.sock"))
            .env("DRL_PLUGIN_SOCKET", dir.join("drl-plugin-x/backend.sock"))
            .env("DK_RELAY_TRIAL", dir.join("trial"))
            .env("DRL_PLUGIN_LOG", dir.join("plugin.log"))
            .env("DECKY_PLUGIN_NAME", "Relay Test")
            .env("DECKY_PLUGIN_DIR", &dir)
            .env("DECKY_PLUGIN_RUNTIME_DIR", dir.join("data"))
            .envs(env.iter().copied())
            .stdin(Stdio::piped()) // closes when Decky dies
            .spawn()
            .expect("cargo builds the example with the tests");
        Self { child, dir }
    }

    fn connect(&self) -> Decky {
        let path = self.dir.join("decky.sock");
        let stream = until("the socket", || UnixStream::connect(&path).ok());
        stream.set_read_timeout(Some(WAIT)).unwrap();
        Decky {
            read: BufReader::new(stream.try_clone().unwrap()),
            write: stream,
        }
    }

    fn steps(&self) -> String {
        let text = std::fs::read_to_string(self.dir.join("data/steps.txt")).unwrap_or_default();
        let steps: Vec<_> = text.lines().map(|l| l.split(' ').next().unwrap()).collect();
        steps.join(" ")
    }

    fn log(&self) -> String {
        std::fs::read_to_string(self.dir.join("plugin.log")).unwrap_or_default()
    }

    /// Whether the next start stays in Python.
    fn failed(&self) -> bool {
        std::fs::read_to_string(self.dir.join("trial")).is_ok_and(|text| text == "tried")
    }

    fn signal(&self, signal: &str) {
        let pid = self.child.id().to_string();
        let sent = Command::new("kill").args([signal, &pid]).status().unwrap();
        assert!(sent.success());
    }

    fn ends(&mut self) {
        let status = until("the relay's end", || self.child.try_wait().unwrap());
        assert_eq!(status.code(), Some(0));
        assert!(!self.dir.join("decky.sock").exists());
        until("the end of the socket's folder", || {
            (!self.dir.join("drl-plugin-x").exists()).then_some(())
        });
    }
}

impl Drop for Relay {
    fn drop(&mut self) {
        // As when Decky dies: killed, it would leave a backend that still writes into the folder removed below.
        drop(self.child.stdin.take());
        let end = Instant::now() + WAIT;
        while matches!(self.child.try_wait(), Ok(None)) && Instant::now() < end {
            std::thread::sleep(Duration::from_millis(20));
        }
        let _ = self.child.kill();
        let _ = self.child.wait();
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

struct Decky {
    read: BufReader<UnixStream>,
    write: UnixStream,
}

impl Decky {
    fn send(&mut self, line: &Value) {
        writeln!(self.write, "{line}").unwrap();
    }

    fn line(&mut self) -> Value {
        let mut line = String::new();
        self.read.read_line(&mut line).unwrap();
        serde_json::from_str(&line).unwrap()
    }

    fn echoes(&mut self, id: &str) {
        let answer = self.call(id, "echo");
        assert_eq!(
            (&answer["id"], &answer["success"]),
            (&json!(id), &json!(true)),
            "{answer}"
        );
    }

    fn call(&mut self, id: &str, method: &str) -> Value {
        self.send(&json!({"type": 0, "id": id, "method": method, "args": []}));
        self.line()
    }
}

#[test]
fn an_uninstall_announced_right_before_the_signal_counts() {
    // connected before, and only for the announcement
    for before in [true, false] {
        let mut relay = Relay::start(&format!("uninstall-{before}"), None, &[]);
        let early = before.then(|| relay.connect());
        until("the backend", || {
            (relay.steps() == "start migration main").then_some(())
        });
        std::thread::sleep(Duration::from_millis(300)); // the relay connects to it
        relay.signal("-STOP"); // so it finds the line and the signal together
        let mut decky = early.unwrap_or_else(|| relay.connect());
        decky.send(&json!({"uninstall": true}));
        relay.signal("-TERM");
        relay.signal("-CONT");
        relay.ends();
        assert_eq!(
            relay.steps(),
            "start migration main unload uninstall",
            "{before}"
        );
    }
}

#[test]
fn a_decky_that_died_ends_the_plugin_as_a_stop_does() {
    let mut relay = Relay::start("dies", None, &[]);
    let mut decky = relay.connect();
    decky.echoes("a");
    drop(decky);
    std::thread::sleep(Duration::from_millis(400));
    assert!(
        relay.child.try_wait().unwrap().is_none(),
        "a closed connection alone is no stop"
    );
    relay.connect().echoes("b");
    drop(relay.child.stdin.take());
    relay.ends();
    assert_eq!(relay.steps(), "start migration main unload");
}

#[test]
fn the_next_start_stays_in_python_only_after_a_relay_that_did_not_work() {
    let relay = Relay::start("works", None, &[]);
    relay.connect().echoes("a");
    assert!(!relay.failed(), "both sides are connected");

    let mut relay = Relay::start("stopped", Some("exec sleep 5"), &[]);
    let _decky = relay.connect();
    assert!(relay.failed(), "no backend yet");
    relay.signal("-TERM");
    let status = until("the relay's end", || relay.child.try_wait().unwrap());
    assert_eq!(status.code(), Some(0));
    assert!(!relay.failed(), "a stop during the start says nothing");

    let mut relay = Relay::start("killed", Some("exec sleep 5"), &[]);
    let _decky = relay.connect();
    relay.child.kill().unwrap();
    relay.child.wait().unwrap();
    assert!(relay.failed());

    // a backend ends with 0 when it lost the relay
    let relay = Relay::start("lost", None, &[]);
    relay.connect().echoes("a");
    assert!(!relay.failed());
    let pid = relay.child.id();
    let children = std::fs::read_to_string(format!("/proc/{pid}/task/{pid}/children")).unwrap();
    let sent = Command::new("kill")
        .args(["-TERM", children.trim()])
        .status();
    assert!(sent.unwrap().success());
    until("the relay's note", || relay.failed().then_some(()));
}

#[test]
fn a_second_connection_does_not_close_deckys() {
    let relay = Relay::start("second", None, &[]);
    let mut decky = relay.connect();
    decky.echoes("a");
    let _other = relay.connect();
    std::thread::sleep(Duration::from_millis(300));
    decky.echoes("b");
}

#[test]
fn calls_at_any_moment_of_the_start_are_answered() {
    let relay = Relay::start("busy", None, &[]);
    let mut decky = relay.connect();
    let mut write = decky.write.try_clone().unwrap();
    let sender = std::thread::spawn(move || {
        for id in 0..3000 {
            let call = json!({"type": 0, "id": id.to_string(), "method": "echo", "args": []});
            writeln!(write, "{call}").unwrap();
            std::thread::sleep(Duration::from_micros(100));
        }
    });
    for _ in 0..3000 {
        let answer = decky.line();
        assert_eq!(answer["success"], true, "{answer}");
    }
    sender.join().unwrap();
}

#[test]
fn a_call_to_a_backend_that_never_gets_ready_is_answered() {
    let mut relay = Relay::start("never", Some("exec sleep 12"), &[]);
    let started = Instant::now();
    let answer = relay.connect().call("a", "echo");
    assert_eq!(
        (&answer["id"], &answer["success"]),
        (&json!("a"), &json!(false))
    );
    assert!(answer["res"].as_str().unwrap().contains("not ready yet"));
    assert!(started.elapsed() >= Duration::from_secs(10));
    relay.signal("-TERM");
    let status = until("the relay's end", || relay.child.try_wait().unwrap());
    assert_eq!(status.code(), Some(0));
}

#[test]
fn calls_after_the_backends_end_fail_and_the_log_says_why() {
    let mut relay = Relay::start("ends", Some("exit 3"), &[]);
    let mut decky = relay.connect();
    decky
        .write
        .write_all(b"not json\n{\"no\": \"id\"}\n")
        .unwrap();
    for id in ["a", "b"] {
        let answer = decky.call(id, "echo");
        assert_eq!((&answer["type"], &answer["id"]), (&json!(1), &json!(id)));
        let text = answer["res"].as_str().unwrap();
        assert!(text.contains("backend stopped. Restart Decky"), "{text}");
    }
    assert!(relay.log().contains("exit status: 3"), "{}", relay.log());
    relay.signal("-INT");
    relay.ends();
}

#[test]
fn a_plugin_that_forgot_the_first_line_works_all_the_same() {
    let mut relay = Relay::start("forgets", None, &[("CONTRACT_FORGETS", "1")]);
    relay.connect().echoes("a");
    relay.signal("-TERM");
    relay.ends();
    assert_eq!(relay.steps(), "start start migration main unload");
}
