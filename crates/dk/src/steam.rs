// SPDX-License-Identifier: GPL-3.0-or-later
// Additional terms under GPL section 7: see ADDITIONAL-TERMS.md

//! Steam's own files, read without trusting them (feature `steam`): binary KeyValues (`shortcuts.vdf`), text
//! KeyValues (`libraryfolders.vdf`, `appmanifest_*.acf`), the libraries and the installed apps.
//!
//! - Both parsers stop at [`MAX_DEPTH`] (Steam's files nest 3–4 levels): a deeper or damaged file is a [`Damaged`]
//!   error, never a stack overflow or a panic.
//! - Binary KeyValues know every value type Steam writes (0x00–0x07, 0x0A); a file may end without its last 0x08.
//! - Text KeyValues follow Valve's syntax: quoted or bare tokens, `\"` `\\` `\n` `\t` escapes, `//` comments and
//!   `[$COND]` conditions (ignored). A missing closing brace ends the map, like the binary format.
//! - A repeated key keeps its first place and its last value. Keys keep their case; [`get`] ignores it.
//! - The listing functions skip a damaged or unreadable file and keep going: one bad file never hides the others.
//!   Which apps or shortcuts a plugin wants stays in the plugin.
//!
//! ```
//! use dk::steam::{self, Kv};
//! let text = br#""AppState" { "appid" "620" "name" "Portal \"2\"" "installdir" "Portal 2" }"#;
//! let root = steam::text_kv(text).unwrap();
//! let app = steam::get(&root, "appstate").and_then(Kv::as_map).unwrap();
//! assert_eq!(steam::get(app, "Name").and_then(Kv::as_str), Some("Portal \"2\""));
//! ```

use std::path::{Path, PathBuf};

/// The deepest nesting either parser reads.
pub const MAX_DEPTH: usize = 32;
/// The most bytes read of any Steam file.
pub const MAX_BYTES: usize = 16 << 20;

/// A KeyValues map: (key, value) in file order.
pub type Map = Vec<(String, Kv)>;

/// A KeyValues value.
#[derive(Clone, Debug, PartialEq)]
pub enum Kv {
    /// A nested map (0x00, or `{ }` in text).
    Map(Map),
    /// A string (0x01, 0x05 wide, or any text value).
    Text(String),
    /// A 32-bit integer as Steam stores it (0x02 int32, 0x04 pointer, 0x06 colour); app ids read unsigned.
    U32(u32),
    /// 0x07, unsigned 64-bit.
    U64(u64),
    /// 0x0A, signed 64-bit.
    I64(i64),
    /// 0x03, 32-bit float.
    F32(f32),
}

impl Kv {
    /// The map, if this is one.
    pub fn as_map(&self) -> Option<&Map> {
        match self {
            Kv::Map(map) => Some(map),
            _ => None,
        }
    }

    /// The string, if this is one.
    pub fn as_str(&self) -> Option<&str> {
        match self {
            Kv::Text(text) => Some(text),
            _ => None,
        }
    }

    /// A whole number: any integer type, or text of ASCII digits (text KeyValues have no types).
    pub fn as_u64(&self) -> Option<u64> {
        match self {
            Kv::U32(n) => Some((*n).into()),
            Kv::U64(n) => Some(*n),
            Kv::I64(n) => u64::try_from(*n).ok(),
            Kv::Text(t) if !t.is_empty() && t.bytes().all(|b| b.is_ascii_digit()) => t.parse().ok(),
            _ => None,
        }
    }
}

/// The value of `key` in `map`, ignoring case (Steam writes `AppName` in one file and `appname` in another).
pub fn get<'a>(map: &'a Map, key: &str) -> Option<&'a Kv> {
    map.iter()
        .find(|(k, _)| k.eq_ignore_ascii_case(key))
        .map(|(_, v)| v)
}

/// A file Steam did not write as it should be: where the parser stopped and why.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Damaged {
    /// The byte offset.
    pub at: usize,
    /// What was wrong there.
    pub reason: &'static str,
}

impl std::fmt::Display for Damaged {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        write!(f, "damaged at byte {}: {}", self.at, self.reason)
    }
}

impl std::error::Error for Damaged {}

fn damaged<T>(at: usize, reason: &'static str) -> Result<T, Damaged> {
    Err(Damaged { at, reason })
}

fn put(map: &mut Map, key: String, value: Kv) {
    match map.iter_mut().find(|(k, _)| *k == key) {
        Some((_, known)) => *known = value,
        None => map.push((key, value)),
    }
}

/// Steam's binary KeyValues.
pub fn binary_kv(data: &[u8]) -> Result<Map, Damaged> {
    let mut at = 0;
    binary_map(data, &mut at, 0)
}

fn binary_map(data: &[u8], at: &mut usize, depth: usize) -> Result<Map, Damaged> {
    if depth > MAX_DEPTH {
        return damaged(*at, "nested too deep");
    }
    let mut map = Map::new();
    while let Some(&kind) = data.get(*at) {
        *at += 1;
        if kind == 0x08 {
            return Ok(map);
        }
        let key = c_string(data, at)?;
        let value = match kind {
            0x00 => Kv::Map(binary_map(data, at, depth + 1)?),
            0x01 => Kv::Text(c_string(data, at)?),
            0x05 => Kv::Text(wide_string(data, at)?),
            0x02 | 0x04 | 0x06 => Kv::U32(u32::from_le_bytes(take(data, at)?)),
            0x03 => Kv::F32(f32::from_le_bytes(take(data, at)?)),
            0x07 => Kv::U64(u64::from_le_bytes(take(data, at)?)),
            0x0A => Kv::I64(i64::from_le_bytes(take(data, at)?)),
            _ => return damaged(*at - 1, "unknown value type"),
        };
        put(&mut map, key, value);
    }
    Ok(map) // ends without its 0x08: Steam's own reader takes it too
}

fn take<const N: usize>(data: &[u8], at: &mut usize) -> Result<[u8; N], Damaged> {
    let Some(bytes) = data.get(*at..*at + N) else {
        return damaged(*at, "cut short");
    };
    *at += N;
    Ok(bytes.try_into().expect("N bytes"))
}

fn c_string(data: &[u8], at: &mut usize) -> Result<String, Damaged> {
    let rest = data.get(*at..).unwrap_or_default();
    let Some(len) = rest.iter().position(|b| *b == 0) else {
        return damaged(*at, "string without its end");
    };
    let text = String::from_utf8_lossy(&rest[..len]).into_owned();
    *at += len + 1;
    Ok(text)
}

fn wide_string(data: &[u8], at: &mut usize) -> Result<String, Damaged> {
    let mut units = vec![];
    loop {
        let unit = u16::from_le_bytes(take(data, at)?);
        if unit == 0 {
            return Ok(String::from_utf16_lossy(&units));
        }
        units.push(unit);
    }
}

/// Valve's text KeyValues.
pub fn text_kv(data: &[u8]) -> Result<Map, Damaged> {
    let data = data.strip_prefix(b"\xef\xbb\xbf").unwrap_or(data);
    let mut lexer = Lexer { data, at: 0 };
    text_map(&mut lexer, 0, true)
}

struct Lexer<'a> {
    data: &'a [u8],
    at: usize,
}

enum Token {
    Text(String),
    Open,
    Close,
}

impl Lexer<'_> {
    fn skip_blank(&mut self) {
        loop {
            match self.data.get(self.at..) {
                Some([b, ..]) if b.is_ascii_whitespace() => self.at += 1,
                Some([b'/', b'/', ..]) => {
                    while self.data.get(self.at).is_some_and(|b| *b != b'\n') {
                        self.at += 1;
                    }
                }
                Some([b'[', ..]) => {
                    // a condition such as [$WIN32]: the value is kept whatever it says
                    while self
                        .data
                        .get(self.at)
                        .is_some_and(|b| *b != b']' && *b != b'\n')
                    {
                        self.at += 1;
                    }
                    self.at += 1;
                }
                _ => return,
            }
        }
    }

    fn next(&mut self) -> Result<Option<Token>, Damaged> {
        self.skip_blank();
        let Some(&first) = self.data.get(self.at) else {
            return Ok(None);
        };
        match first {
            b'{' => {
                self.at += 1;
                Ok(Some(Token::Open))
            }
            b'}' => {
                self.at += 1;
                Ok(Some(Token::Close))
            }
            b'"' => {
                let start = self.at;
                self.at += 1;
                let mut out = vec![];
                loop {
                    match self.data.get(self.at) {
                        None => return damaged(start, "quote without its end"),
                        Some(b'"') => break,
                        Some(b'\\') => {
                            let escaped = match self.data.get(self.at + 1) {
                                Some(b'n') => Some(b'\n'),
                                Some(b't') => Some(b'\t'),
                                Some(b'\\') => Some(b'\\'),
                                Some(b'"') => Some(b'"'),
                                _ => None,
                            };
                            match escaped {
                                Some(b) => {
                                    out.push(b);
                                    self.at += 2;
                                }
                                None => {
                                    out.push(b'\\');
                                    self.at += 1;
                                }
                            }
                        }
                        Some(&b) => {
                            out.push(b);
                            self.at += 1;
                        }
                    }
                }
                self.at += 1;
                Ok(Some(Token::Text(
                    String::from_utf8_lossy(&out).into_owned(),
                )))
            }
            _ => {
                let start = self.at;
                while self
                    .data
                    .get(self.at)
                    .is_some_and(|b| !b.is_ascii_whitespace() && !b"{}\"".contains(b))
                {
                    self.at += 1;
                }
                Ok(Some(Token::Text(
                    String::from_utf8_lossy(&self.data[start..self.at]).into_owned(),
                )))
            }
        }
    }
}

fn text_map(lexer: &mut Lexer, depth: usize, top: bool) -> Result<Map, Damaged> {
    if depth > MAX_DEPTH {
        return damaged(lexer.at, "nested too deep");
    }
    let mut map = Map::new();
    loop {
        let at = lexer.at;
        let key = match lexer.next()? {
            None => return Ok(map), // a missing closing brace ends the map
            Some(Token::Close) if !top => return Ok(map),
            Some(Token::Close) => return damaged(at, "closing brace without its map"),
            Some(Token::Open) => return damaged(at, "map without a key"),
            Some(Token::Text(key)) => key,
        };
        let at = lexer.at;
        let value = match lexer.next()? {
            Some(Token::Text(text)) => Kv::Text(text),
            Some(Token::Open) => Kv::Map(text_map(lexer, depth + 1, false)?),
            Some(Token::Close) | None => return damaged(at, "key without a value"),
        };
        put(&mut map, key, value);
    }
}

fn read(path: &Path) -> Option<Vec<u8>> {
    crate::fs::read_bytes(path, MAX_BYTES, None)
        .ok()
        .filter(|data| data.len() <= MAX_BYTES)
}

/// Steam's folder in a home folder.
pub fn root(home: &Path) -> PathBuf {
    home.join(".local/share/Steam")
}

/// The Steam libraries: `steam_root` first, then each library in `libraryfolders.vdf`, once each by real path.
/// A damaged file gives the main library alone.
pub fn libraries(steam_root: &Path) -> Vec<PathBuf> {
    let mut found = vec![steam_root.to_owned()];
    let mut seen = vec![crate::fs::realpath(steam_root)];
    let file = steam_root.join("steamapps").join("libraryfolders.vdf");
    let Some(root) = read(&file).and_then(|data| text_kv(&data).ok()) else {
        return found;
    };
    let Some(folders) = get(&root, "libraryfolders").and_then(Kv::as_map) else {
        return found;
    };
    for (_, folder) in folders {
        let path = match folder {
            Kv::Map(folder) => get(folder, "path").and_then(Kv::as_str),
            Kv::Text(path) => Some(path.as_str()), // the format before 2021: "1" "/path"
            _ => None,
        };
        let Some(path) = path.filter(|p| Path::new(p).is_absolute()) else {
            continue;
        };
        let real = crate::fs::realpath(Path::new(path));
        if !seen.contains(&real) {
            seen.push(real);
            found.push(PathBuf::from(path));
        }
    }
    found
}

/// An installed app from its `appmanifest_<id>.acf`.
#[derive(Clone, Debug, PartialEq)]
pub struct App {
    /// The app id.
    pub appid: u64,
    /// Its name (the folder name when the manifest has none).
    pub name: String,
    /// Its folder: `<library>/steamapps/common/<installdir>`.
    pub folder: PathBuf,
    /// The library it is in.
    pub library: PathBuf,
}

/// The app in one manifest, or `None` when it is damaged, has no app id or its `installdir` is not a plain folder
/// name (anything path-like could lead out of the library).
pub fn app(manifest: &[u8], library: &Path) -> Option<App> {
    let root = text_kv(manifest).ok()?;
    let state = get(&root, "appstate")?.as_map()?;
    let appid = get(state, "appid")?.as_u64()?;
    let installdir = get(state, "installdir")?.as_str()?;
    if matches!(installdir, "" | "." | "..") || installdir.contains(['/', '\\', '\0']) {
        return None;
    }
    let name = get(state, "name")
        .and_then(Kv::as_str)
        .filter(|n| !n.is_empty())
        .unwrap_or(installdir);
    Some(App {
        appid,
        name: name.to_owned(),
        folder: library.join("steamapps").join("common").join(installdir),
        library: library.to_owned(),
    })
}

/// Every app with a manifest in every library, in library then file name order; an app id is listed once.
pub fn apps(steam_root: &Path) -> Vec<App> {
    let mut found: Vec<App> = vec![];
    for library in libraries(steam_root) {
        let Ok(entries) = std::fs::read_dir(library.join("steamapps")) else {
            continue;
        };
        let mut names: Vec<_> = entries
            .flatten()
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .filter(|n| n.starts_with("appmanifest_") && n.ends_with(".acf"))
            .collect();
        names.sort();
        for name in names {
            let Some(data) = read(&library.join("steamapps").join(&name)) else {
                continue;
            };
            if let Some(app) = app(&data, &library)
                && !found.iter().any(|a| a.appid == app.appid)
            {
                found.push(app);
            }
        }
    }
    found
}

/// A game added to Steam ("Add a Non-Steam Game").
#[derive(Clone, Debug, PartialEq)]
pub struct Shortcut {
    /// The Steam user (folder name in `userdata`).
    pub user: String,
    /// Its app id as Steam shows it (unsigned 32-bit).
    pub appid: u32,
    /// Its name; empty when Steam has none.
    pub name: String,
    /// The program, without the quotes Steam puts around it.
    pub exe: String,
    /// The folder it starts in, without quotes.
    pub start_dir: String,
    /// Its launch options.
    pub launch_options: String,
}

fn unquote(text: &str) -> String {
    text.trim().trim_matches('"').to_owned()
}

/// The shortcuts in one `shortcuts.vdf`; entries that are not maps or have no app id are skipped.
pub fn shortcuts_in(data: &[u8], user: &str) -> Result<Vec<Shortcut>, Damaged> {
    let root = binary_kv(data)?;
    let Some(entries) = get(&root, "shortcuts").and_then(Kv::as_map) else {
        return Ok(vec![]);
    };
    let text = |e: &Map, key| get(e, key).and_then(Kv::as_str).unwrap_or("").to_owned();
    Ok(entries
        .iter()
        .filter_map(|(_, entry)| {
            let entry = entry.as_map()?;
            let appid = match get(entry, "appid")? {
                Kv::U32(id) => *id,
                other => u32::try_from(other.as_u64()?).ok()?,
            };
            Some(Shortcut {
                user: user.to_owned(),
                appid,
                name: text(entry, "appname"),
                exe: unquote(&text(entry, "exe")),
                start_dir: unquote(&text(entry, "startdir")),
                launch_options: text(entry, "launchoptions"),
            })
        })
        .collect())
}

/// Every Steam user's shortcuts, in user folder order; a damaged file is skipped.
pub fn shortcuts(steam_root: &Path) -> Vec<Shortcut> {
    let Ok(users) = std::fs::read_dir(steam_root.join("userdata")) else {
        return vec![];
    };
    let mut users: Vec<String> = users
        .flatten()
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .collect();
    users.sort();
    users
        .iter()
        .filter_map(|user| {
            let file = steam_root
                .join("userdata")
                .join(user)
                .join("config")
                .join("shortcuts.vdf");
            shortcuts_in(&read(&file)?, user).ok()
        })
        .flatten()
        .collect()
}

#[cfg(feature = "testing")]
pub mod fake;
#[cfg(test)]
mod tests;
