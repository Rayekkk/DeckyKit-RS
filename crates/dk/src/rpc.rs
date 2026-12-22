// SPDX-License-Identifier: GPL-3.0-or-later
// Additional terms under GPL section 7: see ADDITIONAL-TERMS.md

//! The RPC contract (DeckyKit D2): every method the panel calls answers `{"ok": bool, "error"?: str, "state"?: ...}`,
//! and the text of an unexpected error never reaches the panel.
//!
//! ```no_run
//! use dk::rpc::{Boundary, Ready, TypedMethods, ok};
//!
//! let ready = Ready::new();
//! let rpc = Boundary::new(Some(ready.clone())).log_fails(true);
//! dk_plugin::Plugin::new()
//!     .rpc(&rpc, "get_state", &[], &[], |()| async { Ok(ok(Some(dk::json!({"on": true})))) })
//!     .rpc(&rpc, "set_on", &["on"], &[], |(on,): (bool,)| async move { Ok(ok(Some(dk::json!({"on": on})))) })
//!     .on_main(move || async move {
//!         // load the settings...
//!         ready.set(); // also after a failure: calls then answer instead of waiting
//!     })
//!     .run()
//! ```
//!
//! Guarantees:
//! - A method runs only once `ready` is set, and answers `fail()` instead of hanging when it is not set within `wait`
//!   (60 s): "The plugin is still starting or failed to start. Details are in the Decky log."
//! - It gets its arguments as the types it names, with the defaults for those left out ([`crate::args`]); a wrong number
//!   or type is an unexpected error, and the method does not run.
//! - An unexpected error (also a panic) is logged and answered as [`UNEXPECTED`]; its text may hold a path, so it never
//!   reaches the panel.
//! - A refusal ([`Error::refusal`], [`Error::into_refusal`]) is answered with its text as it is, logged as one warning
//!   line; with `state` the refusal carries the plugin's state (a failing state is logged and left out); its
//!   [`Error::with`] fields go beside `error` and never replace `ok`, `error` or `state`.
//! - With `log_fails` a `fail()` the method returns itself is logged as a refusal too.
//! - A method that keeps failing the same way logs it once until it succeeds again (the panel polls).
//! - With `private` (errors may hold tokens) an unexpected error is logged with the method and its name only.
//!
//! Deliberately not here: what `dk_rpc.end_listener_at_eof` patches (the shim of dk-plugin handles Decky's socket),
//! timeouts of the work itself (`dk::process`, `dk::net` have their own).

use std::cell::{Cell, RefCell};
use std::future::Future;
use std::pin::Pin;
use std::rc::Rc;
use std::time::Duration;

use serde_json::{Map, Value};
use tokio::sync::Notify;

use crate::Error;
use crate::args::Args;

/// How long a call waits for the plugin's start (`dk_rpc.WAIT`).
pub const WAIT: Duration = Duration::from_secs(60);
const STARTING: &str =
    "The plugin is still starting or failed to start. Details are in the Decky log.";
/// What the panel gets for an error not written for users.
pub const UNEXPECTED: &str = "Unexpected error. Details are in the Decky log.";

/// A successful answer, with the new state when there is one.
pub fn ok(state: Option<Value>) -> Value {
    let mut answer = Map::new();
    answer.insert("ok".into(), Value::Bool(true));
    if let Some(state) = state.filter(|s| !s.is_null()) {
        answer.insert("state".into(), state);
    }
    Value::Object(answer)
}

/// A refused or failed call; `error` is shown to the user (English, no path).
pub fn fail(error: impl std::fmt::Display, state: Option<Value>) -> Value {
    let mut answer = Map::new();
    answer.insert("ok".into(), Value::Bool(false));
    answer.insert("error".into(), Value::String(error.to_string()));
    if let Some(state) = state.filter(|s| !s.is_null()) {
        answer.insert("state".into(), state);
    }
    Value::Object(answer)
}

/// `answer` with more fields (`ok(state, **extra)`); an existing field stays.
pub fn with(mut answer: Value, extra: &Map<String, Value>) -> Value {
    if let Value::Object(fields) = &mut answer {
        for (key, value) in extra {
            fields.entry(key.clone()).or_insert_with(|| value.clone());
        }
    }
    answer
}

/// The plugin has started (`_ready`, an `asyncio.Event` in Python): set at the end of `on_main`.
#[derive(Clone, Default)]
pub struct Ready(Rc<(Cell<bool>, Notify)>);

impl Ready {
    /// Not set yet.
    pub fn new() -> Self {
        Self::default()
    }

    /// The plugin has started (or failed to): waiting calls go on.
    pub fn set(&self) {
        self.0.0.set(true);
        self.0.1.notify_waiters();
    }

    /// Whether it is set.
    pub fn is_set(&self) -> bool {
        self.0.0.get()
    }

    async fn wait(&self) {
        while !self.is_set() {
            let notified = self.0.1.notified();
            if self.is_set() {
                break;
            }
            notified.await;
        }
    }
}

type Boxed<T> = Pin<Box<dyn Future<Output = T>>>;
type StateFn = Rc<dyn Fn() -> Boxed<Result<Value, Error>>>;
/// Where the boundary logs: (level, line); dk-plugin's log by default.
pub type Log = Rc<dyn Fn(dk_plugin::Level, &str)>;

/// The decorator `dk_rpc.boundary(logger, ready, ...)` for the panel's methods.
#[derive(Clone)]
pub struct Boundary {
    ready: Option<Ready>,
    wait: Duration,
    log_fails: bool,
    private: bool,
    state: Option<StateFn>,
    log: Log,
}

impl Boundary {
    /// Methods wait for `ready` (none: they run at once).
    pub fn new(ready: Option<Ready>) -> Self {
        Self {
            ready,
            wait: WAIT,
            log_fails: false,
            private: false,
            state: None,
            log: Rc::new(dk_plugin::log),
        }
    }

    /// How long a call waits for `ready`.
    pub fn wait(mut self, wait: Duration) -> Self {
        self.wait = wait;
        self
    }

    /// A `fail()` the method returns itself is logged as a refusal too.
    pub fn log_fails(mut self, on: bool) -> Self {
        self.log_fails = on;
        self
    }

    /// Unexpected errors are logged without their text (a plugin whose errors may hold tokens).
    pub fn private(mut self, on: bool) -> Self {
        self.private = on;
        self
    }

    /// The plugin's state, for the answers of refusals.
    pub fn state<F, Fut>(mut self, state: F) -> Self
    where
        F: Fn() -> Fut + 'static,
        Fut: Future<Output = Result<Value, Error>> + 'static,
    {
        self.state = Some(Rc::new(move || Box::pin(state())));
        self
    }

    /// Log elsewhere than dk-plugin's log (the plugin's tests).
    pub fn log_to(mut self, log: impl Fn(dk_plugin::Level, &str) + 'static) -> Self {
        self.log = Rc::new(log);
        self
    }

    /// The method `name` behind this boundary, for `dk_plugin::Plugin::method`; [`TypedMethods::rpc`] does both.
    ///
    /// # Panics
    ///
    /// When `method` takes another number of arguments than `required` and `optional` name.
    pub fn handler<A, F, Fut>(
        &self,
        name: &str,
        required: &[&str],
        optional: &[(&str, Value)],
        method: F,
    ) -> impl Fn(Vec<Value>) -> Boxed<Result<Value, String>> + 'static
    where
        A: Args + 'static,
        F: Fn(A) -> Fut + 'static,
        Fut: Future<Output = Result<Value, Error>> + 'static,
    {
        if !A::fits(required.len() + optional.len()) {
            let text =
                format!("{name}: the method takes another number of arguments than it names");
            (self.log)(dk_plugin::Level::Error, &text); // the panic's own text goes only to stderr
            panic!("{text}");
        }
        let call = Rc::new(Call {
            boundary: self.clone(),
            name: name.to_owned(),
            required: required.iter().map(|s| (*s).to_owned()).collect(),
            optional: optional
                .iter()
                .map(|(k, v)| ((*k).to_owned(), v.clone()))
                .collect(),
            last: RefCell::new(None),
        });
        let method = Rc::new(method);
        move |args| {
            let (call, method) = (call.clone(), method.clone());
            Box::pin(async move { Ok(call.answer(args, method).await) })
        }
    }

    /// [`Boundary::handler`] for a method that takes `[Value; N]`.
    pub fn wrap<const N: usize, F, Fut>(
        &self,
        name: &str,
        required: &[&str],
        optional: &[(&str, Value)],
        method: F,
    ) -> impl Fn(Vec<Value>) -> Boxed<Result<Value, String>> + 'static
    where
        F: Fn([Value; N]) -> Fut + 'static,
        Fut: Future<Output = Result<Value, Error>> + 'static,
    {
        self.handler(name, required, optional, method)
    }
}

struct Call {
    boundary: Boundary,
    name: String,
    required: Vec<String>,
    optional: Vec<(String, Value)>,
    /// The failure logged last: a method that keeps failing the same way logs it once.
    last: RefCell<Option<(String, String)>>,
}

impl Call {
    fn log(&self, level: dk_plugin::Level, text: &str, key: (String, String)) {
        if self.last.borrow().as_ref() != Some(&key) {
            *self.last.borrow_mut() = Some(key);
            (self.boundary.log)(level, text);
        }
    }

    async fn answer<A, F, Fut>(self: &Rc<Self>, args: Vec<Value>, method: Rc<F>) -> Value
    where
        A: Args + 'static,
        F: Fn(A) -> Fut + 'static,
        Fut: Future<Output = Result<Value, Error>> + 'static,
    {
        let b = &self.boundary;
        let name = self.name.as_str();
        if let Some(ready) = b.ready.as_ref().filter(|r| !r.is_set())
            && tokio::time::timeout(b.wait, ready.wait()).await.is_err()
        {
            let secs = b.wait.as_secs_f64();
            let secs = if secs.fract() == 0.0 {
                format!("{secs:.0}")
            } else {
                secs.to_string()
            };
            (b.log)(
                dk_plugin::Level::Error,
                &format!("{name}: the plugin did not finish starting within {secs} s"),
            );
            return fail(STARTING, None);
        }
        // a panic, also of an argument's own `Deserialize`, answers this call as an unexpected error and leaves the
        // others running
        let call = self.clone();
        let run = tokio::task::spawn_local(async move {
            let required: Vec<&str> = call.required.iter().map(String::as_str).collect();
            let optional: Vec<(&str, Value)> = call
                .optional
                .iter()
                .map(|(k, v)| (k.as_str(), v.clone()))
                .collect();
            method(crate::args::bind(args, &required, &optional)?).await
        });
        match run.await.unwrap_or_else(|_| Err(crate::panicked())) {
            Ok(answer) => {
                let failed = answer.get("ok") == Some(&Value::Bool(false));
                if b.log_fails && failed {
                    let error = answer
                        .get("error")
                        .map(text)
                        .unwrap_or_else(|| "None".into());
                    self.log(
                        dk_plugin::Level::Warning,
                        &format!("{name} refused: {error}"),
                        ("fail".into(), error),
                    );
                } else {
                    *self.last.borrow_mut() = None;
                }
                answer
            }
            Err(e) if e.is_refusal() => {
                let key = (e.name().to_owned(), e.message().to_owned());
                self.log(
                    dk_plugin::Level::Warning,
                    &format!("{name} refused: {}", e.message()),
                    key,
                );
                let state = match &b.state {
                    Some(state) => {
                        let state = state.clone();
                        let run = tokio::task::spawn_local(async move { state().await });
                        match run.await.unwrap_or_else(|_| Err(crate::panicked())) {
                            Ok(value) => Some(value),
                            Err(error) => {
                                let text = self.report(
                                    &format!("{name}: the state for a refusal could not be read"),
                                    &error,
                                );
                                (b.log)(dk_plugin::Level::Error, &text);
                                None
                            }
                        }
                    }
                    None => None,
                };
                let mut extra = e.extra().clone();
                extra.retain(|k, _| !matches!(k.as_str(), "ok" | "error" | "state"));
                with(fail(e.message(), state), &extra)
            }
            Err(e) => {
                let key = (e.name().to_owned(), e.message().to_owned());
                self.log(
                    dk_plugin::Level::Error,
                    &self.report(&format!("{name} failed"), &e),
                    key,
                );
                fail(UNEXPECTED, None)
            }
        }
    }

    /// The log line of an error: with its text, or when private only its name.
    fn report(&self, text: &str, error: &Error) -> String {
        match (self.boundary.private, error.name()) {
            (true, "") => format!("{text} (private details omitted)"),
            (true, name) => format!("{text} ({name}; private details omitted)"),
            (false, _) => format!("{text}: {error}"),
        }
    }
}

fn text(value: &Value) -> String {
    match value {
        Value::String(s) => s.clone(),
        other => other.to_string(),
    }
}

/// A method of `service` for [`TypedMethods::rpc`]: every call gets a handle of its own.
/// `.rpc(&rpc, "set_on", &["on"], &[], on(&lamp, Lamp::set_on))` with
/// `async fn set_on(self: Rc<Self>, (on,): (bool,)) -> Result<Value, Error>`; a method without arguments takes `(): ()`.
pub fn on<S, A, F, Fut>(service: &Rc<S>, method: F) -> impl Fn(A) -> Fut + use<S, A, F, Fut>
where
    F: Fn(Rc<S>, A) -> Fut,
{
    let service = service.clone();
    move |args| method(service.clone(), args)
}

/// `Plugin::new().rpc(&boundary, "name", &["arg"], &[("opt", json!(1))], |(arg, opt): (String, u32)| async move { ... })`.
pub trait TypedMethods: Sized {
    /// A method of the panel behind `boundary`: the names of its arguments, the defaults of the optional ones, and the
    /// function that takes them all as a tuple ([`Args`]). Keep both lists literal: the plugin's contract test reads them.
    ///
    /// # Panics
    ///
    /// When `method` takes another number of arguments than the lists name.
    fn rpc<A, F, Fut>(
        self,
        boundary: &Boundary,
        name: &str,
        required: &[&str],
        optional: &[(&str, Value)],
        method: F,
    ) -> Self
    where
        A: Args + 'static,
        F: Fn(A) -> Fut + 'static,
        Fut: Future<Output = Result<Value, Error>> + 'static;
}

impl TypedMethods for dk_plugin::Plugin {
    fn rpc<A, F, Fut>(
        self,
        boundary: &Boundary,
        name: &str,
        required: &[&str],
        optional: &[(&str, Value)],
        method: F,
    ) -> Self
    where
        A: Args + 'static,
        F: Fn(A) -> Fut + 'static,
        Fut: Future<Output = Result<Value, Error>> + 'static,
    {
        self.method(name, boundary.handler(name, required, optional, method))
    }
}

/// [`TypedMethods`] for methods that take their arguments as JSON values, `|[arg, opt]| async move { ... }`: for plugins
/// that have not moved yet. Its own trait, as Rust cannot tell the types of `|[arg, opt]|` from [`TypedMethods::rpc`]; a
/// file imports one of the two.
pub trait Methods: Sized {
    /// As [`TypedMethods::rpc`]; the method checks the types itself.
    fn rpc<const N: usize, F, Fut>(
        self,
        boundary: &Boundary,
        name: &str,
        required: &[&str],
        optional: &[(&str, Value)],
        method: F,
    ) -> Self
    where
        F: Fn([Value; N]) -> Fut + 'static,
        Fut: Future<Output = Result<Value, Error>> + 'static;
}

impl Methods for dk_plugin::Plugin {
    fn rpc<const N: usize, F, Fut>(
        self,
        boundary: &Boundary,
        name: &str,
        required: &[&str],
        optional: &[(&str, Value)],
        method: F,
    ) -> Self
    where
        F: Fn([Value; N]) -> Fut + 'static,
        Fut: Future<Output = Result<Value, Error>> + 'static,
    {
        self.method(name, boundary.wrap(name, required, optional, method))
    }
}

#[cfg(test)]
mod tests {
    use super::{Boundary, Ready, STARTING, TypedMethods, UNEXPECTED, fail, ok, on, with};
    use crate::Error;
    use dk_plugin::Plugin;
    use serde_json::{Value, json};
    use std::cell::{Cell, RefCell};
    use std::rc::Rc;
    use std::time::Duration;

    type Lines = Rc<RefCell<Vec<(String, String)>>>;

    fn logged() -> (Lines, impl Fn(dk_plugin::Level, &str) + 'static) {
        let lines: Lines = Rc::default();
        let sink = lines.clone();
        (lines, move |level: dk_plugin::Level, text: &str| {
            sink.borrow_mut().push((level.as_str().into(), text.into()))
        })
    }

    #[test]
    fn answers_follow_the_contract() {
        assert_eq!(ok(None), json!({"ok": true}));
        assert_eq!(
            ok(Some(json!({"a": 1}))),
            json!({"ok": true, "state": {"a": 1}})
        );
        assert_eq!(fail("no", None), json!({"ok": false, "error": "no"}));
        assert_eq!(
            fail("no", Some(json!(1))),
            json!({"ok": false, "error": "no", "state": 1})
        );
        let extra = json!({"retry_after": 5, "ok": true})
            .as_object()
            .cloned()
            .unwrap();
        assert_eq!(
            with(fail("no", None), &extra),
            json!({"ok": false, "error": "no", "retry_after": 5})
        );
    }

    #[test]
    fn an_unexpected_error_is_logged_and_never_reaches_the_panel() {
        let (lines, log) = logged();
        let rpc = Boundary::new(None).log_to(log);
        let plugin = Plugin::new().rpc(&rpc, "boom", &[], &[], |()| async {
            Err(Error::os(Some(2), "'/home/deck/secret'"))
        });
        let answer = plugin.call("boom", vec![]).unwrap();
        assert_eq!(
            answer,
            json!({"ok": false, "error": "Unexpected error. Details are in the Decky log."})
        );
        assert!(!answer.to_string().contains("/home/deck"));
        assert_eq!(lines.borrow()[0].0, "ERROR");
        assert!(
            lines.borrow()[0]
                .1
                .starts_with("boom failed: FileNotFoundError: [Errno 2]")
        );
    }

    #[test]
    fn a_panic_is_an_unexpected_error_too() {
        let (lines, log) = logged();
        let rpc = Boundary::new(None).log_to(log);
        let plugin = Plugin::new().rpc(&rpc, "boom", &[], &[], |()| async {
            panic!("secret=token123")
        });
        let answer = plugin.call("boom", vec![]).unwrap();
        assert_eq!(answer["error"], UNEXPECTED);
        let line = &lines.borrow()[0].1;
        assert!(line.starts_with("boom failed: PanicException"), "{line}");
        assert!(!line.contains("token123"), "{line}");
    }

    #[test]
    fn a_panic_while_an_argument_is_read_is_an_unexpected_error_too() {
        struct Broken;
        impl<'de> serde::Deserialize<'de> for Broken {
            fn deserialize<D: serde::Deserializer<'de>>(_: D) -> Result<Self, D::Error> {
                panic!("secret=token123")
            }
        }
        let (lines, log) = logged();
        let rpc = Boundary::new(None).log_to(log);
        let plugin = Plugin::new().rpc(&rpc, "set", &["on"], &[], |(_,): (Broken,)| async {
            Ok(ok(None))
        });
        assert_eq!(
            plugin.call("set", vec![json!(true)]).unwrap(),
            fail(UNEXPECTED, None)
        );
        let line = &lines.borrow()[0].1;
        assert!(line.starts_with("set failed: PanicException"), "{line}");
        assert!(!line.contains("token123"), "{line}");
    }

    #[test]
    fn a_method_gets_the_types_it_names_and_wrong_arguments_are_one_error() {
        let (lines, log) = logged();
        let rpc = Boundary::new(None).log_to(log);
        let runs = Rc::new(Cell::new(0));
        let count = runs.clone();
        let plugin = Plugin::new().rpc(
            &rpc,
            "set",
            &["name", "on"],
            &[("times", json!(1))],
            move |(name, on, times): (String, bool, u32)| {
                count.set(count.get() + 1);
                async move { Ok(ok(Some(json!([name, on, times])))) }
            },
        );
        assert_eq!(
            plugin.call("set", vec![json!("a"), json!(true)]).unwrap(),
            json!({"ok": true, "state": ["a", true, 1]})
        );
        for (args, why) in [
            (json!(["a"]), "the number of arguments is 1, not 2 to 3"),
            (json!(["a", "token123"]), "argument 2 has a wrong type"),
        ] {
            let args = args.as_array().unwrap().clone();
            assert_eq!(plugin.call("set", args).unwrap(), fail(UNEXPECTED, None));
            let logged = lines.borrow_mut().pop().unwrap();
            let line = format!("set failed: BadArguments: {why}");
            assert_eq!(logged, ("ERROR".into(), line));
        }
        assert_eq!(runs.get(), 1, "a refused call does not run the method");
    }

    #[test]
    fn methods_of_one_service_share_it_and_name_their_types_themselves() {
        #[derive(Default)]
        struct Names(RefCell<Vec<String>>);
        impl Names {
            async fn add(self: Rc<Self>, (name, times): (String, usize)) -> Result<Value, Error> {
                tokio::task::yield_now().await; // the handle lives as long as the call
                self.0.borrow_mut().extend(vec![name; times]);
                Ok(ok(None))
            }
            async fn list(self: Rc<Self>, (): ()) -> Result<Value, Error> {
                Ok(ok(Some(json!(*self.0.borrow()))))
            }
        }
        let names = Rc::new(Names::default());
        let rpc = Boundary::new(None);
        let plugin = Plugin::new()
            .rpc(
                &rpc,
                "add",
                &["name"],
                &[("times", json!(1))],
                on(&names, Names::add),
            )
            .rpc(&rpc, "list", &[], &[], on(&names, Names::list))
            .rpc(
                &rpc,
                "count",
                &[],
                &[],
                on(&names, |names, ()| async move {
                    Ok(ok(Some(json!(names.0.borrow().len()))))
                }),
            );
        drop(names);
        plugin.call("add", vec![json!("a"), json!(2)]).unwrap();
        plugin.call("add", vec![json!("b")]).unwrap();
        assert_eq!(
            plugin.call("list", vec![]).unwrap(),
            ok(Some(json!(["a", "a", "b"])))
        );
        assert_eq!(plugin.call("count", vec![]).unwrap(), ok(Some(json!(3))));
        assert_eq!(
            plugin.call("add", vec![json!("c"), json!("2")]).unwrap(),
            fail(UNEXPECTED, None)
        );
    }

    #[test]
    fn lists_that_do_not_match_the_method_stop_the_plugins_start_and_say_so_in_the_log() {
        let (lines, log) = logged();
        let rpc = Boundary::new(None).log_to(log);
        let start = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let _ = Plugin::new().rpc(&rpc, "set", &["on"], &[], |(_, _): (bool, bool)| async {
                Ok(ok(None))
            });
        }));
        let text = "set: the method takes another number of arguments than it names";
        assert_eq!(start.unwrap_err().downcast_ref::<String>().unwrap(), text);
        assert_eq!(*lines.borrow(), [("ERROR".into(), text.into())]);
    }

    #[test]
    fn a_refusal_reaches_the_panel_as_it_is_with_state_and_extra() {
        let (lines, log) = logged();
        let rpc = Boundary::new(None)
            .log_to(log)
            .state(|| async { Ok(json!({"on": false})) });
        let plugin = Plugin::new().rpc(&rpc, "set", &[], &[], |()| async {
            Err(Error::refusal("This device is not supported")
                .with("retry_after", 3)
                .with("ok", true))
        });
        assert_eq!(
            plugin.call("set", vec![]).unwrap(),
            json!({"ok": false, "error": "This device is not supported", "state": {"on": false}, "retry_after": 3})
        );
        assert_eq!(
            lines.borrow()[0],
            (
                "WARNING".into(),
                "set refused: This device is not supported".into()
            )
        );
    }

    #[test]
    fn a_failing_state_is_logged_and_left_out() {
        let (lines, log) = logged();
        let rpc = Boundary::new(None)
            .log_to(log)
            .state(|| async { Err(Error::other("no state")) });
        let plugin = Plugin::new().rpc(&rpc, "set", &[], &[], |()| async {
            Err(Error::refusal("no"))
        });
        assert_eq!(
            plugin.call("set", vec![]).unwrap(),
            json!({"ok": false, "error": "no"})
        );
        assert!(
            lines.borrow()[1]
                .1
                .starts_with("set: the state for a refusal could not be read")
        );
    }

    #[test]
    fn a_method_that_keeps_failing_the_same_way_logs_once_until_it_succeeds() {
        let (lines, log) = logged();
        let rpc = Boundary::new(None).log_to(log).log_fails(true);
        let fails = Rc::new(Cell::new(true));
        let switch = fails.clone();
        let plugin = Plugin::new().rpc(&rpc, "poll", &[], &[], move |()| {
            let fails = switch.get();
            async move { Ok(if fails { fail("busy", None) } else { ok(None) }) }
        });
        for _ in 0..3 {
            plugin.call("poll", vec![]).unwrap();
        }
        assert_eq!(lines.borrow().len(), 1);
        assert_eq!(
            lines.borrow()[0],
            ("WARNING".into(), "poll refused: busy".into())
        );
        fails.set(false);
        plugin.call("poll", vec![]).unwrap();
        fails.set(true);
        plugin.call("poll", vec![]).unwrap();
        assert_eq!(lines.borrow().len(), 2);
    }

    #[test]
    fn a_private_boundary_logs_no_message() {
        let (lines, log) = logged();
        let rpc = Boundary::new(None).log_to(log).private(true);
        let plugin = Plugin::new()
            .rpc(&rpc, "login", &[], &[], |()| async {
                Err(Error::new("Expired", "token=abc123"))
            })
            .rpc(&rpc, "logout", &[], &[], |()| async {
                Err(Error::other("token=abc123"))
            });
        plugin.call("login", vec![]).unwrap();
        plugin.call("logout", vec![]).unwrap();
        let lines: Vec<String> = lines.borrow().iter().map(|line| line.1.clone()).collect();
        assert_eq!(
            lines,
            [
                "login failed (Expired; private details omitted)",
                "logout failed (private details omitted)"
            ]
        );
    }

    #[test]
    fn a_plugin_that_never_gets_ready_answers_instead_of_hanging() {
        let (lines, log) = logged();
        let rpc = Boundary::new(Some(Ready::new()))
            .wait(Duration::from_millis(50))
            .log_to(log);
        let plugin = Plugin::new().rpc(&rpc, "get", &[], &[], |()| async { Ok(ok(None)) });
        assert_eq!(plugin.call("get", vec![]).unwrap(), fail(STARTING, None));
        assert_eq!(
            lines.borrow()[0].1,
            "get: the plugin did not finish starting within 0.05 s"
        );
    }

    #[test]
    fn calls_wait_until_the_plugin_is_ready() {
        let ready = Ready::new();
        let order = Rc::new(RefCell::new(vec![]));
        let seen = order.clone();
        let get = Boundary::new(Some(ready.clone())).handler("get", &[], &[], move |()| {
            let seen = seen.clone();
            async move {
                seen.borrow_mut().push("call");
                Ok(ok(None))
            }
        });
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        tokio::task::LocalSet::new().block_on(&runtime, async {
            let call = tokio::task::spawn_local(get(vec![]));
            tokio::time::sleep(Duration::from_millis(30)).await;
            order.borrow_mut().push("ready");
            ready.set();
            assert_eq!(call.await.unwrap(), Ok(ok(None)));
        });
        assert_eq!(*order.borrow(), vec!["ready", "call"]);
    }

    #[test]
    fn a_panicking_state_callback_is_caught_and_respects_privacy() {
        let (lines, log) = logged();
        let rpc = Boundary::new(None)
            .state(|| async {
                panic!("secret=token123");
            })
            .log_to(log)
            .private(true);
        let plugin = Plugin::new().rpc(&rpc, "save", &[], &[], |()| async {
            Err(Error::refusal("bad input"))
        });
        let answer = plugin.call("save", vec![]).unwrap();
        assert_eq!(answer, json!({"ok": false, "error": "bad input"}));
        assert!(lines.borrow().iter().any(|(lvl, msg)| {
            lvl == "ERROR"
                && msg.contains("PanicException; private details omitted")
                && !msg.contains("secret=token123")
        }));
    }
}

#[cfg(test)]
mod value_tests {
    use super::{Boundary, Methods, UNEXPECTED, ok};
    use dk_plugin::Plugin;
    use serde_json::{Value, json};

    #[test]
    fn a_method_may_take_its_arguments_as_they_came() {
        let rpc = Boundary::new(None);
        let default = [("b", json!(1))];
        let list = |args: Vec<Value>| async { Ok(ok(Some(Value::Array(args)))) };
        let plugin = Plugin::new()
            .rpc(&rpc, "none", &[], &[], |[]| async { Ok(ok(None)) })
            .rpc(&rpc, "array", &["a"], &default, |[a, b]| async move {
                Ok(ok(Some(json!([a, b]))))
            })
            .method("list", rpc.handler("list", &["a"], &default, list));
        assert_eq!(plugin.call("none", vec![]).unwrap(), ok(None));
        for name in ["array", "list"] {
            let answer = plugin.call(name, vec![json!("x")]).unwrap();
            assert_eq!(answer, ok(Some(json!(["x", 1]))), "{name}");
            for args in [vec![], vec![json!(1); 3]] {
                let answer = plugin.call(name, args).unwrap();
                assert_eq!(answer["error"], UNEXPECTED, "{name}");
            }
        }
    }
}
