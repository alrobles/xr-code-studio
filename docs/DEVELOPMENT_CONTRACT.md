# Contrato de Desarrollo — `xr-code-studio` (`xr-code-studio-devel`)

## 1. Arquitectura de Crates (100% MIT, 0% `libR` / `ADR-003`)
- `crates/xrcs-protocol`: DTOs compartidos (`ComponentId`, `ComponentSnapshot`, `ComponentActionSpec`, `ProviderKind`, `AiProviderProfile`, `IntentModality`, `IntentRequest`, `ActionPlan`, `ExecutionReceipt`, `PolicyError`).
- `crates/xrcs-core`: `StudioEngine`, registro de los 6 componentes, análisis estático `xr-mcp`/`xr-types`/`xr-transpile`/`xr-pkg`, `IntentRouter` bilingüe (ES/EN), `pkg.packager` (`xr.lock` + `xr build --cran` + `R CMD build`) y pruebas E2E.
- `crates/xrcs-harness`: Integración nativa con `alrobles/harness-sdk` (`strands-rs`): herramientas `#[strands::tools]`, bucle agéntico `strands::Agent` (Offline determinista, Ollama local, OpenAI/Anthropic US), `SessionManager` y `ScientificAuditLedger` SHA-256 encadenado.
- `crates/xrcs-tui`: Dashboard TUI en `ratatui` + `crossterm` con modo interactivo y renderer determinista `TestBackend` para SSH/HPC y tests.
- `crates/xrcs-daemon`: Servidor HTTP/JSON en `axum` ligado **exclusivamente a `127.0.0.1`** con interfaz Web Studio embebida (componentes conectables a IA, entrada de voz Web Speech API, editor `.xr` y empaquetador CRAN).
- `crates/xrcs-cli`: Binario único `xr-code-studio` (`init-demo`, `status`, `bind-ai`, `intent`, `package`, `tui`, `serve`).

## 2. Invariantes de Seguridad y Gobernanza
1. **Aislamiento de Red (`POLICY-ku-network-separation.md`):** `xrcs-daemon` solo escucha en `127.0.0.1` (nunca `0.0.0.0` ni túneles públicos en nodos KU).
2. **Prohibición de IA China (`POLICY-no-chinese-ai.md`):** `validate_provider_policy()` rechaza cualquier `AiProviderProfile` con modelos/endpoints prohibidos (`deepseek`, `qwen`, `glm`, `zhipu`, `kimi`, `moonshot`, `minimax`, `yi-`, `baichuan`, `doubao`, `ernie`, `hermes`).
3. **Frontera GPL-2+ (`ADR-003`):** `deny.toml` prohíbe `libr`, `harp`, `libloading`, `extendr-api`, `libR-sys` y licencias copyleft; todo uso de GNU R ocurre fuera de proceso (`Rscript --vanilla` / `R CMD build`).
4. **Cero secretos y cero rutas locales:** `AiProviderProfile` solo almacena nombres de variables de entorno (`api_key_env`), jamás tokens ni rutas absolutas de usuario.
5. **Calidad Rust:** archivos `<= 800 LOC`, `cargo fmt --check`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo deny check licenses bans`, `cargo test --workspace --locked`.
