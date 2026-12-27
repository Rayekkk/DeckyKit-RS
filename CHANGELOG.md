# Changelog

## [Unreleased]

### 🐛 Fixed
- **Network:** a plugin stopped or reloaded during a lookup of a server's name ends at once. Without a network its old
  backend stayed up to 5 s, and the new one answered no call until then.

## [1.1.0] - 2026-12-25

### 🔧 Changed
- **Shim:** `main.py` no longer keeps Python in memory. It becomes the plugin's own program, which relays between Decky and
  the backend: 1.4 instead of 26.6 MiB for each plugin with its backend, 91 instead of 329 MiB for Decky with 10 small
  plugins (Decky 4.0.0 on a PC). Under a Decky whose plugin code it does not know, and after a start where the
  relay did not work, `main.py` relays in Python as before.
- **Moving a plugin:** copy `main.py` and make `dk::plugin::relay_if_asked();` the first line of `main`; `check-copies.mjs`
  asks for it.

## [1.0.1] - 2026-12-25

### 🔧 Changed
- **Release:** a release is titled with its version alone, such as 2.0.0, as the plugins did before.

### 🐛 Fixed
- **Checks:** `check-rust.sh` no longer fails now and then although every test passed. It took the rest of a log line that
  another test's output broke in two for an error of cargo; now the exit code of `cargo test` decides.

## [1.0.0] - 2026-12-24

### ✨ Added
- **Panel:** `Switch` in `frontend/ui`, a `ToggleField` that goes back when its change failed. Steam's stays where it was
  pressed until the panel is opened again. Use it for every toggle, with an `onChange` that gives a promise.
- **Panel:** `useKeptState` in `frontend/ui` keeps the open page when Decky unmounts the panel for the menu of a `Select`,
  `confirmAction` or `openWindow`, and a page set meanwhile wins. `Select` is a `DropdownItem` that also takes the focus
  back: [switches, dropdowns and dialogs](docs/GUIDE.md#switches-dropdowns-and-dialogs).

### 🔧 Changed
- **Panel:** `Update channel` in About is a `Select`. About stays open after a choice once the plugin keeps its page in
  `useKeptState` instead of `useState`; a plugin with `alwaysRender` changes nothing.
- **Panel:** Rayek's store in About shows "Switching store…" and an error also when the dialog had unmounted the panel.
- **Panel:** `Check automatically` and `Hide update banner` are a `Switch`.
- **Checks:** `check-rust.sh` builds with `CARGO_INCREMENTAL=0` and `CARGO_PROFILE_DEV_DEBUG=line-tables-only` unless they are
  set, which takes half the disk space (407 instead of 912 MB for DeckyLS); a build after a change takes 8 s instead of 4 s.
  Releases stay the same.
- **Tests:** the `ToggleField` of `frontend_harness.cjs` moves by itself when pressed, as Steam's does. A test that expects a
  plain `ToggleField` back in its place after a refused change now fails: use `Switch`. A state set from a panel closed by
  `remount()` is ignored, as in React. `createContext` and `useContext`, which `frontend/ui` needs now, are there too.
  With the option `node` a test sees what gets the focus.

### 🐛 Fixed
- **Shim:** an unload or uninstall step that gives no answer in 4 seconds is logged as `TimeoutError`; before, the line ended
  after "step:". A plugin copies `main.py` when it moves to this version.

## [0.6.0] - 2026-12-22

### ✨ Added
- **Backend:** from `Plugin::run` on, a panic anywhere, also in a background task, leaves an ERROR line in the plugin's log
  with the file and line. The panic's message goes only to stderr, because it may hold a path or a secret; before, the
  log had the message of a panic in `on_main` or in a method, and nothing about one in a background task.
- **Backend:** methods take typed arguments. With `use dk::rpc::TypedMethods` a method is
  `.rpc(&rpc, "set_on", &["on"], &[], |(on,): (bool,)| …)`: any type `serde` reads, defaults as before. A wrong type or number
  of arguments is one error, `dk::args::BAD_ARGUMENTS`; the log says which argument, never its value, and the method does not
  run. `Methods` with `|[on]|` and JSON values works as before; a file imports one of the two.
- **Backend:** `dk::rpc::on` gives every call its own handle on the plugin's service, so a method is registered by its name:
  `.rpc(&rpc, "set_on", &["on"], &[], on(&lamp, Lamp::set_on))`, with `async fn set_on(self: Rc<Self>, (on,): (bool,))`.
- **Backend:** `Boundary::handler`, for a table of calls: a method there may take `Vec<Value>`.
- **Backend:** constants for the names of dk's errors: `dk::INVALID`, `dk::process::TIMED_OUT` and `FAILED`,
  `dk::net::NET_ERROR`, `TOO_LARGE` and `MISMATCH`, and `dk::ENOENT` for `Error::errno`. These names have the values they
  had before, so code that compares them with a text still works.
- **Backend:** `dk::net::NOT_SAVED`, how the message of a download that could not be written to the disk starts. The error's
  kind and text are as before.
- **Backend:** `dk::Error::other`, an error with only a text, `dk::panicked`, the error of a task that panicked, and
  `dk::rpc::UNEXPECTED`.
- **Backend:** `dk::caught` runs work that may borrow and gives its panic as the error `dk::panicked()`, so the code after
  it can put things back or go on; `dk::caught_async` does the same for a future.
- **Backend:** update channels. `Updates::check_in` and `download_from` take a `dk::update::Channel`: `Stable`, which is what
  `check` and `download` still use, or `Beta`, which also offers pre-releases tagged `X.Y.Z-pre.N`. An installed pre-release
  gets the first newer stable release.
- **Panel:** `Update channel` (Stable or Beta) in the Updates section, for a plugin whose `UpdateClient` has `channels: true`.
  Nothing changes for other plugins. How to add it: [update channels](docs/GUIDE.md#update-channels).
- **Release:** `package.mjs` takes the version `X.Y.Z-pre.N`, and `plugin-release.yml` marks the draft of such a tag as a
  pre-release.
- **Checks:** between releases a plugin may use the branch `next` of this repository, when Cargo, npm and the workflows all
  do; the checks of a plugin's tag refuse it.

### 🔧 Changed
- **Requirements:** only the newest stable Decky Loader is supported, and CI tests the shim under it; before, 3.3.1 or newer.
- **Backend:** the panel shows `Unexpected error. Details are in the Decky log.` without the name of a Python exception in
  it; the log still has the error's name and text. A plugin's tests that expect the old text need the new one.
- **Backend** (breaking): `dk::args::bind` no longer takes the method's name, and gives any `dk::args::Args`: a tuple of
  types, `[Value; N]` or `Vec<Value>`. The error for a wrong number of arguments has another name (`BadArguments`, before
  `TypeError`) and a shorter text.
- **Backend:** a method whose lists name another number of arguments than it takes stops the plugin's start, so its first test
  finds it; the log says which method. Before, only a call of that method failed.
- **Backend:** `Record::place` into a game folder that is gone gives an error with the errno, so the user reads
  "No such file or directory" instead of "FileNotFoundError".
- **Backend:** other names for errors no plugin tells apart: `dk::INVALID` for an entry the record does not have (before
  `KeyError`) and for an empty command (before `IndexError`), none for an unknown home folder (before `EnvironmentError`).
- **Checks:** `check-rust.sh` runs clippy on every crate of the workspace, and an `#[allow(…)]` or `#[expect(…)]` without
  a `reason` fails it. A plugin adds the missing reasons when it moves to this version.
- **Backend:** the answer of a plain `.method(…)` that panicked says only that it panicked, without the panic's message.
- **Backend:** `net::spool` that fails or is cancelled answers once its file is closed, after a second at most when the disk
  hangs. Before, on Windows the file could still be in its folder for a moment.
- **Build:** `package.mjs` refuses a `backend/Cargo.toml` whose version is not the plugin's.
- **Checks:** Ayaneo3Companion is built and tested against every change here.
- **Checks:** `check-rust.sh` on Windows builds in `%USERPROFILE%\.cache\DeckyKit-RS\target` unless `CARGO_TARGET_DIR`
  names a folder. Under a folder with a low integrity label the tests could not write to the temp folder.
- **Checks:** each machine of a mutation run first runs the tests three times without a mutant, 20 minutes at most each,
  and ends when one fails, so a test that fails now and then no longer counts mutants as caught. A test may use 4 GiB of
  memory at most, in every repository.
- **Checks:** comparisons with `tools/compare/diff.py` can run side by side. Each has a sandbox of its own at the same path
  and sees only its own processes, which needs user namespaces also for a case without `mounts`.

### 🐛 Fixed
- **Backend:** a number with a long fraction in a JSON file is read exactly; its last digit could change before.
- **Backend:** `Record::take_back` no longer forgets a file while the game's folder is missing (an SD card taken out). It gives
  an error with `ENOENT`, as `place` does, and the file can be taken back once the folder is there again. For a game that
  is gone for good, call `Record::forget`.
- **Build:** `build-backend.sh` always builds in `backend/target`, also when `CARGO_TARGET_DIR` or a cargo config names another
  folder; before, an old program from `backend/target` could get into the package without an error.
- **Release:** the check of older updaters no longer fails on a tag with a Rust backend that keeps an empty `dk_update.py` for
  them.
- **Checks:** a compiler warning with the word "panicked" in it no longer fails `check-rust.sh`.

### 🗑️ Removed
- **Backend:** `dk_plugin::homebrew_dir()`. A plugin that needs the folder reads `DECKY_HOME` itself.
- **Panel:** the package's `./steam` export. The types of the Steam client stay at
  `node_modules/@rayek/deckykit/frontend/steam.d.ts`, where the plugins take them from.
- **Checks:** the test helpers `_harness.py` and `rpc_contract.py` no longer check a backend in Python, nor stand in for the
  `decky` module. A plugin copies both files, and `test_rpc_contract_rust.py`, when it moves to this version.

## [0.5.0] - 2026-12-21

### 🗑️ Removed

**Backend** (breaking for code that used it)
- `dk::py` is gone: the Python-compatible values and text a plugin needs stay in that plugin, in its own code.
  `dk::json::py_repr` and `dk::json::float_repr` are gone too: error messages quote with Rust's `{:?}` and `dumps`
  writes numbers with serde_json (`0.00001` instead of `1e-05`); the files hold the same values.

### 🔧 Changed

- **Checks:** mutation-test runs can go side by side when they cover different files; a new run replaces only one with
  the same files or start commit. One failed part is repeated on several machines.
- **Checks:** mutation runs are allowed for Ayaneo3Companion.

### 🐛 Fixed

- **Checks:** a folder left locked by a killed mutation test no longer fails a finished part, and a long file list no
  longer fails the run before it starts.

## [0.4.1] - 2026-12-19

### ✨ Added
- **Checks:** `plugin-checks.yml` also runs the Rust tests on an aarch64 machine when `plugin.json` lists an aarch64
  backend. It only compiled them before.
- **Release:** `plugin-release.yml` stops when the updater of a version already released would refuse the new ZIP.

### 🔧 Changed
- **Checks:** a plugin's package stays on GitHub for 3 days instead of 90.

### 🐛 Fixed

**Backend** (copy the new `shim/main.py`)
- An event sent while Decky stops the plugin held the stop up for 4 seconds, and at an uninstall or update Decky killed the
  plugin after 5.
- A call the backend had not read when it was killed never got an answer, and the next ones failed with "Connection reset by
  peer".
- After a reload or update in the middle of a copy in `spawn_blocking`, the new backend started before the old one had
  finished. It now waits, at most 10 seconds longer than before.

**Settings**
- A damaged or missing file on a full disk gave the defaults, and the next save replaced the last-good copy with them.
  `load_json` and `load_settings` now use the copy also when it cannot be put back.

**Panel**
- `errorText`, the update check and the store section show what went wrong when a plugin's backend stopped or raised an
  error. Decky sends such an error with an empty message, so they said "Unknown error" or "The update request failed".

**Build**
- `plugin-release.yml` runs the plugin's `scripts/ci-native.sh`, as `plugin-checks.yml` does. A plugin with its own native
  code could pass its checks and fail its release.
- `build/check-rust.sh` could report failed tests as passed when they printed a lot (about 60 KB) after the failure, and
  tests run as root when the test program crashed or none ran.

## [0.4.0] - 2026-12-17

### 🐛 Fixed

**Backend** (copy the new `shim/main.py`)
- After Decky crashed or was killed, the plugin's old backend stayed and blocked every new one until the device restarted.
- Stopping a plugin right after its start could leave a backend that blocked the next ones in the same way.
- Calls to a backend that stopped fail at once and say to restart Decky. They used to wait 10 seconds and fail without a
  message.
- An error about the lock file no longer writes the user's home folder to the log.

**Game folders**
- `Record`: when two apps share a folder and the plugin's file was updated for only one of them, turning both off left the
  file in the game.

### 🗑️ Removed

- **Breaking:** `dk_plugin::Settings`. No plugin used it and it kept no last-good copy; use `dk::fs::load_settings` and
  `dk::fs::write_json`.

## [0.3.2] - 2026-12-17

### ✨ Added

- `ui.openWindow` shows a window with content of the plugin's own. One that fails while drawing closes with a toast;
  with plain `showModal` the error page covers Steam's whole screen.
- `steamInternals.onAppLifetime` reports a game that started or ended, and never throws when Steam lacks the event.

### 🐛 Fixed

**Steam client of December 2026**
- `SLIDER_TRACK` was undefined, so colored sliders lost their colors.
- `watchRunningApp` no longer heard about a wake from sleep.

## [0.3.1] - 2026-12-16

### 🔧 Changed

- `dk::net` sends `Authorization`, `Proxy-Authorization` and `Cookie` only to the host of the first URL. After a
  redirect to another host they are gone for the rest of the request. A plugin that needs them there has to request
  that URL itself.
- `dk::fs::sha256_file` refuses anything but a regular file (a FIFO used to hang it), and as root also a symbolic link.
  A root plugin that hashes a linked file has to resolve the link first.
- `dk::fs::open_directory` refuses a part that is not a single folder name, such as `..` or `a/b`.
- `plugin-checks.yml` runs `cargo deny` from its release binary, so a plugin's CI no longer depends on Docker Hub.

### 🐛 Fixed

**Backend**
- Two backends of one plugin could run at the same time after an uninstall or update removed the lock file.
- Running out of open files no longer keeps a whole processor core busy.
- A panic in `on_main` is written to the plugin's log.
- A panic while reading the state for a refusal no longer replaces the refusal's message.

**Settings**
- `Settings::set` keeps the permissions of the file and never writes through a link left at `<name>.json.new`.

**Updates**
- A download that panicked no longer blocks every later one until a restart.

**Steam**
- `text_kv` reads a file that starts with a byte order mark.

## [0.3.0] - 2026-12-15

### 🔧 Changed

- **Breaking:** the license is GPL-3.0-or-later instead of BSD 3-Clause (and MIT or Apache-2.0 for `dk-plugin`), with
  the additional terms in `ADDITIONAL-TERMS.md`: modified versions are marked as such, and combining with the Steam
  client and Decky Loader is allowed. A plugin that moves to this version has to change its own license to
  GPL-3.0-or-later: `LICENSE`, `ADDITIONAL-TERMS.md`, `NOTICE`, `license` in `package.json` and `backend/Cargo.toml`,
  the headers of its source files and its About page. 0.2.1 and older stay under their licenses.
- `package.mjs` ships the `NOTICE` and `ADDITIONAL-TERMS` files of bundled npm packages and linked crates, and refuses
  to build while the plugin's own are missing from `decky.files`.
- `deny.toml` allows `GPL-3.0-or-later` and no longer `GPL-2.0-only`, which cannot be combined with it.

## [0.2.1] - 2026-12-15

### ✨ Added

- `template/` and `tools/new-plugin.mjs`: a new plugin (panel, two methods, a setting, tests with a full disk, CI and
  release workflows) pinned to this version's tag; CI makes one and runs its checks.

### 🐛 Fixed

- The shim read at most 64 KiB in one answer: a panel whose state was larger, such as a list of about 700 games,
  stopped working for good. The limit is 64 MiB now.

## [0.2.0] - 2026-12-14

### ✨ Added

- `testing` feature with `dk::fs::fault`: tests make dk's writes hit a full disk, an error at any step or a kill
  that leaves the disk as it was.
- `dk::fs::sweep_temp`: removes the temp files killed writes left in a folder, for a plugin's start.
- `tests/test_shim_contract.py`: the shim and an example backend (`dk-plugin`'s `contract` example) run under Decky
  Loader 3.3.1's own plugin code in CI: calls, errors, events, restart, stop and uninstall.
- `dk::fs::Record`: the record of the files a plugin puts into game folders and the only way it writes or removes
  them there. A file is recorded before it is written; a user's file is never overwritten or deleted; a changed file
  is kept; a folder shared by two apps keeps its files until the last one; a damaged record refuses every change.
- `dk::fs::sha256` for bytes and `dk::blocking` (work off the event loop, a panic as `PanicException`).
- `dk::fs::load_settings`: settings merged over their defaults, value by value of the same type.
- `dk::plugin_version` (Decky's, then plugin.json's, then the build's), `dk::user_home` (never empty or relative)
  and `dk::time` (UTC ISO dates).
- `tools/compare` runs whole again: its Rust fixture backend is `dk-plugin`'s `diff_fixture` example, and CI runs
  the comparison of it against its Python original.
- `dk::py`, temporary: Python's answers (`str()`, `repr()`, `==`, `strip`, `splitlines`, `casefold`, `json.loads`
  with its error texts) for ports that must answer like their Python originals, from five ports' copies; one set of
  Unicode tables from `tools/unicode/generate.py`. It goes once the last port no longer needs it.
- `steam` feature with `dk::steam`: one parser for binary KeyValues (`shortcuts.vdf`, every value type) and one
  for text KeyValues (`libraryfolders.vdf`, app manifests, escaped quotes), both with a depth limit; the libraries,
  the installed apps and the shortcuts, skipping a damaged file. `dk::steam::fake` builds a Steam folder for tests.

### 🔧 Changed

- HTTPS and the updater are features: a plugin that uses `dk::net` or `dk::update` adds `features = ["net"]` or
  `["update"]` to its `deckykit` dependency; one without them builds without hyper and rustls.

## [0.1.0] - 2026-12-14

### ✨ Added

- `dk` and `dk-plugin` crates, moved from DeckyKit's `shared/rust`; `dk-plugin` is DeckyReloaded's `drl-plugin`
  0.1.0-rc.1, reached as `dk::plugin`, with its file names on the device unchanged.
- The shim `shim/main.py`.
- The npm package `@rayek/deckykit`: compiled panel code, `steam.d.ts`, the rollup config, `check-build.mjs`,
  `package.mjs`, `build-backend.sh`, `check-rust.sh` and the test harnesses.
- `build/check-copies.mjs`: a plugin's checked copies and its one DeckyKit-RS tag.
- Reusable workflows `plugin-checks.yml` and `plugin-release.yml` (attestation can be switched off).
- Comparison tools for ports from Python (`tools/compare`).
