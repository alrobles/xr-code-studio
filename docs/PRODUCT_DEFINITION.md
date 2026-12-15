# Definición de Producto — `xr-code-studio` (`xr-code-studio-devel`)

**alrobles Factory** · Adjudicado tras DiDAL Ronda 1 (`4ec4c91ea78c`, 8 asientos KU) y requisitos de producto del usuario.

## 1. Visión y Diferenciador Central
`xr-code-studio` es un **agente co-científico** y entorno de desarrollo nativo en Rust para **Extended R (`xr`)** y **R**, construido sobre `alrobles/harness-sdk` (`strands-rs`):

1. **Unificación `IDE == Agent Harness` (`xrcs-harness` + `strands::Agent`):** Cada acción del humano (CLI, TUI, Web UI, voz) y del modelo de IA pasa por las mismas herramientas tipadas (`#[strands::tools]`), los mismos hooks (`BeforeToolCallEvent`, `AfterToolCallEvent`, `AfterInvocationEvent`), persistencia de sesiones (`SessionManager` en `.xr-harness/sessions/`) y un **ledger criptográfico SHA-256 encadenado** (`.xr-harness/audit_ledger.jsonl`) que registra lado a lado cada mutación humana y agéntica con hashes de código y `xr.lock`.
2. **Daemon único (`xrcsd`, 0% `libR`):** comparte el compilador estático de `xr-devel` (`xr-syntax`, `xr-hir`, `xr-types`, `xr-diagnostic`, `xr-transpile`, `xr-pkg`, `xr-mcp`) y sirve simultáneamente:
   - **TUI Cockpit (`ratatui`)** para SSH/Slurm en `kuhpc` y nodos sin escritorio.
   - **Web Studio (`axum`, solo `127.0.0.1`)** para inspección visual, pruebas interactivas y control multimodal en navegador local.
2. **Cada componente del entorno es conectable a una IA (local o de pago):**
   Cada panel (`editor.buffer`, `data.explorer`, `plot.deck`, `env.inspector`, `repl.console`, `pkg.packager`) expone un puerto tipado `ComponentPort` (`snapshot`, `actions`, `ai_binding`, `dispatch`). El usuario puede conectar cada componente por separado —o todos en conjunto— a:
   - **Deterministic Offline:** motor estático local de `xr` (0 ms de latencia de red, 100% reproducible).
   - **IA Local (OpenAI-compatible HTTP):** Ollama / `llama.cpp` / `vLLM` en `127.0.0.1` o red local autorizada.
   - **IA de Pago (Cloud US):** Gemini (`agy`), GPT-Astra (`devin`), Claude (`muse` / Anthropic / OpenAI) referenciando únicamente el **nombre de variable de entorno** (`api_key_env`), sin guardar secretos en el repo.
   - **Guardia `POLICY-no-chinese-ai.md`:** validación obligatoria en tiempo de binding que rechaza proveedores/modelos chinos en nodos KU.
3. **Control por Intención y Voz (`xrcs-intent`):**
   Bus unificado de intenciones (`TextPrompt`, `VoiceTranscript`, `UiAction`, `AgentRpc`) que compila comandos naturales o transcripciones de voz (p. ej. *"empaqueta el proyecto para CRAN"*, *"verifica el lockfile"*, *"corrige los errores del editor"*) en un `ActionPlan` auditable (`Plan -> ApprovalGate -> Execute`) sobre los componentes conectados.
4. **Empaquetado CRAN de primer nivel (`pkg.packager`):**
   Orquestación de `xr check` + verificación SHA-256 de `xr.lock` + `xr build --cran` + `R CMD build --no-build-vignettes` desde CLI, TUI, Web UI o comando de voz.

## 2. Recorte MVP y Hoja de Ruta
- **v0.1 (Prototipo runnable inmediato — en curso):**
  - `xrcs-protocol` + `xrcs-core` (6 componentes + `ComponentPort` + `AiProviderProfile` + `IntentRouter` bilingüe ES/EN + `pkg.packager`).
  - `xrcs-tui` (`ratatui` cockpit + `TestBackend` snapshot).
  - `xrcs-daemon` + `xrcs-cli` (`xr-code-studio serve` en `127.0.0.1`, `init-demo`, `bind-ai`, `intent --voice`, `package --tarball`).
- **v0.2:**
  - `xr-worker` persistente con `worker_generation`, inspección `PROMSXP`-safe (`base::bindingIsActive` + `rlang::env_binding_are_lazy` opcional), paginación de `DataFrame` y `.xr-provenance.json` con `inputs_sha256` y `rng_state`.
- **v0.3:**
  - Desktop nativo (evaluando compatibilidad de licencias frente a `deny.toml`) y `ACP` completo.
