// SPDX-License-Identifier: BSD-3-Clause

//! The record of the files a plugin put into folders it does not own (game folders), and the only way it writes or
//! removes them there (DeckyKit BUGHUNT B1, B2, B4, B6, B11).
//!
//! - The record is a JSON store ([`super::load_json`]): key (an app id) → entry `{"target_dir": ..., "files":
//!   {name: sha256}, ...}` plus the plugin's own fields, checked by the plugin's validator. A damaged record comes back
//!   from its last-good copy; when that is impossible, [`Record::problem`] says why and nothing is ever saved over it
//!   (every change is refused), so what the plugin put where is never forgotten.
//! - [`Record::place`] records a file **before** it exists, then writes it atomically, never through a symlink. A
//!   file that was there before and is not the plugin's is never overwritten; one with the same content is left
//!   alone and not taken as the plugin's, so turning the plugin off never deletes a file the user put there.
//! - [`Record::take_back`] removes a file only when its content is still what the plugin wrote and no other entry
//!   uses the same folder (two Steam apps sharing one install); such a file counts as the plugin's for each of them.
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
    /// The file was gone already.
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

fn files_of(entry: &Value) -> Option<&Map<String, Value>> {
    entry.get("files")?.as_object()
}

/// The shape every entry has, then the plugin's own `validate`.
fn check(data: &Value, validate: Option<dk_json::Validate>) -> Result<(), String> {
    dk_json::require_object(data)?;
    for (key, entry) in data.as_object().expect("checked") {
        let good = !key.is_empty()
            && entry.get("target_dir").is_some_and(Value::is_string)
            && files_of(entry).is_some_and(|f| f.values().all(Value::is_string));
        if !good {
            return Err(format!(
                "entry {} is not one this plugin set up",
                dk_json::py_repr(key)
            ));
        }
    }
    validate.map_or(Ok(()), |v| v(data))
}

fn plain_name(name: &str) -> Result<(), Error> {
    if name.is_empty() || name == "." || name == ".." || name.contains(['/', '\\', '\0']) {
        return Err(Error::new(
            "ValueError",
            format!("not a file name: {}", dk_json::py_repr(name)),
        ));
    }
    Ok(())
}

impl Record {
    /// Open the record at `path`. `what` names it for the user ("The list of games set up"); `validate` checks the
    /// plugin's own fields.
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
            return Err(Error::new("ValueError", "an entry is an object"));
        };
        map.entry("files").or_insert_with(|| json!({}));
        let mut entries = self.entries.clone();
        entries.insert(key.to_owned(), entry);
        check(&Value::Object(entries.clone()), None).map_err(|e| Error::new("ValueError", e))?;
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
        self.entries
            .get(key)
            .and_then(files_of)
            .map(|f| f.keys().cloned().collect())
            .unwrap_or_default()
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

    fn set_file(&mut self, key: &str, name: &str, sha: Option<String>) {
        let files = self
            .entries
            .get_mut(key)
            .and_then(|e| e.get_mut("files"))
            .and_then(Value::as_object_mut)
            .expect("an entry with files");
        match sha {
            Some(sha) => files.insert(name.to_owned(), json!(sha)),
            None => files.shift_remove(name),
        };
    }

    fn recorded(&self, key: &str, name: &str) -> Option<String> {
        Some(
            self.entries
                .get(key)
                .and_then(files_of)?
                .get(name)?
                .as_str()?
                .to_owned(),
        )
    }

    /// Put `data` as `name` into entry `key`'s folder (see the module). An error leaves the record and the folder as
    /// they were, or the file recorded but not written (which [`Record::take_back`] then finds gone).
    pub fn place(&mut self, key: &str, name: &str, data: &[u8]) -> Result<Placed, Error> {
        self.refuse_if_broken()?;
        plain_name(name)?;
        let folder = self
            .target_dir(key)
            .ok_or_else(|| Error::new("KeyError", dk_json::py_repr(key)))?;
        let target = folder.join(name);
        let sha = super::sha256(data);
        let ours = self.recorded(key, name);
        if ours.is_none() {
            // the same folder's file, put there for another entry (two apps sharing one install)
            let shared = self
                .sharing(key)
                .into_iter()
                .filter_map(|other| self.recorded(&other, name))
                .collect::<Vec<_>>();
            match super::sha256_file(&target) {
                Ok(there) if shared.contains(&there) => {}
                Ok(there) if there == sha => return Ok(Placed::AlreadyThere),
                Ok(_) => {
                    return Err(Error::new(
                        NOT_OURS,
                        format!("{name} is there already and is not the plugin's"),
                    ));
                }
                Err(e) if e.errno() == Some(crate::errno::ENOENT) => {}
                Err(e) => return Err(e),
            }
        }
        self.set_file(key, name, Some(sha));
        if let Err(e) = self.save() {
            self.set_file(key, name, ours);
            return Err(e);
        }
        let options = WriteOptions {
            no_links: Some(true),
            ..Default::default()
        };
        super::write_atomic(&target, Content::Bytes(data), &options)?;
        Ok(Placed::Written)
    }

    /// Take file `name` of entry `key` back out of its folder (see the module); the record forgets it unless it is
    /// [`Taken::Shared`] or [`Taken::NotOurs`].
    pub fn take_back(&mut self, key: &str, name: &str) -> Result<Taken, Error> {
        self.refuse_if_broken()?;
        plain_name(name)?;
        let Some(sha) = self.recorded(key, name) else {
            return Ok(Taken::NotOurs);
        };
        if !self.sharing(key).is_empty() {
            return Ok(Taken::Shared);
        }
        let target = self
            .target_dir(key)
            .expect("an entry with files")
            .join(name);
        let taken = match std::fs::symlink_metadata(&target) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Taken::Gone,
            Err(e) => return Err(e.into()),
            Ok(info) if !info.is_file() => Taken::Changed, // a link or folder now: not the file written
            Ok(_) if super::sha256_file(&target)? != sha => Taken::Changed,
            Ok(_) => Taken::Removed,
        };
        if taken == Taken::Removed {
            match std::fs::remove_file(&target) {
                Ok(()) => {}
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                Err(e) => return Err(e.into()),
            }
        }
        self.set_file(key, name, None);
        if let Err(e) = self.save() {
            self.set_file(key, name, Some(sha));
            return Err(e);
        }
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
