//! Self-contained 4-quadrant localhost Web Studio HTML shell for `xr-code-studio`
//! (clean-room `alrobles Factory` dark-scientific workbench; zero RStudio trade dress).

use crate::ui_script::UI_JS;
use crate::ui_style::UI_CSS;

#[must_use]
pub fn render_index_html(session_token: &str) -> String {
    let combined_js = format!(
        "(() => {{\n{}\n{}\n{}\n}})();",
        crate::ui_editor_js::UI_EDITOR_JS,
        UI_JS,
        crate::ui_m5_js::UI_M5_JS
    );
    INDEX_TEMPLATE
        .replace("__UI_CSS__", UI_CSS)
        .replace("__UI_JS__", &combined_js)
        .replace("__XRCS_TOKEN__", session_token)
}

const INDEX_TEMPLATE: &str = r#"<!doctype html>
<html lang="en">
<head>
  <meta charset="utf-8" />
  <meta name="viewport" content="width=device-width,initial-scale=1" />
  <title>xr-code-studio · alrobles Factory</title>
  <style>__UI_CSS__</style>
</head>
<body>
  <header>
    <div>
      <span class="brand">xr-code-studio</span>
      <span class="sub"> · alrobles Factory · 4-Quadrant Workbench (0% libR · 127.0.0.1)</span>
    </div>
    <div class="row">
      <span id="projPill" class="proj-pill">📁 project.xrproj</span>
      <span id="activeModelPill" class="model-pill">🤖 Model: loading...</span>
      <select id="globalModelPreset" title="Switch global model">
        <option value="authenticated_cli|agy|gemini-4-neon-medium">agy · gemini-4-neon-medium (US)</option>
        <option value="authenticated_cli|agy|gemini-4-carbon-high">agy · gemini-4-carbon-high (US)</option>
        <option value="authenticated_cli|agy|claude-sonnet-5-5-high">agy · claude-sonnet-5-5-high (US)</option>
        <option value="authenticated_cli|devin|swe-2-flash-high">devin · swe-2-flash-high (US)</option>
        <option value="authenticated_cli|muse|default">muse · default (Meta US)</option>
        <option value="local_open_ai_compatible|http://127.0.0.1:11434/v1|llama-3.3-70b">Local Ollama · llama-3.3-70b</option>
        <option value="deterministic_offline||xr-static-v1">Offline · xr-static-v1</option>
      </select>
      <button data-i18n="use_model" onclick="applyGlobalModel()">Use Model</button>
      <select id="uiLangSelect" onchange="setUiLang(this.value)" title="UI Language">
        <option value="en" selected>EN</option>
        <option value="es">ES</option>
      </select>
      <button type="button" onclick="adjustFontSize(-1)" title="Decrease font size">A-</button>
      <span id="fontSizePill" class="badge" title="Editor font size">16px</span>
      <button type="button" onclick="adjustFontSize(1)" title="Increase font size">A+</button>
      <div id="meta" class="sub">Loading...</div>
    </div>
  </header>

  <main class="workbench">
    <!-- Q1: Top-Left · .xr Editor, Scratchpad & # %% Cells -->
    <section class="panel">
      <div class="panel-head">
        <h3 data-i18n="q1_title">1 · .xr Editor &amp; Scratchpad</h3>
        <div class="row">
          <button type="button" data-i18n="run_line" onclick="runEditorLineOrSelection()" title="Evaluate line or selection in xr> (Ctrl+Enter)">▶ Line/Sel</button>
          <button type="button" onclick="sourceActiveBuffer()" title="Evaluate entire file (Ctrl+Shift+Enter)">⏩ Source</button>
          <button type="button" data-i18n="add_cell" onclick="insertCellDivider()" title="Insert # %% cell (Ctrl+Shift+I)"># %% +Cell</button>
          <button type="button" onclick="toggleLineComment()" title="Toggle line comment (Ctrl+/)">💬 #</button>
          <button type="button" onclick="insertFromToolbar('&lt;-')" title="Insert &lt;- (Alt + -)">&lt;-</button>
          <button type="button" onclick="insertFromToolbar('|&gt;')" title="Insert |&gt; (Alt + Shift + M)">|&gt;</button>
          <button id="promoteBtn" type="button" data-i18n="save_to_r" class="warn hidden" onclick="promoteScratchpad()" title="Save scratchpad note into R/*.xr">📂 Save to R/…</button>
          <button class="primary" data-i18n="save" onclick="saveEditor()" title="Ctrl/Cmd + S">💾 Save</button>
          <button type="button" data-i18n="format_lint" onclick="formatAndLintEditor()" title="Align code and apply lintr autofixes (Alt + Shift + F)">✨ Align + Lintr</button>
          <button data-i18n="run_cells" onclick="runCells('all')">▶ Cells</button>
          <button type="button" data-i18n="stop" class="danger stop-btn" onclick="stopComputation()" title="Stop running computation (Ctrl+C)">⏹ Stop</button>
        </div>
      </div>
      <div id="bufferTabs" class="buf-tabs"></div>
      <div id="statusMsg" class="sub">Ctrl+Enter: line · Ctrl+Shift+Enter: Source · Alt+-: &lt;- · Alt+Shift+M: |&gt;</div>
      <div class="code-shell">
        <div id="lineGutter" class="line-gutter" aria-hidden="true">1</div>
        <div class="code-stage">
          <pre id="editorHighlight" class="code-layer code-hl" aria-hidden="true"></pre>
          <textarea id="editor" class="code-layer code-input" spellcheck="false" autocomplete="off" autocapitalize="off" wrap="off"></textarea>
        </div>
      </div>
      <div>
        <div class="sub" data-i18n="diags_label" style="margin-bottom:4px;">Static diagnostics (<code>xr.diagnostic.v1</code>)</div>
        <pre id="diags" class="console" style="max-height:115px;">[]</pre>
      </div>
    </section>

    <!-- Q3: Top-Right · Environment & Inferred DataFrames -->
    <section class="panel">
      <div class="panel-head">
        <h3 data-i18n="q3_title">3 · Environment (PROMSXP-safe) &amp; Inferred DataFrames</h3>
        <span id="workerGen" class="badge">worker gen 0</span>
      </div>
      <div class="row">
        <span class="sub" data-i18n="explore_table">Explore table:</span>
        <button type="button" onclick="loadDataSlice('mtcars', 0)">🔍 mtcars</button>
        <button type="button" onclick="loadDataSlice('iris', 0)">🔍 iris</button>
        <div id="envViewButtons" class="row"></div>
      </div>
      <div class="sub" data-i18n="inferred_label">Automatically inferred schemas (zero forced annotations):</div>
      <pre id="inferredTypes" class="console" style="max-height:135px;">[]</pre>
      <div class="sub" data-i18n="live_env_label">Live .GlobalEnv in xr-worker (without forcing promises):</div>
      <pre id="liveEnv" class="console" style="max-height:135px;">[]</pre>
    </section>

    <!-- Q2: Bottom-Left · Interactive Console xr> + AI Co-Scientist -->
    <section class="panel">
      <div class="panel-head">
        <h3 data-i18n="q2_title">2 · Interactive Console <code>xr&gt;</code> &amp; AI Co-Scientist</h3>
        <div class="row">
          <button onclick="runReplQuick('View(mtcars)')">View(mtcars)</button>
          <button onclick="runReplQuick('plot(mtcars$wt, mtcars$mpg, main = &quot;MPG vs WT&quot;, pch = 19, col = &quot;teal&quot;)')">Plot Demo</button>
          <button data-i18n="preset_3x3" onclick="presetAi('generate code that sums two random 3x3 matrices')">Preset: 3x3 Matrices</button>
          <button type="button" data-i18n="stop" class="danger stop-btn" onclick="stopComputation()" title="Stop running computation (Ctrl+C)">⏹ Stop</button>
          <button type="button" data-i18n="clear" class="clear-btn" onclick="clearConsole()" title="Clear console like bash (Ctrl+L)">🧹 Clear</button>
        </div>
      </div>
      <pre id="consoleOutput" class="console">Ready. Try `xr&gt;` below (e.g. `View(mtcars)`, `head(mtcars)`, `plot(1:10, (1:10)^2)`) or ask the AI Co-Scientist.</pre>
      <div class="row">
        <span class="badge">xr&gt;</span>
        <input id="replInput" class="grow" data-i18n-placeholder="repl_ph" placeholder="xr> console: e.g. View(mtcars) | head(mtcars, 5) | plot(mtcars$wt, mtcars$mpg)" />
        <button class="primary" data-i18n="eval_repl" onclick="sendRepl()">Eval xr&gt;</button>
        <button type="button" data-i18n="stop" class="danger stop-btn" onclick="stopComputation()" title="Stop running computation (Ctrl+C)">⏹ Stop</button>
        <button type="button" data-i18n="clear" onclick="clearConsole()" title="Clear console like bash (Ctrl+L)">🧹 Clear</button>
      </div>
      <div id="hitlBanner" class="row hidden"></div>
      <div class="row">
        <button id="voiceBtn" title="Voice dictation">🎙️</button>
        <label class="badge" title="HumanInTheLoop approval gate"><input id="hitlToggle" type="checkbox" onchange="toggleHitlMode(this.checked)" /> 🛡️ HITL</label>
        <input id="intentInput" class="grow" data-i18n-placeholder="intent_ph" placeholder="AI Co-Scientist: e.g. 'generate code that sums two random 3x3 matrices'" />
        <button class="primary" data-i18n="send_ai" onclick="askAgent(false)">🤖 Send to AI</button>
      </div>
    </section>

    <!-- Q4: Bottom-Right · Tabs: Plots | Data | CRAN Packages | Worktrees | Audit & AI -->
    <section class="panel">
      <div class="panel-head">
        <h3 data-i18n="q4_title">4 · Scientific Output &amp; Packaging</h3>
        <div class="row">
          <button id="tabBtn-plots" class="tab active" onclick="switchTab('plots')">📈 Plots (<span id="plotCount">0</span>)</button>
          <button id="tabBtn-data" class="tab" data-i18n="tab_data" onclick="switchTab('data')">🗂️ Data</button>
          <button id="tabBtn-packages" class="tab" data-i18n="tab_packages" onclick="switchTab('packages')">📦 CRAN Packages</button>
          <button id="tabBtn-worktrees" class="tab" data-i18n="tab_worktrees" onclick="switchTab('worktrees');refreshWorktrees();">🌿 AI Worktrees</button>
          <button id="tabBtn-audit" class="tab" onclick="switchTab('audit')">🔗 Audit &amp; AI</button>
        </div>
      </div>

      <!-- Tab: Plots -->
      <div id="tab-plots" style="display:flex;flex-direction:column;gap:8px;flex:1;">
        <div class="row">
          <button data-i18n="prev_plot" onclick="stepPlot(-1)">◀ Prev</button>
          <button data-i18n="next_plot" onclick="stepPlot(1)">Next ▶</button>
          <span id="plotLabel" class="sub">No plots yet</span>
          <button data-i18n="dl_svg" onclick="downloadCurrentPlot()">⬇ Download SVG</button>
        </div>
        <div id="plotStage" class="plot-stage">
          <span data-i18n="plot_hint" style="color:#475569;font-size:var(--sub-font);">Run <code>plot(...)</code> or <code>hist(...)</code> in the <code>xr&gt;</code> console to view SVG vector plots here.</span>
        </div>
      </div>

      <!-- Tab: Paginated Data (View(df) <= 500 rows) -->
      <div id="tab-data" class="hidden" style="display:flex;flex-direction:column;gap:8px;flex:1;">
        <div class="row">
          <input id="dataBindingInput" value="mtcars" placeholder="DataFrame or Matrix (e.g. mtcars)" style="width:160px;" />
          <button class="primary" data-i18n="view_table" onclick="loadDataSlice(null, 0)">🔍 View Table</button>
          <button data-i18n="prev_page" onclick="stepDataPage(-1)">◀ Prev Page</button>
          <button data-i18n="next_page" onclick="stepDataPage(1)">Next Page ▶</button>
        </div>
        <div id="dataMeta" class="sub">Click '🔍 View Table' or run <code>View(mtcars)</code> in <code>xr&gt;</code>.</div>
        <div class="data-wrap"><table id="dataTable" class="data-table"></table></div>
      </div>

      <!-- Tab: CRAN Packages -->
      <div id="tab-packages" class="hidden" style="display:flex;flex-direction:column;gap:8px;flex:1;">
        <div class="row">
          <button class="primary" data-i18n="transpile_cran" onclick="packageCran(false)">📦 Transpile CRAN (.R)</button>
          <button class="warn" onclick="packageCran(true)">🗜️ Build .tar.gz (R CMD build)</button>
          <button type="button" onclick="runCranCheck()">✅ R CMD check --as-cran</button>
          <button data-i18n="check_lock" onclick="askAgentPrompt('review diagnostics and verify the lockfile')">🔒 Check + xr.lock</button>
        </div>
        <pre id="pkgReport" class="console" style="max-height:240px;">No CRAN build executed yet in this session.</pre>
      </div>

      <!-- Tab: AI Worktrees -->
      <div id="tab-worktrees" class="hidden" style="display:flex;flex-direction:column;gap:8px;flex:1;">
        <div class="row">
          <input id="wtAgentId" value="agent-refactor" placeholder="agent_id" style="width:140px;" />
          <input id="wtPrompt" class="grow" value="multi-file refactor" placeholder="Prompt in isolated worktree..." />
          <button type="button" data-i18n="wt_create" onclick="createWorktreeSandbox()">🌿 Create Worktree</button>
          <button type="button" class="primary" data-i18n="wt_run" onclick="runInWorktreeSandbox()">🤖 Run AI</button>
          <button type="button" data-i18n="wt_diff" onclick="diffWorktreeSandbox()">🔍 View Diff</button>
          <button type="button" class="warn" data-i18n="wt_promote" onclick="promoteWorktreeSandbox()">⬆️ Promote to Project</button>
        </div>
        <pre id="worktreeList" class="console" style="max-height:95px;">[]</pre>
        <pre id="wtOutput" class="console" style="max-height:145px;">No worktree activity yet.</pre>
      </div>

      <!-- Tab: Audit SHA-256, Provenance & AI Components -->
      <div id="tab-audit" class="hidden" style="display:flex;flex-direction:column;gap:8px;flex:1;">
        <div class="row">
          <button class="primary" data-i18n="prov_export" onclick="handleProvenance(false)">🧬 Export .xr-provenance.json</button>
          <button data-i18n="prov_verify" onclick="handleProvenance(true)">✔ Verify Provenance</button>
        </div>
        <pre id="provReport" class="console" style="max-height:90px;">No .xr-provenance.json manifest exported in this session.</pre>
        <div id="chainStatus" class="sub">Verifying SHA-256 chain...</div>
        <pre id="audit" class="console" style="max-height:115px;">[]</pre>
        <div id="cards" class="cards"></div>
      </div>
    </section>
  </main>

  <script>__UI_JS__</script>
</body>
</html>
"#;

#[cfg(test)]
mod tests {
    use super::render_index_html;

    #[test]
    fn renders_english_default_with_selectable_spanish_option() {
        let html = render_index_html("test-tok");
        assert!(html.contains(r#"<html lang="en">"#));
        assert!(html.contains(r#"<option value="en" selected>EN</option>"#));
        assert!(html.contains(r#"<option value="es">ES</option>"#));
    }
}
