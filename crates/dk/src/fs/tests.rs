// SPDX-License-Identifier: GPL-3.0-or-later
// Additional terms under GPL section 7: see ADDITIONAL-TERMS.md
//! The guarantees of dk::fs, ported from shared/tests/test_dk_fs.py (same names where a test is the same).

use std::cell::Cell;

use serde_json::json;

use super::*;
use crate::TempDir;

fn read(path: &Path) -> Vec<u8> {
    std::fs::read(path).unwrap()
}

fn write(path: &Path, data: &[u8]) {
    std::fs::write(path, data).unwrap();
}

fn names(dir: &TempDir) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(&dir.0)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    names
}

fn plain() -> WriteOptions<'static> {
    WriteOptions::default()
}

#[cfg(unix)]
fn mode(path: &Path) -> u32 {
    use std::os::unix::fs::PermissionsExt;
    std::fs::symlink_metadata(path)
        .unwrap()
        .permissions()
        .mode()
        & 0o7777
}

#[test]
fn write_is_atomic_and_leaves_no_temp_file() {
    let dir = TempDir::new();
    let path = dir.join("a.bin");
    assert!(write_atomic(&path, Content::Bytes(b"one"), &plain()).unwrap());
    assert!(write_atomic(&path, Content::Bytes(b"two"), &plain()).unwrap());
    assert_eq!(read(&path), b"two");
    assert_eq!(names(&dir), ["a.bin"]);
}

#[test]
fn a_reader_is_copied_whole_and_a_writer_cancels_by_failing() {
    let dir = TempDir::new();
    let path = dir.join("a.bin");
    let big = vec![7u8; CHUNK * 2 + 5];
    write_atomic(&path, Content::Reader(&mut big.as_slice()), &plain()).unwrap();
    assert_eq!(read(&path), big);
    let mut fill = |f: &mut File| f.write_all(b"built").map_err(Error::from);
    write_atomic(&path, Content::Writer(&mut fill), &plain()).unwrap();
    assert_eq!(read(&path), b"built");
    let mut cancel = |f: &mut File| {
        f.write_all(b"half").unwrap();
        Err(Error::new("ValueError", "cancelled"))
    };
    let e = write_atomic(&path, Content::Writer(&mut cancel), &plain()).unwrap_err();
    assert_eq!(e.message(), "cancelled");
    assert_eq!(read(&path), b"built", "the old file stays");
    assert_eq!(names(&dir), ["a.bin"], "the temp file is gone");
}

#[test]
fn never_writes_over_anything_but_a_regular_file() {
    let dir = TempDir::new();
    let path = dir.join("settings.json");
    std::fs::create_dir(&path).unwrap();
    let e = write_atomic(&path, Content::Bytes(b"x"), &plain()).unwrap_err();
    assert_eq!(
        (e.name(), e.message()),
        (UNSAFE_PATH, "settings.json is not a regular file")
    );
    let e = write_json(&path, &json!({}), &Json::default()).unwrap_err();
    assert!(
        !e.message().contains(&*dir.0.to_string_lossy()),
        "names the file, never the folders above it"
    );
}

#[test]
fn json_stores_create_a_private_folder_and_write_json_text() {
    let dir = TempDir::new();
    let path = dir.join("sub").join("settings.json");
    write_json(
        &path,
        &json!({"name": "Ärger", "list": [1, 2.5, true, null], "f": 1e-05}),
        &Json::default(),
    )
    .unwrap();
    // one-space indent, as dk_fs writes it
    let expected = "{\n \"name\": \"Ärger\",\n \"list\": [\n  1,\n  2.5,\n  true,\n  null\n ],\n \"f\": 0.00001\n}\n";
    assert_eq!(String::from_utf8(read(&path)).unwrap(), expected);
    assert_eq!(read(&with_suffix(&path, LAST_GOOD)), expected.as_bytes());
    #[cfg(unix)]
    {
        assert_eq!(mode(&dir.join("sub")), 0o700);
        assert_eq!(
            (mode(&path), mode(&with_suffix(&path, LAST_GOOD))),
            (0o600, 0o600)
        );
    }
}

#[test]
fn a_store_of_another_format_is_written_in_it() {
    let dir = TempDir::new();
    let path = dir.join("safe_settings.json");
    let legion = Format {
        indent: 4,
        mode: 0o644,
        folder_mode: Some(0o755),
    };
    write_json(
        &path,
        &json!({"a": {"b": 1}}),
        &Json {
            format: legion,
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(
        read(&path),
        b"{\n    \"a\": {\n        \"b\": 1\n    }\n}\n"
    );
    #[cfg(unix)]
    assert_eq!(mode(&path), 0o644);
}

#[test]
fn reads_regular_files_only_and_at_most_limit_bytes() {
    let dir = TempDir::new();
    let path = dir.join("f");
    write(&path, b"12345");
    assert_eq!(read_bytes(&path, 5, None).unwrap(), b"12345");
    let e = read_bytes(&path, 4, None).unwrap_err();
    assert_eq!(
        (e.name(), e.message()),
        (json::DAMAGED, "f is larger than 4 bytes")
    );
    let e = read_bytes(&dir.join("missing"), 4, None).unwrap_err();
    assert_eq!(
        (e.name(), e.shown().as_str()),
        ("FileNotFoundError", "No such file or directory")
    );
}

#[test]
fn missing_or_empty_file_reads_as_default() {
    let dir = TempDir::new();
    let path = dir.join("settings.json");
    let loaded = load_json(&path, json!({"d": 1}), &Json::default()).unwrap();
    assert_eq!(
        loaded,
        Loaded {
            value: json!({"d": 1}),
            status: Status::Missing,
            detail: "".into(),
            kept: "".into()
        }
    );
    write(&path, b"");
    assert_eq!(
        load_json(&path, json!({}), &Json::default())
            .unwrap()
            .status,
        Status::Missing
    );
}

#[test]
fn the_last_good_copy_is_what_was_just_written() {
    let dir = TempDir::new();
    let path = dir.join("settings.json");
    write_json(&path, &json!({"v": 1}), &Json::default()).unwrap();
    write_json(&path, &json!({"v": 2}), &Json::default()).unwrap();
    write(&path, b"{\"v\": 3");
    let loaded = load_json(&path, Value::Null, &Json::default()).unwrap();
    assert_eq!(
        (loaded.value, loaded.status),
        (json!({"v": 2}), Status::Recovered)
    );
}

#[test]
fn an_inherited_file_gets_its_good_copy_on_the_first_read() {
    let dir = TempDir::new();
    let path = dir.join("settings.json");
    write(&path, b"{\"v\": 7}");
    assert_eq!(
        read_json(&path, Value::Null, &Json::default()).unwrap(),
        json!({"v": 7})
    );
    assert_eq!(read(&with_suffix(&path, LAST_GOOD)), b"{\"v\": 7}");
}

#[test]
fn a_damaged_file_is_kept_aside_and_the_good_copy_put_back_in_one_step() {
    let dir = TempDir::new();
    let path = dir.join("settings.json");
    write_json(&path, &json!({"v": 1}), &Json::default()).unwrap();
    write(&path, b"{\"v\": 3");
    let before = crate::time::now_secs();
    let loaded = load_json(&path, Value::Null, &Json::default()).unwrap();
    let after = crate::time::now_secs();
    assert_eq!(
        (loaded.value.clone(), loaded.status),
        (json!({"v": 1}), Status::Recovered)
    );
    assert!(
        loaded.detail.starts_with("settings.json: "),
        "{}",
        loaded.detail
    );
    assert!(
        loaded
            .detail
            .ends_with(&format!(" (kept as {})", loaded.kept))
    );
    let aside: Vec<String> = names(&dir)
        .into_iter()
        .filter(|n| n.contains(".corrupt-"))
        .collect();
    assert_eq!(aside, std::slice::from_ref(&loaded.kept));
    assert_eq!(read(&dir.join(&aside[0])), b"{\"v\": 3");
    // settings.json.corrupt-20261213T101500Z-a1b2c3
    let stamp = aside[0].trim_start_matches("settings.json.corrupt-");
    assert_eq!(
        (stamp.len(), &stamp[8..9], &stamp[15..17]),
        (23, "T", "Z-"),
        "{stamp}"
    );
    let (date, time) = (&stamp[..8], &stamp[9..15]);
    let kept_at = crate::time::parse_iso(&format!(
        "{}-{}-{}T{}:{}:{}Z",
        &date[..4],
        &date[4..6],
        &date[6..],
        &time[..2],
        &time[2..4],
        &time[4..]
    ));
    assert!(
        kept_at.is_some_and(|t| (before..=after).contains(&t)),
        "{stamp} is not between {before} and {after}"
    );
    assert_eq!(
        load_json(&path, Value::Null, &Json::default())
            .unwrap()
            .status,
        Status::Ok
    );
}

#[test]
fn a_missing_file_beside_a_good_copy_is_restored() {
    let dir = TempDir::new();
    let path = dir.join("settings.json");
    write_json(&path, &json!({"v": 1}), &Json::default()).unwrap();
    std::fs::remove_file(&path).unwrap();
    let loaded = load_json(&path, Value::Null, &Json::default()).unwrap();
    assert_eq!(
        (loaded.value, loaded.status, loaded.detail.as_str()),
        (json!({"v": 1}), Status::Recovered, "the file was missing")
    );
    #[cfg(unix)]
    assert_eq!(mode(&path), 0o600, "restored as private as its copy");
}

#[test]
fn a_full_disk_at_the_recovery_never_loses_the_good_copy() {
    let defaults = json!({"v": 0}).as_object().unwrap().clone();
    for damaged in [Some(&b"{\"v\": 3"[..]), None] {
        let dir = TempDir::new();
        let path = dir.join("settings.json");
        write_json(&path, &json!({"v": 1}), &Json::default()).unwrap();
        match damaged {
            Some(data) => write(&path, data),
            None => std::fs::remove_file(&path).unwrap(),
        }
        fault::fail_after_bytes(0, 28); // ENOSPC
        let loaded = load_settings(&path, &defaults);
        fault::clear();
        assert_eq!(
            (&loaded.value, loaded.status),
            (&json!({"v": 1}), Status::Recovered)
        );
        assert!(loaded.detail.contains("not put back"), "{}", loaded.detail);
        assert_eq!(
            std::fs::read(&path).ok().as_deref(),
            damaged,
            "left as it was"
        );
        let again = load_settings(&path, &defaults); // there is space again
        assert_eq!(
            (&again.value, again.status),
            (&json!({"v": 1}), Status::Recovered)
        );
        assert_eq!(load_settings(&path, &defaults).status, Status::Ok);
    }
}

#[test]
fn a_damaged_file_without_a_good_copy_stays_and_is_reported_lost() {
    let dir = TempDir::new();
    let path = dir.join("settings.json");
    write(&path, b"{\"v\": 3");
    let mut loaded = load_json(&path, json!({"d": 1}), &Json::default()).unwrap();
    for _ in 0..2 {
        loaded = load_json(&path, json!({"d": 1}), &Json::default()).unwrap();
        assert_eq!(
            (loaded.value.clone(), loaded.status),
            (json!({"d": 1}), Status::Lost)
        );
        assert!(loaded.detail.contains("settings.json"));
        assert!(loaded.detail.contains("no last-good copy"));
    }
    assert_eq!(read(&path), b"{\"v\": 3");
    let aside: Vec<String> = names(&dir)
        .into_iter()
        .filter(|n| n.contains(".corrupt-"))
        .collect();
    assert_eq!(aside, std::slice::from_ref(&loaded.kept), "saved once");
    write_json(&path, &json!({"d": 1}), &Json::default()).unwrap();
    assert_eq!(
        read(&dir.join(&loaded.kept)),
        b"{\"v\": 3",
        "the damaged bytes survive"
    );
}

#[test]
fn a_missing_file_beside_a_damaged_copy_is_lost_not_a_first_install() {
    let dir = TempDir::new();
    let path = dir.join("settings.json");
    write(&with_suffix(&path, LAST_GOOD), b"null");
    let options = Json {
        validate: Some(&json::require_object),
        ..Default::default()
    };
    let loaded = load_json(&path, json!({"d": 1}), &options).unwrap();
    let detail = "the file was missing; last-good copy: the root is not a JSON object";
    assert_eq!(
        (loaded.status, loaded.detail.as_str()),
        (Status::Lost, detail)
    );
    write(&path, b"");
    assert_eq!(
        load_json(&path, Value::Null, &options).unwrap().status,
        Status::Lost
    );
    assert_eq!(
        read(&with_suffix(&path, LAST_GOOD)),
        b"null",
        "the damaged copy stays"
    );
}

#[test]
fn content_validate_refuses_starts_a_recovery() {
    let dir = TempDir::new();
    let path = dir.join("settings.json");
    let options = Json {
        validate: Some(&json::require_object),
        ..Default::default()
    };
    write_json(&path, &json!({"v": 1}), &options).unwrap();
    write(&path, b"[1, 2]");
    let loaded = load_json(&path, Value::Null, &options).unwrap();
    assert_eq!(
        (loaded.value, loaded.status),
        (json!({"v": 1}), Status::Recovered)
    );
    assert_eq!(
        write_json(&path, &json!([1]), &options).unwrap_err().name(),
        json::DAMAGED
    );
}

#[test]
fn values_its_own_reader_would_refuse_are_never_written() {
    let dir = TempDir::new();
    let path = dir.join("settings.json");
    write_json(&path, &json!({"v": 1}), &Json::default()).unwrap();
    let before = names(&dir);
    let mut deep = json!([]);
    for _ in 0..70 {
        deep = json!([deep]);
    }
    let options = Json {
        limit: 1024,
        ..Default::default()
    };
    let e = write_json(&path, &json!({"v": "x".repeat(2048)}), &options).unwrap_err();
    assert_eq!(
        (e.name(), e.message()),
        (
            "ValueError",
            "settings.json would be larger than 1024 bytes"
        )
    );
    assert_eq!(
        write_json(&path, &deep, &options).unwrap_err().name(),
        json::DAMAGED
    );
    assert_eq!(names(&dir), before);
}

#[test]
fn an_empty_file_can_be_lost_intent_instead_of_a_first_install() {
    let dir = TempDir::new();
    let path = dir.join("settings.json");
    write(&path, b"");
    let options = Json {
        empty_is_missing: false,
        ..Default::default()
    };
    let loaded = load_json(&path, json!({"d": 1}), &options).unwrap();
    let detail = "settings.json: the file is empty; no last-good copy";
    assert_eq!(
        (loaded.status, loaded.detail.as_str()),
        (Status::Lost, detail)
    );
    write_json(&path, &json!({"v": 1}), &options).unwrap();
    write(&path, b"  \n");
    assert_eq!(
        load_json(&path, Value::Null, &options).unwrap().status,
        Status::Recovered
    );
}

#[test]
fn an_unusable_last_good_copy_is_an_error_not_a_copy_left_stale() {
    let dir = TempDir::new();
    let path = dir.join("settings.json");
    write_json(&path, &json!({"v": 1}), &Json::default()).unwrap();
    let copy = with_suffix(&path, LAST_GOOD);
    std::fs::remove_file(&copy).unwrap();
    std::fs::create_dir(&copy).unwrap();
    assert_eq!(
        load_json(&path, Value::Null, &Json::default())
            .unwrap_err()
            .name(),
        UNSAFE_PATH
    );
    let e = write_json(&path, &json!({"v": 2}), &Json::default()).unwrap_err();
    assert_eq!(e.message(), "settings.json.last-good is not a regular file");
    assert!(
        String::from_utf8(read(&path)).unwrap().contains("\"v\": 1"),
        "refused before any write"
    );
}

#[test]
fn removed_json_does_not_come_back_from_its_copy() {
    let dir = TempDir::new();
    let path = dir.join("settings.json");
    write_json(&path, &json!({"v": 1}), &Json::default()).unwrap();
    remove_json(&path, false).unwrap();
    remove_json(&path, false).unwrap();
    assert_eq!(
        load_json(&path, Value::Null, &Json::default())
            .unwrap()
            .status,
        Status::Missing
    );
    assert!(names(&dir).is_empty());
}

#[test]
fn only_the_rename_runs_in_commit_and_it_can_cancel_the_write() {
    let dir = TempDir::new();
    let path = dir.join("a.zip");
    let ran = Cell::new(0);
    let counting = |rename: &mut dyn FnMut() -> Result<(), Error>| {
        ran.set(ran.get() + 1);
        rename()
    };
    write_atomic(
        &path,
        Content::Bytes(b"1"),
        &WriteOptions {
            commit: Some(&counting),
            ..plain()
        },
    )
    .unwrap();
    assert_eq!((ran.get(), read(&path)), (1, b"1".to_vec()));
    let closed = |_: &mut dyn FnMut() -> Result<(), Error>| Err(Error::refusal("closed"));
    let e = write_atomic(
        &path,
        Content::Bytes(b"2"),
        &WriteOptions {
            commit: Some(&closed),
            ..plain()
        },
    )
    .unwrap_err();
    assert_eq!(e.message(), "closed");
    assert_eq!(read(&path), b"1");
    assert_eq!(names(&dir), ["a.zip"]);
}

#[test]
fn sha256_file_reads_in_blocks() {
    let dir = TempDir::new();
    let path = dir.join("f");
    write(&path, b"abc");
    assert_eq!(
        sha256_file(&path).unwrap(),
        "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
    );
}

#[test]
fn a_secret_is_never_left_in_copies() {
    let dir = TempDir::new();
    let path = dir.join("account.json");
    let secret = Json {
        secret: true,
        ..Default::default()
    };
    write_json(&path, &json!({"token": "a"}), &secret).unwrap();
    write(&path, b"{\"token\": ");
    let loaded = load_json(&path, Value::Null, &secret).unwrap();
    assert_eq!(
        (loaded.status, loaded.kept.as_str()),
        (Status::Recovered, "")
    );
    write(&dir.join(".account.json.1.x.tmp"), b"t");
    write(&dir.join("account.json.corrupt-old"), b"t");
    remove_json(&path, true).unwrap();
    assert!(names(&dir).is_empty(), "{:?}", names(&dir));
}

#[test]
fn a_store_may_weigh_a_mebibyte_and_not_a_byte_more() {
    let dir = TempDir::new();
    let path = dir.join("settings.json");
    let text = |len: usize| json!({"v": "x".repeat(len)});
    write_json(&path, &text(0), &Json::default()).unwrap();
    let room = 1_048_576 - read(&path).len();
    assert!(write_json(&path, &text(room), &Json::default()).unwrap());
    assert_eq!(read(&path).len(), 1_048_576);
    let e = write_json(&path, &text(room + 1), &Json::default()).unwrap_err();
    assert_eq!(e.name(), crate::INVALID);
    let loaded = load_json(&path, Value::Null, &Json::default()).unwrap();
    assert_eq!((loaded.value, loaded.status), (text(room), Status::Ok));
}

#[test]
fn a_store_over_the_limit_is_damaged_and_so_is_its_copy() {
    let dir = TempDir::new();
    let path = dir.join("settings.json");
    let options = Json {
        limit: 64,
        ..Default::default()
    };
    write_json(&path, &json!({"v": 1}), &options).unwrap();
    write(&path, &[b' '; 65]);
    let loaded = load_json(&path, Value::Null, &options).unwrap();
    assert_eq!(
        (loaded.value, loaded.status),
        (json!({"v": 1}), Status::Recovered)
    );
    assert!(loaded.detail.contains("is larger than 64 bytes"));
    std::fs::remove_file(&path).unwrap();
    write(&with_suffix(&path, LAST_GOOD), &[b' '; 65]);
    let loaded = load_json(&path, json!({"d": 1}), &options).unwrap();
    assert_eq!(
        (loaded.value, loaded.status, loaded.detail.as_str()),
        (
            json!({"d": 1}),
            Status::Lost,
            "the file was missing; last-good copy: settings.json.last-good is larger than 64 bytes"
        )
    );
}

#[test]
fn a_file_or_folder_that_is_not_there_is_enoent() {
    let dir = TempDir::new();
    for path in [dir.join("f"), dir.join("folder").join("f")] {
        for no_links in [Some(true), Some(false)] {
            let e = read_bytes(&path, 4, no_links).unwrap_err();
            assert_eq!(e.errno(), Some(crate::ENOENT), "{path:?} {no_links:?}");
        }
        let e = sha256_file(&path).unwrap_err();
        assert_eq!(e.errno(), Some(crate::ENOENT), "{path:?}");
    }
}

#[test]
fn a_path_without_a_usable_file_name_is_refused() {
    let dir = TempDir::new();
    for path in [PathBuf::from("/"), dir.join("a\0b")] {
        let e = write_atomic(&path, Content::Bytes(b"x"), &plain()).unwrap_err();
        assert_eq!(e.name(), crate::INVALID, "{path:?}");
        let e = read_bytes(&path, 4, None).unwrap_err();
        assert_eq!(e.name(), crate::INVALID, "{path:?}");
    }
}

#[test]
fn a_token_has_two_hex_digits_a_byte_and_does_not_repeat() {
    for bytes in [0, 3, 6, 8, 32] {
        let text = token(bytes);
        assert_eq!(text.len(), bytes * 2);
        assert!(text.bytes().all(|b| b.is_ascii_hexdigit()), "{text}");
    }
    assert_ne!(token(6), token(6));
}

#[test]
fn a_status_has_the_text_python_gave_it() {
    let texts = [Status::Ok, Status::Missing, Status::Recovered, Status::Lost].map(|s| s.as_str());
    assert_eq!(texts, ["ok", "missing", "recovered", "lost"]);
}

#[test]
fn removing_a_secret_leaves_the_files_of_others() {
    let dir = TempDir::new();
    let path = dir.join("account.json");
    let others = [
        ".account.json.notes",
        "account.json.bak",
        "other.json.corrupt-old",
        "other.tmp",
    ];
    for name in others {
        write(&dir.join(name), b"x");
    }
    write(&path, b"{}");
    write(&dir.join("account.json.corrupt-old"), b"t");
    remove_json(&path, true).unwrap();
    assert_eq!(names(&dir), others);
    remove_json(&dir.join("folder").join("account.json"), true).unwrap(); // no folder: nothing to remove
}

#[test]
fn a_store_that_cannot_be_removed_whole_is_an_error() {
    let dir = TempDir::new();
    let path = dir.join("account.json");
    std::fs::create_dir(&path).unwrap();
    assert!(remove_json(&path, false).is_err());
    std::fs::remove_dir(&path).unwrap();
    std::fs::create_dir(dir.join("account.json.corrupt-old")).unwrap();
    assert!(remove_json(&path, true).is_err());
}

#[cfg(unix)]
mod posix {
    use std::os::unix::fs::{PermissionsExt, symlink};

    use super::*;

    fn chmod(path: &Path, bits: u32) {
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(bits)).unwrap();
    }

    fn secret() -> Json<'static> {
        Json {
            secret: true,
            ..Default::default()
        }
    }

    fn links(no_links: bool) -> Json<'static> {
        Json {
            no_links: Some(no_links),
            ..Default::default()
        }
    }

    const EACCES: Option<i32> = Some(nix::errno::Errno::EACCES as i32);
    const ELOOP: Option<i32> = Some(nix::errno::Errno::ELOOP as i32);
    const ENOTDIR: Option<i32> = Some(nix::errno::Errno::ENOTDIR as i32);

    #[test]
    fn a_replaced_file_keeps_its_mode_and_a_new_one_gets_0644() {
        let dir = TempDir::new();
        let path = dir.join("f");
        write_atomic(&path, Content::Bytes(b"1"), &plain()).unwrap();
        assert_eq!(mode(&path), 0o644);
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o640)).unwrap();
        write_atomic(&path, Content::Bytes(b"2"), &plain()).unwrap();
        assert_eq!(mode(&path), 0o640);
        write_atomic(
            &path,
            Content::Bytes(b"3"),
            &WriteOptions {
                mode: Some(0o600),
                ..plain()
            },
        )
        .unwrap();
        assert_eq!(mode(&path), 0o600);
    }

    #[test]
    fn a_link_to_a_missing_file_is_written_through_as_realpath_resolves_it() {
        // dk_fs: os.path.realpath without strict; the target's folder is made, the link stays
        let dir = TempDir::new();
        std::fs::create_dir(dir.join("cfg")).unwrap();
        symlink("../dotfiles/lsfg/conf.toml", dir.join("cfg/conf.toml")).unwrap();
        let user = WriteOptions {
            no_links: Some(false),
            ..plain()
        };
        write_atomic(&dir.join("cfg/conf.toml"), Content::Bytes(b"new"), &user).unwrap();
        assert!(dir.join("cfg/conf.toml").is_symlink(), "the link stays");
        assert_eq!(read(&dir.join("dotfiles/lsfg/conf.toml")), b"new");
        // a link to a link to a missing file, and a loop, which stops on the link's own name
        symlink(dir.join("cfg/conf.toml.bak"), dir.join("bak")).unwrap();
        symlink("missing.bak", dir.join("cfg/conf.toml.bak")).unwrap();
        write_atomic(&dir.join("bak"), Content::Bytes(b"copy"), &user).unwrap();
        assert_eq!(read(&dir.join("cfg/missing.bak")), b"copy");
        symlink("loop", dir.join("loop")).unwrap();
        let e = write_atomic(&dir.join("loop"), Content::Bytes(b"x"), &user).unwrap_err();
        assert_eq!(
            (e.name(), e.message()),
            (UNSAFE_PATH, "loop is not a regular file")
        );
        assert_eq!(realpath(&dir.join("loop")), dir.join("loop"));
        // the strict mode still refuses the link
        let strict = WriteOptions {
            no_links: Some(true),
            ..plain()
        };
        assert!(write_atomic(&dir.join("cfg/conf.toml"), Content::Bytes(b"x"), &strict).is_err());
    }

    #[test]
    fn a_symlinked_file_is_refused_with_no_links_and_written_through_for_a_user() {
        let dir = TempDir::new();
        let (target, link) = (dir.join("target"), dir.join("link"));
        write(&target, b"old");
        symlink(&target, &link).unwrap();
        let strict = WriteOptions {
            no_links: Some(true),
            ..plain()
        };
        let e = write_atomic(&link, Content::Bytes(b"new"), &strict).unwrap_err();
        assert_eq!(
            (e.name(), e.message()),
            (UNSAFE_PATH, "link is not a regular file")
        );
        assert_eq!(
            read_bytes(&link, 10, Some(true)).unwrap_err().message(),
            "link is a symbolic link"
        );
        write_atomic(
            &link,
            Content::Bytes(b"new"),
            &WriteOptions {
                no_links: Some(false),
                ..plain()
            },
        )
        .unwrap();
        assert!(link.is_symlink(), "the link stays");
        assert_eq!(read(&target), b"new");
    }

    #[test]
    fn a_symlinked_folder_is_refused_with_no_links_for_reads_and_writes() {
        let dir = TempDir::new();
        std::fs::create_dir(dir.join("real")).unwrap();
        symlink(dir.join("real"), dir.join("folder")).unwrap();
        let path = dir.join("folder").join("f");
        let strict = WriteOptions {
            no_links: Some(true),
            ..plain()
        };
        let e = write_atomic(&path, Content::Bytes(b"x"), &strict).unwrap_err();
        assert_eq!(e.message(), "folder is a symbolic link");
        write(&dir.join("real").join("f"), b"x");
        assert_eq!(
            read_bytes(&path, 10, Some(true)).unwrap_err().message(),
            "folder is a symbolic link"
        );
        assert_eq!(read_bytes(&path, 10, Some(false)).unwrap(), b"x");
    }

    #[test]
    fn a_fifo_is_refused_for_writing_and_reading_without_blocking() {
        let dir = TempDir::new();
        let path = dir.join("fifo");
        nix::unistd::mkfifo(&path, nix::sys::stat::Mode::from_bits_truncate(0o600)).unwrap();
        assert_eq!(
            read_bytes(&path, 10, None).unwrap_err().message(),
            "fifo is not a regular file"
        );
        assert_eq!(
            write_atomic(&path, Content::Bytes(b"x"), &plain())
                .unwrap_err()
                .name(),
            UNSAFE_PATH
        );
    }

    #[test]
    fn temp_files_of_a_killed_write_are_removed_by_the_next_write() {
        let dir = TempDir::new();
        let path = dir.join("f");
        let (old, fresh) = (
            dir.join(".f.1.aaaaaaaaaaaa.tmp"),
            dir.join(".f.2.bbbbbbbbbbbb.tmp"),
        );
        write(&old, b"x");
        write(&fresh, b"x");
        let hour_ago = SystemTime::now() - Duration::from_secs(3600);
        File::options()
            .write(true)
            .open(&old)
            .unwrap()
            .set_modified(hour_ago)
            .unwrap();
        write_atomic(&path, Content::Bytes(b"1"), &plain()).unwrap();
        assert!(!old.exists(), "an old one goes");
        assert!(fresh.exists(), "a live write's stays");
    }

    #[test]
    fn a_write_into_an_opened_folder_stays_in_it_and_leaves_the_fd_open() {
        use std::os::fd::AsFd;
        let dir = TempDir::new();
        let fd = open_directory(
            &[],
            Some(std::fs::File::open(&dir.0).unwrap().into()),
            None,
            None,
        )
        .unwrap();
        write_atomic_in(fd.as_fd(), "a.zip", Content::Bytes(b"z"), &plain()).unwrap();
        write_atomic_in(fd.as_fd(), "b.zip", Content::Bytes(b"z"), &plain()).unwrap();
        assert_eq!(names(&dir), ["a.zip", "b.zip"]);
        assert_eq!(
            write_atomic_in(fd.as_fd(), "../x", Content::Bytes(b"z"), &plain())
                .unwrap_err()
                .name(),
            "ValueError"
        );
    }

    #[test]
    fn open_directory_walks_without_symlinks_and_creates_folders() {
        let dir = TempDir::new();
        let start = || Some(std::fs::File::open(&dir.0).unwrap().into());
        let uid = nix::unistd::geteuid().as_raw();
        let gid = nix::unistd::getegid().as_raw();
        let create = |_: &str| (0o700, uid, gid);
        open_directory(&["a", "b"], start(), Some(&create), None).unwrap();
        assert_eq!(mode(&dir.join("a").join("b")), 0o700);
        symlink(dir.join("a"), dir.join("link")).unwrap();
        let e = open_directory(&["link"], start(), None, None).unwrap_err();
        assert!(matches!(e.errno(), Some(20 | 40)), "{e}"); // O_DIRECTORY|O_NOFOLLOW on a link: ENOTDIR
        let refuse = |_: std::os::fd::BorrowedFd| Err(Error::refusal("not theirs"));
        assert_eq!(
            open_directory(&["a"], start(), None, Some(&refuse))
                .unwrap_err()
                .message(),
            "not theirs"
        );
    }

    #[test]
    fn mode_makes_an_existing_store_and_its_copy_private() {
        let dir = TempDir::new();
        let path = dir.join("settings.json");
        let open = Json {
            format: Format {
                mode: 0o644,
                ..Format::DK_FS
            },
            ..Default::default()
        };
        write_json(&path, &json!({"v": 1}), &open).unwrap();
        let private = Json {
            mode: Some(0o600),
            ..Default::default()
        };
        assert_eq!(
            load_json(&path, Value::Null, &private).unwrap().status,
            Status::Ok
        );
        assert_eq!(
            (mode(&path), mode(&with_suffix(&path, LAST_GOOD))),
            (0o600, 0o600)
        );
    }

    #[test]
    fn json_stores_are_private_and_recovery_keeps_the_mode() {
        let dir = TempDir::new();
        let path = dir.join("settings.json");
        write_json(&path, &json!({"v": 1}), &Json::default()).unwrap();
        write(&path, b"{\"v\": 3");
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o640)).unwrap();
        load_json(&path, Value::Null, &Json::default()).unwrap();
        assert_eq!(mode(&path), 0o640);
    }

    #[test]
    fn a_secret_store_makes_its_existing_folder_private() {
        let dir = TempDir::new();
        let folder = dir.join("data");
        std::fs::create_dir(&folder).unwrap();
        std::fs::set_permissions(&folder, std::fs::Permissions::from_mode(0o755)).unwrap();
        let secret = Json {
            secret: true,
            ..Default::default()
        };
        load_json(&folder.join("account.json"), Value::Null, &secret).unwrap();
        assert_eq!(mode(&folder), 0o700);
    }

    #[test]
    fn without_no_links_only_root_refuses_a_symlink() {
        let dir = TempDir::new();
        write(&dir.join("target"), b"old");
        symlink("target", dir.join("link")).unwrap();
        let result = write_atomic(&dir.join("link"), Content::Bytes(b"new"), &plain());
        if nix::unistd::geteuid().is_root() {
            assert_eq!(result.unwrap_err().name(), UNSAFE_PATH);
        } else {
            result.unwrap();
            assert_eq!(read(&dir.join("target")), b"new");
        }
    }

    #[test]
    fn realpath_follows_40_links_and_keeps_the_rest_as_named() {
        let dir = TempDir::new();
        for n in 0..41 {
            symlink(format!("{}", n + 1), dir.join(&n.to_string())).unwrap();
        }
        assert_eq!(realpath(&dir.join("1")), dir.join("41"));
        assert_eq!(realpath(&dir.join("0")), dir.join("40"), "itself a link");
    }

    #[test]
    fn a_hash_of_a_symlink_loop_names_the_link() {
        let dir = TempDir::new();
        symlink("loop", dir.join("loop")).unwrap();
        let e = sha256_file(&dir.join("loop")).unwrap_err();
        assert_eq!(
            (e.name(), e.message()),
            (UNSAFE_PATH, "loop is a symbolic link")
        );
    }

    #[test]
    fn a_refused_access_is_reported_as_it_is() {
        if nix::unistd::geteuid().is_root() {
            return; // root is never refused
        }
        let dir = TempDir::new();
        let folder = dir.join("folder");
        std::fs::create_dir(&folder).unwrap();
        let (closed, open) = (folder.join("closed"), folder.join("open"));
        write(&closed, b"x");
        chmod(&closed, 0);
        write(&open, b"x");
        write(&folder.join(".f.4000000000.aaaaaaaaaaaa.tmp"), b"x");
        let mut errors = vec![];
        for no_links in [Some(true), Some(false)] {
            errors.push(("read a file", read_bytes(&closed, 4, no_links).err()));
        }
        chmod(&folder, 0o300); // its files can be reached, not listed
        for no_links in [Some(true), Some(false)] {
            let options = WriteOptions {
                no_links,
                ..plain()
            };
            let result = write_atomic(&open, Content::Bytes(b"y"), &options);
            errors.push(("write", result.err()));
        }
        errors.push(("read", read_bytes(&open, 4, Some(true)).err()));
        // copies of the secret may be left in it
        errors.push(("remove", remove_json(&folder.join("s"), true).err()));
        for bits in [0o400, 0o500] {
            chmod(&folder, bits); // listed, but its files cannot be looked at or removed
            errors.push(("sweep", sweep_temp(&folder).err()));
        }
        chmod(&folder, 0o700);
        for (what, e) in errors {
            assert_eq!(e.as_ref().and_then(Error::errno), EACCES, "{what}: {e:?}");
        }
        assert_eq!(read(&open), b"x");
    }

    #[test]
    fn a_failed_write_gives_its_own_error_when_its_temp_file_cannot_go() {
        let dir = TempDir::new();
        let folder = dir.join("folder");
        std::fs::create_dir(&folder).unwrap();
        let mut cancel = |_: &mut File| {
            chmod(&folder, 0o500);
            Err(Error::new("ValueError", "cancelled"))
        };
        let result = write_atomic(&folder.join("f"), Content::Writer(&mut cancel), &plain());
        chmod(&folder, 0o700);
        assert_eq!(result.unwrap_err().message(), "cancelled");
    }

    #[test]
    fn a_program_started_while_writing_does_not_inherit_the_temp_file() {
        use nix::fcntl::{FcntlArg, FdFlag, fcntl};
        let dir = TempDir::new();
        let mut flags = 0;
        let mut look = |f: &mut File| {
            flags = fcntl(&*f, FcntlArg::F_GETFD).unwrap();
            Ok(())
        };
        write_atomic(&dir.join("f"), Content::Writer(&mut look), &plain()).unwrap();
        assert!(FdFlag::from_bits_truncate(flags).contains(FdFlag::FD_CLOEXEC));
    }

    #[test]
    fn harden_changes_regular_files_only_and_never_waits_or_follows_a_refused_link() {
        let dir = TempDir::new();
        let (file, link, fifo) = (dir.join("file"), dir.join("link"), dir.join("fifo"));
        write(&file, b"x");
        chmod(&file, 0o644);
        symlink(&file, &link).unwrap();
        nix::unistd::mkfifo(&fifo, nix::sys::stat::Mode::S_IRWXU).unwrap();
        assert_eq!(
            unix::harden(&link, 0o600, Some(true)).unwrap_err().errno(),
            ELOOP
        );
        assert_eq!(mode(&file), 0o644);
        unix::harden(&fifo, 0o600, Some(true)).unwrap();
        assert_eq!(mode(&fifo), 0o700);
        unix::harden(&link, 0o600, Some(false)).unwrap();
        assert_eq!(mode(&file), 0o600);
    }

    #[test]
    fn a_folder_in_place_of_a_store_or_its_copy_is_an_error() {
        let dir = TempDir::new();
        let path = dir.join("settings.json");
        write_json(&path, &json!({"v": 1}), &Json::default()).unwrap();
        std::fs::remove_file(&path).unwrap();
        std::fs::create_dir(&path).unwrap();
        let e = load_json(&path, Value::Null, &Json::default()).unwrap_err();
        assert_eq!(e.message(), "settings.json is not a regular file");
        std::fs::remove_file(with_suffix(&path, LAST_GOOD)).unwrap();
        std::fs::rename(&path, with_suffix(&path, LAST_GOOD)).unwrap();
        let e = load_json(&path, Value::Null, &Json::default()).unwrap_err();
        assert_eq!(e.message(), "settings.json.last-good is not a regular file");
    }

    #[test]
    fn a_folder_that_is_a_file_is_not_called_a_symlink() {
        let dir = TempDir::new();
        write(&dir.join("file"), b"x");
        let path = dir.join("file").join("f");
        for e in [
            read_bytes(&path, 4, Some(true)).unwrap_err(),
            load_json(&path, Value::Null, &secret()).unwrap_err(),
            copy_present(&path, None).unwrap_err(),
        ] {
            assert_eq!(e.errno(), ENOTDIR, "{e}");
        }
        let e = write_json(&path, &json!({}), &secret()).unwrap_err();
        assert_eq!(e.message(), "file is not a folder");
    }

    #[test]
    fn a_copy_that_is_a_link_is_written_through_for_a_user_only() {
        let dir = TempDir::new();
        let path = dir.join("settings.json");
        let copy = with_suffix(&path, LAST_GOOD);
        symlink("target", &copy).unwrap(); // to nothing yet
        let e = write_json(&path, &json!({"v": 1}), &links(true)).unwrap_err();
        assert_eq!(e.message(), "settings.json.last-good is a symbolic link");
        assert!(!path.exists(), "refused before any write");
        assert!(write_json(&path, &json!({"v": 1}), &links(false)).unwrap());
        assert!(copy.is_symlink(), "the link stays");
        assert_eq!(read(&dir.join("target")), read(&path));
        std::fs::remove_file(&copy).unwrap();
        symlink("settings.json.last-good", &copy).unwrap(); // to itself
        let e = write_json(&path, &json!({"v": 2}), &links(false)).unwrap_err();
        assert_eq!(e.errno(), ELOOP);
        assert_eq!(
            read(&path),
            b"{\n \"v\": 1\n}\n",
            "refused before any write"
        );
    }

    #[test]
    fn copies_a_read_makes_are_as_private_as_the_store() {
        let dir = TempDir::new();
        let path = dir.join("settings.json");
        write(&path, b"{\"v\": 1}");
        chmod(&path, 0o600);
        load_json(&path, Value::Null, &Json::default()).unwrap();
        assert_eq!(mode(&with_suffix(&path, LAST_GOOD)), 0o600);
        write(&path, b"{\"v\": ");
        chmod(&path, 0o644);
        let kept = load_json(&path, Value::Null, &Json::default())
            .unwrap()
            .kept;
        assert_eq!(mode(&dir.join(&kept)), 0o600, "damaged bytes too");
    }

    #[test]
    fn a_secret_that_is_there_already_is_made_private() {
        let dir = TempDir::new();
        let folder = dir.join("data");
        let path = folder.join("account.json");
        let files = [path.clone(), with_suffix(&path, LAST_GOOD)];
        write_json(&path, &json!({"token": "a"}), &secret()).unwrap();
        let expose = || {
            files.iter().for_each(|f| chmod(f, 0o644));
            chmod(&folder, 0o755);
        };
        let modes = || (mode(&folder), mode(&files[0]), mode(&files[1]));
        expose();
        load_json(&path, Value::Null, &secret()).unwrap();
        assert_eq!(modes(), (0o700, 0o600, 0o600), "by a read");
        expose();
        write_json(&path, &json!({"token": "b"}), &secret()).unwrap();
        assert_eq!(modes(), (0o700, 0o600, 0o600), "by a write");
    }

    #[test]
    fn a_secret_is_never_read_or_written_through_a_link() {
        let dir = TempDir::new();
        let real = dir.join("real");
        std::fs::create_dir(&real).unwrap();
        chmod(&real, 0o755);
        write(&real.join("account.json"), b"{}");
        symlink("real", dir.join("folder")).unwrap();
        let path = dir.join("folder").join("account.json");
        for e in [
            load_json(&path, Value::Null, &secret()).unwrap_err(),
            write_json(&path, &json!({"token": "a"}), &secret()).unwrap_err(),
        ] {
            assert_eq!(e.message(), "folder is a symbolic link");
        }
        assert_eq!(
            mode(&real),
            0o755,
            "the folder behind the link stays as it was"
        );
        symlink("real/account.json", dir.join("account.json")).unwrap();
        let path = dir.join("account.json");
        for e in [
            load_json(&path, Value::Null, &secret()).unwrap_err(),
            write_json(&path, &json!({"token": "a"}), &secret()).unwrap_err(),
        ] {
            assert_eq!(e.name(), UNSAFE_PATH);
        }
        assert_eq!(read(&real.join("account.json")), b"{}");
    }

    #[test]
    fn a_name_for_an_opened_folder_is_one_file_name() {
        use std::os::fd::AsFd;
        let dir = TempDir::new();
        let fd = File::open(&dir.0).unwrap();
        for leaf in ["", ".", "..", "a/b", "a\0b"] {
            let e = write_atomic_in(fd.as_fd(), leaf, Content::Bytes(b"x"), &plain()).unwrap_err();
            assert_eq!(e.name(), crate::INVALID, "{leaf:?}");
        }
        assert!(names(&dir).is_empty());
    }

    #[test]
    fn open_directory_makes_nothing_unasked_and_refuses_a_link_on_the_way() {
        let dir = TempDir::new();
        let start = || Some(File::open(&dir.0).unwrap().into());
        let e = open_directory(&["a"], start(), None, None).unwrap_err();
        assert_eq!(e.errno(), Some(crate::ENOENT));
        assert!(names(&dir).is_empty());
        std::fs::create_dir_all(dir.join("real").join("sub")).unwrap();
        symlink("real", dir.join("link")).unwrap();
        let e = open_directory(&["link", "sub"], start(), None, None).unwrap_err();
        assert_eq!(e.errno(), ENOTDIR);
    }

    /// Needs root: `--ignored owners` as root (build/check-rust.sh).
    #[test]
    #[ignore]
    fn owners_new_files_get_the_folders_owner_and_a_given_owner_wins() {
        use std::os::unix::fs::MetadataExt;
        let dir = TempDir::new();
        let user: u32 = std::env::var("UNPRIVILEGED_UID")
            .ok()
            .and_then(|u| u.parse().ok())
            .unwrap_or(1000);
        nix::unistd::chown(
            &dir.0,
            Some(nix::unistd::Uid::from_raw(user)),
            Some(nix::unistd::Gid::from_raw(user)),
        )
        .unwrap();
        let path = dir.join("f");
        write_atomic(&path, Content::Bytes(b"1"), &plain()).unwrap();
        assert_eq!(
            std::fs::metadata(&path).unwrap().uid(),
            user,
            "the folder's owner"
        );
        let root = WriteOptions {
            owner: Some((0, 0)),
            ..plain()
        };
        write_atomic(&path, Content::Bytes(b"2"), &root).unwrap();
        assert_eq!(
            std::fs::metadata(&path).unwrap().uid(),
            0,
            "a given owner wins"
        );
        write_atomic(&path, Content::Bytes(b"3"), &plain()).unwrap();
        assert_eq!(
            std::fs::metadata(&path).unwrap().uid(),
            0,
            "a replaced file keeps its owner"
        );
        // as root a secret store refuses another user's folder
        let theirs = dir.join("theirs");
        std::fs::create_dir(&theirs).unwrap();
        nix::unistd::chown(&theirs, Some(nix::unistd::Uid::from_raw(user)), None).unwrap();
        let secret = Json {
            secret: true,
            ..Default::default()
        };
        let e = write_json(&theirs.join("a.json"), &json!({}), &secret).unwrap_err();
        assert_eq!(e.message(), "theirs belongs to another user");
    }

    /// Needs root: `--ignored owners` as root (build/check-rust.sh).
    #[test]
    #[ignore]
    fn owners_as_root_a_hash_never_follows_a_link() {
        let dir = TempDir::new();
        write(&dir.join("data"), b"hello");
        assert_eq!(sha256_file(&dir.join("data")).unwrap(), sha256(b"hello"));
        std::os::unix::fs::symlink(dir.join("data"), dir.join("link")).unwrap();
        let e = sha256_file(&dir.join("link")).unwrap_err();
        assert_eq!(e.message(), "link is a symbolic link");
    }

    #[test]
    fn a_hash_of_a_fifo_or_a_folder_is_refused_at_once() {
        let dir = TempDir::new();
        nix::unistd::mkfifo(&dir.join("pipe"), nix::sys::stat::Mode::S_IRWXU).unwrap();
        std::fs::create_dir(dir.join("folder")).unwrap();
        for name in ["pipe", "folder"] {
            let e = sha256_file(&dir.join(name)).unwrap_err();
            assert_eq!(e.message(), format!("{name} is not a regular file"));
        }
    }
}

/// The shared failure tests (DeckyKit TESTING.md §3) run against dk::fs's own writes.
mod faults {
    use super::*;
    use crate::fs::fault::{self, Step};

    fn temps(dir: &TempDir) -> Vec<String> {
        names(dir)
            .into_iter()
            .filter(|n| n.ends_with(".tmp"))
            .collect()
    }

    fn steps_of_a_write(path: &Path) -> Vec<Step> {
        fault::record();
        write_atomic(path, Content::Bytes(b"new"), &plain()).unwrap();
        let steps = fault::steps();
        fault::clear();
        steps
    }

    #[test]
    fn a_write_takes_its_steps_in_order() {
        let dir = TempDir::new();
        let path = dir.join("sub").join("f");
        let mut expected = vec![
            Step::Folder,
            Step::Open,
            Step::Write,
            Step::Sync,
            Step::Rename,
        ];
        if cfg!(unix) {
            expected.push(Step::SyncFolder);
        }
        assert_eq!(steps_of_a_write(&path), expected);
    }

    #[test]
    fn a_full_disk_at_any_byte_keeps_the_old_file_and_leaves_no_temp() {
        let dir = TempDir::new();
        let path = dir.join("f");
        let new = b"0123456789";
        for n in 0..new.len() as u64 {
            write(&path, b"old");
            fault::fail_after_bytes(n, fault::ENOSPC);
            let e = write_atomic(&path, Content::Bytes(new), &plain()).unwrap_err();
            fault::clear();
            assert_eq!(e.errno(), Some(fault::ENOSPC), "after {n} bytes");
            assert_eq!(read(&path), b"old", "after {n} bytes");
            assert_eq!(temps(&dir), Vec::<String>::new(), "after {n} bytes");
        }
        fault::fail_after_bytes(new.len() as u64, fault::ENOSPC);
        write_atomic(&path, Content::Bytes(new), &plain()).unwrap();
        fault::clear();
        assert_eq!(read(&path), new);
    }

    #[test]
    fn a_full_disk_fails_a_reader_and_a_writer_too() {
        let dir = TempDir::new();
        let path = dir.join("f");
        write(&path, b"old");
        fault::fail_after_bytes(2, fault::ENOSPC);
        let mut reader: &[u8] = b"abcdef";
        assert!(write_atomic(&path, Content::Reader(&mut reader), &plain()).is_err());
        let mut fill = |f: &mut File| Ok(f.write_all(b"abcdef")?);
        assert!(write_atomic(&path, Content::Writer(&mut fill), &plain()).is_err());
        fault::clear();
        assert_eq!(read(&path), b"old");
        assert_eq!(temps(&dir), Vec::<String>::new());
    }

    #[test]
    fn an_error_at_any_step_leaves_a_whole_file_and_no_temp() {
        let dir = TempDir::new();
        let path = dir.join("f");
        write(&path, b"old");
        let steps = steps_of_a_write(&path);
        for (k, step) in steps.iter().enumerate() {
            write(&path, b"old");
            fault::fail_at_step(k, fault::EIO);
            let result = write_atomic(&path, Content::Bytes(b"new"), &plain());
            fault::clear();
            match step {
                // the new file is already in place: only a strict write fails then
                Step::SyncFolder => assert!(!result.unwrap()),
                _ => assert_eq!(result.unwrap_err().errno(), Some(fault::EIO), "{step:?}"),
            }
            let after = read(&path);
            let renamed = matches!(step, Step::SyncFolder);
            assert_eq!(
                after,
                if renamed { &b"new"[..] } else { b"old" },
                "{step:?}"
            );
            assert_eq!(temps(&dir), Vec::<String>::new(), "{step:?}");
        }
    }

    #[test]
    fn a_kill_at_any_step_leaves_a_whole_file_and_the_sweep_removes_the_temp() {
        let dir = TempDir::new();
        let path = dir.join("f");
        write(&path, b"old");
        let steps = steps_of_a_write(&path);
        let mut left_behind = 0;
        for (k, step) in steps.iter().enumerate() {
            write(&path, b"old");
            fault::kill_at_step(k);
            let result = write_atomic(&path, Content::Bytes(b"new"), &plain());
            fault::clear(); // the restart
            // a kill at the folder's fsync is reported like any failed folder fsync: the new file is in place
            if let Err(e) = result {
                assert_eq!(e.name(), fault::KILLED, "{step:?}");
            }
            let after = read(&path);
            assert!(after == b"old" || after == b"new", "{step:?}: {after:?}");
            let left = temps(&dir);
            left_behind += left.len();
            assert_eq!(sweep_temp(&dir.0).unwrap(), left, "{step:?}");
            assert_eq!(temps(&dir), Vec::<String>::new(), "{step:?}");
        }
        assert!(
            left_behind >= 3,
            "a killed write leaves its temp file from Write to Rename"
        );
    }

    #[test]
    fn a_failed_json_write_keeps_the_store_and_its_good_copy() {
        let dir = TempDir::new();
        let path = dir.join("s.json");
        let options = Json::default();
        write_json(&path, &json!({"a": 1}), &options).unwrap();
        fault::fail_after_bytes(1, fault::ENOSPC);
        assert!(write_json(&path, &json!({"a": 2}), &options).is_err());
        fault::clear();
        assert_eq!(
            read_json(&path, json!({}), &options).unwrap(),
            json!({"a": 1})
        );
        assert_eq!(temps(&dir), Vec::<String>::new());
    }

    #[test]
    fn the_sweep_removes_only_temp_files_of_dead_or_own_writes() {
        let dir = TempDir::new();
        let own = format!(".f.{}.aaaaaaaaaaaa.tmp", std::process::id());
        let dead = ".f.4000000000.bbbbbbbbbbbb.tmp".to_string(); // above any pid_max
        for name in [
            &own,
            &dead,
            &"f".into(),
            &".f.tmp".into(),
            &".f.1.short.tmp".into(),
        ] {
            write(&dir.join(name), b"x");
        }
        std::fs::create_dir(dir.join(".d.1.cccccccccccc.tmp")).unwrap();
        let mut expected = vec![own, dead];
        if !cfg!(target_os = "linux") {
            expected.retain(|n| !n.contains("4000000000")); // no way to tell it is dead
        }
        expected.sort();
        assert_eq!(sweep_temp(&dir.0).unwrap(), expected);
        assert!(
            dir.join("f").exists()
                && dir.join(".f.tmp").exists()
                && dir.join(".f.1.short.tmp").exists()
        );
        assert!(dir.join(".d.1.cccccccccccc.tmp").is_dir());
        assert_eq!(
            sweep_temp(&dir.join("missing")).unwrap(),
            Vec::<String>::new()
        );
    }

    #[cfg(unix)]
    #[test]
    fn strict_sync_makes_a_failed_folder_sync_a_failed_write() {
        let dir = TempDir::new();
        let path = dir.join("f");
        let steps = steps_of_a_write(&path);
        let options = WriteOptions {
            strict_sync: true,
            ..plain()
        };
        fault::fail_at_step(steps.len() - 1, fault::EIO);
        let result = write_atomic(&path, Content::Bytes(b"strict"), &options);
        fault::clear();
        assert_eq!(steps.last(), Some(&Step::SyncFolder));
        assert_eq!(result.unwrap_err().errno(), Some(fault::EIO));
    }

    #[test]
    fn a_copy_that_cannot_be_written_does_not_undo_the_store() {
        let dir = TempDir::new();
        let path = dir.join("s.json");
        let options = Json::default();
        fault::record();
        write_json(&path, &json!({"v": 0}), &options).unwrap();
        let copy = fault::steps().len() / 2; // the first step of the copy's write
        fault::fail_at_step(copy, fault::EIO);
        let result = write_json(&path, &json!({"v": 1}), &options);
        fault::clear();
        assert!(!result.unwrap(), "says the copy is not fresh");
        assert_eq!(
            read_json(&path, Value::Null, &options).unwrap(),
            json!({"v": 1})
        );
        fault::kill_at_step(copy);
        let result = write_json(&path, &json!({"v": 2}), &options);
        fault::clear();
        assert_eq!(result.unwrap_err().name(), fault::KILLED);
        assert_eq!(
            read_json(&path, Value::Null, &options).unwrap(),
            json!({"v": 2})
        );
    }

    #[test]
    fn a_full_disk_at_the_recovery_is_an_error_without_a_good_copy() {
        let dir = TempDir::new();
        let path = dir.join("settings.json");
        write(&path, b"{\"v\": 3");
        fault::fail_after_bytes(0, fault::ENOSPC);
        let result = load_json(&path, Value::Null, &Json::default());
        fault::clear();
        assert_eq!(result.unwrap_err().errno(), Some(fault::ENOSPC));
        assert_eq!(names(&dir), ["settings.json"]);
        assert_eq!(read(&path), b"{\"v\": 3");
    }

    #[test]
    fn the_sweep_keeps_a_live_write_until_it_is_old_and_names_it_did_not_give() {
        let dir = TempDir::new();
        let own = std::process::id();
        let (old, young) = (".f.1.aaaaaaaaaaaa.tmp", ".f.1.bbbbbbbbbbbb.tmp"); // process 1 always runs
        let mut kept = vec![
            young.to_owned(),
            format!(".f.{own}.abc.tmp"),
            format!(".f.{own}.zzzzzzzzzzzz.tmp"),
            format!("..{own}.aaaaaaaaaaaa.tmp"),
            format!("f.{own}.aaaaaaaaaaaa.tmp"),
        ];
        for name in kept.iter().map(String::as_str).chain([old]) {
            write(&dir.join(name), b"x");
        }
        File::options()
            .write(true)
            .open(dir.join(old))
            .unwrap()
            .set_modified(SystemTime::now() - Duration::from_secs(3600))
            .unwrap();
        assert_eq!(sweep_temp(&dir.0).unwrap(), [old]);
        kept.sort();
        assert_eq!(names(&dir), kept);
        assert!(
            sweep_temp(&dir.join(young)).is_err(),
            "a file is not a folder"
        );
    }

    #[cfg(unix)]
    #[test]
    fn the_sweep_does_not_follow_or_remove_a_symlink() {
        let dir = TempDir::new();
        write(&dir.join("target"), b"keep");
        let link = format!(".f.{}.aaaaaaaaaaaa.tmp", std::process::id());
        std::os::unix::fs::symlink(dir.join("target"), dir.join(&link)).unwrap();
        assert_eq!(sweep_temp(&dir.0).unwrap(), Vec::<String>::new());
        assert_eq!(read(&dir.join("target")), b"keep");
    }

    #[test]
    fn a_missing_folder_that_cannot_be_made_fails_before_any_file() {
        let dir = TempDir::new();
        fault::fail_at_step(0, fault::EACCES);
        let e =
            write_atomic(&dir.join("sub").join("f"), Content::Bytes(b"x"), &plain()).unwrap_err();
        fault::clear();
        assert_eq!(e.errno(), Some(fault::EACCES));
        assert!(!dir.join("sub").exists());
    }
}

mod settings {
    use super::*;

    fn defaults() -> serde_json::Map<String, Value> {
        json!({"on": true, "name": "x", "level": 3, "list": [], "any": null})
            .as_object()
            .unwrap()
            .clone()
    }

    #[test]
    fn saved_values_of_the_same_type_win_and_unknown_keys_go() {
        let dir = TempDir::new();
        let path = dir.join("settings.json");
        write(
            &path,
            br#"{"on": false, "name": 5, "level": 2.5, "list": [1], "any": {"a": 1}, "old": 1}"#,
        );
        let loaded = load_settings(&path, &defaults());
        assert_eq!(loaded.status, Status::Ok);
        assert_eq!(
            loaded.value,
            json!({"on": false, "name": "x", "level": 2.5, "list": [1], "any": {"a": 1}})
        );
    }

    #[test]
    fn a_missing_or_damaged_file_gives_the_defaults() {
        let dir = TempDir::new();
        let path = dir.join("settings.json");
        assert_eq!(load_settings(&path, &defaults()).status, Status::Missing);
        write(&path, b"[1, 2]");
        let loaded = load_settings(&path, &defaults());
        assert_eq!(loaded.status, Status::Lost);
        assert_eq!(loaded.value, Value::Object(defaults()));
    }

    #[cfg(unix)]
    #[test]
    fn an_unreadable_file_gives_the_defaults_and_says_why() {
        let dir = TempDir::new();
        let path = dir.join("settings.json");
        std::fs::create_dir(&path).unwrap(); // not a file
        let loaded = load_settings(&path, &defaults());
        assert_eq!(loaded.status, Status::Lost);
        assert!(!loaded.detail.is_empty());
        assert_eq!(loaded.value, Value::Object(defaults()));
    }
}

#[test]
fn sha256_file_hashes_regular_file_and_respects_symlink_policy() {
    let dir = TempDir::new();
    let path = dir.join("data.bin");
    write(&path, b"hello");
    assert_eq!(sha256_file(&path).unwrap(), sha256(b"hello"));
    #[cfg(unix)]
    {
        let link = dir.join("link.bin");
        std::os::unix::fs::symlink(&path, &link).unwrap();
        if strict(None) {
            let err = sha256_file(&link).unwrap_err();
            assert_eq!(err.name(), UNSAFE_PATH);
        } else {
            assert_eq!(sha256_file(&link).unwrap(), sha256(b"hello"));
        }
    }
}

#[cfg(unix)]
#[test]
fn open_directory_rejects_traversal_parts() {
    for bad in ["..", ".", "a/b", "a\0b", ""] {
        let err = open_directory(&[bad], None, None, None).unwrap_err();
        assert_eq!(err.name(), UNSAFE_PATH, "part {bad:?}");
    }
}
