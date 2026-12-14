# Changelog

## [Unreleased]

### ✨ Added

- `dk` and `dk-plugin` crates, moved from DeckyKit's `shared/rust`; `dk-plugin` is DeckyReloaded's `drl-plugin`
  0.1.0-rc.1, reached as `dk::plugin`, with its file names on the device unchanged.
- The shim `shim/main.py`.
- The npm package `@rayek/deckykit`: compiled panel code, `steam.d.ts`, the rollup config, `check-build.mjs`,
  `package.mjs`, `build-backend.sh`, `check-rust.sh` and the test harnesses.
- `build/check-copies.mjs`: a plugin's checked copies and its one DeckyKit-RS tag.
- Reusable workflows `plugin-checks.yml` and `plugin-release.yml` (attestation can be switched off).
- Comparison tools for ports from Python (`tools/compare`).
