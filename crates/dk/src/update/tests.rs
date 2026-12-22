// SPDX-License-Identifier: GPL-3.0-or-later
// Additional terms under GPL section 7: see ADDITIONAL-TERMS.md
//! The guarantees of dk::update, ported from shared/tests/test_dk_update.py, with GitHub answered by the test.

use std::io::Write as _;

use proptest::prelude::*;
use sha2::Digest;
use zip::write::SimpleFileOptions;

use super::*;
use crate::TempDir;

const REPO: &str = "Rayekkk/DeckyLS";
const API: &str = "https://api.github.com/repos/Rayekkk/DeckyLS/releases/latest";
const ARCH: &str = std::env::consts::ARCH;

fn block_on<F: std::future::Future>(f: F) -> F::Output {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    tokio::task::LocalSet::new().block_on(&runtime, f)
}

fn elf(machine: u16) -> Vec<u8> {
    let mut data = b"\x7fELF\x02\x01\x01".to_vec();
    data.resize(18, 0);
    data.extend_from_slice(&machine.to_le_bytes());
    data.resize(64, 0);
    data
}

fn machine() -> u16 {
    ELF_MACHINES.iter().find(|m| m.0 == ARCH).unwrap().1
}

/// The files of a good DeckyLS 1.2.0 ZIP: (name, content).
fn files(version: &str) -> Vec<(String, Vec<u8>)> {
    let plugin = json!({"name": "DeckyLS", "version": version, "flags": [],
        "decky_reloaded": {"backend": {ARCH: format!("bin/backend-{ARCH}")}, "protocol": 1}});
    vec![
        ("DeckyLS/".into(), vec![]),
        ("DeckyLS/main.py".into(), b"# shim".to_vec()),
        (
            "DeckyLS/plugin.json".into(),
            plugin.to_string().into_bytes(),
        ),
        (
            "DeckyLS/package.json".into(),
            json!({"name": "deckyls", "version": version})
                .to_string()
                .into_bytes(),
        ),
        ("DeckyLS/dist/".into(), vec![]),
        ("DeckyLS/dist/index.js".into(), b"export{}".to_vec()),
        (format!("DeckyLS/bin/backend-{ARCH}"), elf(machine())),
    ]
}

fn zip_of(files: &[(String, Vec<u8>)]) -> Vec<u8> {
    let mut writer = zip::ZipWriter::new(Cursor::new(vec![]));
    for (name, data) in files {
        if name.ends_with('/') {
            writer
                .add_directory(name.as_str(), SimpleFileOptions::default())
                .unwrap();
        } else {
            writer
                .start_file(name.as_str(), SimpleFileOptions::default())
                .unwrap();
            writer.write_all(data).unwrap();
        }
    }
    writer.finish().unwrap().into_inner()
}

fn release(version: &str, zip: &[u8]) -> Value {
    let tag = format!("v{version}");
    let name = format!("DeckyLS-{version}.zip");
    json!({
        "tag_name": tag, "draft": false, "prerelease": false, "body": "## Fixed\n- a thing",
        "html_url": format!("https://github.com/{REPO}/releases/tag/{tag}"),
        "assets": [{"name": name, "state": "uploaded", "size": zip.len(),
            "digest": format!("sha256:{}", fs::hex(&sha2::Sha256::digest(zip))),
            "browser_download_url": format!("https://github.com/{REPO}/releases/download/{tag}/{name}"),
            "uploader": {"login": "github-actions[bot]"}}],
    })
}

fn github(release: &Value, zip: &[u8]) {
    let url = release["assets"][0]["browser_download_url"]
        .as_str()
        .unwrap_or_default()
        .to_owned();
    FAKE.with(|f| {
        let mut fake = f.borrow_mut();
        fake.0.clear();
        fake.1.clear();
        fake.0
            .insert(API.into(), Ok(release.to_string().into_bytes()));
        fake.0.insert(url, Ok(zip.to_vec()));
    });
}

fn requests() -> Vec<Made> {
    FAKE.with(|f| f.borrow().1.clone())
}

fn updates(home: &Path) -> Updates {
    let mut config = Config::new(REPO, "DeckyLS", "DeckyLS", "1.1.0", home);
    config.package_name = Some("deckyls".into());
    Updates::new(config).log_to(|_, _| {})
}

fn refused(updates: &Updates, files: &[(String, Vec<u8>)]) -> String {
    updates
        .validate(&zip_of(files), "1.2.0")
        .unwrap_err()
        .message()
        .to_owned()
}

#[test]
fn a_stable_release_with_a_verified_zip_can_be_downloaded() {
    let home = TempDir::new();
    let zip = zip_of(&files("1.2.0"));
    github(&release("1.2.0", &zip), &zip);
    let updates = updates(&home.0);
    let view = block_on(updates.check(false));
    assert_eq!(view["update_available"], true);
    assert_eq!(view["download_available"], true);
    assert_eq!(view["latest_version"], "1.2.0");
    assert_eq!(view["asset_name"], "DeckyLS-1.2.0.zip");
    assert_eq!(view["notes"], "## Fixed\n- a thing");
    assert_eq!(view["plugin"], "DeckyLS");
    let keys: Vec<&str> = view
        .as_object()
        .unwrap()
        .keys()
        .map(String::as_str)
        .collect();
    let python = [
        "ok",
        "current_version",
        "latest_version",
        "update_available",
        "download_available",
        "notes",
        "asset_name",
        "size",
        "url",
        "sha256",
        "plugin",
        "checked_at",
    ];
    assert_eq!(keys, python, "the keys of dk_update's answer, in its order");
    let answer = block_on(updates.download("1.2.0"));
    assert_eq!(answer["ok"], true, "{answer}");
    let path = home.join("Downloads").join("DeckyLS-1.2.0.zip");
    assert_eq!(answer["path"], path.to_string_lossy().as_ref());
    assert_eq!(std::fs::read(&path).unwrap(), zip);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = |p: &Path| std::fs::metadata(p).unwrap().permissions().mode() & 0o777;
        assert_eq!((mode(&path), mode(&home.join("Downloads"))), (0o644, 0o700));
    }
}

#[test]
fn a_download_that_panics_does_not_block_the_next_one() {
    let home = TempDir::new();
    let zip = zip_of(&files("1.2.0"));
    github(&release("1.2.0", &zip), &zip);
    let updates = updates(&home.0);
    FAKE.with(|f| {
        let _held = f.borrow(); // the test's GitHub panics when asked now
        let download = std::panic::AssertUnwindSafe(|| block_on(updates.download("1.2.0")));
        assert!(std::panic::catch_unwind(download).is_err());
    });
    let answer = block_on(updates.download("1.2.0"));
    assert_eq!(answer["ok"], true, "{answer}");
}

#[test]
fn only_published_stable_x_y_z_releases() {
    let home = TempDir::new();
    let zip = zip_of(&files("1.2.0"));
    for (field, value, error) in [
        (
            "draft",
            json!(true),
            "Only published stable releases can be downloaded.",
        ),
        (
            "prerelease",
            json!(true),
            "Only published stable releases can be downloaded.",
        ),
        (
            "tag_name",
            json!("v1.2"),
            "The version must be a stable X.Y.Z number.",
        ),
        (
            "tag_name",
            json!("1.02.0"),
            "The version must be a stable X.Y.Z number.",
        ),
        ("tag_name", json!(12), "GitHub returned no release tag."),
        (
            "html_url",
            json!("https://github.com/someone/else/releases/tag/v1.2.0"),
            "The release does not belong to this plugin's repository.",
        ),
    ] {
        let mut data = release("1.2.0", &zip);
        data[field] = value;
        github(&data, &zip);
        let view = block_on(updates(&home.0).check(false));
        assert_eq!(
            (view["ok"].clone(), view["error"].clone()),
            (json!(false), json!(error)),
            "{field}"
        );
    }
    assert_eq!(version_tuple("123456.0.1").unwrap(), (123456, 0, 1));
    assert!(version_tuple("1234567.0.0").is_err());
}

#[test]
fn a_newer_release_brings_its_notes_cut_at_a_whole_line() {
    let home = TempDir::new();
    let zip = zip_of(&files("1.2.0"));
    let mut data = release("1.2.0", &zip);
    let line = "x".repeat(99);
    data["body"] = json!(format!("\r\n{}", vec![line.as_str(); 30].join("\r\n")));
    github(&data, &zip);
    let notes = block_on(updates(&home.0).check(false))["notes"]
        .as_str()
        .unwrap()
        .to_owned();
    assert_eq!(
        notes,
        vec![line.as_str(); 20].join("\n"),
        "20 lines of 100 characters fit in 2000"
    );
}

#[test]
fn notes_of_exactly_the_limit_are_shown_and_a_longer_line_is_not() {
    let home = TempDir::new();
    let zip = zip_of(&files("1.2.0"));
    let mut data = release("1.2.0", &zip);
    let line = "ż".repeat(2000); // characters, not bytes
    for (body, notes) in [
        (line.clone(), Some(line.as_str())),
        (format!("{line}ż"), None),
        (format!("short\n{line}"), Some("short")),
    ] {
        data["body"] = json!(body);
        github(&data, &zip);
        let view = block_on(updates(&home.0).check(false));
        assert_eq!(view.get("notes").and_then(Value::as_str), notes);
    }
}

#[test]
fn text_is_split_into_lines_as_python_does() {
    for (text, lines) in [
        ("", &[][..]),
        ("a", &["a"]),
        ("a\n", &["a"]),
        ("a\n\nb", &["a", "", "b"]),
        ("a\r\nb\rc\r", &["a", "b", "c"]),
        ("\n\r", &["", ""]),
        ("a\u{1c}b\u{2028}ż\u{85}", &["a", "b", "ż"]),
    ] {
        assert_eq!(splitlines(text), lines, "{text:?}");
    }
}

#[test]
fn release_and_asset_must_be_this_repositorys() {
    let home = TempDir::new();
    let zip = zip_of(&files("1.2.0"));
    let message = "The release ZIP has no trusted size, address or SHA-256 yet.";
    for (field, value) in [
        (
            "browser_download_url",
            json!("https://evil.com/DeckyLS-1.2.0.zip"),
        ),
        ("state", json!("starter")),
        ("size", json!(0)),
        ("size", json!(33 << 20)),
        ("size", json!("12")),
        ("digest", json!("sha1:abc")),
        ("digest", json!("sha256:abc")),
        ("digest", json!(format!("sha256:{}", "g".repeat(64)))),
    ] {
        let mut data = release("1.2.0", &zip);
        data["assets"][0][field] = value;
        github(&data, &zip);
        let view = block_on(updates(&home.0).check(false));
        assert_eq!(
            (view["download_available"].clone(), view["message"].clone()),
            (json!(false), json!(message)),
            "{field}"
        );
    }
    let mut data = release("1.2.0", &zip);
    data["assets"][0]["name"] = json!("other.zip");
    github(&data, &zip);
    let view = block_on(updates(&home.0).check(false));
    assert_eq!(
        view["message"],
        "The release has no single DeckyLS-1.2.0.zip yet."
    );
}

#[test]
fn with_an_uploader_only_its_asset_is_offered() {
    let home = TempDir::new();
    let zip = zip_of(&files("1.2.0"));
    let mut data = release("1.2.0", &zip);
    data["assets"][0]["uploader"] = json!({"login": "Rayekkk"});
    github(&data, &zip);
    let mut config = Config::new(REPO, "DeckyLS", "DeckyLS", "1.1.0", &home.0);
    config.uploader = Some("github-actions[bot]".into());
    let view = block_on(Updates::new(config).log_to(|_, _| {}).check(false));
    assert_eq!(
        view["message"],
        "The release ZIP was not uploaded by the release workflow."
    );
}

#[test]
fn network_answers_become_messages() {
    let home = TempDir::new();
    for (status, expected) in [
        (
            Some(403),
            "GitHub's request limit was reached. Try again later.",
        ),
        (
            Some(429),
            "GitHub's request limit was reached. Try again later.",
        ),
        (
            Some(500),
            "GitHub could not check releases (HTTP 500). Try again later.",
        ),
        (
            None,
            "Could not connect securely to GitHub. Check the connection and try again.",
        ),
    ] {
        FAKE.with(|f| {
            let error = net::NetError {
                status,
                ..net::NetError::of("NetError", "x")
            };
            f.borrow_mut().0.insert(API.into(), Err(error));
        });
        assert_eq!(block_on(updates(&home.0).check(false))["error"], expected);
    }
    FAKE.with(|f| f.borrow_mut().0.clear()); // 404: no release yet
    let view = block_on(updates(&home.0).check(false));
    assert_eq!(
        view,
        json!({"ok": true, "current_version": "1.1.0", "update_available": false,
        "download_available": false, "no_release": true,
        "message": "No release has been published yet (or the repository is private).",
        "checked_at": view["checked_at"]})
    );
}

#[test]
fn metadata_without_redirects_and_the_zip_only_from_github_hosts() {
    let home = TempDir::new();
    let zip = zip_of(&files("1.2.0"));
    github(&release("1.2.0", &zip), &zip);
    block_on(updates(&home.0).download("1.2.0"));
    let made = requests();
    assert_eq!(
        made[0],
        (
            API.into(),
            vec!["api.github.com".to_owned()],
            Redirects::Never,
            Duration::from_secs(20),
            1 << 20,
            true
        )
    );
    let redirects = Redirects::To(vec![
        "objects.githubusercontent.com".into(),
        "release-assets.githubusercontent.com".into(),
    ]);
    assert_eq!(
        (made[1].1.len(), made[1].2.clone(), made[1].3),
        (3, redirects, Duration::from_secs(120))
    );
    assert_eq!(
        (made[1].4, made[1].5),
        (zip.len(), true),
        "no more than the ZIP, and cancellable"
    );
}

#[test]
fn a_good_zip_passes_and_unsafe_entries_are_refused() {
    let home = TempDir::new();
    let updates = updates(&home.0);
    assert_eq!(updates.validate(&zip_of(&files("1.2.0")), "1.2.0"), Ok(()));
    let unsafe_entry = "The release ZIP contains an unsafe or unsupported entry.";
    for name in [
        "DeckyLS/../x",
        "Other/x",
        "DeckyLS/a\\b",
        "DeckyLS/a:b",
        "loose.txt",
        "DeckyLS//x",
        "DeckyLS/\u{1}",
    ] {
        let mut all = files("1.2.0");
        all.push((name.into(), b"x".to_vec()));
        assert_eq!(refused(&updates, &all), unsafe_entry, "{name}");
    }
    let mut all = files("1.2.0");
    all.push(("DeckyLS/MAIN.PY".into(), b"x".to_vec()));
    assert_eq!(
        refused(&updates, &all),
        unsafe_entry,
        "a duplicate ignoring case"
    );
    let mut all = files("1.2.0");
    all.push(("DeckyLS/main.py/x".into(), b"x".to_vec()));
    assert_eq!(
        refused(&updates, &all),
        "The release ZIP contains a file and a folder of the same name."
    );
    assert!(
        updates
            .validate(b"not a zip", "1.2.0")
            .unwrap_err()
            .message()
            .contains("is not a complete DeckyLS package")
    );
    let link = {
        let mut writer = zip::ZipWriter::new(Cursor::new(vec![]));
        writer
            .add_symlink("DeckyLS/link", "/etc/passwd", SimpleFileOptions::default())
            .unwrap();
        writer.finish().unwrap().into_inner()
    };
    assert_eq!(
        updates.validate(&link, "1.2.0").unwrap_err().message(),
        unsafe_entry
    );
}

#[test]
fn limits_are_kept() {
    let home = TempDir::new();
    let mut config = Config::new(REPO, "DeckyLS", "DeckyLS", "1.1.0", &home.0);
    config.max_members = 3;
    let few = Updates::new(config.clone());
    assert_eq!(
        refused(&few, &files("1.2.0")),
        "The release ZIP is empty or has too many entries."
    );
    config.max_members = 1024;
    config.max_expanded = 100;
    let small = Updates::new(config);
    assert_eq!(
        refused(&small, &files("1.2.0")),
        "The release ZIP expands beyond the size limit."
    );
}

#[test]
fn the_limits_hold_to_the_byte() {
    let home = TempDir::new();
    let mut config = Config::new(REPO, "DeckyLS", "DeckyLS", "1.1.0", &home.0);
    let all = files("1.2.0");
    let total: u64 = all.iter().map(|(_, d)| d.len() as u64).sum();
    for (members, expanded, ok) in [(7, total, true), (6, total, false), (7, total - 1, false)] {
        config.max_members = members;
        config.max_expanded = expanded;
        let limited = Updates::new(config.clone());
        let zip = zip_of(&all);
        assert_eq!(
            limited.validate(&zip, "1.2.0").is_ok(),
            ok,
            "{members} {expanded}"
        );
    }
    let updates = updates(&home.0);
    let unsafe_entry = "The release ZIP contains an unsafe or unsupported entry.";
    for (name, ok) in [
        (format!("DeckyLS/{}", "a".repeat(1016)), true),
        (format!("DeckyLS/{}", "a".repeat(1017)), false),
        ("DeckyLS/a b.txt".to_owned(), true),
    ] {
        let mut more = files("1.2.0");
        more.push((name.clone(), b"x".to_vec()));
        let result = updates.validate(&zip_of(&more), "1.2.0");
        assert_eq!(result.is_ok(), ok, "{} characters", name.chars().count());
        if !ok {
            assert_eq!(result.unwrap_err().message(), unsafe_entry);
        }
    }
    for (size, ok) in [(65536, true), (65537, false)] {
        let mut padded = files("1.2.0");
        let text = &mut padded[2].1;
        text.resize(size, b' ');
        let result = updates.validate(&zip_of(&padded), "1.2.0");
        assert_eq!(result.is_ok(), ok, "a plugin.json of {size} bytes");
    }
    for (len, ok) in [(20, true), (19, false)] {
        let mut short = files("1.2.0");
        short[6].1.truncate(len);
        assert_eq!(
            updates.validate(&zip_of(&short), "1.2.0").is_ok(),
            ok,
            "an ELF of {len} bytes"
        );
    }
    for (key, value) in [("main", "other.py"), ("bin", "dist/other.js")] {
        let mut entry = files("1.2.0");
        let mut plugin: Value = serde_json::from_slice(&entry[2].1).unwrap();
        plugin[key] = json!(value);
        entry[2].1 = plugin.to_string().into_bytes();
        assert_eq!(
            refused(&updates, &entry),
            "The release ZIP contains a different plugin or entry point.",
            "{key}"
        );
    }
}

#[test]
fn every_entry_is_read_to_its_end_whatever_its_size() {
    let home = TempDir::new();
    let updates = updates(&home.0);
    let mut large = files("1.2.0");
    large[6].1.resize(300_000, 7); // read in several pieces, as every real backend
    assert_eq!(updates.validate(&zip_of(&large), "1.2.0"), Ok(()));
    // what the list of entries says of main.py: another CRC, a larger size, a smaller one
    let good = zip_of(&files("1.2.0"));
    let mut headers = (0..good.len()).filter(|at| good[*at..].starts_with(b"PK\x01\x02"));
    let main = headers.nth(1).unwrap();
    for (field, change) in [(16, 1), (24, 1), (24, 2)] {
        let mut zip = good.clone();
        zip[main + field] ^= change;
        let result = updates.validate(&zip, "1.2.0");
        assert!(result.is_err(), "field {field} ^ {change}");
    }
}

#[test]
fn required_files_and_manifests() {
    let home = TempDir::new();
    let updates = updates(&home.0);
    let without = |name: &str| {
        files("1.2.0")
            .into_iter()
            .filter(|(n, _)| !n.ends_with(name))
            .collect::<Vec<_>>()
    };
    assert_eq!(
        refused(&updates, &without("index.js")),
        "The release ZIP is missing a required plugin file: dist/index.js."
    );
    let backend = format!("backend-{ARCH}");
    let message = format!("The release ZIP is missing a required plugin file: bin/{backend}.");
    assert_eq!(
        refused(&updates, &without(&backend)),
        message,
        "a backend in Rust needs its binary"
    );
    assert_eq!(
        updates
            .validate(&zip_of(&files("1.3.0")), "1.2.0")
            .unwrap_err()
            .message(),
        "The release ZIP's version does not match the release."
    );
    let mut renamed = files("1.2.0");
    renamed[2].1 =
        json!({"name": "Other", "version": "1.2.0", "decky_reloaded": {"backend": {ARCH: "x"}}})
            .to_string()
            .into_bytes();
    assert_eq!(
        refused(&updates, &renamed),
        "The release ZIP contains a different plugin or entry point."
    );
    let mut package = files("1.2.0");
    package[3].1 = json!({"name": "other", "version": "1.2.0"})
        .to_string()
        .into_bytes();
    assert_eq!(
        refused(&updates, &package),
        "The release ZIP contains a different package."
    );
}

#[test]
fn every_backend_is_a_program_for_its_processor() {
    let home = TempDir::new();
    let updates = updates(&home.0);
    let wrong = "The release ZIP has a backend that is not a program for its processor.";
    let mut script = files("1.2.0");
    script[6].1 = b"#!/bin/sh\necho hi\n".to_vec();
    assert_eq!(refused(&updates, &script), wrong);
    let mut other = files("1.2.0");
    other[6].1 = elf(if ARCH == "x86_64" { 183 } else { 62 });
    assert_eq!(refused(&updates, &other), wrong, "another processor's ELF");
    let mut none = files("1.2.0");
    none[2].1 = json!({"name": "DeckyLS", "version": "1.2.0", "flags": []})
        .to_string()
        .into_bytes();
    assert_eq!(
        refused(&updates, &none),
        "The release ZIP has no backend for this device's processor."
    );
    let mut missing_other = files("1.2.0");
    let both = json!({"name": "DeckyLS", "version": "1.2.0",
        "decky_reloaded": {"backend": {ARCH: format!("bin/backend-{ARCH}"), "riscv64": "bin/backend-riscv64"}}});
    missing_other[2].1 = both.to_string().into_bytes();
    assert_eq!(
        refused(&updates, &missing_other),
        wrong,
        "every listed backend"
    );
}

#[test]
fn a_release_asking_for_other_flags_is_refused() {
    let home = TempDir::new();
    let mut config = Config::new(REPO, "DeckyLS", "DeckyLS", "1.1.0", &home.0);
    config.flags = Some(vec![]);
    let updates = Updates::new(config);
    let mut root = files("1.2.0");
    let plugin = json!({"name": "DeckyLS", "version": "1.2.0", "flags": ["root"],
        "decky_reloaded": {"backend": {ARCH: format!("bin/backend-{ARCH}")}}});
    root[2].1 = plugin.to_string().into_bytes();
    assert_eq!(
        refused(&updates, &root),
        "The release ZIP contains a different plugin or entry point."
    );
}

#[test]
fn the_xdg_download_folder_inside_home_only() {
    let home = "/home/deck";
    assert_eq!(
        download_parts("XDG_DOWNLOAD_DIR=\"$HOME/Pobrane\"\n", home),
        Some(vec!["Pobrane".into()])
    );
    assert_eq!(
        download_parts("  XDG_DOWNLOAD_DIR=\"/home/deck/a/b\"  ", home),
        Some(vec!["a".into(), "b".into()])
    );
    for outside in [
        "XDG_DOWNLOAD_DIR=\"/tmp\"",
        "XDG_DOWNLOAD_DIR=\"$HOME/../x\"",
        "XDG_DOWNLOAD_DIR=\"$HOME/$X\"",
    ] {
        assert_eq!(download_parts(outside, home), None, "{outside}");
    }
    let dir = TempDir::new();
    std::fs::create_dir_all(dir.join(".config")).unwrap();
    std::fs::write(
        dir.join(".config").join("user-dirs.dirs"),
        "XDG_DOWNLOAD_DIR=\"$HOME/Pobrane\"\n",
    )
    .unwrap();
    assert_eq!(downloads_dir(&dir.0), dir.join("Pobrane"));
}

#[test]
fn nothing_is_kept_when_the_zip_is_bad_or_the_hash_differs() {
    let home = TempDir::new();
    let bad = zip_of(&files("1.3.0")); // the wrong version inside
    github(&release("1.2.0", &bad), &bad);
    let answer = block_on(updates(&home.0).download("1.2.0"));
    assert_eq!(
        answer,
        json!({"ok": false, "error": "The release ZIP's version does not match the release."})
    );
    let good = zip_of(&files("1.2.0"));
    github(&release("1.2.0", &good), &bad);
    let answer = block_on(updates(&home.0).download("1.2.0"));
    let error =
        "The release ZIP could not be downloaded (not the expected file (SHA-256 differs)).";
    assert_eq!(answer["error"], error);
    assert!(!home.join("Downloads").join("DeckyLS-1.2.0.zip").exists());
}

#[cfg(unix)]
#[test]
fn a_downloads_folder_it_makes_is_the_users_alone() {
    use std::os::unix::fs::PermissionsExt as _;
    let home = TempDir::new();
    let zip = zip_of(&files("1.2.0"));
    github(&release("1.2.0", &zip), &zip);
    assert_eq!(block_on(updates(&home.0).download("1.2.0"))["ok"], true);
    let folder = home.join("Downloads");
    let mode = |p: &Path| std::fs::metadata(p).unwrap().permissions().mode() & 0o777;
    let file = folder.join("DeckyLS-1.2.0.zip");
    assert_eq!((mode(&file), mode(&folder)), (0o644, 0o700));
}

#[cfg(unix)]
#[test]
fn a_replaced_zip_is_readable_whatever_the_old_ones_mode() {
    use std::os::unix::fs::PermissionsExt as _;
    let home = TempDir::new();
    let zip = zip_of(&files("1.2.0"));
    github(&release("1.2.0", &zip), &zip);
    std::fs::create_dir(home.join("Downloads")).unwrap();
    let path = home.join("Downloads").join("DeckyLS-1.2.0.zip");
    std::fs::write(&path, b"an older one").unwrap();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600)).unwrap();
    assert_eq!(block_on(updates(&home.0).download("1.2.0"))["ok"], true);
    let mode = std::fs::metadata(&path).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode, 0o644);
}

#[test]
fn a_verified_file_is_reused_and_another_one_replaced() {
    let home = TempDir::new();
    let zip = zip_of(&files("1.2.0"));
    github(&release("1.2.0", &zip), &zip);
    let events = Rc::new(std::cell::RefCell::new(vec![]));
    let heard = events.clone();
    let updates = updates(&home.0)
        .on_event(move |name, fields| heard.borrow_mut().push((name.to_owned(), fields)));
    let path = home.join("Downloads").join("DeckyLS-1.2.0.zip");
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(&path, b"someone else's").unwrap();
    assert_eq!(block_on(updates.download("1.2.0"))["ok"], true);
    assert_eq!(std::fs::read(&path).unwrap(), zip);
    let mut same_size = zip.clone();
    *same_size.last_mut().unwrap() ^= 1;
    std::fs::write(&path, &same_size).unwrap();
    assert_eq!(block_on(updates.download("1.2.0"))["ok"], true);
    assert_eq!(
        std::fs::read(&path).unwrap(),
        zip,
        "the same size is not the same file"
    );
    assert_eq!(block_on(updates.download("1.2.0"))["ok"], true);
    let outcomes: Vec<Value> = events
        .borrow()
        .iter()
        .filter(|e| e.0 == "download")
        .map(|e| e.1["outcome"].clone())
        .collect();
    assert_eq!(outcomes, [json!("saved"), json!("saved"), json!("reused")]);
    let fields: Vec<String> = events.borrow()[0].1.keys().cloned().collect();
    assert_eq!(
        fields,
        ["duration_ms", "outcome", "latest"],
        "no path or error text"
    );
}

#[test]
fn check_is_cached_and_download_refuses_a_release_that_changed() {
    let home = TempDir::new();
    let zip = zip_of(&files("1.2.0"));
    github(&release("1.2.0", &zip), &zip);
    let updates = updates(&home.0);
    block_on(updates.check(false));
    block_on(updates.check(false));
    assert_eq!(requests().len(), 1, "the second check came from the cache");
    let answer = block_on(updates.download("1.1.5"));
    assert_eq!(
        answer["error"],
        "The latest release changed. Check for updates again."
    );
}

const LIST: &str = "https://api.github.com/repos/Rayekkk/DeckyLS/releases?per_page=10";

/// GitHub with `latest` (`None`: 404), the `list` of releases, and every release's ZIP.
fn github_beta(latest: Option<&str>, list: &[Value]) {
    let stable = latest.map(|version| release(version, &zip_of(&files(version))));
    FAKE.with(|f| {
        let mut fake = f.borrow_mut();
        fake.0.clear();
        fake.1.clear();
        for data in list.iter().chain(&stable) {
            let url = data["assets"][0]["browser_download_url"].as_str();
            let version = data["tag_name"].as_str().unwrap_or_default();
            let zip = zip_of(&files(version.trim_start_matches('v')));
            if let Some(url) = url {
                fake.0.insert(url.into(), Ok(zip));
            }
        }
        if let Some(stable) = stable {
            fake.0
                .insert(API.into(), Ok(stable.to_string().into_bytes()));
        }
        fake.0
            .insert(LIST.into(), Ok(json!(list).to_string().into_bytes()));
    });
}

fn pre(version: &str) -> Value {
    let mut data = release(version, &zip_of(&files(version)));
    data["prerelease"] = json!(true);
    data
}

fn installed(home: &TempDir, version: &str) -> Updates {
    let config = Config::new(REPO, "DeckyLS", "DeckyLS", version, &home.0);
    Updates::new(config).log_to(|_, _| {})
}

/// (latest_version, update_available) of a fresh check.
fn offered(current: &str, channel: Channel) -> (Value, Value) {
    let home = TempDir::new();
    let view = block_on(installed(&home, current).check_in(channel, false));
    assert_eq!(view["ok"], true, "{view}");
    (
        view["latest_version"].clone(),
        view["update_available"].clone(),
    )
}

#[test]
fn a_pre_release_sorts_before_its_release_and_by_its_number() {
    let sorted = [
        "2.0.9",
        "2.1.0-pre.1",
        "2.1.0-pre.2",
        "2.1.0-pre.10",
        "2.1.0-pre.999999",
        "2.1.0",
        "2.1.1-pre.1",
    ];
    for pair in sorted.windows(2) {
        assert!(
            version_key(pair[0]).unwrap() < version_key(pair[1]).unwrap(),
            "{pair:?}"
        );
    }
    for bad in [
        "2.1.0-pre.0",
        "2.1.0-pre.01",
        "2.1.0-pre.1000000",
        "2.1.0-pre.",
        "2.1.0-pre",
        "2.1.0-pre.1.2",
        "2.1.0-pre.1-pre.2",
        "2.1.0-pre.-1",
        "2.1.0-PRE.1",
        "2.1.0-beta.1",
        "2.1.0+pre.1",
        "2.1-pre.1",
        "-pre.1",
        " 2.1.0-pre.1",
    ] {
        assert!(version_key(bad).is_err(), "{bad}");
    }
    assert!(version_tuple("2.1.0-pre.1").is_err(), "not a stable one");
}

#[test]
fn stable_never_sees_a_pre_release_and_asks_only_for_the_latest() {
    github_beta(Some("1.2.0"), &[pre("1.3.0-pre.1")]);
    let stable = (json!("1.2.0"), json!(true));
    assert_eq!(offered("1.1.0", Channel::Stable), stable);
    assert_eq!(requests().len(), 1);
    assert_eq!(requests()[0].0, API);
    // not even when GitHub calls one the latest, whatever its flag
    for flag in [true, false] {
        let mut data = pre("1.3.0-pre.1");
        data["prerelease"] = json!(flag);
        github(&data, &[]);
        let home = TempDir::new();
        let view = block_on(installed(&home, "1.1.0").check(false));
        assert_eq!(view["error"], "The version must be a stable X.Y.Z number.");
    }
}

#[test]
fn an_installed_pre_release_gets_the_first_newer_stable_and_never_an_older_one() {
    for (latest, channel, expected) in [
        ("2.0.0", Channel::Stable, false),
        ("2.1.0", Channel::Stable, true),
        ("2.0.0", Channel::Beta, false),
        ("2.1.0", Channel::Beta, true),
    ] {
        github_beta(Some(latest), &[]);
        assert_eq!(
            offered("2.1.0-pre.2", channel),
            (json!(latest), json!(expected)),
            "{channel:?}"
        );
    }
}

#[test]
fn beta_offers_the_newest_of_both_kinds() {
    let many: Vec<Value> = (1..=10).map(|n| pre(&format!("1.3.0-pre.{n}"))).collect();
    let older: Vec<Value> = (1..=10).map(|n| pre(&format!("1.2.0-pre.{n}"))).collect();
    for (latest, list, expected) in [
        (Some("1.2.0"), &many[..], "1.3.0-pre.10"),
        (Some("1.3.0"), &many[..], "1.3.0"),
        (Some("1.2.0"), &older[..], "1.2.0"), // the list has no stable one at all
        (Some("1.2.0"), &[], "1.2.0"),
        (None, &many[..2], "1.3.0-pre.2"),
    ] {
        github_beta(latest, list);
        let found = offered("1.1.0", Channel::Beta);
        assert_eq!(found, (json!(expected), json!(true)));
        let made = requests();
        assert_eq!((made.len(), made[1].0.as_str()), (2, LIST));
        assert_eq!(made[1].1, ["api.github.com"]);
        assert_eq!((made[1].2.clone(), made[1].4), (Redirects::Never, 1 << 20));
    }
    github_beta(None, &[]);
    let home = TempDir::new();
    let view = block_on(installed(&home, "1.1.0").check_in(Channel::Beta, false));
    assert_eq!(
        (&view["ok"], &view["no_release"]),
        (&json!(true), &json!(true))
    );
}

#[test]
fn beta_leaves_out_drafts_foreign_and_unreadable_releases_and_a_wrong_flag() {
    let mut draft = pre("1.9.0-pre.1");
    draft["draft"] = json!(true);
    let mut foreign = pre("1.9.0-pre.2");
    foreign["html_url"] = json!("https://github.com/someone/else/releases/tag/v1.9.0-pre.2");
    let mut unflagged = pre("1.9.0-pre.3");
    unflagged["prerelease"] = json!(false);
    let bad = [
        draft,
        foreign,
        unflagged,
        pre("1.9.0"), // a stable number with the pre-release flag
        pre("1.9.0-beta.1"),
        json!({"prerelease": true}),
        json!(null),
        json!("text"),
    ];
    let mut list = bad.to_vec();
    list.push(pre("1.3.0-pre.1"));
    github_beta(Some("1.2.0"), &list);
    let good = (json!("1.3.0-pre.1"), json!(true));
    assert_eq!(offered("1.1.0", Channel::Beta), good);
    github_beta(Some("1.2.0"), &bad);
    let stable = (json!("1.2.0"), json!(true));
    assert_eq!(offered("1.1.0", Channel::Beta), stable);
    // a latest release that cannot be read does not hide the pre-releases, and is the error without them
    for (list, expected) in [(&list[..], None), (&bad[..], Some("stable X.Y.Z"))] {
        github_beta(Some("1.2.0"), list);
        let odd = json!({"tag_name": "nightly"}).to_string().into_bytes();
        FAKE.with(|f| f.borrow_mut().0.insert(API.into(), Ok(odd)));
        let home = TempDir::new();
        let view = block_on(installed(&home, "1.1.0").check_in(Channel::Beta, false));
        match expected {
            None => assert_eq!(view["latest_version"], "1.3.0-pre.1"),
            Some(text) => assert!(view["error"].as_str().unwrap().contains(text), "{view}"),
        }
    }
}

#[test]
fn beta_prefers_a_release_with_a_zip() {
    let mut no_zip = pre("1.3.0-pre.2");
    no_zip["assets"] = json!([]);
    github_beta(Some("1.2.0"), &[no_zip.clone(), pre("1.3.0-pre.1")]);
    let good = (json!("1.3.0-pre.1"), json!(true));
    assert_eq!(offered("1.1.0", Channel::Beta), good);
    github_beta(Some("1.1.0"), &[no_zip]);
    let waiting = (json!("1.3.0-pre.2"), json!(true));
    assert_eq!(
        offered("1.1.0", Channel::Beta),
        waiting,
        "nothing else is newer"
    );
}

#[test]
fn a_list_that_is_too_large_leaves_the_stable_release_and_other_failures_are_errors() {
    let home = TempDir::new();
    for (answer, error) in [
        (Err(net::NetError::of(net::TOO_LARGE, "larger")), None),
        (
            Err(net::NetError {
                status: Some(403),
                ..net::NetError::of("NetError", "x")
            }),
            Some("GitHub's request limit was reached. Try again later."),
        ),
        (
            Ok(b"{}".to_vec()),
            Some("GitHub returned unreadable release data."),
        ),
    ] {
        github_beta(Some("1.2.0"), &[]);
        FAKE.with(|f| f.borrow_mut().0.insert(LIST.into(), answer));
        let view = block_on(installed(&home, "1.1.0").check_in(Channel::Beta, false));
        match error {
            None => assert_eq!(view["latest_version"], "1.2.0"),
            Some(error) => assert_eq!(view["error"], error),
        }
    }
}

#[test]
fn a_download_takes_the_release_of_its_channel_and_the_caches_are_apart() {
    let home = TempDir::new();
    github_beta(Some("1.2.0"), &[pre("1.3.0-pre.1")]);
    let updates = installed(&home, "1.1.0");
    for _ in 0..2 {
        let stable = block_on(updates.check_in(Channel::Stable, false));
        let beta = block_on(updates.check_in(Channel::Beta, false));
        assert_eq!(stable["latest_version"], "1.2.0");
        assert_eq!(beta["latest_version"], "1.3.0-pre.1");
    }
    assert_eq!(requests().len(), 3, "each channel asked once: 1 + 2");
    let changed = "The latest release changed. Check for updates again.";
    let answer = block_on(updates.download("1.3.0-pre.1"));
    assert_eq!(answer["error"], changed, "not from Stable");
    let answer = block_on(updates.download_from(Channel::Beta, "1.2.0"));
    assert_eq!(answer["error"], changed);
    assert!(!home.join("Downloads").exists());
    let answer = block_on(updates.download_from(Channel::Beta, "1.3.0-pre.1"));
    assert_eq!(answer["version"], "1.3.0-pre.1", "{answer}");
    assert!(home.join("Downloads/DeckyLS-1.3.0-pre.1.zip").exists());
}

#[test]
fn a_pre_releases_zip_is_checked_like_any_other() {
    let home = TempDir::new();
    let zip = zip_of(&files("1.3.0")); // the stable number inside
    let mut data = release("1.3.0-pre.1", &zip);
    data["prerelease"] = json!(true);
    github_beta(Some("1.2.0"), &[data.clone()]);
    let url = data["assets"][0]["browser_download_url"].as_str().unwrap();
    FAKE.with(|f| f.borrow_mut().0.insert(url.into(), Ok(zip)));
    let updates = installed(&home, "1.1.0");
    let answer = block_on(updates.download_from(Channel::Beta, "1.3.0-pre.1"));
    let error = "The release ZIP's version does not match the release.";
    assert_eq!(answer, json!({"ok": false, "error": error}));
    let mut config = Config::new(REPO, "DeckyLS", "DeckyLS", "1.1.0", &home.0);
    config.uploader = Some("someone".into());
    let updates = Updates::new(config).log_to(|_, _| {});
    github_beta(None, &[pre("1.3.0-pre.1")]);
    let view = block_on(updates.check_in(Channel::Beta, false));
    let error = "The release ZIP was not uploaded by the release workflow.";
    assert_eq!(view["message"], error);
}

#[test]
fn the_panels_words_name_the_channel() {
    let read = |text: &str| serde_json::from_value::<Channel>(json!(text)).ok();
    assert_eq!(read("stable"), Some(Channel::Stable));
    assert_eq!(read("beta"), Some(Channel::Beta));
    assert_eq!(read("nightly"), None);
}

#[test]
fn after_close_nothing_new_is_saved() {
    let home = TempDir::new();
    let zip = zip_of(&files("1.2.0"));
    github(&release("1.2.0", &zip), &zip);
    let updates = updates(&home.0);
    updates.close();
    let answer = block_on(updates.download("1.2.0"));
    assert_eq!(answer, json!({"ok": false, "error": CANCELLED}));
    assert!(!home.join("Downloads").join("DeckyLS-1.2.0.zip").exists());
}

#[test]
fn after_close_a_check_asks_nobody_and_says_why() {
    let home = TempDir::new();
    let zip = zip_of(&files("1.2.0"));
    github(&release("1.2.0", &zip), &zip);
    let updates = updates(&home.0);
    assert_eq!(block_on(updates.check(false))["ok"], true);
    updates.close();
    let view = block_on(updates.check(false));
    assert_eq!(
        (&view["ok"], &view["error"]),
        (&json!(false), &json!(CANCELLED))
    );
    assert_eq!(requests().len(), 1, "only before close()");
}

/// A stop after the ZIP is checked and before its rename: the error, and what is left in Downloads.
fn closed_before_the_rename(home: &Path) -> (Error, usize) {
    let zip = zip_of(&files("1.2.0"));
    let config = Config::new(REPO, "DeckyLS", "DeckyLS", "1.1.0", home);
    let release = Release {
        version: "1.2.0".into(),
        name: "DeckyLS-1.2.0.zip".into(),
        url: String::new(),
        size: zip.len(),
        sha256: fs::hex(&sha2::Sha256::digest(&zip)),
    };
    let closed = Arc::new(AtomicBool::new(false));
    let place = Place::find(&config, &closed, &release).unwrap();
    closed.store(true, Ordering::SeqCst);
    let saved = place.save(&release.name, &zip, &closed, &Arc::default());
    let left = std::fs::read_dir(home.join("Downloads")).unwrap().count();
    (saved.unwrap_err(), left)
}

#[test]
fn a_zip_not_yet_in_place_at_close_is_not_saved() {
    let home = TempDir::new();
    let (e, left) = closed_before_the_rename(&home.0);
    assert_eq!((e.message(), left), (CANCELLED, 0));
}

#[test]
fn an_answer_is_kept_60_s_an_error_20_s_and_a_click_asks_after_2() {
    let home = TempDir::new();
    let zip = zip_of(&files("1.2.0"));
    for (good, age, click, asks) in [
        (true, 40, false, false),
        (true, 61, false, true),
        (true, 3, true, true),
        (false, 10, false, false),
        (false, 21, false, true),
        (false, 3, true, true),
    ] {
        github(&release("1.2.0", &zip), &zip);
        if !good {
            FAKE.with(|f| f.borrow_mut().0.insert(API.into(), Ok(b"{}".to_vec())));
        }
        let updates = updates(&home.0);
        assert_eq!(block_on(updates.check(false))["ok"], good);
        let then = Instant::now().checked_sub(Duration::from_secs(age));
        updates.cache.try_lock().unwrap()[Channel::Stable as usize].at = Some(then.unwrap());
        block_on(updates.check(click));
        let asked = requests().len() == 2;
        assert_eq!(asked, asks, "good: {good}, {age} s old, click: {click}");
    }
}

#[test]
fn a_failure_is_logged_as_a_warning_and_the_rest_as_information() {
    use dk_plugin::Level;
    let home = TempDir::new();
    let zip = zip_of(&files("1.2.0"));
    github(&release("1.2.0", &zip), &zip);
    let levels = Rc::new(std::cell::RefCell::new(vec![]));
    let logged = levels.clone();
    let config = Config::new(REPO, "DeckyLS", "DeckyLS", "1.1.0", &home.0);
    let updates = Updates::new(config).log_to(move |level, _| logged.borrow_mut().push(level));
    block_on(updates.download("1.2.0")); // checks first
    assert_eq!(levels.take(), [Level::Info, Level::Info]);
    block_on(updates.download("1.1.5"));
    assert_eq!(levels.take().last(), Some(&Level::Warning));
}

#[test]
fn an_event_says_how_many_milliseconds_it_took() {
    let took = Rc::new(Cell::new(0.0));
    let heard = took.clone();
    let updates = updates(Path::new(""))
        .on_event(move |_, fields| heard.set(fields["duration_ms"].as_f64().unwrap()));
    let started = Instant::now().checked_sub(Duration::from_secs(5)).unwrap();
    updates.event("check", started, json!({}));
    assert!((5000.0..35000.0).contains(&took.get()), "{}", took.get());
}

#[test]
fn a_disk_error_is_a_message_without_the_path() {
    let home = TempDir::new();
    let zip = zip_of(&files("1.2.0"));
    github(&release("1.2.0", &zip), &zip);
    std::fs::write(home.join("Downloads"), b"a file where the folder goes").unwrap();
    let answer = block_on(updates(&home.0).download("1.2.0"));
    let error = answer["error"].as_str().unwrap();
    assert!(
        error.starts_with("The release ZIP could not be saved to Downloads ("),
        "{error}"
    );
    assert!(!error.contains(&*home.0.to_string_lossy()));
}

/// Whether unpacking `names` writes only below `DeckyLS/` and no entry replaces another, also ignoring case.
fn unpacks_safely(names: &[String]) -> bool {
    let paths: Vec<String> = names
        .iter()
        .map(|n| n.trim_end_matches('/').to_lowercase())
        .collect();
    let unique: std::collections::HashSet<&String> = paths.iter().collect();
    let below_a_file = |path: &String| {
        names.iter().zip(&paths).any(|(name, file)| {
            !name.ends_with('/')
                && path.starts_with(file.as_str())
                && path[file.len()..].starts_with('/')
        })
    };
    let safe = |part: &str| {
        !["", ".", ".."].contains(&part)
            && !part.contains(['\\', ':'])
            && !part.contains(|c: char| c.is_ascii_control())
    };
    unique.len() == names.len()
        && names.iter().all(|name| {
            name.starts_with("DeckyLS/") && name.trim_end_matches('/').split('/').all(safe)
        })
        && !paths.iter().any(below_a_file)
}

/// A name for one more entry: mostly a good one, often one that meets another.
fn entry_name() -> impl Strategy<Value = String> {
    let part = prop_oneof![
        6 => prop::sample::select(vec!["a", "A", "b.txt", "ż", "Ż", "main.py", "dist", "DIST", "..."]),
        1 => prop::sample::select(vec![".", "..", "..", "/a", "a\\b", "c:", "\u{1}", "\u{7f}"]),
    ];
    let folder =
        prop_oneof![12 => Just("DeckyLS"), 1 => Just("deckyls"), 1 => Just(""), 1 => Just("..")];
    let end = prop::sample::select(vec!["", "/"]);
    (folder, prop::collection::vec(part, 1..3), end)
        .prop_map(|(folder, parts, end)| format!("{folder}/{}{end}", parts.join("/")))
}

type Version = ((u32, u32, u32), Option<u32>);

/// A version and the number of its pre-release.
fn version() -> impl Strategy<Value = Version> {
    let part = || prop_oneof![4 => 0u32..=2, 1 => 0u32..=999_999, 1 => Just(999_999)];
    let pre = prop_oneof![4 => 1u32..=11, 1 => Just(999_999)];
    ((part(), part(), part()), prop::option::of(pre))
}

fn written(((major, minor, patch), pre): Version) -> String {
    let pre = pre.map_or_else(String::new, |n| format!("-pre.{n}"));
    format!("{major}.{minor}.{patch}{pre}")
}

proptest! {
    #[test]
    fn any_bytes_are_never_a_release_zip(data in prop::collection::vec(any::<u8>(), 0..512)) {
        prop_assert!(updates(Path::new("")).validate(&data, "1.2.0").is_err());
    }

    #[test]
    fn a_cut_release_zip_is_refused(cut in any::<prop::sample::Index>()) {
        let zip = zip_of(&files("1.2.0"));
        prop_assert!(updates(Path::new("")).validate(&zip[..cut.index(zip.len())], "1.2.0").is_err());
    }

    #[test]
    fn a_zip_passes_only_when_its_entries_unpack_safely(names in prop::collection::vec(entry_name(), 0..4)) {
        let mut all = files("1.2.0");
        for name in names {
            // the writer refuses the very same name twice
            if !all.iter().any(|(known, _)| *known == name) {
                all.push((name, b"x".to_vec()));
            }
        }
        let names: Vec<String> = all.iter().map(|(name, _)| name.clone()).collect();
        let passed = updates(Path::new("")).validate(&zip_of(&all), "1.2.0").is_ok();
        prop_assert_eq!(passed, unpacks_safely(&names), "{:?}", names);
    }

    /// Damage in a field nobody reads may pass; what is unpacked is then still the release.
    #[test]
    fn a_damaged_release_zip_is_refused_or_still_whole(
        kind in prop::option::of((any::<prop::sample::Index>(), 0u16..16)),
        damage in prop::collection::vec(
            (any::<prop::sample::Index>(), prop_oneof![(0u32..8).prop_map(|bit| 1u8 << bit), 1u8..]),
            0..4,
        ),
    ) {
        let good = files("1.2.0");
        let mut zip = zip_of(&good);
        if let Some((entry, kind)) = kind {
            // the Unix mode of one entry: a link, a device...
            let headers: Vec<usize> = (0..zip.len()).filter(|at| zip[*at..].starts_with(b"PK\x01\x02")).collect();
            let mode = entry.get(&headers) + 40;
            zip[mode..mode + 2].copy_from_slice(&(kind << 12 | 0o644).to_le_bytes());
        }
        for (at, bits) in damage {
            let at = at.index(zip.len());
            zip[at] ^= bits;
        }
        if updates(Path::new("")).validate(&zip, "1.2.0").is_ok() {
            let mut archive = zip::ZipArchive::new(Cursor::new(&zip)).unwrap();
            let mut found = vec![];
            for i in 0..archive.len() {
                let mut entry = archive.by_index(i).unwrap();
                let kind = entry.external_attributes() >> 28;
                prop_assert!([0, 0o4, 0o10].contains(&kind) && !entry.encrypted(), "{:o}", kind);
                let mut data = vec![];
                entry.read_to_end(&mut data).unwrap();
                found.push((entry.name().unwrap().into_owned(), data));
            }
            let names: Vec<String> = found.iter().map(|(name, _)| name.clone()).collect();
            prop_assert!(unpacks_safely(&names), "{:?}", names);
            for file in good.iter().filter(|(name, _)| !name.ends_with('/')) {
                prop_assert!(found.contains(file), "{} changed", file.0);
            }
        }
    }

    #[test]
    fn a_download_folder_below_home_is_read_among_other_lines(
        parts in prop::collection::vec("[A-Za-z0-9ż ()'.-]{0,8}[A-Za-z0-9ż]", 1..4),
        before in prop::collection::vec("(#|#XDG_DOWNLOAD_DIR=|XDG_[A-CE-Z]{1,6}_DIR=)[ -~]{0,16}", 0..4),
        after in prop::collection::vec("[ -~]{0,16}", 0..4),
        start in prop::sample::select(vec!["$HOME", "/home/deck"]),
        home in prop::sample::select(vec!["/home/deck", "/home/deck/"]),
    ) {
        let line = format!("XDG_DOWNLOAD_DIR=\"{start}/{}\"", parts.join("/"));
        let text = [before, vec![line], after].concat().join("\n");
        prop_assert_eq!(download_parts(&text, home), Some(parts));
    }

    #[test]
    fn a_download_folder_never_leads_out_of_home(
        start in prop::sample::select(vec!["$HOME/", "/home/deck/", "/", "$HOME", ""]),
        parts in prop::collection::vec(
            prop_oneof![
                prop::sample::select(vec!["a", "b c", "", ".", "..", "$X", "`x`", "a\\b", "a\0"]).prop_map(str::to_owned),
                any::<String>(),
            ],
            0..4,
        ),
        end in prop::sample::select(vec!["\"", "\"\n", ""]),
    ) {
        let text = format!("XDG_DOWNLOAD_DIR=\"{start}{}{end}", parts.join("/"));
        if let Some(found) = download_parts(&text, "/home/deck") {
            prop_assert!(!found.is_empty());
            for part in &found {
                prop_assert!(!["", ".", ".."].contains(&part.as_str()), "{:?}", found);
                prop_assert!(!part.contains(['/', '\\', '$', '`', '\0']), "{:?}", found);
            }
        }
    }

    #[test]
    fn any_user_dirs_file_never_panics(text in any::<String>(), home in any::<String>()) {
        let _ = download_parts(&text, &home);
        let _ = download_parts(&format!("XDG_DOWNLOAD_DIR=\"{text}\""), &home);
    }

    #[test]
    fn a_newer_version_is_offered_and_a_pre_release_is_older_than_its_release(
        installed in version(),
        latest in version(),
        same_release in any::<bool>(),
    ) {
        let latest = if same_release { (installed.0, latest.1) } else { latest };
        let rank = |(release, pre): Version| (release, pre.is_none(), pre);
        let newer = rank(latest) > rank(installed);
        let (current, version) = (written(installed), written(latest));
        prop_assert_eq!(version_key(&version).unwrap() > version_key(&current).unwrap(), newer);
        let updates = Updates::new(Config::new(REPO, "DeckyLS", "DeckyLS", &current, Path::new("")));
        let prerelease = latest.1.is_some();
        let mut data = release(&version, b"zip");
        data["prerelease"] = json!(prerelease);
        let (view, _) = updates.parse(&data, prerelease).unwrap();
        prop_assert_eq!(&view["latest_version"], &json!(version));
        prop_assert_eq!(&view["update_available"], &json!(newer));
        prop_assert_eq!(&view["download_available"], &json!(newer));
    }

    #[test]
    fn only_x_y_z_and_x_y_z_pre_n_are_versions(
        text in prop_oneof![
            "(0|1|[0-9]{1,7})(\\.(0|1|[0-9]{1,7})){2}(-pre\\.(0|1|[0-9]{1,7}))?",
            "[0-9]{1,2}(\\.[0-9]{1,2}){1,3}(-(pre|PRE|rc)\\.?[0-9]{0,2}){0,2}[ +.v-]?",
            any::<String>(),
        ],
        prerelease in any::<bool>(),
    ) {
        let key = version_key(&text);
        if let Ok((release, pre)) = key {
            let pre = (pre != u32::MAX).then_some(pre);
            prop_assert_eq!(written((release, pre)), text.clone());
            prop_assert!(pre != Some(0) && [release.0, release.1, release.2].iter().all(|p| *p <= 999_999));
        }
        let mut data = release(&text, b"zip");
        data["prerelease"] = json!(prerelease);
        let accepted = updates(Path::new("")).parse(&data, prerelease).is_ok();
        prop_assert_eq!(accepted, key.is_ok() && text.contains("-pre.") == prerelease);
    }

    /// Every branch of `Updates::parse`: generated GitHub release answers with their assets, flags,
    /// page, body and asset flaws (0 is a correct asset; 1..=9 break one rule each).
    #[test]
    fn generated_github_release_answers_follow_the_update_contract(
        major in 0u32..=3,
        minor in 0u32..=9,
        patch in 0u32..=20,
        prefixed in any::<bool>(),
        draft in any::<bool>(),
        prerelease in any::<bool>(),
        right_page in any::<bool>(),
        body in prop::option::of(
            prop::collection::vec("[ -~]{0,120}", 0..=30).prop_map(|lines| lines.join("\n"))
        ),
        asset_specs in prop::collection::vec(
            (0u8..=9, 1i64..=(32 << 20), "[0-9a-fA-F]{64}"),
            0..=3
        ),
        duplicate in any::<bool>(),
    ) {
        let home = TempDir::new();
        let updates = updates(&home.0);
        let version = format!("{major}.{minor}.{patch}");
        let tag = format!("{}{version}", if prefixed { "v" } else { "" });
        let base = format!("https://github.com/{REPO}/releases");
        let expected_name = format!("DeckyLS-{version}.zip");
        let expected_url = format!("{base}/download/{tag}/{expected_name}");
        let mut assets: Vec<(Value, bool)> = Vec::new();
        for (flaw, size, hex) in &asset_specs {
            let mut asset = json!({
                "url": format!("https://api.github.com/repos/{REPO}/releases/assets/1"),
                "id": 1,
                "name": expected_name.clone(),
                "state": "uploaded",
                "content_type": "application/zip",
                "size": size,
                "download_count": 0,
                "digest": format!("sha256:{hex}"),
                "browser_download_url": expected_url.clone(),
                "uploader": {"login": "github-actions[bot]", "id": 41898282, "type": "Bot"},
            });
            match flaw {
                1 => asset["name"] = json!(format!("{expected_name}.sig")),
                2 => asset["state"] = json!("starter"),
                3 => asset["size"] = json!(0),
                4 => asset["size"] = json!((32 << 20) + 1),
                5 => asset["size"] = json!("12"),
                6 => asset["digest"] = json!(format!("sha256:{}", &hex[..63])),
                7 => {
                    let other_tag = if prefixed { version.clone() } else { format!("v{version}") };
                    asset["browser_download_url"] =
                        json!(format!("{base}/download/{other_tag}/{expected_name}"));
                }
                8 => asset = json!({"name": expected_name.clone()}),
                9 => asset["browser_download_url"] =
                    json!(format!("https://github.com/someone/else/releases/download/{tag}/{expected_name}")),
                _ => {}
            }
            assets.push((asset, *flaw == 0));
        }
        if duplicate && !assets.is_empty() {
            assets.push(assets[0].clone());
        }
        let assets_json: Vec<Value> = assets.iter().map(|(asset, _)| asset.clone()).collect();

        let expected_notes = if body.as_deref().is_some_and(|b| !b.trim().is_empty()) {
            let mut lines = Vec::new();
            let mut used = 0;
            for line in body.as_deref().unwrap().trim().lines() {
                used += line.chars().count() + 1;
                if used > NOTES_MAX + 1 {
                    break;
                }
                lines.push(line);
            }
            (!lines.is_empty()).then(|| lines.join("\n"))
        } else {
            None
        };
        let html_url = if right_page {
            format!("{base}/tag/{tag}")
        } else {
            format!("https://github.com/someone/else/releases/tag/{tag}")
        };
        let data = json!({
            "url": format!("https://api.github.com/repos/{REPO}/releases/1"),
            "id": 1,
            "node_id": "RE_kwDO",
            "tag_name": tag,
            "target_commitish": "rust-rc",
            "name": format!("DeckyLS {version}"),
            "draft": draft,
            "prerelease": prerelease,
            "created_at": "2026-12-21T00:00:00Z",
            "published_at": "2026-12-21T00:00:00Z",
            "html_url": html_url,
            "body": body,
            "assets": assets_json,
            "tarball_url": format!("{base}/tarball/{tag}"),
            "zipball_url": format!("{base}/zipball/{tag}"),
            "author": {"login": "github-actions[bot]", "id": 41898282, "type": "Bot"},
        });

        let parsed = Updates::parse(&updates, &data, false);
        if draft || prerelease {
            let error = parsed.expect_err("a draft or pre-release is not a stable release");
            prop_assert!(error.is_refusal());
            prop_assert_eq!(error.message(), "Only published stable releases can be downloaded.");
        } else if !right_page {
            let error = parsed.expect_err("another repository's release is not this plugin's");
            prop_assert!(error.is_refusal());
            prop_assert_eq!(error.message(), "The release does not belong to this plugin's repository.");
        } else {
            let (view, release) = parsed.expect("a well-formed GitHub release answer is parsed");
            let available = (major, minor, patch) > (1, 1, 0);
            prop_assert_eq!(view["ok"].clone(), json!(true));
            prop_assert_eq!(view["current_version"].clone(), json!("1.1.0"));
            prop_assert_eq!(view["latest_version"].clone(), json!(version));
            prop_assert_eq!(view["update_available"].clone(), json!(available));
            let notes = expected_notes.filter(|_| available);
            prop_assert_eq!(view.get("notes").and_then(Value::as_str), notes.as_deref());

            let matching: Vec<&(Value, bool)> = assets
                .iter()
                .filter(|(asset, _)| asset["name"].as_str() == Some(expected_name.as_str()))
                .collect();
            let downloadable = matching.len() == 1 && matching[0].1;
            prop_assert_eq!(view["download_available"].clone(), json!(downloadable && available));
            if matching.len() != 1 {
                prop_assert!(release.is_none());
                if available {
                    prop_assert_eq!(
                        view["message"].clone(),
                        json!(format!("The release has no single {expected_name} yet."))
                    );
                } else {
                    prop_assert!(view.get("message").is_none());
                }
            } else if !downloadable {
                prop_assert!(release.is_none());
                if available {
                    prop_assert_eq!(
                        view["message"].clone(),
                        json!("The release ZIP has no trusted size, address or SHA-256 yet.")
                    );
                } else {
                    prop_assert!(view.get("message").is_none());
                }
            } else {
                let asset = &matching[0].0;
                let size = asset["size"].as_i64().unwrap() as usize;
                let sha256 = asset["digest"].as_str().unwrap().strip_prefix("sha256:").unwrap().to_ascii_lowercase();
                prop_assert_eq!(view["asset_name"].clone(), json!(expected_name));
                prop_assert_eq!(view["size"].clone(), json!(size));
                prop_assert_eq!(view["url"].clone(), json!(expected_url));
                prop_assert_eq!(view["sha256"].clone(), json!(sha256));
                prop_assert_eq!(view["plugin"].clone(), json!("DeckyLS"));
                prop_assert!(view.get("message").is_none());
                let release = release.expect("a trusted asset makes a release");
                prop_assert_eq!(&release.version, &version);
                prop_assert_eq!(&release.name, &expected_name);
                prop_assert_eq!(&release.url, &expected_url);
                prop_assert_eq!(release.size, size);
                prop_assert_eq!(&release.sha256, &sha256);
            }
        }
    }
}

#[cfg(unix)]
mod root {
    use std::os::unix::fs::{MetadataExt, PermissionsExt, symlink};

    use super::*;

    fn user() -> u32 {
        std::env::var("UNPRIVILEGED_UID")
            .ok()
            .and_then(|u| u.parse().ok())
            .unwrap_or(1000)
    }

    fn chown(path: &Path, uid: u32) {
        nix::unistd::chown(
            path,
            Some(nix::unistd::Uid::from_raw(uid)),
            Some(nix::unistd::Gid::from_raw(uid)),
        )
        .unwrap();
    }

    /// Needs root: `--ignored owners` as root (build/check-rust.sh).
    #[test]
    #[ignore]
    fn owners_as_root_the_way_to_downloads_never_follows_a_link_and_the_zip_is_the_users() {
        let home = TempDir::new();
        let zip = zip_of(&files("1.2.0"));
        chown(&home.0, user());
        github(&release("1.2.0", &zip), &zip);
        let answer = block_on(updates(&home.0).download("1.2.0"));
        assert_eq!(answer["ok"], true, "{answer}");
        let path = home.join("Downloads").join("DeckyLS-1.2.0.zip");
        let meta = std::fs::metadata(&path).unwrap();
        assert_eq!(
            (
                meta.uid(),
                std::fs::metadata(home.join("Downloads")).unwrap().uid()
            ),
            (user(), user())
        );
        // a linked Downloads folder is never followed
        let elsewhere = TempDir::new();
        std::fs::remove_dir_all(home.join("Downloads")).unwrap();
        symlink(&elsewhere.0, home.join("Downloads")).unwrap();
        let answer = block_on(updates(&home.0).download("1.2.0"));
        assert_eq!(answer["ok"], false, "{answer}");
        assert!(std::fs::read_dir(&elsewhere.0).unwrap().next().is_none());
        std::fs::remove_file(home.join("Downloads")).unwrap();
        // neither is a link where the ZIP goes: refused, and what it leads to stays
        std::fs::create_dir(home.join("Downloads")).unwrap();
        chown(&home.join("Downloads"), user());
        std::fs::write(elsewhere.join("victim"), b"theirs").unwrap();
        symlink(elsewhere.join("victim"), &path).unwrap();
        let answer = block_on(updates(&home.0).download("1.2.0"));
        assert_eq!(answer["ok"], false, "{answer}");
        assert!(path.is_symlink());
        assert_eq!(std::fs::read(elsewhere.join("victim")).unwrap(), b"theirs");
        std::fs::remove_file(&path).unwrap();
        // a verified ZIP there is used again
        for outcome in ["saved", "reused"] {
            let heard = Rc::new(std::cell::RefCell::new(Value::Null));
            let last = heard.clone();
            let updates =
                updates(&home.0).on_event(move |_, f| *last.borrow_mut() = f["outcome"].clone());
            let answer = block_on(updates.download("1.2.0"));
            assert_eq!(answer["ok"], true, "{answer}");
            assert_eq!(*heard.borrow(), outcome);
            assert_eq!(std::fs::read(&path).unwrap(), zip);
        }
        // a folder of another user
        chown(&home.join("Downloads"), user() + 1);
        let answer = block_on(updates(&home.0).download("1.2.0"));
        assert_eq!(
            answer["error"],
            "The Downloads folder does not belong to the user."
        );
        // nor another user's than the plugin says
        let mut config = Config::new(REPO, "DeckyLS", "DeckyLS", "1.1.0", &home.0);
        config.uid = Some(user() + 1);
        let answer = block_on(Updates::new(config).log_to(|_, _| {}).download("1.2.0"));
        assert_eq!(
            answer["error"],
            "The user's home folder could not be verified."
        );
        // home must not be root's
        let roots = TempDir::new();
        let answer = block_on(updates(&roots.0).download("1.2.0"));
        assert_eq!(
            answer["error"],
            "The user's home folder could not be verified."
        );
    }

    /// Needs root: `--ignored owners` as root (build/check-rust.sh).
    #[test]
    #[ignore]
    fn owners_as_root_only_the_users_own_whole_zip_counts_as_saved() {
        let home = TempDir::new();
        let elsewhere = TempDir::new();
        let zip = zip_of(&files("1.2.0"));
        github(&release("1.2.0", &zip), &zip);
        chown(&home.0, user());
        std::fs::create_dir(home.join("Downloads")).unwrap();
        chown(&home.join("Downloads"), user());
        let path = home.join("Downloads").join("DeckyLS-1.2.0.zip");
        // a link to the very same ZIP
        std::fs::write(elsewhere.join("same.zip"), &zip).unwrap();
        symlink(elsewhere.join("same.zip"), &path).unwrap();
        let answer = block_on(updates(&home.0).download("1.2.0"));
        assert_eq!(answer["ok"], false, "{answer}");
        std::fs::remove_file(&path).unwrap();
        // a pipe is refused, not waited for
        nix::unistd::mkfifo(&path, nix::sys::stat::Mode::S_IRWXU).unwrap();
        let answer = block_on(updates(&home.0).download("1.2.0"));
        assert_eq!(answer["ok"], false, "{answer}");
        std::fs::remove_file(&path).unwrap();
        // root's private file that only begins with the ZIP: replaced by one the user can read
        std::fs::write(&path, [&zip[..], b"more"].concat()).unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600)).unwrap();
        let answer = block_on(updates(&home.0).download("1.2.0"));
        assert_eq!(answer["ok"], true, "{answer}");
        assert_eq!(std::fs::read(&path).unwrap(), zip);
        let meta = std::fs::metadata(&path).unwrap();
        let found = (meta.uid(), meta.gid(), meta.mode() & 0o777);
        assert_eq!(found, (user(), user(), 0o644));
    }

    /// Needs root: `--ignored owners` as root (build/check-rust.sh).
    #[test]
    #[ignore]
    fn owners_as_root_a_zip_not_yet_in_place_at_close_is_not_saved() {
        let home = TempDir::new();
        chown(&home.0, user());
        let (e, left) = closed_before_the_rename(&home.0);
        assert_eq!((e.message(), left), (CANCELLED, 0));
    }

    /// Needs root: `--ignored owners` as root (build/check-rust.sh).
    #[test]
    #[ignore]
    fn owners_as_root_the_users_own_choice_of_downloads_counts_and_nobody_elses() {
        let choice = "XDG_DOWNLOAD_DIR=\"$HOME/Pobrane\"\n";
        let padded = format!("{choice}{}", "#".repeat(8193 - choice.len()));
        for (case, text, folder) in [
            ("the user's", choice, "Pobrane"),
            ("root's file", choice, "Downloads"),
            ("root's folder", choice, "Downloads"),
            ("a link", choice, "Downloads"),
            ("too large", &padded, "Downloads"),
            ("a pipe", choice, "Downloads"), // not waited for
        ] {
            let home = TempDir::new();
            chown(&home.0, user());
            let (config, file) = (home.join(".config"), home.join(".config/user-dirs.dirs"));
            std::fs::create_dir(&config).unwrap();
            if case == "a pipe" {
                nix::unistd::mkfifo(&file, nix::sys::stat::Mode::S_IRWXU).unwrap();
            } else {
                std::fs::write(&file, text).unwrap();
            }
            if case != "root's folder" {
                chown(&config, user());
            }
            if case != "root's file" {
                chown(&file, user());
            }
            if case == "a link" {
                std::fs::rename(&file, home.join("real")).unwrap();
                symlink(home.join("real"), &file).unwrap();
            }
            let zip = zip_of(&files("1.2.0"));
            github(&release("1.2.0", &zip), &zip);
            let answer = block_on(updates(&home.0).download("1.2.0"));
            assert_eq!(answer["ok"], true, "{case}: {answer}");
            assert!(
                home.join(folder).join("DeckyLS-1.2.0.zip").exists(),
                "{case}"
            );
        }
    }
}
