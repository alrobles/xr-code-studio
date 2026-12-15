# Clean-Room Workbench UX Study: `alrobles/rstudio` -> `xr-code-studio`

## 1. License & Clean-Room Boundary
- **Reference repository studied:** `https://github.com/alrobles/rstudio` (cloned locally at `../rstudio`, AGPLv3).
- **Clean-room rule:** Zero source code, CSS, icons, or trade dress from `rstudio` are copied into `xr-code-studio-devel` (MIT). Only high-level **4-quadrant workbench ergonomics** and **information architecture** are analyzed here.
- **Process boundary (`ADR-003`):** Unlike RStudio's `rsession` C++ embedding of `libR`, `xr-code-studio` maintains **0% `libR` in-process**; all R evaluation and headless SVG plot rendering run in the isolated out-of-process `xr-worker` (`Rscript --vanilla`).

## 2. RStudio GWT Workbench Views Observed (`views/`)
Inspecting `src/gwt/src/org/rstudio/studio/client/workbench/views/` shows 21 view modules accumulated over a decade:
`buildtools`, `chat`, `choosefile`, `connections`, `console`, `edit`, `environment`, `files`, `help`, `history`, `jobs`, `output`, `packages`, `plots`, `presentation`, `presentation2`, `source`, `terminal`, `tutorial`, `vcs`, `viewer`.

## 3. What `xr-code-studio` Keeps & Elevates (4-Quadrant AI-Native Workbench)
Instead of 21 sprawling legacy tabs, `xr-code-studio` distills the classic 4-quadrant scientific layout where every pane is an AI-connectable `#[strands::tools]` port sealed in `.xr-harness/audit_ledger.jsonl`:

| Quadrant | RStudio Equivalent | `xr-code-studio` Evolution |
|---|---|---|
| **Q1 (Top-Left)** | `source/` + `edit/` | **`.xr` Editor & `# %%` Reactive Cell DAG:** Natural zero-annotation R/xr syntax, `<5 ms` static typecheck (`xr.diagnostic.v1`), trivia-safe autofixes, and `Fresh`/`Stale`/`Tainted` cell badges. |
| **Q2 (Bottom-Left)** | `console/` + `chat/` | **Live `xr>` Interactive Console (REPL) + Co-Scientist AI:** Direct `xr>` data exploration (`head(mtcars)`, `plot(...)`) side-by-side with `agy`/`devin`/`muse`/Ollama/paid AI generation and voice commands, with unmistakable active model visibility. |
| **Q3 (Top-Right)** | `environment/` | **Inferred DataFrames & `PROMSXP`-Safe Environment:** Automatic `RowSchema` column/type inference (`data.frame(...)`, `subset(...)`, `matrix(...)`) without manual `<:` annotations, plus non-forcing `.GlobalEnv` inspection (`delayedAssign`/`makeActiveBinding` safe). |
| **Q4 (Bottom-Right)** | `plots/` + `buildtools/` + `packages/` | **3-Tab Scientific Output & Packaging Window:**<br>1. **`[📈 Plots]`**: Headless SVG vector plot viewer with plot history (`Prev`/`Next`) & SVG download.<br>2. **`[📦 Paquetes CRAN]`**: Dedicated package dev cockpit (`xr.toml`, `xr.lock`, `DESCRIPTION`, 1-click CRAN transpilation + `R CMD build`).<br>3. **`[🔗 Audit SHA-256 & IA]`**: Tamper-evident `harness-sdk` audit chain + per-component AI provider bindings. |

## 4. What `xr-code-studio` Eliminates (Replaced by AI Agents & Modern CLI)
- `connections/` (ODBC/DB wizards) -> replaced by natural-language AI tool/code generation + `xr.toml`.
- `tutorial/` (`learnr` pane) -> replaced by Co-Scientist AI explanations and `xr explain <CODE>`.
- `history/` (flat command log pane) -> replaced by inline REPL history + tamper-evident SHA-256 `audit_ledger.jsonl`.
- `presentation/` & `presentation2/` (legacy `.Rpres` / Sweave) -> out of core IDE scope.
- `jobs/`, `vcs/`, `terminal/`, `choosefile/`, `help/` -> handled cleanly by the user's host terminal, `git`/`gh`, and the Co-Scientist AI agent without cluttering the 4-quadrant scientific cockpit.

## 5. Clean-Room `.xrproj` Manifest & Implicit Scratchpad Notepad (`M4`)
- **`.xrproj` (`<project>.xrproj`, TOML):** Replaces legacy `.Rproj` DCF files with an explicit TOML workspace manifest (`[workspace]`, `[r_engine]`, `[editor_state]` tracking open buffers and active buffer) that can be passed directly to `xrcs --project <path>.xrproj`.
- **Implicit Scratchpad (`Scratch-N.xr`):** Every project opens with a persistent scratchpad buffer under `.xr-harness/scratchpad/Scratch-N.xr` (never polluting `R/` during CRAN builds) plus clean-room toolbar actions (`+ Nota`, `📂 Guardar en R/…`, `▶ Línea/Sel`, `⏩ Source`, `# %% +Celda`, `💬 #`, `<-`, `|>`, `✨ Alinear + Lintr`) and a paginated `[🗂️ Datos]` table viewer (`View(df)` <= 500 rows/page).
