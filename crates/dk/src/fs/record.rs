// SPDX-License-Identifier: GPL-3.0-or-later
// Additional terms under GPL section 7: see ADDITIONAL-TERMS.md

//! The record of the files a plugin put into folders it does not own (game folders), and the only way it writes or
//! removes them there (DeckyKit BUGHUNT B1, B2, B4, B6, B11).
//!
//! - The record is a JSON store ([`super::load_json`]): key (an app id) → entry `{"target_dir": ..., "files":
//!   {name: sha256}, "pending": {name: sha256}?, ...}` plus the plugin's own fields (`pending`: a write that has not
//!   ended, so a kill in it leaves a file the record still knows), checked by the plugin's validator. A damaged record comes back
//!   from its last-good copy; when that is impossible, [`Record::problem`] says why and nothing is ever saved over it
//!   (every change is refused), so what the plugin put where is never forgotten.
//! - [`Record::place`] records a file **before** it exists, then writes it atomically, never through a symlink. A
//!   file that was there before and is not the plugin's is never overwritten; one with the same content is left
//!   alone and not taken as the plugin's, so turning the plugin off never deletes a file the user put there.
//! - Writing a file again checks it first: one changed since (the user, a game update) is no longer the plugin's and
//!   is never written over. A failed or killed write leaves the old or the new file, and the record knows both.
//! - [`Record::take_back`] removes a file only when its content is still what the plugin wrote and no other entry
//!   that has it uses the same folder (two Steam apps sharing one install); such a file is the plugin's for each.
//! - A missing game folder is never made again just to hold the plugin's file, and never makes the record forget one:
//!   the folder may be on a card that is out, and the file is back with it.
//! - [`change`] runs a change off the event loop on a copy and keeps it only when it ends; a panic is an error.
//!
//! ```
//! use dk::fs::record::{Record, Placed};
//! use serde_json::json;
//! # let dir = std::env::temp_dir().join(format!("dk-record-doc-{}", std::process::id()));
//! # let game = dir.join("game");
//! # std::fs::create_dir_all(&game).unwrap();
//! let mut record = Record::open(dir.join("installed.json"), "The list of games set up", None);
//! record.add("620", json!({"target_dir": game.to_string_lossy()})).unwrap();
//! assert_eq!(record.place("620", "dxgi.dll", b"ours").unwrap(), Placed::Written);
//! assert_eq!(record.files("620"), vec!["dxgi.dll".to_owned()]);
//! # std::fs::remove_dir_all(&dir).unwrap();
//! ```

use std::path::{Path, PathBuf};

use serde_json::{Map, Value, json};

use super::{Content, Json, Status, WriteOptions};
use crate::{Error, json as dk_json};

/// The class of a refusal to touch a file the plugin did not put there.
pub const NOT_OURS: &str = "NotOurs";
/// The class of an error from a record that cannot be changed (its [`Record::problem`]).
pub const RECORD_ERROR: &str = "RecordError";

/// What [`Record::place`] did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Placed {
    /// The file is the plugin's now.
    Written,
    /// The same content was there already, put by someone else: left alone and not recorded.
    AlreadyThere,
}

/// What [`Record::take_back`] did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Taken {
    /// The plugin's file is removed.
    Removed,
    /// The file was gone already, from a folder that is there.
    Gone,
    /// Its content changed since (an update of the game, the user): kept, no longer recorded.
    Changed,
    /// Another entry uses the same folder: kept for it.
    Shared,
    /// The record does not have this file.
    NotOurs,
}

/// The record (see the module).
#[derive(Clone, Debug)]
pub struct Record {
    path: PathBuf,
    what: String,
    /// Key → entry, in the file's order.
    pub entries: Map<String, Value>,
    /// Why nothing can be changed; empty when all is well.
    pub problem: String,
    /// What a recovery did when the store was opened (for the log); empty when nothing was wrong.
    pub recovered: String,
}

fn strings(map: Option<&Value>) -> bool {
    map.and_then(Value::as_object)
        .is_some_and(|m| m.values().all(Value::is_string))
}

/// The shape every entry has, then the plugin's own `validate`.
fn check(data: &Value, validate: Option<dk_json::Validate>) -> Result<(), String> {
    dk_json::require_object(data)?;
    for (key, entry) in data.as_object().expect("checked") {
        let good = !key.is_empty()
            && entry.get("target_dir").is_some_and(Value::is_string)
            && strings(entry.get("files"))
            && entry.get("pending").is_none_or(|p| strings(Some(p)));
        if !good {
            return Err(format!("entry {key:?} is not one this plugin set up"));
        }
    }
    validate.map_or(Ok(()), |v| v(data))
}

fn plain_name(name: &str) -> Result<(), Error> {
    if name.is_empty() || name == "." || name == ".." || name.contains(['/', '\\', '\0']) {
        return Err(Error::new(
            crate::INVALID,
            format!("not a file name: {name:?}"),
        ));
    }
    Ok(())
}

impl Record {
    /// Open the record at `path`. `what` names it for the user ("The list of games set up"); `validate` checks the
    /// plugin's own fields and must accept `files` and `pending` in an entry.
    pub fn open(path: PathBuf, what: &str, validate: Option<dk_json::Validate>) -> Self {
        let mut record = Self {
            path,
            what: what.to_owned(),
            entries: Map::new(),
            problem: String::new(),
            recovered: String::new(),
        };
        let check = |data: &Value| check(data, validate);
        let options = Json {
            validate: Some(&check),
            ..Default::default()
        };
        let loaded = match super::load_json(&record.path, json!({}), &options) {
            Ok(loaded) => loaded,
            Err(e) => {
                record.problem = format!("{what} could not be read ({}).", e.shown());
                return record;
            }
        };
        if loaded.status == Status::Lost {
            record.problem = format!(
                "{what} is damaged, so nothing can be changed. It is kept as it is; the Decky log has the details."
            );
        }
        if matches!(loaded.status, Status::Lost | Status::Recovered) {
            record.recovered = loaded.detail;
        }
        if let Value::Object(map) = loaded.value {
            record.entries = map;
        }
        record
    }

    fn refuse_if_broken(&self) -> Result<(), Error> {
        match self.problem.is_empty() {
            true => Ok(()),
            false => Err(Error::new(RECORD_ERROR, self.problem.clone())),
        }
    }

    /// Save the record; refused while it has a [`Record::problem`].
    pub fn save(&self) -> Result<(), Error> {
        self.refuse_if_broken()?;
        let check = |data: &Value| check(data, None);
        let options = Json {
            validate: Some(&check),
            ..Default::default()
        };
        super::write_json(&self.path, &Value::Object(self.entries.clone()), &options)?;
        Ok(())
    }

    /// Add (or replace) entry `key`; it needs `target_dir`, gets `files: {}` when it has none, and is saved.
    pub fn add(&mut self, key: &str, mut entry: Value) -> Result<(), Error> {
        self.refuse_if_broken()?;
        let Some(map) = entry.as_object_mut() else {
            return Err(Error::new(crate::INVALID, "an entry is an object"));
        };
        map.entry("files").or_insert_with(|| json!({}));
        let mut entries = self.entries.clone();
        entries.insert(key.to_owned(), entry);
        check(&Value::Object(entries.clone()), None).map_err(|e| Error::new(crate::INVALID, e))?;
        let before = std::mem::replace(&mut self.entries, entries);
        self.save().inspect_err(|_| self.entries = before)
    }

    /// Remove entry `key` from the record (its files stay where they are: [`Record::take_back`] them first).
    pub fn forget(&mut self, key: &str) -> Result<(), Error> {
        self.refuse_if_broken()?;
        let Some(old) = self.entries.shift_remove(key) else {
            return Ok(());
        };
        self.save().inspect_err(|_| {
            self.entries.insert(key.to_owned(), old);
        })
    }

    /// Entry `key`.
    pub fn entry(&self, key: &str) -> Option<&Map<String, Value>> {
        self.entries.get(key)?.as_object()
    }

    /// The folder of entry `key`.
    pub fn target_dir(&self, key: &str) -> Option<PathBuf> {
        Some(PathBuf::from(self.entry(key)?.get("target_dir")?.as_str()?))
    }

    /// The names of entry `key`'s files.
    pub fn files(&self, key: &str) -> Vec<String> {
        let mut names: Vec<String> = vec![];
        for field in ["files", "pending"] {
            let found = self
                .entries
                .get(key)
                .and_then(|e| e.get(field)?.as_object());
            for name in found.into_iter().flat_map(|m| m.keys()) {
                if !names.contains(name) {
                    names.push(name.clone());
                }
            }
        }
        names
    }

    /// The other entries whose folder is the same folder as `key`'s (by real path).
    pub fn sharing(&self, key: &str) -> Vec<String> {
        let Some(mine) = self.target_dir(key).map(|d| super::realpath(&d)) else {
            return vec![];
        };
        self.entries
            .keys()
            .filter(|k| *k != key)
            .filter(|k| {
                self.target_dir(k)
                    .is_some_and(|d| super::realpath(&d) == mine)
            })
            .cloned()
            .collect()
    }

    /// Set or clear `field` (`files`, or `pending` while a write runs) of `name` in entry `key`.
    fn set(&mut self, key: &str, field: &str, name: &str, sha: Option<String>) {
        let entry = self
            .entries
            .get_mut(key)
            .and_then(Value::as_object_mut)
            .expect("an entry");
        let map = entry
            .entry(field)
            .or_insert_with(|| json!({}))
            .as_object_mut()
            .expect("checked: a map");
        match sha {
            Some(sha) => map.insert(name.to_owned(), json!(sha)),
            None => map.shift_remove(name),
        };
        if field == "pending" && map.is_empty() {
            entry.shift_remove("pending");
        }
    }

    /// The contents the record takes as the plugin's for `name`: what it wrote, and what a write still running (or
    /// killed) was writing.
    fn hashes(&self, key: &str, name: &str) -> Vec<String> {
        ["files", "pending"]
            .iter()
            .filter_map(|field| self.entries.get(key)?.get(*field)?.get(name)?.as_str())
            .map(str::to_owned)
            .collect()
    }

    /// Change the record and save it; the change is undone when the save fails, so memory and file agree.
    fn commit(&mut self, change: impl FnOnce(&mut Self)) -> Result<(), Error> {
        let before = self.entries.clone();
        change(self);
        self.save().inspect_err(|_| self.entries = before)
    }

    /// Put `data` as `name` into entry `key`'s folder (see the module). Whatever fails, the folder holds either no
    /// file, the plugin's old one or its new one, and the record takes each of those as the plugin's.
    pub fn place(&mut self, key: &str, name: &str, data: &[u8]) -> Result<Placed, Error> {
        self.refuse_if_broken()?;
        plain_name(name)?;
        let folder = self
            .target_dir(key)
            .ok_or_else(|| Error::new(crate::INVALID, format!("no entry {key:?}")))?;
        if !folder.is_dir() {
            // an uninstalled game: never make its folder again just to hold the plugin's file
            return Err(Error::os(Some(crate::ENOENT), "the game's folder"));
        }
        let target = folder.join(name);
        let sha = super::sha256(data);
        let known = self.hashes(key, name);
        let shared: Vec<String> = self
            .sharing(key)
            .iter()
            .flat_map(|other| self.hashes(other, name))
            .collect();
        // every entry that has this file learns the new content: the last one to take it back has to know it
        let mut owners = self.sharing(key);
        owners.retain(|other| !self.hashes(other, name).is_empty());
        owners.push(key.to_owned());
        // the plugin's file now in the folder, if any: it stays recorded whatever this write does
        let mut present = None;
        match std::fs::symlink_metadata(&target) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(e.into()),
            Ok(info) if !info.is_file() => {
                return Err(Error::new(
                    super::UNSAFE_PATH,
                    format!("{name} is not a regular file"),
                ));
            }
            Ok(_) => {
                let there = super::sha256_file(&target)?;
                if !known.contains(&there) && !shared.contains(&there) {
                    if !known.is_empty() {
                        // changed since the plugin wrote it (the user, a game update): no longer the plugin's
                        self.commit(|r| {
                            r.set(key, "files", name, None);
                            r.set(key, "pending", name, None);
                        })?;
                        return Err(Error::new(
                            NOT_OURS,
                            format!("{name} changed since the plugin wrote it"),
                        ));
                    }
                    if there == sha {
                        return Ok(Placed::AlreadyThere);
                    }
                    return Err(Error::new(
                        NOT_OURS,
                        format!("{name} is there already and is not the plugin's"),
                    ));
                }
                present = Some(there);
            }
        }
        // recorded before it exists: a kill from here on leaves a file the record knows. The file there now (also
        // one a killed write left as `pending`) becomes `files` first, so replacing `pending` never forgets it.
        self.commit(|r| {
            for owner in &owners {
                if let Some(there) = present
                    .clone()
                    .filter(|t| r.hashes(owner, name).contains(t))
                {
                    r.set(owner, "files", name, Some(there));
                }
                r.set(owner, "pending", name, Some(sha.clone()));
            }
        })?;
        let options = WriteOptions {
            no_links: Some(true),
            ..Default::default()
        };
        // shortcut: write_atomic makes a folder removed since the check above; a flag to refuse that, if it matters
        if let Err(e) = super::write_atomic(&target, Content::Bytes(data), &options) {
            // an error after the rename (a failed cleanup) still left the new file: then it stays recorded
            let landed = super::sha256_file(&target).is_ok_and(|t| t == sha);
            if super::fault::may_clean() && !landed {
                // still safe if this save fails
                let _ = self.commit(|r| {
                    for owner in &owners {
                        r.set(owner, "pending", name, None);
                    }
                });
            }
            return Err(e);
        }
        self.commit(|r| {
            for owner in &owners {
                r.set(owner, "files", name, Some(sha.clone()));
                r.set(owner, "pending", name, None);
            }
        })?;
        Ok(Placed::Written)
    }

    /// Take file `name` of entry `key` back out of its folder (see the module); the record forgets it unless it is
    /// [`Taken::Shared`] or [`Taken::NotOurs`]. While the folder is missing this is an error with `ENOENT` and the file
    /// stays recorded; [`Record::forget`] drops an entry whose folder will not come back.
    pub fn take_back(&mut self, key: &str, name: &str) -> Result<Taken, Error> {
        self.refuse_if_broken()?;
        plain_name(name)?;
        let known = self.hashes(key, name);
        if known.is_empty() {
            return Ok(Taken::NotOurs);
        }
        if self
            .sharing(key)
            .iter()
            .any(|other| !self.hashes(other, name).is_empty())
        {
            return Ok(Taken::Shared);
        }
        let folder = self.target_dir(key).expect("an entry");
        let target = folder.join(name);
        let taken = match std::fs::symlink_metadata(&target) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Taken::Gone,
            Err(e) => return Err(e.into()),
            Ok(info) if !info.is_file() => Taken::Changed, // a link or folder now: not the file written
            Ok(_) if !known.contains(&super::sha256_file(&target)?) => Taken::Changed,
            Ok(_) => Taken::Removed,
        };
        if taken == Taken::Removed {
            match std::fs::remove_file(&target) {
                Ok(()) => {}
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                Err(e) => return Err(e.into()),
            }
        }
        // checked last, so a card taken out during the steps above counts too
        if !folder.is_dir() {
            return Err(Error::os(Some(crate::ENOENT), "the game's folder"));
        }
        self.commit(|r| {
            r.set(key, "files", name, None);
            r.set(key, "pending", name, None);
        })?;
        Ok(taken)
    }
}

/// Run `work` on a copy of `record` off the event loop's thread (file work on a slow card must not stall the
/// plugin's other calls); the others read the record as it was until `work` ends. The copy is kept also when `work`
/// fails, since every step of a [`Record`] keeps the file and the copy alike; after a panic (a `PanicException`) the
/// record is opened again from its file. The caller makes sure only one change runs at a time.
pub async fn change<T: Send + 'static>(
    record: &std::cell::RefCell<Record>,
    work: impl FnOnce(&mut Record) -> Result<T, Error> + Send + 'static,
) -> Result<T, Error> {
    let mut copy = record.borrow().clone();
    let reopen = (record.borrow().path.clone(), record.borrow().what.clone());
    let done = crate::blocking(move || {
        let result = work(&mut copy);
        Ok((copy, result))
    })
    .await;
    match done {
        Ok((copy, result)) => {
            *record.borrow_mut() = copy;
            result
        }
        Err(e) => {
            // shortcut: reopened without the plugin's validator; its own fields are checked again at its next start
            let (path, what) = reopen;
            *record.borrow_mut() = Record::open(path, &what, None);
            Err(e)
        }
    }
}

/// The record's file path.
impl AsRef<Path> for Record {
    fn as_ref(&self) -> &Path {
        &self.path
    }
}

#[cfg(test)]
mod tests;
