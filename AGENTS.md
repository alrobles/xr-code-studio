# `xr-code-studio-devel` — Agent Rules

- Organization: **alrobles Factory** (independent MIT project; not affiliated with Posit Software, PBC).
- Keep `xrcsd` and all static/UI crates 0% linked to `libR` / `libr` / `harp` / `libloading` (`ADR-003`).
- Enforce `POLICY-no-chinese-ai.md` on KU nodes: reject Chinese models/providers in `AiProviderProfile` validation.
- Never hardcode local user home, cluster scratch, or external mount paths or read `~/env`.
- Keep Rust source files `<= 800 LOC` and run `cargo fmt`, `cargo clippy -- -D warnings`, and `cargo deny check licenses bans`.
