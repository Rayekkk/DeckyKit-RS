# Changelog

## [Unreleased]

### ✨ Added

- `testing` feature with `dk::fs::fault`: tests make dk's writes hit a full disk, an error at any step or a kill
  that leaves the disk as it was.
- `dk::fs::sweep_temp`: removes the temp files killed writes left in a folder, for a plugin's start.
- `tests/test_shim_contract.py`: the shim and an example backend (`dk-plugin`'s `contract` example) run under Decky
  Loader 3.3.1's own plugin code in CI: calls, errors, events, restart, stop and uninstall.
- `steam` feature with `dk::steam`: one parser for binary KeyValues (`shortcuts.vdf`, every value type) and one
  for text KeyValues (`libraryfolders.vdf`, app manifests, escaped quotes), both with a depth limit; the libraries,
  the installed apps and the shortcuts, skipping a damaged file. `dk::steam::fake` builds a Steam folder for tests.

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
