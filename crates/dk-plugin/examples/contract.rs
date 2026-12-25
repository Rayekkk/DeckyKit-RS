// SPDX-License-Identifier: GPL-3.0-or-later
// Additional terms under GPL section 7: see ADDITIONAL-TERMS.md
// Forked from DeckyReloaded's drl-plugin, Copyright (c) 2026 DeckyReloaded contributors, MIT OR Apache-2.0.
//! The backend tests/test_shim_contract.py runs under Decky Loader itself, and crates/dk-plugin/tests/native.rs without the
//! shim: one of each thing a loader must carry.
//! Every step leaves a line in `steps.txt` in the plugin's runtime folder, so the test sees what ran and in what
//! environment.

use std::io::Write as _;

use dk_plugin::{Plugin, emit, json, restart, runtime_dir};

fn note(line: &str) {
    let Some(dir) = runtime_dir() else { return };
    let mut file = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(dir.join("steps.txt"))
        .expect("the runtime folder");
    writeln!(file, "{line}").expect("a step");
}

fn main() {
    if std::env::var_os("CONTRACT_FORGETS").is_none() {
        dk_plugin::relay_if_asked();
    }
    // the tests' own program in the place of this backend, also under the relay
    #[cfg(unix)]
    if let Some(instead) = dk_plugin::plugin_dir().map(|dir| dir.join("bin/instead"))
        && instead.exists()
    {
        let error =
            std::os::unix::process::CommandExt::exec(&mut std::process::Command::new(instead));
        panic!("the test's program does not start: {error}");
    }
    note(&format!(
        "start home={} version={}",
        std::env::var("DECKY_USER_HOME").unwrap_or_default(),
        std::env::var("DECKY_PLUGIN_VERSION").unwrap_or_default()
    ));
    Plugin::new()
        .method("echo", |args| async move { Ok(json!(args)) })
        .method("fail", |_| async move { Err("it failed".to_owned()) })
        .method("emit", |args| async move {
            emit("contract_event", args);
            Ok(json!(null))
        })
        .method("copy", |_| async move {
            let work = || {
                note("copy starts");
                std::thread::sleep(std::time::Duration::from_secs(2));
                note("copy ends");
            };
            tokio::task::spawn_blocking(work).await.expect("the copy");
            Ok(json!(null))
        })
        .method("panic_now", |_| async move { panic!("secret=token123") })
        .method("panic_later", |_| async move {
            tokio::spawn(async { panic!("secret=token123") });
            Ok(json!(null))
        })
        .method("restart", |_| async move {
            note("restart");
            restart()
        })
        .method("loader", |_| async move {
            let folders = [
                dk_plugin::settings_dir(),
                dk_plugin::plugin_dir(),
                dk_plugin::user_home(),
            ];
            Ok(json!({
                "available": dk_plugin::available(),
                "version": dk_plugin::version(),
                "features": dk_plugin::features(),
                "folders": folders,
            }))
        })
        .on_migration(|| async { note("migration") })
        .on_main(|| async {
            note("main");
            if std::env::var_os("CONTRACT_PANIC").is_some() {
                panic!("a mistake in on_main");
            }
        })
        .on_unload(|| async {
            for _ in 0..5 {
                emit("contract_event", vec![json!("unload")]); // Decky no longer reads them
                tokio::time::sleep(std::time::Duration::from_millis(50)).await;
            }
            note("unload")
        })
        .on_uninstall(|| async { note("uninstall") })
        .run()
}
