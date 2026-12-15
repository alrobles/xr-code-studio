# `xr-code-studio` (`xr-code-studio-devel`)

**alrobles Factory** — Agente co-científico e IDE nativo en Rust para **Extended R (`xr`)** y **R**, construido sobre [`alrobles/harness-sdk`](https://github.com/alrobles/harness-sdk) (`strands-rs`) con un único daemon (`xrcsd`, 0% `libR`) y superficies nativas: TUI (`ratatui` para SSH/HPC), Web Studio (`axum` + HTTP local) y CLI.

Cada componente del entorno (`editor.buffer`, `data.explorer`, `plot.deck`, `env.inspector`, `repl.console`, `pkg.packager`) es una herramienta tipada `#[strands::tools]` conectable a **IA local o de pago** (respetando la política de aislamiento y sin modelos chinos en nodos KU), preparada para **comandos por voz** (`xr build --cran`) y trazada lado a lado (Humano ↔ IA) en un ledger criptográfico SHA-256 (`.xr-harness/audit_ledger.jsonl`) con sesiones persistentes (`SessionManager`).

> *Aviso de marcas:* `xr-code-studio` es un proyecto independiente bajo licencia MIT de alrobles Factory y **no está afiliado, patrocinado ni respaldado por Posit Software, PBC**. Posit®, RStudio® y Shiny® son marcas registradas de Posit Software, PBC.

## Documentación
- Semilla inicial: [VISION_AND_ARCHITECTURE_SEED.md](docs/VISION_AND_ARCHITECTURE_SEED.md)
- Foro DiDAL Ronda 1: [ROUND_01_REPORT.md](docs/forum/ROUND_01_REPORT.md) y [ROUND_01_DIALOGUE.md](docs/forum/ROUND_01_DIALOGUE.md)
- Definición de producto: [PRODUCT_DEFINITION.md](docs/PRODUCT_DEFINITION.md)
- Contrato de desarrollo: [DEVELOPMENT_CONTRACT.md](docs/DEVELOPMENT_CONTRACT.md)
- División de trabajo en la flota KU: [FLEET_WORK_DIVISION.md](docs/FLEET_WORK_DIVISION.md)
- ADR-004 Desktop Shell (`deny.toml`-compliant): [ADR-004-deny-compliant-desktop-shell.md](docs/architecture/ADR-004-deny-compliant-desktop-shell.md)
- Dossier público de benchmarks y auditoría (`v0.1.0`): [PUBLIC_BENCHMARK_AND_AUDIT_DOSSIER.md](docs/PUBLIC_BENCHMARK_AND_AUDIT_DOSSIER.md)

## Quickstart (`v0.1.0`)

```bash
cargo build --release --locked -p xrcs-cli
xrcs init-demo ./demo-pkg
xrcs status --project ./demo-pkg --json
xrcs cran-check --project ./demo-pkg
xrcs desktop --project ./demo-pkg --dry-run
```
