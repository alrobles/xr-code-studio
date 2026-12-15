//! Stylesheet for the 4-quadrant localhost `xr-code-studio` Web Workbench.

pub const UI_CSS: &str = r#"
    :root {
      --bg: #0b1116; --panel: #121b22; --border: #243442;
      --text: #e6edf3; --muted: #8b9eb0; --accent: #2dd4bf;
      --warn: #f59e0b; --err: #f87171; --ok: #34d399;
      --ui-font: 15px; --ctrl-font: 14px; --sub-font: 13.5px; --badge-font: 12.5px;
      --h3-font: 16.5px; --brand-font: 18px;
      --code-font: 16px; --code-lh: 25px; --mono-font: 14.5px;
    }
    * { box-sizing: border-box; }
    body { margin: 0; font-family: ui-sans-serif, system-ui, sans-serif; font-size: var(--ui-font); background: var(--bg); color: var(--text); }
    header { display: flex; justify-content: space-between; align-items: center; padding: 10px 16px; border-bottom: 1px solid var(--border); background: #0e161d; gap: 10px; flex-wrap: wrap; }
    .brand { font-weight: 700; font-size: var(--brand-font); letter-spacing: .4px; color: var(--accent); }
    .sub { color: var(--muted); font-size: var(--sub-font); }
    .model-pill { background: #134e4a; color: #5eead4; border: 1px solid var(--accent); border-radius: 999px; padding: 4px 10px; font-size: var(--ctrl-font); font-weight: 600; }
    .proj-pill { background: #1e293b; color: #93c5fd; border: 1px solid #38bdf8; border-radius: 999px; padding: 4px 10px; font-size: var(--ctrl-font); font-weight: 600; }
    input, select, textarea, button { background: #0d151b; color: var(--text); border: 1px solid var(--border); border-radius: 6px; padding: 6px 10px; font-size: var(--ctrl-font); }
    button { cursor: pointer; font-weight: 600; }
    button.primary { background: #115e59; border-color: var(--accent); }
    button.warn { background: #78350f; border-color: var(--warn); }
    button.danger { background: #7f1d1d; border-color: var(--err); color: #fecaca; }
    button.danger.busy { box-shadow: 0 0 0 2px rgba(248, 113, 113, 0.45); }
    button.tab { background: #0e161d; border-color: var(--border); color: var(--muted); }
    button.tab.active { background: #164e63; border-color: var(--accent); color: var(--text); }
    .workbench { display: grid; grid-template-columns: 1.15fr 1fr; gap: 12px; padding: 12px 16px; }
    .panel { background: var(--panel); border: 1px solid var(--border); border-radius: 8px; padding: 12px; display: flex; flex-direction: column; gap: 8px; min-height: 400px; }
    .panel-head { display: flex; justify-content: space-between; align-items: center; gap: 8px; flex-wrap: wrap; }
    .panel-head h3 { margin: 0; font-size: var(--h3-font); color: var(--text); }
    .row { display: flex; gap: 6px; align-items: center; flex-wrap: wrap; }
    .grow { flex: 1; min-width: 180px; }
    .buf-tabs { display: flex; gap: 6px; align-items: center; flex-wrap: wrap; border-bottom: 1px solid var(--border); padding-bottom: 6px; }
    .buf-tab { display: inline-flex; align-items: center; gap: 6px; padding: 4px 10px; border-radius: 6px; background: #0d151b; border: 1px solid var(--border); color: var(--muted); font-size: var(--ctrl-font); cursor: pointer; }
    .buf-tab.active { background: #164e63; border-color: var(--accent); color: var(--text); }
    .buf-tab .x-close { color: var(--muted); font-weight: 700; padding: 0 2px; }
    .buf-tab .x-close:hover { color: var(--err); }
    textarea { width: 100%; flex: 1; min-height: 240px; font-family: ui-monospace, SFMono-Regular, Menlo, monospace; line-height: 1.5; }
    .code-shell { display: flex; flex: 1; min-height: 280px; background: #091015; border: 1px solid var(--border); border-radius: 6px; overflow: hidden; }
    .code-shell { display: flex; flex: 1; min-height: 280px; border: 1px solid var(--border); border-radius: 6px; background: #091015; overflow: hidden; }
    .cm6-host { flex: 1; min-height: 280px; height: 100%; overflow: auto; }
    .cm6-host .cm-editor { height: 100%; min-height: 280px; background: #091015; color: var(--text); font-family: ui-monospace, SFMono-Regular, Menlo, monospace; font-size: var(--code-font); line-height: var(--code-lh); }
    .cm6-host .cm-gutters { background: #0b1319; border-right: 1px solid var(--border); color: #4b6175; }
    .line-gutter .lg-err { color: var(--err); font-weight: 700; }
    .line-gutter .lg-warn { color: var(--warn); font-weight: 700; }
    .code-stage { position: relative; flex: 1; overflow: hidden; min-height: 280px; }
    .code-layer { position: absolute; inset: 0; margin: 0; padding: 10px 12px; font-family: ui-monospace, SFMono-Regular, Menlo, monospace; font-size: var(--code-font); line-height: var(--code-lh); letter-spacing: 0; tab-size: 2; white-space: pre; border: 0; width: 100%; height: 100%; overflow: auto; }
    .code-hl { pointer-events: none; color: var(--text); z-index: 1; }
    .code-input { background: transparent; color: transparent; caret-color: var(--accent); resize: none; outline: none; z-index: 2; min-height: 0; }
    .code-input::selection { background: rgba(45, 212, 191, 0.25); }
    .tok-cell { color: #2dd4bf; font-weight: 700; background: #0f292e; border-radius: 3px; }
    .tok-com { color: #64748b; font-style: italic; }
    .tok-kw { color: #c084fc; font-weight: 600; }
    .tok-lit { color: #fbbf24; font-weight: 600; }
    .tok-ty { color: #38bdf8; font-weight: 600; }
    .tok-op { color: #34d399; font-weight: 700; }
    .tok-fn { color: #93c5fd; }
    .tok-str { color: #a3e635; }
    .tok-num { color: #fb923c; }
    pre { margin: 0; white-space: pre-wrap; font-family: ui-monospace, monospace; font-size: var(--mono-font); line-height: 1.5; color: var(--muted); }
    .console { background: #091015; border: 1px solid var(--border); border-radius: 6px; padding: 10px; color: #cbd5e1; max-height: 230px; overflow: auto; flex: 1; }
    .plot-stage { background: #ffffff; border: 1px solid var(--border); border-radius: 6px; min-height: 240px; display: flex; align-items: center; justify-content: center; overflow: hidden; padding: 6px; }
    .plot-stage svg { max-width: 100%; max-height: 270px; height: auto; }
    .data-wrap { max-height: 270px; overflow: auto; border: 1px solid var(--border); border-radius: 6px; background: #091015; }
    table.data-table { width: 100%; border-collapse: collapse; font-family: ui-monospace, monospace; font-size: var(--mono-font); }
    table.data-table th, table.data-table td { padding: 5px 9px; border-bottom: 1px solid #1b2834; border-right: 1px solid #1b2834; text-align: left; white-space: nowrap; }
    table.data-table th { position: sticky; top: 0; background: #0e1821; color: #93c5fd; z-index: 1; }
    .cards { display: grid; grid-template-columns: repeat(auto-fill, minmax(220px, 1fr)); gap: 8px; max-height: 240px; overflow: auto; }
    .card { background: #0e161d; border: 1px solid var(--border); border-radius: 6px; padding: 8px; display: flex; flex-direction: column; gap: 4px; }
    .badge { font-size: var(--badge-font); padding: 2px 7px; border-radius: 4px; background: #164e63; color: var(--accent); }
    .hidden { display: none !important; }
    @media (max-width: 980px) { .workbench { grid-template-columns: 1fr; } }
"#;
