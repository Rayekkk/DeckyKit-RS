# dk-plugin

The runtime of a Decky Loader plugin whose backend is in Rust. Decky imports the plugin's `main.py` (the shim from
DeckyKit-RS), which becomes the program for the device's processor. That relays the panel's calls and the events of the
backend, the same program started once more. Forked from DeckyReloaded's `drl-plugin` 0.1.0-rc.1; protocol 1 and the `decky_reloaded` key in `plugin.json`
are unchanged.

A plugin depends on `deckykit` only and reaches this crate as `dk::plugin`:

```rust,no_run
use dk::plugin::{Plugin, json};

fn main() {
    dk::plugin::relay_if_asked(); // first: under Decky Loader main runs twice
    Plugin::new()
        .method("add", |args| async move {
            Ok(json!(args[0].as_i64().unwrap_or(0) + args[1].as_i64().unwrap_or(0)))
        })
        .run()
}
```

The panel calls the methods with `callable` from `@decky/api`, as it would a Python backend. Keep the plugin's
`main.py` equal to the shim of the DeckyKit-RS version it builds with.

The crate turns on `serde_json`'s `preserve_order`, so settings keep the order of their keys as Decky writes them;
it applies to every `serde_json` map in the plugin.

Rust 1.89 or later.

## License

[GPL-3.0-or-later](LICENSE) with [additional terms](ADDITIONAL-TERMS.md). It is a modified version of DeckyReloaded's
`drl-plugin` 0.1.0-rc.1, Copyright (c) 2026 DeckyReloaded contributors, which is MIT or Apache-2.0, at your option
([LICENSE-MIT](LICENSE-MIT), [LICENSE-APACHE](LICENSE-APACHE)).
