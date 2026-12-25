// SPDX-License-Identifier: GPL-3.0-or-later
// Additional terms under GPL section 7: see ADDITIONAL-TERMS.md
//! The plugin's backend: one setting, `on`, kept in settings.json with dk::fs (atomic writes, a last-good copy).
//! The panel (src/index.tsx) calls these methods with `callable` from @decky/api.

use std::cell::Cell;
use std::path::PathBuf;
use std::rc::Rc;

use dk::fs::{Json, load_settings, write_json};
use dk::plugin::{Plugin, warn};
use dk::rpc::{Boundary, Ready, TypedMethods, ok, on};
use dk::{Error, Value, json};

struct Backend {
    on: Cell<bool>,
    path: PathBuf,
}

impl Backend {
    /// A damaged file is kept aside by dk::fs and the defaults used.
    fn load(&self) {
        let defaults = json!({ "on": false });
        let saved = load_settings(&self.path, defaults.as_object().expect("an object"));
        if !saved.detail.is_empty() {
            warn!("settings: {}", saved.detail);
        }
        self.on.set(saved.value["on"] == true);
    }

    async fn get_state(self: Rc<Self>, (): ()) -> Result<Value, Error> {
        Ok(ok(Some(json!({ "on": self.on.get() }))))
    }

    async fn set_on(self: Rc<Self>, (value,): (bool,)) -> Result<Value, Error> {
        write_json(&self.path, &json!({ "on": value }), &Json::default())?;
        self.on.set(value);
        Ok(ok(Some(json!({ "on": value }))))
    }
}

fn plugin(path: PathBuf, ready: Ready) -> Plugin {
    let rpc = Boundary::new(Some(ready.clone()));
    let backend = Rc::new(Backend {
        on: Cell::new(false),
        path,
    });
    Plugin::new()
        .rpc(
            &rpc,
            "get_state",
            &[],
            &[],
            on(&backend, Backend::get_state),
        )
        .rpc(&rpc, "set_on", &["on"], &[], on(&backend, Backend::set_on))
        .on_main(move || async move {
            backend.load();
            ready.set(); // calls answer either way
        })
}

fn main() {
    dk::plugin::relay_if_asked(); // first: under Decky Loader main runs twice
    plugin(
        dk::plugin::settings_dir()
            .unwrap_or_default()
            .join("settings.json"),
        Ready::new(),
    )
    .run()
}

#[cfg(test)]
mod tests {
    use super::*;
    use dk::fs::{fault, read_json};
    use dk::rpc::UNEXPECTED;

    /// The plugin on a settings file in a folder of its own.
    fn fixture(name: &str) -> (Plugin, PathBuf) {
        let folder = std::env::temp_dir().join(format!("backend-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        let path = folder.join("settings.json");
        let ready = Ready::new();
        ready.set();
        (plugin(path.clone(), ready), path)
    }

    #[test]
    fn set_on_is_kept_in_the_settings_file() {
        let (plugin, path) = fixture("kept");
        assert_eq!(
            plugin.call("set_on", vec![json!(true)]),
            Ok(json!({"ok": true, "state": {"on": true}}))
        );
        assert_eq!(
            read_json(&path, json!({}), &Json::default()).unwrap(),
            json!({"on": true})
        );
        let refused = plugin.call("set_on", vec![json!("yes")]).unwrap();
        assert_eq!(refused["error"], UNEXPECTED);
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn a_full_disk_is_an_error_and_changes_nothing() {
        let (plugin, path) = fixture("full");
        plugin.call("set_on", vec![json!(true)]).unwrap();
        fault::fail_after_bytes(0, fault::ENOSPC);
        let answer = plugin.call("set_on", vec![json!(false)]);
        fault::clear();
        assert_eq!(answer.unwrap()["ok"], false);
        assert_eq!(
            plugin.call("get_state", vec![]),
            Ok(json!({"ok": true, "state": {"on": true}}))
        );
        assert_eq!(
            read_json(&path, json!({}), &Json::default()).unwrap(),
            json!({"on": true})
        );
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }
}
