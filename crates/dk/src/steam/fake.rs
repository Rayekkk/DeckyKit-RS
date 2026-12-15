// SPDX-License-Identifier: GPL-3.0-or-later
// Additional terms under GPL section 7: see ADDITIONAL-TERMS.md

//! A Steam folder for tests (feature `testing`): libraries, app manifests and shortcuts written the way Steam
//! writes them, plus the encoders the parsers' round-trip tests use.
//!
//! ```
//! use dk::steam::{self, fake::FakeSteam};
//! let steam = FakeSteam::new();
//! steam.app(&steam.root, 620, "Portal 2", "Portal 2");
//! steam.shortcut("1", 3_000_000_000, "Game", "/games/game.exe");
//! assert_eq!(steam::apps(&steam.root)[0].name, "Portal 2");
//! assert_eq!(steam::shortcuts(&steam.root)[0].appid, 3_000_000_000);
//! ```

use std::path::{Path, PathBuf};

use super::{Kv, Map};

/// Binary KeyValues of `map`, ending with its 0x08.
pub fn binary_bytes(map: &Map) -> Vec<u8> {
    let mut out = vec![];
    for (key, value) in map {
        let (kind, body): (u8, Vec<u8>) = match value {
            Kv::Map(inner) => (0x00, binary_bytes(inner)),
            Kv::Text(text) => (0x01, [text.as_bytes(), &[0]].concat()),
            Kv::U32(n) => (0x02, n.to_le_bytes().to_vec()),
            Kv::F32(n) => (0x03, n.to_le_bytes().to_vec()),
            Kv::U64(n) => (0x07, n.to_le_bytes().to_vec()),
            Kv::I64(n) => (0x0A, n.to_le_bytes().to_vec()),
        };
        out.push(kind);
        out.extend_from_slice(key.as_bytes());
        out.push(0);
        out.extend(body);
    }
    out.push(0x08);
    out
}

fn quoted(text: &str) -> String {
    let mut out = String::from("\"");
    for c in text.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\t' => out.push_str("\\t"),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// Text KeyValues of `map` as Steam indents them; numbers are written as text.
pub fn text_bytes(map: &Map) -> Vec<u8> {
    fn write(map: &Map, depth: usize, out: &mut String) {
        let tabs = "\t".repeat(depth);
        for (key, value) in map {
            let text = match value {
                Kv::Map(inner) => {
                    out.push_str(&format!("{tabs}{}\n{tabs}{{\n", quoted(key)));
                    write(inner, depth + 1, out);
                    out.push_str(&format!("{tabs}}}\n"));
                    continue;
                }
                Kv::Text(text) => text.clone(),
                Kv::U32(n) => n.to_string(),
                Kv::U64(n) => n.to_string(),
                Kv::I64(n) => n.to_string(),
                Kv::F32(n) => n.to_string(),
            };
            out.push_str(&format!("{tabs}{}\t\t{}\n", quoted(key), quoted(&text)));
        }
    }
    let mut out = String::new();
    write(map, 0, &mut out);
    out.into_bytes()
}

fn text(value: &str) -> Kv {
    Kv::Text(value.to_owned())
}

/// A Steam folder in a fresh temp folder, removed on drop.
pub struct FakeSteam {
    /// Steam's root (`~/.local/share/Steam`).
    pub root: PathBuf,
    /// The home folder above it.
    pub home: PathBuf,
}

impl Default for FakeSteam {
    fn default() -> Self {
        Self::new()
    }
}

impl FakeSteam {
    /// An empty Steam folder with its main library.
    pub fn new() -> Self {
        use std::sync::atomic::{AtomicUsize, Ordering};
        static COUNT: AtomicUsize = AtomicUsize::new(0);
        let n = COUNT.fetch_add(1, Ordering::Relaxed);
        let home = std::env::temp_dir().join(format!("dk-steam-{}-{n}", std::process::id()));
        let _ = std::fs::remove_dir_all(&home);
        let root = super::root(&home);
        std::fs::create_dir_all(root.join("steamapps").join("common")).unwrap();
        Self { root, home }
    }

    /// Write `data` at `path`, making its folders.
    pub fn file(&self, path: &Path, data: &[u8]) {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, data).unwrap();
    }

    /// A second library at `<home>/<name>`, listed in `libraryfolders.vdf` with the main one.
    pub fn library(&self, name: &str) -> PathBuf {
        let library = self.home.join(name);
        std::fs::create_dir_all(library.join("steamapps").join("common")).unwrap();
        let file = self.root.join("steamapps").join("libraryfolders.vdf");
        let mut folders = std::fs::read(&file)
            .ok()
            .and_then(|d| super::text_kv(&d).ok())
            .and_then(|root| {
                super::get(&root, "libraryfolders")
                    .and_then(Kv::as_map)
                    .cloned()
            })
            .unwrap_or_else(|| {
                vec![(
                    "0".into(),
                    Kv::Map(vec![("path".into(), text(&self.root.to_string_lossy()))]),
                )]
            });
        let path = text(&library.to_string_lossy());
        folders.push((
            folders.len().to_string(),
            Kv::Map(vec![("path".into(), path)]),
        ));
        self.file(
            &file,
            &text_bytes(&vec![("libraryfolders".into(), Kv::Map(folders))]),
        );
        library
    }

    /// An installed app in `library`, with its folder.
    pub fn app(&self, library: &Path, appid: u64, name: &str, installdir: &str) -> PathBuf {
        let state = vec![
            ("appid".into(), text(&appid.to_string())),
            ("name".into(), text(name)),
            ("installdir".into(), text(installdir)),
        ];
        let apps = library.join("steamapps");
        self.file(
            &apps.join(format!("appmanifest_{appid}.acf")),
            &text_bytes(&vec![("AppState".into(), Kv::Map(state))]),
        );
        let folder = apps.join("common").join(installdir);
        std::fs::create_dir_all(&folder).unwrap();
        folder
    }

    /// A shortcut of Steam user `user`, appended to its `shortcuts.vdf`.
    pub fn shortcut(&self, user: &str, appid: u32, name: &str, exe: &str) {
        let file = self
            .root
            .join("userdata")
            .join(user)
            .join("config")
            .join("shortcuts.vdf");
        let mut entries = std::fs::read(&file)
            .ok()
            .and_then(|d| super::binary_kv(&d).ok())
            .and_then(|root| super::get(&root, "shortcuts").and_then(Kv::as_map).cloned())
            .unwrap_or_default();
        let folder = Path::new(exe)
            .parent()
            .map(|p| p.to_string_lossy().into_owned())
            .unwrap_or_default();
        entries.push((
            entries.len().to_string(),
            Kv::Map(vec![
                ("appid".into(), Kv::U32(appid)),
                ("AppName".into(), text(name)),
                ("Exe".into(), text(&format!("\"{exe}\""))),
                ("StartDir".into(), text(&format!("\"{folder}\""))),
                ("LaunchOptions".into(), text("")),
                ("LastPlayTime".into(), Kv::U32(0)),
                ("tags".into(), Kv::Map(vec![])),
            ]),
        ));
        self.file(
            &file,
            &binary_bytes(&vec![("shortcuts".into(), Kv::Map(entries))]),
        );
    }
}

impl Drop for FakeSteam {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.home);
    }
}
