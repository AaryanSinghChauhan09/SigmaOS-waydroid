# SigmaOS-waydroid

Android container session manager for SigmaOS — library-only
component (no CLI binary yet) that models waydroid-style sessions:
configuration, bind-mount planning, and Android property management.

- **Category:** System / Containers
- **Language:** Rust

## Model

- `SessionManager` — create/get/remove/list sessions, `images()`
  registry, `property_args(name)` emits `(key, value)` pairs for the
  session's Android properties
- `SessionSpec` — per-session spec; names validated by
  `valid_session_name()`
- `BindMount` — planned bind mounts (with `with_mount_roots` roots)
- `GfxMode`, `Resources`, `Property` — session graphics/resources/
  property types
- `WaydroidError` — fail-fast error enum

## Build & Test

```sh
cargo build
cargo test
cargo clippy -- -D warnings
cargo fmt --check
```

Part of the SigmaOS multi-repository component ecosystem.

## See Also

- [SigmaOS](https://github.com/AaryanSinghChauhan09/SigmaOS) — fleet connector & registry
- [SigmaOS-ISO](https://github.com/AaryanSinghChauhan09/SigmaOS-ISO) — bootable images + installers
