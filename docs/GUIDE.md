# DeckyKit-RS guide

DeckyKit-RS holds what my Decky Loader plugins with a Rust backend share. A plugin pins one tag of this repository
in Cargo, npm and its workflows; `build/check-copies.mjs` checks that the three agree.

Between releases a plugin may use the branch `next`, also in all three: `branch = "next"` instead of the tag in Cargo (the
`version` stays), `#next` in npm, `@next` in the workflows. After new commits on `next`, `npm update @rayek/deckykit` and
`cargo update -p deckykit` move both lock files to the same one. A release needs a tag: the checks of a plugin's tag refuse
the branch.

## Using DeckyKit-RS

### A new plugin

```sh
node tools/new-plugin.mjs ../DeckyFoo "Decky Foo" "One line about the plugin."
cd ../DeckyFoo && npm run check
```

It fills in `template/`, adds the checked copies from this version's tag and makes both lockfiles, so the tag must be
in the local clone (`git fetch --tags`). The result has a panel with one toggle, its backend and tests, builds for
x86_64 and aarch64 and passes `npm run check`. Add `README.md`, `docs/logo.webp` and the store's tags yourself.

### The dk crate

Package `deckykit`, library `dk` (`crates/dk`), GPL-3.0-or-later. Features (none by default): `net`, `update` (with
`net`), `steam`, and `testing` for a plugin's `dev-dependencies` only:

```toml
[dependencies]
deckykit = { git = "https://github.com/Rayekkk/DeckyKit-RS", tag = "vX.Y.Z", version = "=X.Y.Z", features = ["update", "steam"] }

[dev-dependencies]
deckykit = { git = "https://github.com/Rayekkk/DeckyKit-RS", tag = "vX.Y.Z", version = "=X.Y.Z", features = ["testing"] }
```

| Module | What it gives a plugin |
|---|---|
| `dk::rpc` | Methods with typed, required and optional arguments, calls that wait for the plugin's start, errors that reach the panel only as refusals written for users |
| `dk::args` | A method's arguments as the types it names, with their defaults |
| `dk::fs` | Atomic writes (unique temp name, fsync, optional symlink refusal), JSON stores with `.last-good` and `.corrupt-*` copies, settings over their defaults (`load_settings`), `sweep_temp` for a start, `realpath`, `sha256`, `sha256_file` |
| `dk::fs::record` | `Record`: the only way to put files into game folders and take them back, without ever touching a file the user put there |
| `dk::fs::fault` | (`testing`) a full disk, an error or a kill at any step of dk's writes, for failure tests |
| `dk::steam` | (`steam`) Steam's binary and text KeyValues with a depth limit, libraries, installed apps, shortcuts; `dk::steam::fake` (`testing`) builds a Steam folder for tests |
| `dk::time` | UTC ISO dates |
| `dk::json` | Strict JSON reading and writing: no duplicate keys, NaN or Infinity, bounded nesting; keys keep their order |
| `dk::process` | Other programs with the system's libraries and a timeout, the user's session environment |
| `dk::net` | (`net`) HTTPS with verified TLS (webpki roots), bounded in size and time, downloads with cancel |
| `dk::update` | (`update`) The plugin's own update from GitHub releases into the user's Downloads, on the Stable or the Beta [channel](#update-channels) |
| `dk::sys` | System calls without a safe interface (an amdgpu query, a signal to a child when the plugin ends); the only `unsafe` code |
| `dk::plugin` | The `dk-plugin` crate, re-exported |

Also at the top: `dk::blocking` (work off the event loop, a panic as the error `dk::panicked()`), `dk::caught` and
`dk::caught_async` ([after a panic](#after-a-panic)), `dk::plugin_version` and `dk::user_home` (never empty or relative).

### Methods and errors

The panel's methods are methods of one service. Each names its arguments in two lists, the required ones and the optional
ones with their defaults, and takes them all as one tuple of the types it works with. `dk::rpc::on` gives every call its
own handle on the service:

```rust
use std::cell::RefCell;
use std::rc::Rc;

use dk::plugin::Plugin;
use dk::rpc::{Boundary, TypedMethods, UNEXPECTED, ok, on};
use dk::{Error, Value, json};

/// The error when another program holds the fan.
const BUSY: &str = "Busy";

#[derive(Default)]
struct Fan {
    curves: RefCell<Vec<(String, u8)>>,
}

impl Fan {
    async fn count_curves(self: Rc<Self>, (): ()) -> Result<Value, Error> {
        Ok(ok(Some(json!(self.curves.borrow().len()))))
    }

    async fn save_curve(
        self: Rc<Self>,
        (name, percent, note): (String, u8, Option<String>),
    ) -> Result<Value, Error> {
        if percent > 100 {
            return Err(Error::refusal("Choose a speed from 0 to 100 %.")); // shown to the user as it is
        }
        match self.write(&name, percent) {
            Err(e) if e.name() == BUSY => return Err(Error::refusal("Another app controls the fan.")),
            Err(e) if e.errno() == Some(dk::ENOENT) => return Err(Error::refusal("The fan is gone.")),
            done => done?, // any other error: the log has its text, the panel gets UNEXPECTED
        }
        Ok(ok(Some(json!({ "name": name, "percent": percent, "note": note }))))
    }

    fn write(&self, name: &str, percent: u8) -> Result<(), Error> {
        let mut curves = self.curves.try_borrow_mut().map_err(|_| Error::new(BUSY, "the fan is held"))?;
        if name.is_empty() {
            return Err(Error::other("the curve has no name")); // nobody asks which error it is, so no name
        }
        curves.push((name.to_owned(), percent));
        Ok(())
    }
}

fn plugin(fan: &Rc<Fan>) -> Plugin {
    let rpc = Boundary::new(None);
    Plugin::new()
        .rpc(&rpc, "count_curves", &[], &[], on(fan, Fan::count_curves))
        .rpc(
            &rpc,
            "save_curve",
            &["name", "percent"],
            &[("note", json!(null))],
            on(fan, Fan::save_curve),
        )
}

let plugin = plugin(&Rc::default());
let saved = plugin.call("save_curve", vec![json!("Quiet"), json!(40)]).unwrap();
assert_eq!(saved["state"], json!({ "name": "Quiet", "percent": 40, "note": null }));
let refused = plugin.call("save_curve", vec![json!("Quiet"), json!(101)]).unwrap();
assert_eq!(refused["error"], "Choose a speed from 0 to 100 %.");
// a wrong type, a wrong number of arguments and an error not written for the user look the same in the panel
for args in [vec![json!("Quiet"), json!("40")], vec![json!("Quiet")], vec![json!(""), json!(40)]] {
    assert_eq!(plugin.call("save_curve", args).unwrap()["error"], UNEXPECTED);
}
assert_eq!(plugin.call("count_curves", vec![]).unwrap()["state"], 1);
```

- One argument is `(on,): (bool,)`, none `(): ()`. A method takes `self: Rc<Self>`, not `&self`: a call may outlive the
  place that started it. A closure does as well, `on(&fan, |fan, (percent,): (u8,)| async move { … })`. A type is
  anything `serde` reads, also a struct with `#[derive(serde::Deserialize)]`, for which the plugin's `Cargo.toml` needs
  `serde = { version = "1", features = ["derive"] }`. `Option<T>` takes `null`, which is what the panel's `undefined`
  becomes. A number with a fraction, below zero or too large does not fit `u8`.
- A function that needs no service goes as it is, without `on`: `.rpc(&rpc, "reset", &[], &[], colors::reset)` with
  `async fn reset((): ()) -> Result<Value, Error>`.
- A default must fit its type too, `json!(null)` only an `Option`: otherwise every call that leaves the argument out fails.
- Wrong arguments are for mistakes in the panel's code: the log says which argument (`save_curve failed: BadArguments:
  argument 2 has a wrong type`), never its value. What a user can get wrong the method checks itself and refuses with a text.
- `Error::refusal` is for the user, `Error::new(NAME, …)` for an error other code handles apart, with `NAME` a constant,
  `Error::other` for the rest. dk's own names are constants too: `dk::INVALID`, `dk::fs::UNSAFE_PATH`,
  `dk::json::DAMAGED`, `dk::process::TIMED_OUT` and `FAILED`, `dk::net::TOO_LARGE` and `MISMATCH`. A system error is told by
  `errno()`.
- `use dk::rpc::Methods` instead of `TypedMethods` keeps the older form, `|[name, percent, note]|` with JSON values. A file
  imports one of the two. `boundary.handler(…)` with a method that takes `Vec<Value>` serves a table of calls whose number of
  arguments is known only at run time.
- Keep the shape `.rpc(&boundary, "name", &[…], &[…], …)` with literal names: `tests/test_rpc_contract_rust.py` reads it.

### After a panic

A panic (a bug) in a method, in `dk::blocking` or in a task ends only that piece of work, and the plugin's log has its file
and line. Code that has something to put back first, or a loop that has to go on, runs the work in `dk::caught`, or in
`dk::caught_async` when it is a future. Both take work that gives a `Result`, may borrow, and turn a panic into the error
`dk::panicked()`, the one `dk::blocking` gives:

```rust
use dk::Error;

/// Works on a copy of the list off the event loop; the list comes back also after a panic, as the work left it.
async fn change(games: &mut Vec<u32>, work: fn(&mut Vec<u32>) -> Result<(), Error>) -> Result<(), Error> {
    let mut copy = games.clone();
    let (copy, result) = dk::blocking(move || {
        let result = dk::caught(|| work(&mut copy));
        Ok((copy, result))
    })
    .await?;
    *games = copy;
    result
}

/// One check of a loop that never ends: a failed one is logged, a later one tries again.
async fn tick(games: &mut Vec<u32>) {
    if let Err(e) = dk::caught_async(change(games, |_| panic!("a bug"))).await {
        dk::plugin::error!("the check failed: {e}");
    }
}
```

What the work changed before the panic stays changed, so the caller decides what is still good.

### The dk-plugin crate

`crates/dk-plugin`, GPL-3.0-or-later, forked from DeckyReloaded's `drl-plugin` 0.1.0-rc.1. It runs the backend:
`Plugin::new().method(...).run()`, events with `emit`, `restart()` (exit code 75, the shim starts it again), Decky's
folders (`settings_dir`, `runtime_dir`, `log_dir`, `plugin_dir`, `user_home`) and logging (`info!`, `warn!`,
`error!`). Plugins reach it as `dk::plugin` and never depend on it directly, so there is one copy of its types.

It keeps the file names `drl-plugin` used on the device (`/run/drl-plugin` for the lock of a root backend, the
shim's `drl-plugin-*` socket folders), so an update from a build with `drl-plugin` finds the old lock and cleans up.

### The shim

`shim/main.py` is the plugin's `main.py`, unchanged. Decky Loader imports it; it reads `plugin.json`
(`"decky_reloaded": {"backend": {"x86_64": "bin/backend-x86_64", ...} }`) and becomes that program (`exec`), so no Python
stays in memory. The program sees that it is the relay (`dk::plugin::relay_if_asked()`, the first line of `main`): it serves
Decky's plugin socket, starts itself again as the backend, passes the panel's calls and the backend's events, and tells the
backend when the plugin stops or is uninstalled. There are two processes because Decky 4.0.0 stands still when the process
it started ends by itself; the relay outlives a backend that crashed and answers for it.

The relay speaks Decky's own protocol, which is no public interface. So `main.py` compares a fingerprint of Decky's code
that starts, calls and stops a plugin with `KNOWN_DECKY`, the ones the relay was tested with. Under any other Decky it
stays and does the relay's work in Python through `decky.emit` and the `Plugin` class, which takes about 25 MiB more for each
plugin; one line in the plugin's log says so and gives the fingerprint. An update of Decky that leaves these
files and Python's version alone changes nothing. When it does not, `test_the_process_decky_knows` fails in CI and in the weekly `watch.yml`: read what
changed, add the fingerprint, and keep it when all of `tests/test_shim_contract.py` passes. Plugins get it with their
next release.

There is no way back from the relay to Python within one start. So `main.py` leaves the file `.relay-trial` in the plugin's
data folder right before it becomes the relay, and the relay removes it once both Decky and the backend are connected. When
the next start finds it, the relay did not work: `main.py` stays in Python until the plugin or Decky is updated, and says so
in the plugin's log. The relay also leaves the file when the backend ended by itself with exit code 0, which a backend does
only when it lost its relay. A stop during the start leaves none,
except in the few milliseconds in which `main.py` becomes the relay; that costs only memory. A relay that fails later in another way is not covered.

While it stays in Python, it also works around Decky's plugin socket spinning at EOF
(SteamDeckHomebrew/decky-loader#975), so the stop and uninstall hooks run before Decky's SIGKILL. When Decky itself crashed
or was killed, the shim stops the plugin either way, so the next start is not blocked.

### The npm package

`@rayek/deckykit`, installed from git at a tag. npm installs only what `package.json` `"files"` lists.

| Path | What it is |
|---|---|
| `@rayek/deckykit/frontend/ui` | Buttons, rows, switches, dropdowns, confirmation, guarded windows, toasts, colours and icons of the panels |
| `@rayek/deckykit/frontend/about` | The About page with update check and download |
| `@rayek/deckykit/frontend/result` | `Result`, `settle`, error texts and toasts for RPC answers |
| `@rayek/deckykit/frontend/writeQueue` | Slider writes coalesced and sent in order |
| `@rayek/deckykit/frontend/curve` | Curve editor |
| `@rayek/deckykit/frontend/tabs` | Tabs switched with the bumpers |
| `@rayek/deckykit/frontend/steamInternals` | Running app watcher, started and ended games, resume from suspend, Steam's slider track class |
| `frontend/steam.d.ts` | Types of Steam's globals and `__PLUGIN_VERSION__`; a plugin's `tsconfig.json` includes it |
| `build/rollup.config.js` | The rollup config of every plugin (Steam's globals, decky:// source maps, guarded `dist/` clean-up) |
| `build/check-build.mjs` | Checks `dist/index.js` the way Steam loads it |
| `build/package.mjs` | Builds the reproducible ZIP with npm and Rust licences, and reads it back |
| `build/build-backend.sh` | Builds the backend for every processor `plugin.json` lists |
| `build/check-rust.sh` | fmt, clippy, tests (also the root-only ones), aarch64 build, cargo deny. On Windows it builds in `%USERPROFILE%\.cache\DeckyKit-RS\target`, one folder for each plugin, unless `CARGO_TARGET_DIR` names another |
| `build/check-copies.mjs` | The checked copies and the one-tag rule (or `next` everywhere) |

The panel code ships compiled (`frontend/dist`, `.js` and `.d.ts`), because a plugin's TypeScript does not compile
sources inside `node_modules` and CI installs with `--ignore-scripts`.

### Switches, dropdowns and dialogs

Steam's controls need help in a panel, so `frontend/ui` has its own:

- `Switch` instead of `ToggleField`. Steam's moves by itself when pressed and follows `checked` only when that changes, so
  after a refused change it would show the wrong state. `onChange` gives a promise that ends once the outcome is known and
  `checked` is up to date: `onChange={on => save(on)}`, not `on => void save(on)`.
- `Select` instead of `DropdownItem`, and `confirmAction` or `openWindow` instead of `showModal`, with `useKeptState` for the
  open page and opened parts. Decky unmounts the panel while a menu or a dialog is open, unless the plugin sets
  `alwaysRender`, so a page kept in `useState` is gone afterwards:

  ```tsx
  const [page, setPage] = useKeptState<"about" | null>("page", null);
  ```

  About has a `Select` and a dialog of its own, so a plugin needs this for its page even without others.

What `useKeptState` does:

- The panel comes back as it was after a menu, a cancelled dialog and a dialog that opened another one. After a `Select` the
  focus is on it again. A panel closed in any other way starts with the initial values.
- `setPage` works from the unmounted panel too, for example in `onOK` or after a call that ends later: the new page wins. It
  does nothing once the user has closed the panel, also when it is open again: a late answer moves nobody to another page. A
  plain `useState` still loses such a change, so what a choice or a dialog changes belongs in `useKeptState`, a module or the
  backend.
- The first change of a `useKeptState` in the panel that is back ends the return: what no part has taken by then is dropped,
  and a later set for a part that is not drawn yet as well. So keep values that change together in one component, above the
  loading placeholder.
- A late `setPage` reaches whatever page uses that key now, so a page for each game needs the game in its keys.
- In a window of `openWindow` it is a plain `useState`, so a `Select` or a `confirmAction` there leaves the panel's page alone.
- A dialog may stay open for any time. The panel must be back within 10 minutes of a menu opening or a dialog closing;
  later it starts with the initial values, so a menu left with the Steam button does not decide what opens an hour later.
- Only `Select`, `confirmAction` and `openWindow` do this. A plain `showModal` or `DropdownItem` closes the panel's page.

The `ToggleField` of `tests/frontend_harness.cjs` behaves like Steam's, so a test sees a switch left in the wrong place. Such
a test calls `render()` between the press and the answer, as React would draw there.

### Update channels

A user can choose the **Stable** or the **Beta** channel in the Updates section of About. Stable is the default and asks only
for GitHub's latest release. Beta offers the newest of that one and of the pre-releases tagged `X.Y.Z-pre.N`, so its users
get `2.1.0-pre.1`, `2.1.0-pre.2` and then `2.1.0`. Who goes back to Stable keeps the installed version until a newer
stable one is out.

A plugin has the choice once its two update methods take the channel and its panel says so. Without that it stays on Stable
and shows no choice. In the backend each method gets an optional last argument, `"stable"` when it is left out:

```rust
use std::rc::Rc;

use dk::json;
use dk::plugin::Plugin;
use dk::rpc::{Boundary, TypedMethods, on};
use dk::update::{Channel, Updates};

fn update_methods(plugin: Plugin, rpc: &Boundary, updates: &Rc<Updates>) -> Plugin {
    plugin
        .rpc(
            rpc,
            "check_for_updates",
            &[],
            &[("channel", json!("stable"))],
            on(updates, |u, (channel,): (Channel,)| async move {
                Ok(u.check_in(channel, true).await) // before: u.check(true)
            }),
        )
        .rpc(
            rpc,
            "perform_update",
            &["expected_version"],
            &[("channel", json!("stable"))],
            on(updates, |u, (expected, channel): (String, Channel)| async move {
                Ok(u.download_from(channel, &expected).await) // before: u.download(&expected)
            }),
        )
}
```

In DeckyLS the updater is a field of the service, so there it is `on(&lsfg, |s, (channel,): (Channel,)| …)` with
`s.updates.check_in(channel, true)`. In the panel, the two types and `channels: true`:

```tsx
const checkUpdates = callable<[channel?: UpdateChannel], UpdateCheck>("check_for_updates");
const performUpdate = callable<[version: string, channel?: UpdateChannel], UpdateDownload>("perform_update");

const updates = new UpdateController({ check: checkUpdates, download: performUpdate, channels: true }, "deckyls");
```

Panel tests that compare the arguments of these calls now see the channel last: `['stable']` and `['0.6.0', 'stable']`.
`UpdateSection` shows the choice and the controller does the rest: it keeps the choice for this plugin, and a change takes the
old channel's offer, download and Decky badge away and checks the new one.

For a pre-release, put the same `X.Y.Z-pre.N` (N from 1) in `plugin.json`, `package.json`, `package-lock.json`,
`backend/Cargo.toml` and at the top of the CHANGELOG (`## [2.1.0-pre.1] - 2027-01-10`), and push that tag. The draft it makes is
marked as a pre-release; keep the mark when you publish it, because the updater refuses a number that does not fit it.
Updaters from before the channels ask for `releases/latest`, which GitHub never answers with a pre-release, so they do not
see it.

### Checked copies

Decky, Cargo, rollup and unittest read these from the plugin's own folder, so the plugin keeps a copy of each.
`build/check-copies.mjs` fails when one differs from the tag (line endings aside).

| In DeckyKit-RS | In the plugin |
|---|---|
| `shim/main.py` | `main.py` |
| `stubs/rollup.config.js` | `rollup.config.js` |
| `rust-toolchain.toml` | `backend/rust-toolchain.toml` |
| `.cargo/config.toml` | `backend/.cargo/config.toml` |
| `deny.toml` | `backend/deny.toml` |
| `testing/_harness.py` | `tests/_harness.py` |
| `testing/rpc_contract.py` | `tests/rpc_contract.py` |
| `testing/test_rpc_contract_rust.py` | `tests/test_rpc_contract_rust.py` |
| `testing/frontend_harness.cjs` | `tests/frontend_harness.cjs` (when the plugin has panel tests) |

### Plugin scripts

```json
"scripts": {
  "build": "rollup -c && node node_modules/@rayek/deckykit/build/check-build.mjs && bash node_modules/@rayek/deckykit/build/build-backend.sh",
  "typecheck": "tsc --noEmit",
  "package": "node node_modules/@rayek/deckykit/build/package.mjs",
  "test:backend": "python -W error -m unittest discover -s tests -p \"test_*.py\"",
  "test:frontend": "node --test \"tests/*.test.cjs\"",
  "test:rust": "bash node_modules/@rayek/deckykit/build/check-rust.sh",
  "test:copies": "node node_modules/@rayek/deckykit/build/check-copies.mjs",
  "check": "npm run typecheck && npm run test:copies && npm run test:backend && npm run test:rust && npm run test:frontend && npm run build && npm run package"
}
```

All scripts run in the plugin's root, where npm starts them.

### Checks and CI

```yaml
# .github/workflows/checks.yml
name: Quality checks
on: { push: {}, pull_request: {}, workflow_dispatch: {} }
permissions: { contents: read }
jobs:
  checks:
    uses: Rayekkk/DeckyKit-RS/.github/workflows/plugin-checks.yml@v1.1.0

# .github/workflows/release.yml
name: Release
on: { push: { tags: ["*.*.*"] } }
permissions: { contents: read }
jobs:
  release:
    uses: Rayekkk/DeckyKit-RS/.github/workflows/plugin-release.yml@v1.1.0
    permissions: { contents: write, id-token: write, attestations: write }
```

A called workflow gets no more permissions than its caller grants, so the release caller grants the publish job's.
A private repository whose plan has no attestations passes `with: { attest: false }`. The release is a draft;
I publish it after testing on hardware.

`plugin-checks.yml` also runs the Rust tests on an aarch64 machine when `plugin.json` lists an aarch64 backend.
`plugin-release.yml` stops when the updater of a version already released would refuse the new ZIP; a tag `X.Y.Z-pre.N`
makes a draft marked as a pre-release, without that check ([update channels](#update-channels)).

Workflows of this repository that look at the plugins:

| Workflow | When | What it does |
|---|---|---|
| `plugins.yml` | push to `main` | Builds and tests every public plugin against that commit instead of its tag. |
| `watch.yml` | every Monday | Looks for new advisories in released plugins and runs the latest plugins under the newest stable Decky Loader. |
| `mutants.yml` | by hand | Changes the code of one repository in many small ways and reports which changes its tests miss. |

## Troubleshooting

| What you see | What to do |
|---|---|
| `<file> differs from <file> of DeckyKit-RS vX.Y.Z (copy it)` | Copy that file of the plugin's tag. |
| `<file> is missing (copy ... )` | Copy it; only `tests/frontend_harness.cjs` is optional. |
| `@rayek/deckykit is ..., not github:Rayekkk/DeckyKit-RS#vX.Y.Z` | The npm reference must be the same tag as the package itself. |
| `deckykit must be { git = ..., tag = ..., version = ... }` | Use the exact form from [Installation](../README.md#installation). |
| `main must begin with dk::plugin::relay_if_asked();` | Make it the first line of `main` in `backend/src/main.rs`: `main` runs twice under Decky Loader, and only the backend may do more. |
| `the relay did not work last time` in the plugin's log | The plugin works through Python and takes more memory until it or Decky is updated. The log lines before say what happened; to try the relay again, remove `.relay-trial` from the plugin's data folder and restart Decky. |
| `this Decky is new to the plugin (...)` in the plugin's log | Nothing is broken, the plugin only takes more memory: see [The shim](#the-shim). |
| `depend on deckykit only and use dk::plugin, not dk-plugin` | Remove `dk-plugin` from `backend/Cargo.toml` and import `dk::plugin`. |
| `.github/workflows/...: DeckyKit-RS@..., not @vX.Y.Z` | Call the workflows at the plugin's tag. |
| `main.py is not DeckyKit-RS's shim/main.py` (build) | Copy `shim/main.py`. |
| `Rust crate ... ships no licence file and there is no standard text for ...` | Add the SPDX text as `build/licenses/<ID>.txt` to DeckyKit-RS. |
| `bin/backend-<cpu> is older than backend/...` | Run `npm run build` again before packaging. |
| On Windows `cargo test` cannot write to the temp folder and leaves `backend/proptest-regressions/` | The folders above have a low integrity label, which a program started from `backend/target` gets too. Run `check-rust.sh`, or set `CARGO_TARGET_DIR` to a folder elsewhere. |

## Updates

A new tag is made after CI is green and at least one plugin was built and tested against the commit. A new major
version may break; every breaking change is listed in the [changelog](../CHANGELOG.md) with how to move.

## What was tested

- `build/check-rust.sh .` on Windows (clippy and tests) with the Linux tests built for musl and run in WSL, also as
  root, the aarch64 build and cargo deny: all passed.
- `tests/test_build.py` (the build scripts and the panel code on a fixture plugin with the package
  installed in its `node_modules`) on Windows, and `tests/check-copies.test.mjs`.
- `tests/test_shim_contract.py`: the shim and an example backend under the newest stable Decky Loader's own plugin code (calls,
  errors, events, restart, stop, uninstall, a stop during the start, a killed Decky, a backend that ended or was killed, a relay that does not start), in
  WSL and in CI, once with the relay and once with `main.py`'s Python.
- The relay under the released Decky Loader 4.0.0 on a Legion Go 2 with SteamOS 3.9.10, with ten plugins at once, two of
  them with the `root` flag: their panels, reloads with calls under way, a killed backend, a restart of Decky, Decky
  killed, an update through Decky's installer, an unknown Decky and a relay that does not start. The relay takes 1.0 to
  1.7 MiB there, Python 25 to 26. In WSL also the memory of 10 plugins. Also after sleep. Not checked: the relay on ARM.
- Failure tests of `dk::fs` and `Record` at every step of a write (full disk, error, kill) and property tests of the
  Steam parsers and dates.
- `tools/compare` tests in WSL and CI, with a whole run of its Python fixture against its Rust port.
- All nine plugins build from 1.0.0 and pass `plugin-checks.yml` on GitHub. DeckyLS, DeckyVibranceHDR, FSR4Injector,
  DeckyReshade, DeckyEQ and SpotiDeck behave like their last Python versions in `tools/compare`. DeckyEQ's audio stage
  passes its tests on GitHub's ARM runner. The ARM backends of DeckyVibranceHDR, DeckyEQ, SpotiDeck and DeckyBlackout ran on
  an Odin 3 with Armada.
- The update channels in a trial build of DeckyLS: its backend against a stand-in for GitHub over TLS in WSL (both channels,
  downloads, an installed pre-release) and its panel tests. Choosing a channel in About was checked on a
  Legion Go 2. Not yet with a real pre-release on GitHub.
- Test builds with SteamOS 3.9.8 and Decky Loader 4.0.0: DeckyLS, DeckyVibranceHDR, DeckyEQ, FSR4Injector and
  DeckyBlackout on a Legion Go 2, Ayaneo3Companion on an AYANEO 3.
- Builds with 1.0.0 on a Legion Go 2 with SteamOS 3.9.10 and Decky Loader 4.0.0: DeckyLS, DeckyVibranceHDR, DeckyEQ,
  FSR4Injector, DeckyBlackout, DeckyReshade, SpotiDeck and LegionGo2Companion. `plugin-release.yml` has not made
  a release yet.

## How it works

Decky Loader imports `main.py` (the shim), which becomes `bin/backend-<cpu>` as a relay. The relay starts the same program
as the backend and talks to it over a Unix socket
with protocol 1 of `dk-plugin` (one JSON message per line: calls, answers, events, stop). The panel calls methods
with `callable` from `@decky/api` as it would a Python backend; the shim forwards any name.

`npm run build` bundles the panel with Steam's globals, checks the bundle, and builds static musl backends for the
processors `plugin.json` lists. `npm run package` writes a ZIP that is byte-identical for the same files, with the
licences of every bundled npm package and every linked Rust crate, and reads it back before publishing it.

## Development

```sh
npm ci --ignore-scripts
npm run check                      # frontend/dist equals a fresh build
node --test "tests/*.test.mjs"
python -W error -m unittest discover -s tests -p "test_*.py"
python -W error -m unittest discover -s testing -p "*rpc_contract*.py"
bash build/check-rust.sh .         # Rust: fmt, clippy, tests, aarch64, cargo deny
```

`node tools/new-plugin.mjs <folder> <title> <description> --local` makes a plugin against the checkout instead of the
tag; CI builds and checks one, so a change that breaks the template fails there.

`tools/compare` holds the comparison tools for ports from Python: `diff.py` runs a Python backend and its Rust port
through the same steps in one sandbox (Linux, user namespaces) and `legacy-updaters.py` checks that every released
version's updater accepts a new release ZIP.

A release: change the version in `package.json` and both crates, add the CHANGELOG section, push, wait for CI, tag
`vX.Y.Z`.

## Credits

- [Decky Loader](https://github.com/SteamDeckHomebrew/decky-loader) and `@decky/ui`, `@decky/api`; the rollup config
  is adapted from `@decky/rollup` 1.0.2 (BSD-3-Clause).
- `dk-plugin` and the shim are forked from DeckyReloaded's `drl-plugin` (MIT or Apache-2.0).
- The crates on [crates.io](https://crates.io) listed in `Cargo.lock`, among them tokio, hyper, rustls with
  graviola, serde_json, sha2 and zip.
