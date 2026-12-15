# ADR-004: `deny.toml`-Compliant Desktop Shell (`xrcs desktop`)

- **Estado:** Aceptado (`M6`, `v0.1.0`)
- **Organización:** alrobles Factory (`MIT`, `ADR-003` 0% `libR`)

## Contexto
El Milestone M6 requiere un shell Desktop para `xr-code-studio` (`xrcs`) que cumpla estrictamente `deny.toml`:
1. Licencias permitidas exclusivamente permisivas (`MIT`, `Apache-2.0`, `BSD-*`, `ISC`, `Zlib`, `MPL-2.0`, etc.).
2. Prohibición absoluta de `libR`, `libloading`, `harp`, `extendr-api` y `libR-sys` (`ADR-003`).
3. Prohibición de puertos no-loopback o exposición de variables de entorno de nube en nodos KU (`POLICY-ku-network-separation.md`).

Los bindings nativos tradicionales de WebView en Linux (`webkit2gtk-sys`, `tao`/`wry`) arrastran dependencias de sistema LGPL/copyleft o `libloading` dinámico en tiempo de compilación/enlace.

## Decisión
Implementar `xrcs desktop` (`crates/xrcs-cli/src/desktop.rs`) como un lanzador **0-dependencias-extra** sobre `xrcs-daemon`:
1. Levanta el servidor `axum` estrictamente en `127.0.0.1:<port>` (puerto efímero `0` por defecto) con token CSPRNG `X-XRCS-Token` y validación estricta de `Host`/`Origin` loopback.
2. Lanza una ventana chromeless (`--app=http://127.0.0.1:<port>/` con perfil aislado `0o700` en `.xr-harness/desktop-profile`, fallback `firefox --new-window` / `xdg-open`) usando `Command::env_clear()` y una lista blanca mínima de variables GUI (`DISPLAY`, `WAYLAND_DISPLAY`, `XDG_RUNTIME_DIR`, `DBUS_SESSION_BUS_ADDRESS`, `HOME`, `PATH`, `XAUTHORITY`, `LANG`) para que nunca se filtren llaves API de nube al navegador.
3. Soporta `--install-desktop-entry` (`xrcs.desktop`) y `--dry-run` (sondeo HTTP `GET / -> 200 OK` verificable sin display gráfico en CI/SSH).

## Consecuencias
- `cargo deny check licenses bans` permanece 100% en verde con `0` crates LGPL y `0` `libloading`.
- `nm -D` sobre `xrcs` mantiene `0` símbolos `libR`.
