# División de Trabajo en la Flota KU — `xr-code-studio-devel`

Regla estricta: **Autor != Verificador** sobre los 4 nodos KU autorizados (`ku-node-1`, `ku-node-2`, `ku-node-3`, `ku-node-4`). Prohibido todo contacto con nodos domésticos o red `<home-lan-cidr>`.

| Nodo KU | Perfil Hardware | Rol Principal (`Autor`) | Rol Cruzado (`Verificador`) | Restricciones |
|---|---|---|---|---|
| `ku-node-1` | Workstation principal + `hyperfine` | `xrcs-protocol`, `xrcs-core`, `xrcs-daemon`, adjudicación e integración `main` | Verifica PRs de `delta` y `alpha` | Sin túneles públicos |
| `ku-node-2` | 59 GiB RAM, `/dev/shm`, R 4.3.3 userland + `rust-lld` | `pkg.packager` / futuros spikes `xr-worker` & DataFrame `/dev/shm` | Verificador limpio de `ku-node-1` (`CARGO_TARGET_DIR=/dev/shm/xr-target -j8`) | Usar `PATH="$HOME/.local/bin:$HOME/.cargo/bin:$PATH"` |
| `ku-node-4` | 31 GiB RAM, `/dev/shm`, modelos rápidos | `xrcs-tui` (`ratatui`) y pruebas de paridad | Verificador limpio de `gamma` y `ku-node-1` (`-j6`) | Solo modelos rápidos (`swe-2-flash-medium`, `gemini-4-neon-medium`) |
| `ku-node-3` | 15 GiB RAM, HDD | Auditoría `cargo-deny`, `nm`/`ldd` 0-`libR`, higiene y smoke `kuhpc` | Verificador serial clean-room (`-j4`) | Estricto `CARGO_BUILD_JOBS=4` (`-j4`) |
