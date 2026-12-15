//! Terminal UI cockpit (`ratatui`) for SSH / `kuhpc` sessions and deterministic
//! `TestBackend` snapshot rendering.

use std::io;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use crossterm::event::{self, Event, KeyCode, KeyModifiers};
use crossterm::execute;
use crossterm::terminal::{
    EnterAlternateScreen, LeaveAlternateScreen, disable_raw_mode, enable_raw_mode,
};
use ratatui::Terminal;
use ratatui::backend::{CrosstermBackend, TestBackend};
use ratatui::layout::{Constraint, Direction, Layout};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Borders, Paragraph, Wrap};
use serde_json::json;
use xrcs_core::{StudioEngine, StudioStateView};
use xrcs_harness::StudioHarness;
use xrcs_harness::ledger::ScientificAuditLedger;
use xrcs_protocol::{IntentModality, ProviderKind};

/// Renders the 6-component `xr-code-studio` cockpit deterministically into a string
/// using `ratatui::backend::TestBackend` (for SSH snapshots and automated tests).
pub fn render_dashboard_snapshot(
    engine: &StudioEngine,
    width: u16,
    height: u16,
) -> anyhow::Result<String> {
    let backend = TestBackend::new(width, height);
    let mut terminal = Terminal::new(backend)?;
    let state = engine.state_view();
    terminal.draw(|frame| draw_ui(frame, &state, "Snapshot ready (q=quit, p=package CRAN)"))?;
    let buf = terminal.backend().buffer();
    let mut out = String::new();
    for y in 0..buf.area.height {
        let mut line = String::new();
        for x in 0..buf.area.width {
            line.push_str(buf[(x, y)].symbol());
        }
        out.push_str(line.trim_end());
        out.push('\n');
    }
    Ok(out)
}

/// Launches the interactive TUI loop over the current terminal, routing
/// `[r]`, `[f]`, `[p]`, and `[a]` AI prompts through `StudioHarness` so every
/// action is sealed in `.xr-harness/audit_ledger.jsonl`.
pub fn run_interactive_tui(engine: Arc<Mutex<StudioEngine>>) -> anyhow::Result<()> {
    let harness = StudioHarness::new(Arc::clone(&engine), "tui-session");
    let rt = tokio::runtime::Runtime::new()?;

    enable_raw_mode()?;
    let mut stdout = io::stdout();
    execute!(stdout, EnterAlternateScreen)?;
    let backend = CrosstermBackend::new(stdout);
    let mut terminal = Terminal::new(backend)?;

    let default_hint =
        "Keys: [q] quit  [a] ask AI  [r] run cells  [f] format  [p] CRAN package  [c] check";
    let mut status_msg = String::from(default_hint);
    let mut prompt_mode = false;
    let mut prompt_buf = String::new();

    let res = (|| -> anyhow::Result<()> {
        loop {
            let state = {
                let guard = engine.lock().expect("engine mutex");
                guard.state_view()
            };
            let footer_text = if prompt_mode {
                format!(
                    "AI Prompt ({}): {prompt_buf}_  [Enter=run, Esc=cancel]",
                    state.active_ai.model
                )
            } else {
                status_msg.clone()
            };
            terminal.draw(|frame| draw_ui(frame, &state, &footer_text))?;
            if event::poll(Duration::from_millis(200))?
                && let Event::Key(key) = event::read()?
            {
                if prompt_mode {
                    match key.code {
                        KeyCode::Esc => {
                            prompt_mode = false;
                            prompt_buf.clear();
                            status_msg = String::from(default_hint);
                        }
                        KeyCode::Enter => {
                            let prompt = prompt_buf.trim().to_string();
                            prompt_mode = false;
                            prompt_buf.clear();
                            if !prompt.is_empty() {
                                match rt.block_on(harness.invoke_coscientist(
                                    &prompt,
                                    IntentModality::TextPrompt,
                                    None,
                                )) {
                                    Ok(rec) => {
                                        status_msg = format!(
                                            "[{}] {}",
                                            rec.provider.model,
                                            rec.reply.lines().next().unwrap_or("done")
                                        );
                                    }
                                    Err(e) => status_msg = format!("AI error: {e}"),
                                }
                            }
                        }
                        KeyCode::Backspace => {
                            prompt_buf.pop();
                        }
                        KeyCode::Char('-') if key.modifiers.contains(KeyModifiers::ALT) => {
                            prompt_buf.push_str(" <- ");
                        }
                        KeyCode::Char('m' | 'M') if key.modifiers.contains(KeyModifiers::ALT) => {
                            prompt_buf.push_str(" |> ");
                        }
                        KeyCode::Char(c) => {
                            prompt_buf.push(c);
                        }
                        _ => {}
                    }
                    continue;
                }

                match key.code {
                    KeyCode::Char('q') => break,
                    KeyCode::Char('a') => {
                        prompt_mode = true;
                        prompt_buf.clear();
                    }
                    KeyCode::Char('r') => {
                        match rt.block_on(harness.invoke_human_tool(
                            "worker_run_cell",
                            json!({ "cell_id": "all" }),
                            "tui",
                        )) {
                            Ok(entry) => {
                                status_msg = format!("Ran all cells (audit seq {})", entry.seq);
                            }
                            Err(e) => status_msg = format!("Worker error: {e}"),
                        }
                    }
                    KeyCode::Char('f') => {
                        match rt.block_on(harness.invoke_human_tool(
                            "editor_format",
                            json!({}),
                            "tui",
                        )) {
                            Ok(entry) => {
                                status_msg = format!("Formatted buffer (audit seq {})", entry.seq);
                            }
                            Err(e) => status_msg = format!("Format error: {e}"),
                        }
                    }
                    KeyCode::Char('p') => {
                        match rt.block_on(harness.invoke_human_tool(
                            "packager_build_cran",
                            json!({ "tarball": false }),
                            "tui",
                        )) {
                            Ok(entry) => {
                                status_msg = format!("CRAN packaged (audit seq {})", entry.seq);
                            }
                            Err(e) => status_msg = format!("Package error: {e}"),
                        }
                    }
                    KeyCode::Char('c') => {
                        status_msg = format!(
                            "Checked: {} diag(s) in {} µs",
                            state.diagnostics.len(),
                            state.timings.total_us
                        );
                    }
                    _ => {}
                }
            }
        }
        Ok(())
    })();

    disable_raw_mode()?;
    execute!(terminal.backend_mut(), LeaveAlternateScreen)?;
    terminal.show_cursor()?;
    res
}

fn draw_ui(frame: &mut ratatui::Frame<'_>, state: &StudioStateView, status_msg: &str) {
    let rows = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(3),
            Constraint::Min(10),
            Constraint::Length(3),
        ])
        .split(frame.area());

    let ai_engine = state.active_ai.endpoint.as_deref().unwrap_or("static");
    let header = Paragraph::new(Line::from(vec![
        Span::styled(
            " xr-code-studio ",
            Style::default()
                .fg(Color::Black)
                .bg(Color::Green)
                .add_modifier(Modifier::BOLD),
        ),
        Span::styled(
            format!("  AI: {} / {} ", ai_engine, state.active_ai.model),
            Style::default()
                .fg(Color::Black)
                .bg(Color::Cyan)
                .add_modifier(Modifier::BOLD),
        ),
        Span::raw(format!(
            "  {}  |  {} µs  |  {} diag(s)  |  0% libR",
            state.active_file,
            state.timings.total_us,
            state.diagnostics.len()
        )),
    ]))
    .block(
        Block::default()
            .borders(Borders::ALL)
            .title("alrobles Factory"),
    );
    frame.render_widget(header, rows[0]);

    let grid_rows = Layout::default()
        .direction(Direction::Vertical)
        .constraints([Constraint::Percentage(50), Constraint::Percentage(50)])
        .split(rows[1]);
    let top_cols = Layout::default()
        .direction(Direction::Horizontal)
        .constraints([
            Constraint::Percentage(34),
            Constraint::Percentage(33),
            Constraint::Percentage(33),
        ])
        .split(grid_rows[0]);
    let bot_cols = Layout::default()
        .direction(Direction::Horizontal)
        .constraints([
            Constraint::Percentage(34),
            Constraint::Percentage(33),
            Constraint::Percentage(33),
        ])
        .split(grid_rows[1]);

    let slots = [
        top_cols[0],
        top_cols[1],
        top_cols[2],
        bot_cols[0],
        bot_cols[1],
        bot_cols[2],
    ];

    for (idx, comp) in state.components.iter().enumerate() {
        if idx >= slots.len() {
            break;
        }
        let badge = match comp.ai_binding.kind {
            ProviderKind::DeterministicOffline => "[OFFLINE]",
            ProviderKind::AuthenticatedCli => "[CLI-US]",
            ProviderKind::LocalOpenAiCompatible => "[LOCAL-AI]",
            ProviderKind::PaidCloudUs => "[PAID-US]",
        };
        let body = format!(
            "AI: {} ({})\n{}\nActions: {}",
            badge,
            comp.ai_binding.model,
            comp.summary,
            comp.actions
                .iter()
                .map(|a| a.action.as_str())
                .collect::<Vec<_>>()
                .join(", ")
        );
        let card = Paragraph::new(body).wrap(Wrap { trim: true }).block(
            Block::default().borders(Borders::ALL).title(format!(
                "{} ({})",
                comp.title,
                comp.id.as_str()
            )),
        );
        frame.render_widget(card, slots[idx]);
    }

    let ledger_status = match ScientificAuditLedger::new(std::path::Path::new(&state.project_root))
        .verify_chain()
    {
        Ok(v) => format!(
            "Harness Ledger: {} events | {} | head {}",
            v.entries_checked,
            if v.valid { "SHA-256 OK" } else { "TAMPERED" },
            &v.head_sha256[..8.min(v.head_sha256.len())]
        ),
        Err(_) => "Harness Ledger: unavailable".to_string(),
    };
    let footer = Paragraph::new(format!("{status_msg}  |  {ledger_status}")).block(
        Block::default()
            .borders(Borders::ALL)
            .title("Voice/Intent & Harness-SDK Audit (xrcs-harness)"),
    );
    frame.render_widget(footer, rows[2]);
}
