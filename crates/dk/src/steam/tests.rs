// SPDX-License-Identifier: GPL-3.0-or-later
// Additional terms under GPL section 7: see ADDITIONAL-TERMS.md
//! dk::steam: real-looking files, damaged ones (DeckyKit BUGHUNT B3, B7, B8) and generated ones (proptest).

use proptest::prelude::*;

use super::fake::{FakeSteam, binary_bytes, text_bytes};
use super::*;

fn text(value: &str) -> Kv {
    Kv::Text(value.into())
}

#[test]
fn binary_kv_reads_every_value_type() {
    let mut data = vec![0x00];
    data.extend(b"root\0");
    data.extend([0x01]);
    data.extend(b"s\0text\0");
    data.extend([0x02]);
    data.extend(b"i\0");
    data.extend(0xFFFF_FFFEu32.to_le_bytes());
    data.extend([0x03]);
    data.extend(b"f\0");
    data.extend(1.5f32.to_le_bytes());
    data.extend([0x04]);
    data.extend(b"p\0");
    data.extend(7u32.to_le_bytes());
    data.extend([0x05]);
    data.extend(b"w\0");
    for unit in "zażółć".encode_utf16().chain([0]) {
        data.extend(unit.to_le_bytes());
    }
    data.extend([0x06]);
    data.extend(b"c\0");
    data.extend(9u32.to_le_bytes());
    data.extend([0x07]);
    data.extend(b"u\0");
    data.extend(u64::MAX.to_le_bytes());
    data.extend([0x0A]);
    data.extend(b"n\0");
    data.extend((-5i64).to_le_bytes());
    data.extend([0x08, 0x08]);
    let root = binary_kv(&data).unwrap();
    let map = get(&root, "ROOT").and_then(Kv::as_map).unwrap();
    assert_eq!(
        map,
        &vec![
            ("s".into(), text("text")),
            ("i".into(), Kv::U32(0xFFFF_FFFE)),
            ("f".into(), Kv::F32(1.5)),
            ("p".into(), Kv::U32(7)),
            ("w".into(), text("zażółć")),
            ("c".into(), Kv::U32(9)),
            ("u".into(), Kv::U64(u64::MAX)),
            ("n".into(), Kv::I64(-5)),
        ]
    );
}

#[test]
fn binary_kv_takes_a_file_without_its_last_end_marker() {
    let data = binary_bytes(&vec![("a".into(), Kv::Map(vec![("b".into(), text("c"))]))]);
    let cut = &data[..data.len() - 2];
    assert_eq!(binary_kv(cut).unwrap(), binary_kv(&data).unwrap());
}

#[test]
fn a_zero_filled_or_cut_binary_file_is_damaged_not_fatal() {
    // DeckyLS 1.1.0: a shortcuts.vdf of zeros (a power cut) recursed without end
    assert_eq!(
        binary_kv(&vec![0; 1 << 16]).unwrap_err().reason,
        "nested too deep"
    );
    assert_eq!(
        binary_kv(b"\x01key\0no end").unwrap_err().reason,
        "string without its end"
    );
    assert_eq!(
        binary_kv(b"\x02key\0\x01\x02").unwrap_err().to_string(),
        "damaged at byte 5: cut short"
    );
    assert_eq!(
        binary_kv(b"\x09key\0").unwrap_err().reason,
        "unknown value type"
    );
}

#[test]
fn text_kv_reads_escapes_comments_conditions_and_bare_tokens() {
    let data = br#"// written by Steam
"AppState"
{
	"appid"		"620"
	"name"		"Portal \"2\" \\ edition"
	bare		value
	"cond"		"x"	[$WIN32]
	"UserConfig" { "language" "polski" }
}
"#;
    let root = text_kv(data).unwrap();
    let app = get(&root, "appstate").and_then(Kv::as_map).unwrap();
    assert_eq!(
        get(app, "NAME").and_then(Kv::as_str),
        Some("Portal \"2\" \\ edition")
    );
    assert_eq!(get(app, "bare").and_then(Kv::as_str), Some("value"));
    assert_eq!(get(app, "cond").and_then(Kv::as_str), Some("x"));
    assert_eq!(get(app, "appid").and_then(Kv::as_u64), Some(620));
    let config = get(app, "userconfig").and_then(Kv::as_map).unwrap();
    assert_eq!(get(config, "language").and_then(Kv::as_str), Some("polski"));
}

#[test]
fn text_kv_refuses_what_is_not_keyvalues() {
    assert_eq!(
        text_kv(b"\"a\" \"b").unwrap_err().reason,
        "quote without its end"
    );
    assert_eq!(
        text_kv(b"}").unwrap_err().reason,
        "closing brace without its map"
    );
    assert_eq!(text_kv(b"\"a\"").unwrap_err().reason, "key without a value");
    assert_eq!(text_kv(b"{").unwrap_err().reason, "map without a key");
    let deep = format!(
        "{}{}",
        "a {".repeat(MAX_DEPTH + 2),
        "}".repeat(MAX_DEPTH + 2)
    );
    assert_eq!(
        text_kv(deep.as_bytes()).unwrap_err().reason,
        "nested too deep"
    );
    assert_eq!(
        text_kv(b"\"a\" { \"b\" \"c\"").unwrap()[0].1,
        Kv::Map(vec![("b".into(), text("c"))])
    );
}

#[test]
fn both_parsers_read_the_deepest_nesting_and_nothing_below_it() {
    let binary = |levels| binary_kv(&b"\0k\0".repeat(levels)).map(|_| ());
    let text = |levels| text_kv(&b"k {".repeat(levels)).map(|_| ());
    for parsed in [binary(MAX_DEPTH), text(MAX_DEPTH)] {
        assert_eq!(parsed, Ok(()));
    }
    for parsed in [binary(MAX_DEPTH + 1), text(MAX_DEPTH + 1)] {
        assert_eq!(parsed.unwrap_err().reason, "nested too deep");
    }
}

#[test]
fn a_comment_ends_with_its_line() {
    assert_eq!(
        text_kv(b"// an odd comment\n\"a\" 1 // \"b\" 2\nc 3 // end").unwrap(),
        vec![("a".into(), text("1")), ("c".into(), text("3"))]
    );
}

#[test]
fn a_whole_number_is_any_integer_or_digits() {
    for (value, number) in [
        (Kv::U32(u32::MAX), Some(u32::MAX.into())),
        (Kv::U64(u64::MAX), Some(u64::MAX)),
        (Kv::I64(620), Some(620)),
        (Kv::I64(-1), None),
        (Kv::F32(1.0), None),
        (text("0620"), Some(620)),
        (text("+620"), None),
        (text("18446744073709551616"), None),
        (text(""), None),
    ] {
        assert_eq!(value.as_u64(), number, "{value:?}");
    }
}

#[test]
fn a_repeated_key_keeps_its_place_and_its_last_value() {
    assert_eq!(
        text_kv(b"a 1 b 2 a 3").unwrap(),
        vec![("a".into(), text("3")), ("b".into(), text("2"))]
    );
}

#[test]
fn libraries_are_listed_once_by_real_path_main_first() {
    let steam = FakeSteam::new();
    let second = steam.library("SD");
    // the main library listed again, and a relative path
    let file = steam.root.join("steamapps").join("libraryfolders.vdf");
    let mut data = std::fs::read(&file).unwrap();
    data.extend(
        format!(
            "\"x\" {{ \"9\" {{ \"path\" \"{}\" }} }}",
            steam.root.display()
        )
        .bytes(),
    );
    std::fs::write(&file, data).unwrap();
    assert_eq!(libraries(&steam.root), vec![steam.root.clone(), second]);
}

#[test]
fn libraries_are_read_from_the_format_before_2021() {
    let steam = FakeSteam::new();
    let second = steam.home.join("SD");
    let folders = vec![
        ("TimeNextStatsReport".into(), text("1600000000")),
        ("1".into(), text(&second.to_string_lossy())),
    ];
    steam.file(
        &steam.root.join("steamapps").join("libraryfolders.vdf"),
        &text_bytes(&vec![("LibraryFolders".into(), Kv::Map(folders))]),
    );
    assert_eq!(libraries(&steam.root), vec![steam.root.clone(), second]);
}

#[test]
fn a_damaged_libraryfolders_gives_the_main_library() {
    let steam = FakeSteam::new();
    steam.file(
        &steam.root.join("steamapps").join("libraryfolders.vdf"),
        b"\"libraryfolders\" { \"0\" { \"path",
    );
    assert_eq!(libraries(&steam.root), vec![steam.root.clone()]);
}

#[test]
fn apps_skip_damaged_manifests_and_unsafe_folders() {
    let steam = FakeSteam::new();
    let sd = steam.library("SD");
    steam.app(&steam.root, 620, "Portal \"2\"", "Portal 2");
    steam.app(&sd, 70, "", "Half-Life");
    steam.app(&sd, 620, "Portal again", "Portal 2"); // listed once
    let apps_dir = steam.root.join("steamapps");
    steam.file(&apps_dir.join("appmanifest_1.acf"), &[0; 64]);
    for (id, dir) in [(2, ".."), (3, "a/b"), (4, "a\\b"), (5, "")] {
        steam.file(
            &apps_dir.join(format!("appmanifest_{id}.acf")),
            format!("\"AppState\" {{ \"appid\" \"{id}\" \"installdir\" \"{dir}\" }}").as_bytes(),
        );
    }
    for other in ["appmanifest_6.acf.tmp", "copy of appmanifest_6.acf"] {
        let state = b"\"AppState\" { \"appid\" \"6\" \"installdir\" \"Game\" }";
        steam.file(&apps_dir.join(other), state);
    }
    let found = apps(&steam.root);
    let ids: Vec<_> = found.iter().map(|a| (a.appid, a.name.as_str())).collect();
    assert_eq!(ids, vec![(620, "Portal \"2\""), (70, "Half-Life")]);
    assert_eq!(
        found[1].folder,
        sd.join("steamapps").join("common").join("Half-Life")
    );
}

#[test]
fn shortcuts_of_every_user_skip_a_damaged_file() {
    let steam = FakeSteam::new();
    steam.shortcut("1", 3_000_000_000, "Game", "/games/game.exe");
    steam.shortcut("1", 7, "", "/games/other.exe");
    steam.file(
        &steam.root.join("userdata/2/config/shortcuts.vdf"),
        &[0; 128],
    );
    steam.shortcut("3", 9, "Third", "/x/y.exe");
    let found = shortcuts(&steam.root);
    let summary: Vec<_> = found
        .iter()
        .map(|s| (s.user.as_str(), s.appid, s.name.as_str(), s.exe.as_str()))
        .collect();
    assert_eq!(
        summary,
        vec![
            ("1", 3_000_000_000, "Game", "/games/game.exe"),
            ("1", 7, "", "/games/other.exe"),
            ("3", 9, "Third", "/x/y.exe"),
        ]
    );
    assert_eq!(found[0].start_dir, "/games");
}

fn key() -> impl Strategy<Value = String> {
    // any text Steam could hold, but no NUL (it ends a binary string)
    "[^\u{0}]{0,12}"
}

fn kv() -> impl Strategy<Value = Kv> {
    let leaf = prop_oneof![
        key().prop_map(Kv::Text),
        any::<u32>().prop_map(Kv::U32),
        any::<u64>().prop_map(Kv::U64),
        any::<i64>().prop_map(Kv::I64),
        any::<f32>()
            .prop_filter("NaN never equals itself", |f| !f.is_nan())
            .prop_map(Kv::F32),
    ];
    leaf.prop_recursive(4, 48, 6, |inner| {
        prop::collection::vec((key(), inner), 0..6).prop_map(|pairs| {
            let mut map = Map::new();
            for (k, v) in pairs {
                put(&mut map, k, v);
            }
            Kv::Map(map)
        })
    })
}

fn map() -> impl Strategy<Value = Map> {
    prop::collection::vec((key(), kv()), 0..6).prop_map(|pairs| {
        let mut map = Map::new();
        for (k, v) in pairs {
            put(&mut map, k, v);
        }
        map
    })
}

/// Text KeyValues have no types: every leaf comes back as text.
fn as_text(map: &Map) -> Map {
    map.iter()
        .map(|(k, v)| {
            let v = match v {
                Kv::Map(inner) => Kv::Map(as_text(inner)),
                Kv::Text(t) => Kv::Text(t.clone()),
                Kv::U32(n) => Kv::Text(n.to_string()),
                Kv::U64(n) => Kv::Text(n.to_string()),
                Kv::I64(n) => Kv::Text(n.to_string()),
                Kv::F32(n) => Kv::Text(n.to_string()),
            };
            (k.clone(), v)
        })
        .collect()
}

/// An `installdir` and whether it is a plain folder name.
fn installdir() -> impl Strategy<Value = (String, bool)> {
    prop_oneof![
        "[A-Za-z0-9ż' .-]{0,12}[A-Za-z0-9ż']".prop_map(|name| (name, true)),
        prop::sample::select(vec!["", ".", ".."]).prop_map(|name| (name.into(), false)),
        "[a.]{0,3}[/\\\\\0][a./\\\\\0]{0,4}".prop_map(|name| (name, false)),
    ]
}

/// A manifest with `other` entries around the ones that count.
fn manifest(appid: Option<u64>, name: &str, installdir: &str, other: &Map) -> Vec<u8> {
    let mut state = as_text(other);
    if let Some(appid) = appid {
        state.push(("appid".into(), Kv::U64(appid)));
    }
    state.push(("name".into(), text(name)));
    state.push(("installdir".into(), text(installdir)));
    state.push(("UserConfig".into(), Kv::Map(as_text(other))));
    text_bytes(&vec![("AppState".into(), Kv::Map(state))])
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(512))]

    #[test]
    fn a_manifest_gives_its_app_only_with_an_id_and_a_plain_folder_name(
        appid in prop::option::weighted(0.8, any::<u64>()),
        name in key(),
        (installdir, plain) in installdir(),
        other in map(),
    ) {
        let library = Path::new("/games/library");
        let expected = appid.filter(|_| plain).map(|appid| App {
            appid,
            name: if name.is_empty() { installdir.clone() } else { name.clone() },
            folder: library.join("steamapps").join("common").join(&installdir),
            library: library.to_owned(),
        });
        prop_assert_eq!(app(&manifest(appid, &name, &installdir, &other), library), expected);
    }

    #[test]
    fn a_damaged_manifest_never_leads_out_of_the_library(
        (installdir, _) in installdir(),
        damage in prop::collection::vec(
            (any::<prop::sample::Index>(), prop_oneof![prop::sample::select(b"\"\\/.{}\0".to_vec()), any::<u8>()]),
            0..4,
        ),
        cut in prop::option::of(any::<prop::sample::Index>()),
    ) {
        let mut data = manifest(Some(620), "Portal 2", &installdir, &vec![]);
        for (at, byte) in damage {
            let at = at.index(data.len());
            data[at] = byte;
        }
        if let Some(cut) = cut {
            data.truncate(cut.index(data.len() + 1));
        }
        prop_assume!(cfg!(unix) || !data.contains(&b':')); // a drive letter, only on Windows
        let library = Path::new("/games/library");
        if let Some(app) = app(&data, library) {
            prop_assert_eq!(app.folder.parent(), Some(&*library.join("steamapps").join("common")));
            prop_assert!(app.folder.file_name().is_some(), "{:?}", app.folder);
        }
    }

    #[test]
    fn a_manifest_of_any_bytes_never_panics(data in prop::collection::vec(any::<u8>(), 0..256)) {
        let _ = app(&data, Path::new("/games/library"));
        let _ = app(&[b"\"AppState\" { ", &data[..]].concat(), Path::new("/games/library"));
    }

    #[test]
    fn binary_kv_round_trips(map in map()) {
        prop_assert_eq!(binary_kv(&binary_bytes(&map)).unwrap(), map);
    }

    #[test]
    fn text_kv_round_trips(map in map()) {
        let map = as_text(&map);
        prop_assert_eq!(text_kv(&text_bytes(&map)).unwrap(), map);
    }

    #[test]
    fn binary_kv_never_panics_on_any_bytes(data in prop::collection::vec(any::<u8>(), 0..512)) {
        let _ = binary_kv(&data);
    }

    #[test]
    fn text_kv_never_panics_on_any_bytes(data in prop::collection::vec(any::<u8>(), 0..512)) {
        let _ = text_kv(&data);
    }

    #[test]
    fn a_cut_binary_file_never_panics(map in map(), cut in any::<prop::sample::Index>()) {
        let data = binary_bytes(&map);
        let _ = binary_kv(&data[..cut.index(data.len() + 1)]);
    }

    #[test]
    fn a_cut_text_file_never_panics(map in map(), cut in any::<prop::sample::Index>()) {
        let data = text_bytes(&as_text(&map));
        let _ = text_kv(&data[..cut.index(data.len() + 1)]);
    }

    #[test]
    fn a_bad_shortcut_entry_does_not_hide_the_good_ones(junk in kv(), at in 0usize..3) {
        let good = |id: u32| Kv::Map(vec![("appid".into(), Kv::U32(id)), ("exe".into(), text("\"/g.exe\""))]);
        let mut entries: Map = vec![("0".into(), good(1)), ("1".into(), good(2))];
        let junk_is_entry = junk.as_map().is_some_and(|m| get(m, "appid").and_then(Kv::as_u64).is_some_and(|id| id <= u32::MAX as u64));
        entries.insert(at.min(entries.len()), ("x".into(), junk));
        let data = binary_bytes(&vec![("shortcuts".into(), Kv::Map(entries))]);
        let found = shortcuts_in(&data, "1").unwrap();
        let ids: Vec<u32> = found.iter().map(|s| s.appid).filter(|id| [1, 2].contains(id)).collect();
        prop_assert_eq!(ids.len(), 2);
        prop_assert_eq!(found.len(), if junk_is_entry { 3 } else { 2 });
    }
}

#[test]
fn text_kv_skips_a_byte_order_mark() {
    let parsed = text_kv("\u{feff}\"AppState\" { \"name\" \"Game\" }".as_bytes()).unwrap();
    let app = get(&parsed, "AppState").and_then(Kv::as_map).unwrap();
    assert_eq!(get(app, "name").and_then(Kv::as_str), Some("Game"));
}
