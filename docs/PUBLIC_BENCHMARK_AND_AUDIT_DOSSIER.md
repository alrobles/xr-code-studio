# `xr-code-studio` (`xrcs`) v0.1.0 — Public Benchmark & Audit Dossier (`alrobles Factory`)

- **Release Version:** `v0.1.0` (`MIT`, `ADR-003` & `ADR-004`: `0% libR`)
- **Public Target:** `https://github.com/alrobles/xr-code-studio`
- **Core Stack:** `alrobles/harness-sdk` (`strands-rs`) + `alrobles/xr` (`v0.1.0`)

## 1. Multi-Agent Audit & Remediation Lineage
1. **Milestone M4 (Round 3 DiDAL `f100ac4e2543`, 9 seats across 4 KU nodes):** `79.07 ± 5.13 / 100`, followed by complete P0/P1 remediation (`SLICE` SIGINT, contravariant `TypedFormula`, atomic post-ledger provenance, RMW DAG, loopback/XSS/anti-symlink guards) and merge to `main`.
2. **Milestone M5 (Round 1 DiDAL `09d9ae8ab423`, 9 seats across 4 KU nodes):** `68.54 ± 4.59 / 100`, catching and closing all P0/P1 findings (`xr.lock` CRAN name validation + `tree_sha256`, `0555` CAS dir audit, multiline `NAMESPACE`/`exportPattern`, `stt.rs` `curl --form-string` + stdin Bearer + endpoint/env allowlist, fail-closed `ScientificAuditLedger`, `00check.log` strict `Status:` parsing, worktree deletion pruning, and UI `#pkgReport` preservation) before merging to `main`.
3. **Milestone M6 (`v0.1.0`, Gate G6):** Verified `cargo deny check licenses bans`, `cargo clippy --workspace --all-targets -- -D warnings`, `<= 800 LOC` across all `.rs` files, `0% libR` (`nm -D`), `xrcs desktop --dry-run` (`ADR-004` chromeless loopback shell), and end-to-end validation on `alrobles/xsdm` and `alrobles/xnicher`.

## 2. Reproducible `--release` Benchmarks (`hyperfine --warmup 3`)

| Command | Runs | Wall Time (`mean ± σ`) | Min … Max | RSS Memory | Result |
|---|---:|---:|---:|---:|---|
| `xr check bench250.xr` (250 LOC) | 599 | `5.1 ± 1.0 ms` | `3.2 … 9.0 ms` | `6.4 ± 0.1 MiB` | `0` errors |
| `xr check xsdm` | 55 | `53.3 ± 1.8 ms` | `50.0 … 57.9 ms` | `10.9 ± 0.2 MiB` | `0` errors (`48` warnings) |
| `xr check xnicher` | 27 | `110.6 ± 2.5 ms` | `107.2 … 117.5 ms` | `12.7 ± 0.2 MiB` | `0` errors (`51` warnings) |
| `xrcs status --project xsdm --json` | 540 | `5.1 ± 0.9 ms` | `3.2 … 7.6 ms` | `10.2 ± 0.2 MiB` | `0` errors |

## 3. Desktop Shell (`xrcs desktop`) & Security Guarantees
- **Zero-LGPL / Zero-`libloading` (`ADR-004`):** `xrcs desktop --dry-run` binds strictly to `127.0.0.1:<ephemeral>` (`HTTP/1.1 200 OK`, `shell_mode: "chromeless-app"`, `deny_toml_compliant: true`, `zero_libr: true`) and clears non-GUI env vars before launching the browser.
- **Reproducible Release Artifacts:** Built via `./scripts/package-release.sh` with `--sort=name --mtime` + `gzip -n` and verified `SHA256SUMS.txt`.
