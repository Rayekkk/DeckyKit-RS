// SPDX-License-Identifier: GPL-3.0-or-later
// Additional terms under GPL section 7: see ADDITIONAL-TERMS.md
//! The shim's work without Python in memory. `shim/main.py` becomes this program (exec), so the process Decky Loader
//! started stays and Python's 25 MiB go. It serves Decky's plugin socket, starts the same program again as the backend and
//! passes the lines between them.
//!
//! deliberate: two processes, not the backend itself on Decky's socket. When the process Decky started ends by itself,
//! Decky 4.0.0 reads that socket's end in a loop that never yields, and all of Decky stands still. This one outlives a
//! backend that crashed and answers for it.

use std::collections::HashSet;
use std::ffi::OsString;
use std::future::pending;
use std::io::Write as _;
use std::os::fd::AsFd as _;
use std::path::{Path, PathBuf};
use std::process::{ExitStatus, Stdio};
use std::time::Duration;

use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt as _, AsyncReadExt as _, AsyncWriteExt as _, BufReader};
use tokio::net::unix::pipe::Receiver;
use tokio::net::unix::{OwnedReadHalf, OwnedWriteHalf};
use tokio::net::{UnixListener, UnixStream};
use tokio::process::{Child, Command};
use tokio::signal::unix::{SignalKind, signal};
use tokio::sync::mpsc::{UnboundedSender, unbounded_channel};
use tokio::time::{Instant, sleep, sleep_until, timeout};

/// The address of Decky's plugin socket, from `main.py`; only the relay has it.
pub(crate) const ADDRESS: &str = "DK_DECKY_SOCKET";
const SOCKET: &str = "DRL_PLUGIN_SOCKET";
/// The path of [`Trial`]'s file, from `main.py`.
const TRIAL: &str = "DK_RELAY_TRIAL";

// the texts of main.py
const STOPPED: &str =
    "The plugin's backend stopped. Restart Decky; if it stops again, the Decky log says why.";
const NOT_READY: &str = "The plugin's backend is not ready yet. Try again in a moment.";

/// How long a call waits for the backend to serve its socket.
const READY: Duration = Duration::from_secs(10);
/// How long an unload or uninstall step may take: Decky kills this process 5 s after asking.
const STEP: Duration = Duration::from_secs(4);
/// How long to wait for what must be there already: lines sent before a signal, or before the backend's end.
const REST: Duration = Duration::from_millis(100);

type Lines = tokio::io::Lines<BufReader<OwnedReadHalf>>;

/// One side's connection. The writing has a task of its own: Decky reads no more at a stop, which must not wait for it.
struct Side {
    lines: Option<Lines>,
    write: UnboundedSender<String>,
}

impl Side {
    fn new(stream: UnixStream) -> Self {
        let (read, mut out): (_, OwnedWriteHalf) = stream.into_split();
        let (write, mut queue) = unbounded_channel::<String>();
        tokio::task::spawn_local(async move {
            while let Some(line) = queue.recv().await {
                if out.write_all(format!("{line}\n").as_bytes()).await.is_err() {
                    break;
                }
            }
        });
        Self {
            lines: Some(BufReader::new(read).lines()),
            write,
        }
    }

    fn send(&self, line: String) {
        let _ = self.write.send(line); // a side that is gone reads nothing
    }
}

/// The side's next line; `None` once at its end, after that it waits for ever, as it does without a connection.
async fn next(side: &mut Option<Side>) -> Option<String> {
    let Some(side) = side else {
        return pending().await;
    };
    let Some(lines) = &mut side.lines else {
        return pending().await;
    };
    let line = lines.next_line().await.ok().flatten();
    if line.is_none() {
        side.lines = None;
    }
    line
}

/// A call that came before the backend served its socket.
struct Early {
    until: Instant,
    id: String,
    line: String,
}

#[derive(Default)]
struct Relay {
    decky: Option<Side>,
    backend: Option<Side>,
    /// The ids of the calls the backend has not answered.
    open: HashSet<String>,
    early: Vec<Early>,
    /// The backend ended for good.
    failed: bool,
    uninstalling: bool,
}

impl Relay {
    fn refuse(&self, id: &str, why: &str) {
        if let Some(decky) = &self.decky {
            decky.send(json!({"type": 1, "id": id, "res": why, "success": false}).to_string());
        }
    }

    fn decky_says(&mut self, line: String) {
        let Ok(data) = serde_json::from_str::<Value>(&line) else {
            return;
        };
        if let Some(flag) = data.get("uninstall") {
            self.uninstalling = flag == true;
            return;
        }
        let Some(id) = data["id"].as_str().map(str::to_owned) else {
            return;
        };
        if self.failed {
            self.refuse(&id, STOPPED);
        } else if self.backend.is_some() {
            self.call(id, line);
        } else {
            let until = Instant::now() + READY;
            self.early.push(Early { until, id, line });
        }
    }

    fn call(&mut self, id: String, line: String) {
        if let Some(backend) = &self.backend {
            self.open.insert(id);
            backend.send(line);
        }
    }

    fn backend_says(&mut self, line: String) {
        let Ok(data) = serde_json::from_str::<Value>(&line) else {
            return;
        };
        // an answer nobody waits for would end Decky's reading of this plugin's answers
        let wanted = match data["type"].as_u64() {
            Some(1) => data["id"].as_str().is_some_and(|id| self.open.remove(id)),
            other => other == Some(2),
        };
        if let (true, Some(decky)) = (wanted, &self.decky) {
            decky.send(line);
        }
    }

    /// The backend serves its socket: it gets the calls that waited.
    fn ready(&mut self, stream: UnixStream) {
        self.backend = Some(Side::new(stream));
        for Early { id, line, .. } in std::mem::take(&mut self.early) {
            self.call(id, line);
        }
    }

    /// The backend ended; what it wrote before still counts.
    async fn ended(&mut self) {
        while let Ok(Some(line)) = timeout(REST, next(&mut self.backend)).await {
            self.backend_says(line);
        }
        self.backend = None;
        for id in std::mem::take(&mut self.open) {
            self.refuse(&id, "the plugin's backend stopped");
        }
    }

    /// No backend will answer any more.
    fn fail(&mut self) {
        self.failed = true;
        for Early { id, .. } in std::mem::take(&mut self.early) {
            self.refuse(&id, STOPPED);
        }
    }

    /// The unload step, and the uninstall step when Decky announced one. The backend ends when this process does.
    async fn stop(&mut self) {
        let mut steps = vec!["unload"];
        if self.uninstalling {
            // first, so the backend still runs that step if Decky kills this process during the unload step
            if let Some(backend) = &self.backend {
                backend.send(json!({"uninstall": true}).to_string());
            }
            steps.push("uninstall");
        }
        for step in steps {
            let Some(backend) = &self.backend else {
                return;
            };
            backend.send(json!({"lifecycle": step, "id": step}).to_string());
            match timeout(STEP, self.answered(step)).await {
                Ok(true) => {}
                Ok(false) => return, // it ended
                Err(_) => crate::error!("the backend's {step} step: no answer in {STEP:?}"),
            }
        }
    }

    async fn answered(&mut self, id: &str) -> bool {
        while let Some(line) = next(&mut self.backend).await {
            if serde_json::from_str::<Value>(&line).is_ok_and(|data| data["id"] == id) {
                return true;
            }
            self.backend_says(line);
        }
        false
    }
}

/// The file `main.py` leaves before it becomes the relay. While it is there, the next start stays in Python.
struct Trial {
    path: PathBuf,
    text: Vec<u8>,
}

impl Trial {
    fn begun() -> Self {
        let path = PathBuf::from(std::env::var_os(TRIAL).unwrap_or_default());
        let text = std::fs::read(&path).unwrap_or_default();
        Self { path, text }
    }

    fn passed(&self) {
        let _ = std::fs::remove_file(&self.path);
    }

    fn failed(&self) {
        self.passed();
        // a new file: it follows no link
        let file = std::fs::File::create_new(&self.path);
        if let Err(e) = file.and_then(|mut file| file.write_all(&self.text)) {
            crate::error!("the next start will not know that the relay failed: {e}");
        }
    }
}

/// Serves Decky at `address` until it stops the plugin or dies; gives the exit code.
pub(crate) async fn relay(address: PathBuf) -> i32 {
    let (Ok(mut term), Ok(mut int)) = (
        signal(SignalKind::terminate()),
        signal(SignalKind::interrupt()),
    ) else {
        crate::error!("cannot wait for Decky's signals");
        return 1;
    };
    let decky_dies = match decky_dies() {
        Ok(pipe) => pipe,
        Err(e) => {
            crate::error!("cannot watch Decky: {e}");
            return 1;
        }
    };
    let listener = match UnixListener::bind(&address) {
        Ok(listener) => listener,
        Err(e) => {
            crate::error!("cannot serve Decky: {e}");
            return 1;
        }
    };
    tokio::pin!(decky_dies);
    // argv[0] is the path main.py read from plugin.json: right also after an update replaced the file
    let program = std::env::args_os().next().unwrap_or_default();
    let socket = PathBuf::from(std::env::var_os(SOCKET).unwrap_or_default());
    let trial = Trial::begun();
    let (began, mut works) = (Instant::now(), false);
    let mut relay = Relay::default();
    let mut child = start(&program, &mut relay);
    // kept over the rounds: the backend ends with its first connection, so none may be dropped half way
    let mut connecting = Box::pin(connect(&socket));
    loop {
        if !works && relay.decky.is_some() && relay.backend.is_some() {
            works = true;
            trial.passed();
        }
        let unconnected = child.is_some() && relay.backend.is_none();
        let served = relay.decky.as_ref().is_some_and(|d| d.lines.is_some());
        let late = relay.early.first().map(|call| call.until);
        tokio::select! {
            _ = term.recv() => break,
            _ = int.recv() => break,
            () = &mut decky_dies => break,
            // another one waits: Decky's own must stay open, as Decky stands still at its end
            Ok((stream, _)) = listener.accept(), if !served => relay.decky = Some(Side::new(stream)),
            // its end is no stop: Decky sends a signal for that. It only lets the next connection in, on a new round.
            line = next(&mut relay.decky) => if let Some(line) = line {
                relay.decky_says(line);
            },
            Some(line) = next(&mut relay.backend) => relay.backend_says(line),
            stream = &mut connecting, if unconnected => {
                relay.ready(stream);
                connecting.set(connect(&socket)); // for the next backend; it does nothing until then
            }
            status = ended(&mut child) => {
                relay.ended().await;
                child = None;
                if status.and_then(|s| s.code()) == Some(crate::RESTART_CODE) {
                    child = start(&program, &mut relay);
                } else {
                    if status.is_some_and(|s| s.success()) {
                        // it ends so only when it is asked to, or when it lost this process: the relay's fault
                        trial.failed();
                    }
                    let how = status.map_or("an unknown status".to_owned(), |s| s.to_string());
                    crate::error!("the backend ended with {how}");
                    relay.fail();
                }
            }
            () = sleep_until(late.unwrap_or_else(Instant::now)), if late.is_some() => {
                let call = relay.early.remove(0);
                relay.refuse(&call.id, NOT_READY);
            }
        }
    }
    if !works && !relay.failed && began.elapsed() < READY {
        trial.passed(); // stopped before it could show that it works
    }
    // Decky announces an uninstall right before the signal, and may have connected only for that
    if relay.decky.is_none()
        && let Ok(Ok((stream, _))) = timeout(REST, listener.accept()).await
    {
        relay.decky = Some(Side::new(stream));
    }
    while let Ok(Some(line)) = timeout(REST, next(&mut relay.decky)).await {
        relay.decky_says(line);
    }
    let _ = std::fs::remove_file(&address);
    relay.stop().await;
    if child.is_none() {
        crate::remove_socket(&socket); // a backend that runs does it itself
    }
    0
}

/// Ends when Decky does: `main.py` puts Python's own sentinel of it, a pipe, in the place of stdin.
fn decky_dies() -> std::io::Result<impl Future<Output = ()>> {
    let stdin = std::io::stdin().as_fd().try_clone_to_owned()?;
    let mut pipe = Receiver::from_owned_fd(stdin)?;
    Ok(async move {
        let _ = pipe.read(&mut [0]).await;
    })
}

/// Starts the backend; without one every call fails.
fn start(program: &OsString, relay: &mut Relay) -> Option<Child> {
    // no stdin: a program the backend starts and leaves behind must not hold Decky's pipe
    let mut command = Command::new(program);
    command
        .env_remove(ADDRESS)
        .env_remove(TRIAL)
        .stdin(Stdio::null());
    match command.spawn() {
        Ok(child) => Some(child),
        Err(e) => {
            crate::error!("the backend does not start: {e}");
            relay.fail();
            None
        }
    }
}

async fn ended(child: &mut Option<Child>) -> Option<ExitStatus> {
    match child {
        Some(child) => child.wait().await.ok(),
        None => pending().await,
    }
}

async fn connect(socket: &Path) -> UnixStream {
    loop {
        if let Ok(stream) = UnixStream::connect(socket).await {
            return stream;
        }
        sleep(Duration::from_millis(50)).await;
    }
}
