//! `xr-code-studio` unified CLI (0% `libR`, MIT) backed by `StudioHarness` (`strands-rs`).

mod desktop;

use std::fs;
use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::{Arc, Mutex};

use anyhow::bail;
use clap::{Parser, Subcommand, ValueEnum};
use serde_json::json;
use xrcs_core::StudioEngine;
use xrcs_core::packager::run_cran_check_gate;
use xrcs_core::plots::svg_to_terminal_preview;
use xrcs_core::project::resolve_project_input;
use xrcs_daemon::serve_localhost;
use xrcs_harness::StudioHarness;
use xrcs_harness::hitl::HitlMode;
use xrcs_harness::ledger::ScientificAuditLedger;
use xrcs_harness::sandbox::AgentWorktreePool;
use xrcs_protocol::{AiProviderProfile, ComponentId, IntentModality, IntentRequest, ProviderKind};
use xrcs_tui::{render_dashboard_snapshot, run_interactive_tui};

#[derive(Debug, Parser)]
#[command(
    name = "xrcs",
    version,
    about = "xrcs (xr-code-studio): harness-sdk co-scientist & 4-quadrant workbench for Extended R (xr)"
)]
struct Cli {
    #[command(subcommand)]
    command: Commands,
}

#[derive(Debug, Clone, Copy, ValueEnum)]
enum CliProviderKind {
    Cli,
    Offline,
    Local,
    Paid,
}

#[derive(Debug, Clone, Copy, ValueEnum)]
enum CliHitlMode {
    Disabled,
    Stdio,
    Approve,
    Deny,
}

#[derive(Debug, Subcommand)]
enum WorktreeSubcommand {
    Create {
        #[arg(long, default_value = ".")]
        project: PathBuf,
        agent_id: String,
    },
    List {
        #[arg(long, default_value = ".")]
        project: PathBuf,
    },
    Run {
        #[arg(long, default_value = ".")]
        project: PathBuf,
        agent_id: String,
        prompt: String,
        #[arg(long)]
        voice: bool,
    },
    Diff {
        #[arg(long, default_value = ".")]
        project: PathBuf,
        agent_id: String,
    },
    Promote {
        #[arg(long, default_value = ".")]
        project: PathBuf,
        agent_id: String,
    },
    Remove {
        #[arg(long, default_value = ".")]
        project: PathBuf,
        agent_id: String,
    },
}

#[derive(Debug, Subcommand)]
enum AuditSubcommand {
    /// Verify SHA-256 hash-chain integrity of .xr-harness/audit_ledger.jsonl
    Verify {
        #[arg(long, default_value = ".")]
        project: PathBuf,
    },
    /// Print audit ledger entries as JSON
    Log {
        #[arg(long, default_value = ".")]
        project: PathBuf,
    },
    /// Export Markdown scientific provenance report
    Export {
        #[arg(long, default_value = ".")]
        project: PathBuf,
        #[arg(long)]
        out: Option<PathBuf>,
    },
}

#[derive(Debug, Subcommand)]
enum Commands {
    /// Create a ready-to-test demo .xr project with DataFrame schemas and xr.lock
    InitDemo { dir: PathBuf },
    /// Show static check, DataFrame schemas, and AI component bindings
    Status {
        #[arg(long, default_value = ".")]
        project: PathBuf,
        #[arg(long)]
        json: bool,
    },
    /// Bind a local or paid US AI provider to a UI component (or 'all')
    BindAi {
        #[arg(long, default_value = ".")]
        project: PathBuf,
        #[arg(long)]
        component: String,
        #[arg(long, value_enum)]
        kind: CliProviderKind,
        #[arg(long)]
        model: String,
        #[arg(long)]
        endpoint: Option<String>,
        #[arg(long)]
        api_key_env: Option<String>,
    },
    /// Invoke the strands-rs co-scientist agent loop with SHA-256 audit tracing
    Agent {
        #[arg(long, default_value = ".")]
        project: PathBuf,
        #[arg(long, default_value = "cli-session")]
        session: String,
        #[arg(long)]
        voice: bool,
        #[arg(long)]
        json: bool,
        prompt: String,
    },
    /// Inspect, verify, or export the SHA-256 Human <-> AI audit ledger
    Audit {
        #[command(subcommand)]
        action: AuditSubcommand,
    },
    /// Plan or execute a text or voice-transcript command across components
    Intent {
        #[arg(long, default_value = ".")]
        project: PathBuf,
        utterance: String,
        #[arg(long)]
        voice: bool,
        #[arg(long)]
        execute: bool,
        #[arg(long, value_enum, default_value_t = CliHitlMode::Disabled)]
        hitl: CliHitlMode,
    },
    /// Verify xr.lock, check .xr files, and transpile/build CRAN package (traced in audit ledger)
    Package {
        #[arg(long, default_value = ".")]
        project: PathBuf,
        #[arg(long)]
        tarball: bool,
    },
    /// Execute a '# %%' cell (or 'all') in persistent out-of-process xr-worker
    RunCell {
        #[arg(long, default_value = ".")]
        project: PathBuf,
        #[arg(long, default_value = "all")]
        cell: String,
    },
    /// Launch the ratatui terminal cockpit (or print a deterministic snapshot)
    Tui {
        #[arg(long, default_value = ".")]
        project: PathBuf,
        #[arg(long)]
        snapshot: bool,
    },
    /// Serve the Web Studio strictly on 127.0.0.1:<port>
    Serve {
        #[arg(long, default_value = ".")]
        project: PathBuf,
        #[arg(long, default_value_t = 7878)]
        port: u16,
    },
    /// Launch the deny.toml-compliant Desktop Shell (127.0.0.1 chromeless window)
    Desktop {
        #[arg(long, default_value = ".")]
        project: PathBuf,
        #[arg(long, default_value = "127.0.0.1")]
        host: String,
        #[arg(long, default_value_t = 0)]
        port: u16,
        #[arg(long)]
        install_desktop_entry: bool,
        #[arg(long)]
        desktop_dir: Option<PathBuf>,
        #[arg(long)]
        dry_run: bool,
    },
    /// View a paginated DataFrame or Matrix slice (<= 500 rows) from xr-worker
    ViewData {
        #[arg(long, default_value = ".")]
        project: PathBuf,
        binding: String,
        #[arg(long, default_value_t = 0)]
        offset: usize,
        #[arg(long, default_value_t = 50)]
        limit: usize,
    },
    /// Export or verify .xr-provenance.json (xr.provenance.v1)
    Provenance {
        #[arg(long, default_value = ".")]
        project: PathBuf,
        #[arg(long)]
        verify: bool,
    },
    /// Show captured SVG plots with ASCII terminal preview fallback
    Plots {
        #[arg(long, default_value = ".")]
        project: PathBuf,
    },
    /// Run multi-file xr check + R CMD build + R CMD check --as-cran --no-manual
    CranCheck {
        #[arg(long, default_value = ".")]
        project: PathBuf,
    },
    /// Manage isolated multi-agent git worktree sandboxes
    Worktree {
        #[command(subcommand)]
        action: WorktreeSubcommand,
    },
}

fn main() -> ExitCode {
    match run() {
        Ok(code) => code,
        Err(err) => {
            eprintln!("xrcs error: {err:#}");
            ExitCode::FAILURE
        }
    }
}

fn run() -> anyhow::Result<ExitCode> {
    let cli = Cli::parse();
    match cli.command {
        Commands::InitDemo { dir } => {
            let engine = StudioEngine::init_demo(&dir)?;
            println!(
                "Initialized xr-code-studio demo project at {} (active: {})",
                engine.project_root.display(),
                engine.active_file.display()
            );
            Ok(ExitCode::SUCCESS)
        }
        Commands::Status { project, json } => {
            let engine = StudioEngine::open_or_init_interactive(&project)?;
            let view = engine.state_view();
            if json {
                println!("{}", serde_json::to_string_pretty(&view)?);
            } else {
                let ai_engine = view.active_ai.endpoint.as_deref().unwrap_or("offline");
                println!(
                    "Active AI Model: {} [{:?}: {} / {}]",
                    view.active_ai.label, view.active_ai.kind, ai_engine, view.active_ai.model
                );
                println!(
                    "Project: {} | Active: {} | {} µs | {} diag(s) | {} DataFrame(s)",
                    view.project_root,
                    view.active_file,
                    view.timings.total_us,
                    view.diagnostics.len(),
                    view.dataframes.len()
                );
                for df in &view.dataframes {
                    let cols = df
                        .columns
                        .iter()
                        .map(|(k, v)| format!("{k}: {v}"))
                        .collect::<Vec<_>>()
                        .join(", ");
                    println!("  DataFrame `{}` -> {{ {} }}", df.binding, cols);
                }
                for comp in &view.components {
                    println!(
                        "  - {:14} | {:24} | {} / {} ({})",
                        comp.id.as_str(),
                        comp.title,
                        comp.ai_binding.endpoint.as_deref().unwrap_or("offline"),
                        comp.ai_binding.model,
                        comp.summary
                    );
                }
            }
            Ok(ExitCode::SUCCESS)
        }
        Commands::BindAi {
            project,
            component,
            kind,
            model,
            endpoint,
            api_key_env,
        } => {
            let mut engine = StudioEngine::open_or_init_interactive(&project)?;
            let mapped_kind = match kind {
                CliProviderKind::Cli => ProviderKind::AuthenticatedCli,
                CliProviderKind::Offline => ProviderKind::DeterministicOffline,
                CliProviderKind::Local => ProviderKind::LocalOpenAiCompatible,
                CliProviderKind::Paid => ProviderKind::PaidCloudUs,
            };
            let resolved_endpoint = match (mapped_kind, endpoint) {
                (ProviderKind::AuthenticatedCli, None) => Some("agy".to_string()),
                (_, ep) => ep,
            };
            let profile = AiProviderProfile {
                id: format!("cli-{component}"),
                label: format!("{kind:?}:{model}"),
                kind: mapped_kind,
                endpoint: resolved_endpoint,
                model,
                api_key_env,
            };
            if component.eq_ignore_ascii_case("all") {
                engine.bind_ai_all(profile)?;
                println!(
                    "Bound AI provider to all 6 components (persisted in .xr-harness/studio_config.json)"
                );
            } else if let Some(id) = ComponentId::parse_id(&component) {
                engine.bind_ai(id, profile)?;
                println!(
                    "Bound AI provider to {} (persisted in .xr-harness/studio_config.json)",
                    id.as_str()
                );
            } else {
                bail!("unknown component '{component}'");
            }
            Ok(ExitCode::SUCCESS)
        }
        Commands::Agent {
            project,
            session,
            voice,
            json,
            prompt,
        } => {
            let engine = Arc::new(Mutex::new(StudioEngine::open_or_init_interactive(
                &project,
            )?));
            {
                let guard = engine.lock().expect("engine mutex");
                let view = guard.state_view();
                let eng = view.active_ai.endpoint.as_deref().unwrap_or("offline");
                eprintln!(
                    "[xrcs] Modelo activo: {} ({} / {})",
                    view.active_ai.label, eng, view.active_ai.model
                );
            }
            let harness = StudioHarness::new(engine, session);
            let modality = if voice {
                IntentModality::VoiceTranscript
            } else {
                IntentModality::TextPrompt
            };
            let rt = tokio::runtime::Runtime::new()?;
            let receipt = rt.block_on(harness.invoke_coscientist(&prompt, modality, None))?;
            if json {
                println!("{}", serde_json::to_string_pretty(&receipt)?);
            } else {
                let eng = receipt.provider.endpoint.as_deref().unwrap_or("offline");
                println!(
                    "Modelo: {} ({} / {}) | Sesión: {}",
                    receipt.provider.label, eng, receipt.provider.model, receipt.session_id
                );
                println!("Respuesta:\n{}\n", receipt.reply);
                if !receipt.executed_entries.is_empty() {
                    println!("Acciones ejecutadas ({}):", receipt.executed_entries.len());
                    for entry in &receipt.executed_entries {
                        println!(
                            "  [seq {}] {} ({}) -> {}",
                            entry.seq,
                            entry.tool_name,
                            if entry.ok { "ok" } else { "err" },
                            entry.result_summary
                        );
                    }
                }
                println!(
                    "Audit SHA-256: {} ({} eventos · head {})",
                    if receipt.verification.valid {
                        "VERIFIED"
                    } else {
                        "TAMPERED"
                    },
                    receipt.verification.entries_checked,
                    &receipt.verification.head_sha256
                        [..12.min(receipt.verification.head_sha256.len())]
                );
            }
            Ok(ExitCode::SUCCESS)
        }
        Commands::Audit { action } => match action {
            AuditSubcommand::Verify { project } => {
                let (root, _) = resolve_project_input(&project);
                let ledger = ScientificAuditLedger::new(&root);
                let report = ledger.verify_chain()?;
                println!("{}", serde_json::to_string_pretty(&report)?);
                if report.valid {
                    Ok(ExitCode::SUCCESS)
                } else {
                    Ok(ExitCode::from(1))
                }
            }
            AuditSubcommand::Log { project } => {
                let (root, _) = resolve_project_input(&project);
                let ledger = ScientificAuditLedger::new(&root);
                let entries = ledger.read_entries()?;
                println!("{}", serde_json::to_string_pretty(&entries)?);
                Ok(ExitCode::SUCCESS)
            }
            AuditSubcommand::Export { project, out } => {
                let (root, _) = resolve_project_input(&project);
                let ledger = ScientificAuditLedger::new(&root);
                let md = ledger.export_provenance_markdown(&root)?;
                if let Some(path) = out {
                    fs::write(&path, &md)?;
                    println!("Exported audit provenance to {}", path.display());
                } else {
                    print!("{md}");
                }
                Ok(ExitCode::SUCCESS)
            }
        },
        Commands::Intent {
            project,
            utterance,
            voice,
            execute,
            hitl,
        } => {
            let modality = if voice {
                IntentModality::VoiceTranscript
            } else {
                IntentModality::TextPrompt
            };
            if execute {
                let engine = Arc::new(Mutex::new(StudioEngine::open_or_init(&project)?));
                let harness = StudioHarness::new(engine, "cli-intent-session");
                let mode = match hitl {
                    CliHitlMode::Disabled => HitlMode::Disabled,
                    CliHitlMode::Stdio => HitlMode::Stdio,
                    CliHitlMode::Approve => HitlMode::AutoApproveAudited,
                    CliHitlMode::Deny => HitlMode::AutoDenyAudited,
                };
                harness.hitl.set_mode(mode);
                let rt = tokio::runtime::Runtime::new()?;
                let receipt =
                    rt.block_on(harness.invoke_coscientist(&utterance, modality, None))?;
                println!("{}", serde_json::to_string_pretty(&receipt)?);
            } else {
                let mut engine = StudioEngine::open_or_init(&project)?;
                let receipt = engine.handle_intent(IntentRequest {
                    modality,
                    utterance,
                    target_component: None,
                    execute: false,
                })?;
                println!("{}", serde_json::to_string_pretty(&receipt)?);
            }
            Ok(ExitCode::SUCCESS)
        }
        Commands::Package { project, tarball } => {
            let engine = Arc::new(Mutex::new(StudioEngine::open_or_init(&project)?));
            let harness = StudioHarness::new(Arc::clone(&engine), "cli-package-session");
            let rt = tokio::runtime::Runtime::new()?;
            let _entry = rt.block_on(harness.invoke_human_tool(
                "packager_build_cran",
                json!({ "tarball": tarball }),
                "cli",
            ))?;
            let guard = engine.lock().expect("engine mutex");
            println!(
                "{}",
                serde_json::to_string_pretty(&guard.last_package_report)?
            );
            Ok(ExitCode::SUCCESS)
        }
        Commands::RunCell { project, cell } => {
            let engine = Arc::new(Mutex::new(StudioEngine::open_or_init(&project)?));
            let harness = StudioHarness::new(Arc::clone(&engine), "cli-worker-session");
            let rt = tokio::runtime::Runtime::new()?;
            let entry = rt.block_on(harness.invoke_human_tool(
                "worker_run_cell",
                json!({ "cell_id": cell }),
                "cli",
            ))?;
            println!("{}", serde_json::to_string_pretty(&entry)?);
            Ok(ExitCode::SUCCESS)
        }
        Commands::Tui { project, snapshot } => {
            let engine = StudioEngine::open_or_init_interactive(&project)?;
            if snapshot {
                let text = render_dashboard_snapshot(&engine, 120, 32)?;
                print!("{text}");
            } else {
                run_interactive_tui(Arc::new(Mutex::new(engine)))?;
            }
            Ok(ExitCode::SUCCESS)
        }
        Commands::Serve { project, port } => {
            let engine = StudioEngine::open_or_init_interactive(&project)?;
            let rt = tokio::runtime::Runtime::new()?;
            rt.block_on(serve_localhost(engine, port))?;
            Ok(ExitCode::SUCCESS)
        }
        Commands::Desktop {
            project,
            host,
            port,
            install_desktop_entry,
            desktop_dir,
            dry_run,
        } => {
            desktop::run_desktop(desktop::DesktopArgs {
                project,
                host,
                port,
                install_desktop_entry,
                desktop_dir,
                dry_run,
            })?;
            Ok(ExitCode::SUCCESS)
        }
        Commands::ViewData {
            project,
            binding,
            offset,
            limit,
        } => {
            let mut engine = StudioEngine::open_or_init(&project)?;
            let page = engine.view_dataframe_page(&binding, offset, limit)?;
            println!("{}", serde_json::to_string_pretty(&page)?);
            Ok(ExitCode::SUCCESS)
        }
        Commands::Provenance { project, verify } => {
            let mut engine = StudioEngine::open_or_init(&project)?;
            let (root, _) = resolve_project_input(&project);
            let ledger = ScientificAuditLedger::new(&root);
            let chain = ledger.verify_chain()?;
            if verify {
                let mut report = engine.verify_provenance(Some(&chain.head_sha256))?;
                if !chain.valid {
                    report.valid = false;
                    report.audit_head_matches = false;
                }
                println!("{}", serde_json::to_string_pretty(&report)?);
                if report.valid {
                    Ok(ExitCode::SUCCESS)
                } else {
                    Ok(ExitCode::from(1))
                }
            } else {
                anyhow::ensure!(
                    chain.valid,
                    "refusing provenance export: audit ledger tampered"
                );
                let manifest = engine.export_provenance(&chain.head_sha256)?;
                println!("{}", serde_json::to_string_pretty(&manifest)?);
                Ok(ExitCode::SUCCESS)
            }
        }
        Commands::Plots { project } => {
            let engine = StudioEngine::open_or_init(&project)?;
            println!(
                "Plots in {}: {} SVG artifact(s)",
                engine.project_root.display(),
                engine.plots.len()
            );
            if let Some(last) = engine.plots.last() {
                println!(
                    "Latest Plot #{} ({}):\n{}",
                    last.id,
                    last.file_path,
                    svg_to_terminal_preview(&last.svg, 64, 14)
                );
            }
            Ok(ExitCode::SUCCESS)
        }
        Commands::CranCheck { project } => {
            let (root, _) = resolve_project_input(&project);
            let rep = run_cran_check_gate(&root)?;
            println!("{}", serde_json::to_string_pretty(&rep)?);
            if rep.passed_zero_errors_warnings {
                Ok(ExitCode::SUCCESS)
            } else {
                Ok(ExitCode::from(1))
            }
        }
        Commands::Worktree { action } => handle_worktree_cli(action),
    }
}

fn handle_worktree_cli(action: WorktreeSubcommand) -> anyhow::Result<ExitCode> {
    let project = match &action {
        WorktreeSubcommand::Create { project, .. }
        | WorktreeSubcommand::List { project }
        | WorktreeSubcommand::Run { project, .. }
        | WorktreeSubcommand::Diff { project, .. }
        | WorktreeSubcommand::Promote { project, .. }
        | WorktreeSubcommand::Remove { project, .. } => project.clone(),
    };
    let engine = Arc::new(Mutex::new(StudioEngine::open_or_init(&project)?));
    let harness = StudioHarness::new(Arc::clone(&engine), "cli-worktree-session");
    let pool = AgentWorktreePool::new(engine, harness.ledger, harness.hitl, "cli-worktree-session");
    match action {
        WorktreeSubcommand::Create { agent_id, .. } => {
            println!(
                "{}",
                serde_json::to_string_pretty(&pool.create_sandbox(&agent_id)?)?
            );
        }
        WorktreeSubcommand::List { .. } => {
            println!("{}", serde_json::to_string_pretty(&pool.list_sandboxes()?)?);
        }
        WorktreeSubcommand::Run {
            agent_id,
            prompt,
            voice,
            ..
        } => {
            let mod_kind = if voice {
                IntentModality::VoiceTranscript
            } else {
                IntentModality::TextPrompt
            };
            let rt = tokio::runtime::Runtime::new()?;
            let rep = rt.block_on(pool.run_agent_in_sandbox(&agent_id, &prompt, mod_kind, None))?;
            println!("{}", serde_json::to_string_pretty(&rep)?);
        }
        WorktreeSubcommand::Diff { agent_id, .. } => {
            println!(
                "{}",
                serde_json::to_string_pretty(&pool.diff_sandbox(&agent_id)?)?
            );
        }
        WorktreeSubcommand::Promote { agent_id, .. } => {
            println!(
                "{}",
                serde_json::to_string_pretty(&pool.promote_sandbox(&agent_id)?)?
            );
        }
        WorktreeSubcommand::Remove { agent_id, .. } => {
            pool.remove_sandbox(&agent_id)?;
            println!("{{\"removed\":\"{agent_id}\"}}");
        }
    }
    Ok(ExitCode::SUCCESS)
}
