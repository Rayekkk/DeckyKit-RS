<p><img src="docs/banner.png" alt="DeckyKit-RS: Shared Rust backend code for my Decky plugins" width="100%"></p>

<div align="center">

[![Last commit](https://img.shields.io/github/last-commit/Rayekkk/DeckyKit-RS?label=last%20commit&style=flat-square&logoColor=white&logo=git&color=0969DA)](https://github.com/Rayekkk/DeckyKit-RS/commits/main)
[![License](https://img.shields.io/badge/license-GPL--3.0--or--later-9A6700?style=flat-square&logoColor=white&logo=opensourceinitiative)](LICENSE)<br>
[![Newest stable Decky Loader](https://img.shields.io/badge/Decky_Loader-newest_stable-0E7490?style=flat-square&logoColor=white&logo=steam)](#requirements)

**Shared code for my Decky Loader plugins whose backend is written in Rust.** A plugin depends on one tagged version
of this repository for its backend library, the `main.py` shim Decky loads, its shared panel code, its build and
packaging scripts and its GitHub checks.

[Features](#features) · [Requirements](#requirements) · [Installation](#installation) · [Quick start](#quick-start) · [Common problems](#common-problems) · [Documentation](#documentation)

</div>

## Features

| Module | What you can do |
|---|---|
| **[`dk` crate](docs/GUIDE.md#the-dk-crate)** | Backend library: RPC methods with typed arguments, atomic writes and JSON stores, HTTPS with verified TLS, other programs with a timeout, the plugin's own update from GitHub. |
| **[`dk-plugin` crate](docs/GUIDE.md#the-dk-plugin-crate)** | The backend runtime behind the shim: methods, events, Decky's folders, logging, a clean stop and uninstall. Reached as `dk::plugin`. |
| **[Shim](docs/GUIDE.md#the-shim)** | `shim/main.py`, the plugin's `main.py`: Decky imports it, it becomes a small relay in Rust, starts the backend for the device's processor and passes calls and events. |
| **[npm package](docs/GUIDE.md#the-npm-package)** | `@rayek/deckykit`: shared panel code (buttons, About page, write queue, curve editor, tabs, Steam internals), the rollup config, the bundle check and the ZIP packager. |
| **[Checks](docs/GUIDE.md#checks-and-ci)** | Reusable GitHub workflows for a plugin's checks and draft releases, the Rust checks script and the check that a plugin keeps its copies and its one DeckyKit-RS tag. |

Everything a plugin takes from here comes from one tag, so Cargo, npm and the workflows always agree.

## Requirements

| Requirement | Details |
|---|---|
| **Plugin loader** | The newest stable [Decky Loader](https://decky.xyz), which runs the shim on Python 3.14 |
| **Devices** | x86_64 and aarch64 SteamOS handhelds; backends are static musl programs |
| **Rust** | 1.99.1, pinned by `rust-toolchain.toml` with both musl targets; MSRV of the crates is 1.89 |
| **Node.js** | 24, for the panel build and the packager |
| **Python** | 3.14, for the shim's tests and the plugin's RPC contract test |
| **cargo-deny** | For the licence and source checks (CI runs it) |

Plugin builds with 1.0.0 have run on a Legion Go 2 (DeckyLS, DeckyVibranceHDR, DeckyEQ, FSR4Injector, DeckyBlackout,
DeckyReshade, SpotiDeck, LegionGo2Companion), on an AYANEO 3 (Ayaneo3Companion) and on an ARM console, an Odin 3 with Armada
(DeckyVibranceHDR, DeckyEQ, SpotiDeck, DeckyBlackout). Not checked yet: a release made by `plugin-release.yml`. Between releases a plugin may build from the
branch `next`.

## Installation

A plugin adds DeckyKit-RS in three places, all at the same tag:

1. `backend/Cargo.toml`:

   ```toml
   [dependencies]
   deckykit = { git = "https://github.com/Rayekkk/DeckyKit-RS", tag = "v1.0.1", version = "=1.0.1", features = ["update"] }
   ```

2. `package.json`, then `npm install`:

   ```json
   "devDependencies": { "@rayek/deckykit": "github:Rayekkk/DeckyKit-RS#v1.0.1" }
   ```

3. `.github/workflows/checks.yml` and `release.yml` call `plugin-checks.yml` and `plugin-release.yml` at `@v1.0.1`
   (callers in [Checks and CI](docs/GUIDE.md#checks-and-ci)).

Then copy the files a plugin must keep in its own folder (listed in [Checked copies](docs/GUIDE.md#checked-copies)).

### Updating and uninstalling

- **Update:** change the tag in all three places, run `npm install` and `cargo update -p deckykit`, copy the checked
  files of the new tag, then `npm run check`.
- **Uninstall:** remove the three references and the checked copies.

## Quick start

1. Add the three references above and copy the checked files.
2. Point the plugin's scripts at the package (`node node_modules/@rayek/deckykit/build/package.mjs` and the others in
   [the guide](docs/GUIDE.md#plugin-scripts)).
3. Write the backend with `dk::plugin::Plugin` and `dk::rpc`.
4. Run `npm run check`; it ends with the ZIP in `artifacts/` when everything passes.

## Common problems

| What you see | What to do |
|---|---|
| `FAIL: main.py differs from shim/main.py` | Copy `shim/main.py` of the tag the plugin uses. |
| `cargo deny` refuses the `deckykit` git source | Copy `deny.toml` of the tag; it allows this repository as a git source. |
| `backend/Cargo.lock has DeckyKit-RS ..., package-lock.json ...` | Run `npm install` and `cargo update -p deckykit` so both lock files name the tag's commit. |
| `dist/ fails check-build.mjs` | Run `npm run build` before `npm run package`. |

More answers are in the [full guide](docs/GUIDE.md#troubleshooting). Still stuck? [Open an issue](https://github.com/Rayekkk/DeckyKit-RS/issues) with the plugin, the DeckyKit-RS tag and the failing output.

## Documentation

- [Guide](docs/GUIDE.md): every module, the plugin layout, scripts, troubleshooting, what was tested
- [How it works](docs/GUIDE.md#how-it-works): the shim, the backend protocol and the packaging
- [Development](docs/GUIDE.md#development): working on this repository and making a release
- [Changelog](CHANGELOG.md)

## AI disclosure

Most of this code was written by AI. What I tested, and what I haven't, is listed under [Requirements](#requirements), and every release is in the [changelog](CHANGELOG.md). I'm an IT engineer, I know what this code does, and I run it on my own hardware. Bugs are on me, not the AI.

## About this project

Released under [GPL-3.0-or-later](LICENSE) with [additional terms](ADDITIONAL-TERMS.md), so a plugin that uses it is distributed under the GPL too. Code of others in it is listed in [NOTICE](NOTICE); versions up to 0.2.1 are BSD 3-Clause. Thanks to the [people and projects](docs/GUIDE.md#credits) it builds on. Not affiliated with Valve or the Decky Loader project.
