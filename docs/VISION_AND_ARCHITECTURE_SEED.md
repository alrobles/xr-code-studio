# `xr-code-studio` — Documento Semilla de Visión y Arquitectura (`v0.1`)

> **Organización:** alrobles Factory · **Licencia:** MIT · **Repo:** `xr-code-studio-devel`  
> **Aviso Legal:** Proyecto independiente sin afiliación ni respaldo de Posit Software, PBC (`Posit®`, `RStudio®`, `Shiny®` son marcas registradas de Posit Software, PBC).

---

## 1. Lecciones de Editores Agénticos Modernos (Antigravity + Devin Desktop + Marimo + Ark)

`xr-studio` no busca clonar los 4 paneles clásicos de 2011; se diseña desde cero para **ciencia de datos moderna, investigación reproducible y colaboración humano + agente**:

1. **De Antigravity (IDE/CLI):**
   - **Daemon local headless + protocolo dual Plan/Execute:** Las tareas complejas de análisis o refactorización pasan por planes auditables y pasos observables antes de mutar código o datos.
   - **Artifacts persistentes:** Reportes de experimentos, bitácoras `.md` ejecutables, resúmenes estadísticos y diagnósticos exportables viven como artefactos de primera clase.
   - **Sidecars científicos interactivos:** Visores especializados junto al flujo de trabajo (tablas curadas con trazabilidad al origen, auditoría bibliográfica, visores de estructuras/gráficas).
2. **De Devin Desktop / Emily:**
   - **Daemon compartido multi-sesión (`xrsd`):** Desacopla el estado del proyecto de la ventana; permite abrir/cerrar clientes TUI o Web sin perder la sesión ni el caché estático.
   - **Panel Auxiliar Científico acoplado:** Pestañas estructuradas para `Data & RowSchema`, `Plots & Visual Diff`, `Provenance & xr.lock`, `R Worker / REPL`, `Agent Worktree Diffs & CRAN Gate` y `DiDAL Peer Review`.
   - **Aislamiento por `git worktree` e interoperabilidad MCP + ACP + LSP:** Los agentes trabajan sobre worktrees aislados y se comunican con `xrsd` vía **MCP**, **ACP** y **LSP**.

---

## 2. Arquitectura Unificada en Rust: Un Daemon (`xrsd`), Tres Superficies

```text
  [ TUI SSH/HPC (ratatui) ]     [ Web Studio (axum+WS) ]     [ Desktop (WebView) ]
              \                             |                             /
               +----------------------------+----------------------------+
                                            |  JSON-RPC / WS (xrs-protocol)
                                            v
                   +--------------------------------------------------+
                   |  xrsd (MIT Rust Daemon, 0% libR en proceso)      |
                   |  xr-syntax · xr-hir · xr-types · xr-diagnostic   |
                   |  xr-transpile · xr-pkg · xr-mcp · DAG # %%       |
                   +--------------------------------------------------+
                                            |  IPC fuera de proceso (stdio/Unix socket)
                                            v
                   +--------------------------------------------------+
                   |  xr-worker (Rscript --vanilla / sesión aislada)  |
                   +--------------------------------------------------+
```

- **Regla Dura `ADR-003`:** `xrsd` jamás enlaza ni hace `dlopen` de `libR.so`. Toda inteligencia estática (`<5 ms` en scripts medianos) corre en Rust puro usando los crates de `xr-devel`, y toda ejecución R corre fuera de proceso en `xr-worker`.
- **Superficie 1 — TUI Científico (`xr-studio tui` sobre `ratatui`):** Operativo por SSH puro en estaciones campus y nodos interactivos Slurm (`kuhpc`), con editor/celdas `# %%`, diagnósticos `xr.diagnostic.v1` inline, REPL R, inspector de entorno/DataFrame y vista previa de gráficas.
- **Superficie 2 — Web Studio (`xr-studio serve` sobre `axum` + WebSocket):** Binario único sin Electron para navegador local/LAN, con explorador virtualizado de DataFrames (millones de filas + tipos estáticos `T!na`/`T?` + `% NA` + sparklines), carrusel vectorial `SVG`/`PDF` con diff visual entre corridas, y Artifacts/Sidecars.
- **Superficie 3 — Desktop Nativo (`xr-studio desktop`):** Empaqueta Superficie 2 + `xrsd` en WebView ligero sin duplicar UI.

---

## 3. Ciencia de Datos Moderna e Investigación Reproducible

1. **DAG Reactivo sobre Scripts Planos `.xr`/`.R` (`# %% [id]`, cero `.ipynb` JSON):**
   `xr-hir` calcula dependencias estáticas `def-use` entre bloques `# %%` en `<2 ms` y marca celdas/figuras aguas abajo como `STALE` cuando cambia una transformación anterior.
2. **Inspector de Entorno Seguro ante `PROMSXP` y Active Bindings:**
   `xr-worker` inspecciona `.GlobalEnv` sin forzar promesas pendientes ni disparar *active bindings* con efectos secundarios.
3. **Sello Criptográfico de Proveniencia Científica (`.xr-provenance.json`):**
   Cada figura o tabla exportada registra `(script_sha256, cell_ast_hash, xr_lock_sha256, r_version, rng_kind_seed)` para reproducibilidad exacta y auditoría de manuscritos.
4. **Blindaje de Marca:**
   Identidad visual propia (`xr-studio` / alrobles Factory), paleta propia y aviso nominativo explícito sin imitar `RStudio®`.

---

## 4. Preguntas Abiertas para el Consenso DiDAL (Ronda 1)
1. **Acoplamiento Cargo `xr-studio-devel <-> xr-devel`:** ¿Path/git deps compartidos con `Cargo.lock` separado y misma revisión `biome_rowan`?
2. **Protocolo IPC `xrsd <-> xr-worker` y seguridad `axum`:** ¿Autenticación por token efímero + Unix socket `0600` + origin/CSRF checks en `serve`?
3. **Priorización MVP de 6 semanas:** ¿Arrancar Sprint 1 con `xrs-protocol` + `xrsd` + TUI `ratatui` (útil en `kuhpc` desde la semana 2) o Web Studio primero? ¿Qué alcance realista tienen el DAG `# %%` y el visor virtualizado de DataFrames en 6 semanas?
