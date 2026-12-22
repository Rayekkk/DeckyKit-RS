// SPDX-License-Identifier: GPL-3.0-or-later
// Additional terms under GPL section 7: see ADDITIONAL-TERMS.md
//! dk::fs::Record against the bugs of the Python originals it replaces (BUGHUNT B1, B2, B4, B6, B11).

use std::cell::RefCell;

use serde_json::json;

use super::*;
use crate::TempDir;
use crate::fs::fault;

struct Game {
    dir: TempDir,
    record: Record,
}

fn game() -> Game {
    let dir = TempDir::new();
    std::fs::create_dir(dir.join("game")).unwrap();
    let mut record = Record::open(dir.join("installed.json"), "The list of games set up", None);
    record
        .add(
            "620",
            json!({"target_dir": dir.join("game").to_string_lossy(), "name": "Portal 2"}),
        )
        .unwrap();
    Game { dir, record }
}

impl Game {
    fn file(&self, name: &str) -> PathBuf {
        self.dir.join("game").join(name)
    }

    fn on_disk(&self) -> Record {
        Record::open(self.dir.join("installed.json"), "x", None)
    }
}

#[test]
fn a_placed_file_is_recorded_with_its_hash_and_taken_back() {
    let mut g = game();
    assert_eq!(
        g.record.place("620", "dxgi.dll", b"ours").unwrap(),
        Placed::Written
    );
    assert_eq!(std::fs::read(g.file("dxgi.dll")).unwrap(), b"ours");
    assert_eq!(
        g.on_disk().entries["620"]["files"]["dxgi.dll"],
        json!(crate::fs::sha256(b"ours"))
    );
    assert_eq!(g.on_disk().entries["620"]["name"], json!("Portal 2"));
    assert!(g.on_disk().entries["620"].get("pending").is_none());
    // ours: written over
    assert_eq!(
        g.record.place("620", "dxgi.dll", b"newer").unwrap(),
        Placed::Written
    );
    assert_eq!(
        g.record.take_back("620", "dxgi.dll").unwrap(),
        Taken::Removed
    );
    assert!(!g.file("dxgi.dll").exists());
    assert!(g.on_disk().files("620").is_empty());
}

#[test]
fn a_users_identical_file_is_left_alone_and_never_deleted() {
    // FSR4 1.4.0: an AMD file the user put there was taken as the plugin's and deleted on turning off
    let mut g = game();
    std::fs::write(g.file("amdxc64.dll"), b"same").unwrap();
    assert_eq!(
        g.record.place("620", "amdxc64.dll", b"same").unwrap(),
        Placed::AlreadyThere
    );
    assert!(g.record.files("620").is_empty());
    assert_eq!(
        g.record.take_back("620", "amdxc64.dll").unwrap(),
        Taken::NotOurs
    );
    assert_eq!(std::fs::read(g.file("amdxc64.dll")).unwrap(), b"same");
}

#[test]
fn a_users_different_file_is_never_overwritten() {
    let mut g = game();
    std::fs::write(g.file("dxgi.dll"), b"the game's").unwrap();
    let e = g.record.place("620", "dxgi.dll", b"ours").unwrap_err();
    assert_eq!(e.name(), NOT_OURS);
    assert_eq!(std::fs::read(g.file("dxgi.dll")).unwrap(), b"the game's");
    assert!(g.on_disk().files("620").is_empty());
}

#[test]
fn a_file_changed_since_is_kept_and_forgotten() {
    let mut g = game();
    g.record.place("620", "dxgi.dll", b"ours").unwrap();
    std::fs::write(g.file("dxgi.dll"), b"a game update").unwrap();
    assert_eq!(
        g.record.take_back("620", "dxgi.dll").unwrap(),
        Taken::Changed
    );
    assert_eq!(std::fs::read(g.file("dxgi.dll")).unwrap(), b"a game update");
    assert!(g.on_disk().files("620").is_empty());
}

#[test]
fn a_folder_shared_by_two_apps_keeps_its_files_until_the_last_one() {
    // FSR4 1.4.0: turning off one of two apps with the same folder broke the other
    let mut g = game();
    let folder = g.dir.join("game").to_string_lossy().into_owned();
    g.record.add("621", json!({"target_dir": folder})).unwrap();
    g.record.place("620", "dxgi.dll", b"ours").unwrap();
    g.record.place("621", "dxgi.dll", b"ours").unwrap();
    assert_eq!(g.record.sharing("620"), vec!["621".to_owned()]);
    assert_eq!(
        g.record.take_back("620", "dxgi.dll").unwrap(),
        Taken::Shared
    );
    assert!(g.file("dxgi.dll").exists());
    g.record.forget("620").unwrap();
    assert_eq!(
        g.record.take_back("621", "dxgi.dll").unwrap(),
        Taken::Removed
    );
    assert!(!g.file("dxgi.dll").exists());
}

#[test]
fn a_shared_file_updated_for_one_app_is_still_the_plugins_for_the_other() {
    let mut g = game();
    let folder = g.dir.join("game").to_string_lossy().into_owned();
    g.record.add("621", json!({"target_dir": folder})).unwrap();
    g.record.place("620", "dxgi.dll", b"v1").unwrap();
    g.record.place("621", "dxgi.dll", b"v2").unwrap();
    assert_eq!(
        g.record.take_back("621", "dxgi.dll").unwrap(),
        Taken::Shared
    );
    g.record.forget("621").unwrap();
    let mut record = g.on_disk();
    assert_eq!(record.take_back("620", "dxgi.dll").unwrap(), Taken::Removed);
    assert!(!g.file("dxgi.dll").exists());
}

#[test]
fn an_app_without_the_file_is_not_given_one_by_the_app_it_shares_a_folder_with() {
    let mut g = game();
    let folder = g.dir.join("game").to_string_lossy().into_owned();
    g.record.add("621", json!({"target_dir": folder})).unwrap();
    g.record.place("620", "dxgi.dll", b"ours").unwrap();
    assert_eq!(
        g.record.take_back("621", "dxgi.dll").unwrap(),
        Taken::NotOurs
    );
    assert_eq!(
        g.record.take_back("620", "dxgi.dll").unwrap(),
        Taken::Removed
    );
}

#[test]
fn a_damaged_record_refuses_every_change() {
    let g = game();
    let path = g.dir.join("installed.json");
    std::fs::write(&path, b"{\"620\": 1}").unwrap();
    std::fs::remove_file(g.dir.join("installed.json.last-good")).unwrap();
    let mut record = Record::open(path.clone(), "The list of games set up", None);
    assert!(
        record
            .problem
            .starts_with("The list of games set up is damaged"),
        "{}",
        record.problem
    );
    let e = record.add("1", json!({"target_dir": "/x"})).unwrap_err();
    assert_eq!(e.name(), RECORD_ERROR);
    assert_eq!(std::fs::read(&path).unwrap(), b"{\"620\": 1}");
}

#[test]
fn an_entry_of_another_shape_is_damage_and_never_added() {
    let mut g = game();
    let path = g.dir.join("installed.json");
    let good = json!({"target_dir": "/x", "files": {"a.dll": "00"}, "pending": {"b.dll": "11"}});
    for (key, field, value) in [
        ("", "name", json!("an empty key")),
        ("621", "target_dir", json!(1)),
        ("621", "files", json!({"a.dll": 1})),
        ("621", "files", json!(["a.dll"])),
        ("621", "pending", json!({"b.dll": null})),
    ] {
        let mut entry = good.clone();
        entry[field] = value;
        let case = format!("{key:?} {entry}");
        let before = (g.record.entries.clone(), std::fs::read(&path).unwrap());
        assert!(g.record.add(key, entry.clone()).is_err(), "{case}");
        assert_eq!(g.record.entries, before.0, "{case}");
        assert_eq!(std::fs::read(&path).unwrap(), before.1, "{case}");
        let damaged = g.dir.join("damaged.json");
        std::fs::write(&damaged, json!({key: entry}).to_string()).unwrap();
        let mut record = Record::open(damaged, "The list", None);
        assert!(!record.problem.is_empty(), "{case}");
        assert!(record.add("622", good.clone()).is_err(), "{case}");
    }
    g.record.add("621", good).unwrap();
    assert_eq!(g.on_disk().files("621"), g.record.files("621"));
}

#[test]
fn an_entry_the_plugin_broke_is_never_saved() {
    let mut g = game();
    let path = g.dir.join("installed.json");
    let before = std::fs::read(&path).unwrap();
    g.record.entries["620"]["files"] = json!(["dxgi.dll"]);
    assert!(g.record.save().is_err());
    assert_eq!(std::fs::read(&path).unwrap(), before);
}

#[test]
fn a_validator_sees_the_plugins_own_fields() {
    let g = game();
    let validate = |data: &Value| match data["620"].get("name") {
        Some(Value::String(_)) => Ok(()),
        _ => Err("no name".to_owned()),
    };
    assert!(
        Record::open(g.dir.join("installed.json"), "x", Some(&validate))
            .problem
            .is_empty()
    );
    let refuse = |_: &Value| Err("no".to_owned());
    std::fs::remove_file(g.dir.join("installed.json.last-good")).unwrap();
    assert!(
        !Record::open(g.dir.join("installed.json"), "x", Some(&refuse))
            .problem
            .is_empty()
    );
}

#[test]
fn a_name_that_is_a_path_is_refused() {
    let mut g = game();
    for name in ["", ".", "..", "../x", "a/b", "a\\b"] {
        assert_eq!(
            g.record.place("620", name, b"x").unwrap_err().name(),
            crate::INVALID,
            "{name}"
        );
    }
    assert_eq!(
        g.record.place("999", "x", b"x").unwrap_err().name(),
        crate::INVALID
    );
}

/// The index of the step where `place` opens the game's file: after one save of the record (its `pending` line).
fn file_open_step(g: &mut Game) -> usize {
    fault::record();
    g.record.save().unwrap();
    let n = fault::steps().len();
    fault::clear();
    n
}

#[test]
fn a_kill_before_the_file_exists_leaves_it_recorded_and_found_gone() {
    let mut g = game();
    let at = file_open_step(&mut g);
    fault::kill_at_step(at);
    assert_eq!(
        g.record
            .place("620", "dxgi.dll", b"ours")
            .unwrap_err()
            .name(),
        fault::KILLED
    );
    fault::clear();
    let mut reopened = g.on_disk();
    assert_eq!(reopened.files("620"), vec!["dxgi.dll".to_owned()]); // recorded first
    assert!(!g.file("dxgi.dll").exists());
    assert_eq!(reopened.take_back("620", "dxgi.dll").unwrap(), Taken::Gone);
    assert!(reopened.files("620").is_empty());
}

#[test]
fn a_full_disk_at_any_step_of_place_leaves_record_and_folder_consistent() {
    let mut g = game();
    let steps = {
        fault::record();
        g.record.place("620", "probe", b"x").unwrap();
        let n = fault::steps().len();
        fault::clear();
        g.record.take_back("620", "probe").unwrap();
        n
    };
    for k in 0..steps {
        fault::fail_at_step(k, fault::ENOSPC);
        // a failed copy of the record's last-good file is not a failed save: the place goes on then
        let placed = g.record.place("620", "dxgi.dll", b"ours").is_ok();
        fault::clear();
        if placed {
            assert!(g.file("dxgi.dll").exists(), "step {k}");
        } else if !g.file("dxgi.dll").exists() {
            assert_eq!(
                g.record.files("620"),
                [""; 0],
                "step {k}: nothing to take back"
            );
        }
        let on_disk = g.on_disk();
        // the file never exists without its record line
        if g.file("dxgi.dll").exists() {
            assert_eq!(
                on_disk.files("620"),
                vec!["dxgi.dll".to_owned()],
                "step {k}"
            );
        }
        assert_eq!(
            g.record.files("620"),
            on_disk.files("620"),
            "step {k}: memory and disk agree"
        );
        if !g.record.files("620").is_empty() {
            assert!(matches!(
                g.record.take_back("620", "dxgi.dll").unwrap(),
                Taken::Gone | Taken::Removed
            ));
        }
        assert!(!g.file("dxgi.dll").exists(), "step {k}");
    }
}

#[cfg(unix)]
#[test]
fn a_recorded_file_replaced_by_a_link_is_never_written_through_or_removed() {
    let mut g = game();
    g.record.place("620", "dxgi.dll", b"ours").unwrap();
    let outside = g.dir.join("outside");
    std::fs::write(&outside, b"keep").unwrap();
    std::fs::remove_file(g.file("dxgi.dll")).unwrap();
    std::os::unix::fs::symlink(&outside, g.file("dxgi.dll")).unwrap();
    assert_eq!(
        g.record
            .place("620", "dxgi.dll", b"evil")
            .unwrap_err()
            .name(),
        crate::fs::UNSAFE_PATH
    );
    assert_eq!(std::fs::read(&outside).unwrap(), b"keep");
    assert_eq!(
        g.record.take_back("620", "dxgi.dll").unwrap(),
        Taken::Changed
    );
    assert!(g.file("dxgi.dll").is_symlink());
    // also when it leads to the very content the plugin wrote
    g.record.place("620", "d3d12.dll", b"ours").unwrap();
    std::fs::write(&outside, b"ours").unwrap();
    std::fs::remove_file(g.file("d3d12.dll")).unwrap();
    std::os::unix::fs::symlink(&outside, g.file("d3d12.dll")).unwrap();
    assert_eq!(
        g.record.take_back("620", "d3d12.dll").unwrap(),
        Taken::Changed
    );
    assert!(g.file("d3d12.dll").is_symlink() && outside.exists());
}

#[cfg(unix)]
#[test]
fn a_game_folder_that_is_a_link_is_never_written_through() {
    let mut g = game();
    let outside = g.dir.join("outside");
    std::fs::rename(g.dir.join("game"), &outside).unwrap();
    std::os::unix::fs::symlink(&outside, g.dir.join("game")).unwrap();
    let e = g.record.place("620", "dxgi.dll", b"ours").unwrap_err();
    assert_eq!(e.name(), crate::fs::UNSAFE_PATH);
    assert_eq!(std::fs::read_dir(&outside).unwrap().count(), 0);
    assert!(g.on_disk().files("620").is_empty());
}

#[cfg(unix)]
#[test]
fn a_file_that_cannot_be_looked_at_or_removed_stays_recorded() {
    use std::os::unix::fs::PermissionsExt;
    if crate::fs::is_root() {
        return; // root is never refused
    }
    let mut g = game();
    g.record.place("620", "dxgi.dll", b"ours").unwrap();
    let folder = g.dir.join("game");
    let chmod = |bits| std::fs::set_permissions(&folder, PermissionsExt::from_mode(bits)).unwrap();
    for bits in [0o400, 0o500] {
        chmod(bits);
        let result = g.record.take_back("620", "dxgi.dll");
        chmod(0o700);
        assert_eq!(
            result.map_err(|e| e.errno()),
            Err(Some(fault::EACCES)),
            "{bits:o}"
        );
        assert_eq!(g.record.files("620"), ["dxgi.dll"], "{bits:o}");
        assert_eq!(g.on_disk().files("620"), ["dxgi.dll"], "{bits:o}");
    }
    assert_eq!(
        g.record.take_back("620", "dxgi.dll").unwrap(),
        Taken::Removed
    );
}

fn block_on<T>(future: impl std::future::Future<Output = T>) -> T {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap()
        .block_on(future)
}

#[test]
fn a_change_keeps_its_copy_and_a_panic_reopens_the_record() {
    let g = game();
    let record = RefCell::new(g.record.clone());
    block_on(change(&record, |r| {
        r.place("620", "a.dll", b"a").map(|_| ())
    }))
    .unwrap();
    assert_eq!(record.borrow().files("620"), vec!["a.dll".to_owned()]);
    let e = block_on(change(&record, |r| -> Result<(), Error> {
        r.place("620", "b.dll", b"b")?;
        panic!("a bug")
    }))
    .unwrap_err();
    assert_eq!(e.name(), "PanicException");
    // the copy is lost with the panic, the file is not: the record is read again
    assert_eq!(
        record.borrow().files("620"),
        vec!["a.dll".to_owned(), "b.dll".to_owned()]
    );
}

/// The steps of writing `name` again, already recorded.
fn steps_of_a_replace(g: &mut Game) -> usize {
    g.record.place("620", "dxgi.dll", b"old").unwrap();
    fault::record();
    g.record.place("620", "dxgi.dll", b"new").unwrap();
    let n = fault::steps().len();
    fault::clear();
    n
}

#[test]
fn a_failed_replace_at_any_step_leaves_a_file_the_record_still_takes_back() {
    // review of 0.2.0: the record held the new hash before the write, so a failed update left the old file for good
    let mut g = game();
    for k in 0..steps_of_a_replace(&mut g) {
        g.record.place("620", "dxgi.dll", b"old").unwrap();
        fault::fail_at_step(k, fault::ENOSPC);
        let _ = g.record.place("620", "dxgi.dll", b"new");
        fault::clear();
        assert_eq!(
            g.record.files("620"),
            g.on_disk().files("620"),
            "step {k}: memory and disk agree"
        );
        let there = std::fs::read(g.file("dxgi.dll")).unwrap();
        assert!(there == b"old" || there == b"new", "step {k}");
        if there == b"old" {
            // a file with the new content would be someone else's
            let pending = g.on_disk().entries["620"].get("pending").cloned();
            assert_eq!(pending, None, "step {k}");
        }
        assert_eq!(
            g.record.take_back("620", "dxgi.dll").unwrap(),
            Taken::Removed,
            "step {k}"
        );
        assert!(!g.file("dxgi.dll").exists(), "step {k}");
    }
}

#[test]
fn a_replace_killed_at_any_step_leaves_a_file_the_record_still_takes_back() {
    let mut g = game();
    for k in 0..steps_of_a_replace(&mut g) {
        g.record.place("620", "dxgi.dll", b"old").unwrap();
        fault::kill_at_step(k);
        let _ = g.record.place("620", "dxgi.dll", b"new");
        fault::clear(); // the restart
        let mut reopened = g.on_disk();
        assert_eq!(
            reopened.take_back("620", "dxgi.dll").unwrap(),
            Taken::Removed,
            "step {k}"
        );
        assert!(!g.file("dxgi.dll").exists(), "step {k}");
        g.record = reopened;
    }
}

#[test]
fn a_file_changed_since_is_never_written_over() {
    // review of 0.2.0: writing a recorded file again skipped the ownership check
    let mut g = game();
    g.record.place("620", "dxgi.dll", b"ours").unwrap();
    std::fs::write(g.file("dxgi.dll"), b"the user's build").unwrap();
    assert_eq!(
        g.record
            .place("620", "dxgi.dll", b"newer")
            .unwrap_err()
            .name(),
        NOT_OURS
    );
    assert_eq!(
        std::fs::read(g.file("dxgi.dll")).unwrap(),
        b"the user's build"
    );
    assert!(g.on_disk().files("620").is_empty());
    assert_eq!(
        g.record.take_back("620", "dxgi.dll").unwrap(),
        Taken::NotOurs
    );
    assert!(g.file("dxgi.dll").exists());
}

#[test]
fn a_missing_game_folder_is_not_made_again() {
    let mut g = game();
    std::fs::remove_dir(g.dir.join("game")).unwrap();
    assert_eq!(
        g.record.place("620", "dxgi.dll", b"x").unwrap_err().errno(),
        Some(crate::ENOENT)
    );
    assert!(!g.dir.join("game").exists());
    assert!(g.on_disk().files("620").is_empty());
}

#[test]
fn a_game_folder_that_is_away_does_not_make_the_record_forget() {
    let mut g = game();
    g.record.place("620", "dxgi.dll", b"ours").unwrap();
    let away = g.dir.join("card taken out");
    std::fs::rename(g.dir.join("game"), &away).unwrap();
    assert_eq!(
        g.record.take_back("620", "dxgi.dll").map_err(|e| e.errno()),
        Err(Some(crate::ENOENT))
    );
    assert_eq!(g.on_disk().files("620"), vec!["dxgi.dll".to_owned()]);
    std::fs::rename(&away, g.dir.join("game")).unwrap();
    assert!(g.file("dxgi.dll").exists());
    assert_eq!(g.record.files("620"), vec!["dxgi.dll".to_owned()]);
    assert_eq!(
        g.record.take_back("620", "dxgi.dll").unwrap(),
        Taken::Removed
    );
}

#[test]
fn a_folder_shared_with_an_entry_without_the_file_does_not_keep_it() {
    let mut g = game();
    let folder = g.dir.join("game").to_string_lossy().into_owned();
    g.record.add("621", json!({"target_dir": folder})).unwrap();
    g.record.place("620", "dxgi.dll", b"ours").unwrap();
    assert_eq!(
        g.record.take_back("620", "dxgi.dll").unwrap(),
        Taken::Removed
    );
    assert!(!g.file("dxgi.dll").exists());
}

/// A kill after the file is written and before the record's last save (the step index of that last save's start).
fn kill_after_the_write(g: &mut Game) -> usize {
    let open = file_open_step(g);
    g.record.place("620", "probe", b"x").unwrap();
    fault::record();
    g.record.place("620", "probe", b"y").unwrap();
    let steps = fault::steps();
    fault::clear();
    g.record.take_back("620", "probe").unwrap();
    // the file's own write follows the first save: Open, Write, Sync, Rename (+ SyncFolder on Linux)
    let file = if cfg!(unix) { 5 } else { 4 };
    assert!(steps.len() > open + file);
    open + file
}

#[test]
fn a_write_after_a_killed_one_never_forgets_the_file_in_the_folder() {
    // review of 0.2.0: a kill after the write left only `pending`, which the next write replaced and then cleared
    for recorded_before in [false, true] {
        for k in 0..16 {
            let mut g = game();
            if recorded_before {
                g.record.place("620", "dxgi.dll", b"s0").unwrap();
            }
            let kill = kill_after_the_write(&mut g);
            fault::kill_at_step(kill);
            let _ = g.record.place("620", "dxgi.dll", b"s1");
            fault::clear();
            assert_eq!(std::fs::read(g.file("dxgi.dll")).unwrap(), b"s1");
            let mut again = g.on_disk(); // the restart
            fault::fail_at_step(k, fault::EIO);
            let _ = again.place("620", "dxgi.dll", b"s2");
            fault::clear();
            let mut last = g.on_disk();
            let at = format!("recorded before: {recorded_before}, step {k}");
            assert_eq!(
                last.take_back("620", "dxgi.dll").unwrap(),
                Taken::Removed,
                "{at}"
            );
            assert!(!g.file("dxgi.dll").exists(), "{at}");
        }
    }
}
