# División de Trabajo en la Flota KU — `xr-code-studio-devel`

Regla estricta: **Autor != Verificador** sobre los 4 nodos KU autorizados (`reumanlab`, `reumanlab-alpha`, `reumanlab-gamma`, `reumanlab-delta`). Prohibido todo contacto con nodos domésticos o red `<home-lan-cidr>`.

| Nodo KU | Perfil Hardware | Rol Principal (`Autor`) | Rol Cruzado (`Verificador`) | Restricciones |
|---|---|---|---|---|
| `reumanlab` | Workstation principal + `hyperfine` | `xrcs-protocol`, `xrcs-core`, `xrcs-daemon`, adjudicación e integración `main` | Verifica PRs de `delta` y `alpha` | Sin túneles públicos |
| `reumanlab-alpha` | 59 GiB RAM, `/dev/shm`, R 4.3.3 userland + `rust-lld` | `pkg.packager` / futuros spikes `xr-worker` & DataFrame `/dev/shm` | Verificador limpio de `reumanlab` (`CARGO_TARGET_DIR=/dev/shm/xr-target -j8`) | Usar `PATH="$HOME/.local/bin:$HOME/.cargo/bin:$PATH"` |
| `reumanlab-delta` | 31 GiB RAM, `/dev/shm`, modelos rápidos | `xrcs-tui` (`ratatui`) y pruebas de paridad | Verificador limpio de `gamma` y `reumanlab` (`-j6`) | Solo modelos rápidos (`swe-2-flash-medium`, `gemini-4-neon-medium`) |
| `reumanlab-gamma` | 15 GiB RAM, HDD | Auditoría `cargo-deny`, `nm`/`ldd` 0-`libR`, higiene y smoke `kuhpc` | Verificador serial clean-room (`-j4`) | Estricto `CARGO_BUILD_JOBS=4` (`-j4`) |
