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
<html lang="es">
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
      <span id="activeModelPill" class="model-pill">🤖 Modelo: cargando...</span>
      <select id="globalModelPreset" title="Cambiar modelo global">
        <option value="authenticated_cli|agy|gemini-4-neon-medium">agy · gemini-4-neon-medium (US)</option>
        <option value="authenticated_cli|agy|gemini-4-carbon-high">agy · gemini-4-carbon-high (US)</option>
        <option value="authenticated_cli|agy|claude-sonnet-5-5-high">agy · claude-sonnet-5-5-high (US)</option>
        <option value="authenticated_cli|devin|swe-2-flash-high">devin · swe-2-flash-high (US)</option>
        <option value="authenticated_cli|muse|default">muse · default (Meta US)</option>
        <option value="local_open_ai_compatible|http://127.0.0.1:11434/v1|llama-3.3-70b">Local Ollama · llama-3.3-70b</option>
        <option value="deterministic_offline||xr-static-v1">Offline · xr-static-v1</option>
      </select>
      <button onclick="applyGlobalModel()">Usar Modelo</button>
      <button type="button" onclick="adjustFontSize(-1)" title="Reducir tamaño de letra">A-</button>
      <span id="fontSizePill" class="badge" title="Tamaño de letra del editor">16px</span>
      <button type="button" onclick="adjustFontSize(1)" title="Aumentar tamaño de letra">A+</button>
      <div id="meta" class="sub">Cargando...</div>
    </div>
  </header>

  <main class="workbench">
    <!-- Q1: Top-Left · Editor .xr, Bloc Implícito & Celdas # %% -->
    <section class="panel">
      <div class="panel-head">
        <h3>1 · Editor .xr &amp; Bloc Implícito</h3>
        <div class="row">
          <button type="button" onclick="runEditorLineOrSelection()" title="Evaluar línea o selección en xr> (Ctrl+Enter)">▶ Línea/Sel</button>
          <button type="button" onclick="sourceActiveBuffer()" title="Evaluar archivo completo (Ctrl+Shift+Enter)">⏩ Source</button>
          <button type="button" onclick="insertCellDivider()" title="Insertar celda # %% (Ctrl+Shift+I)"># %% +Celda</button>
          <button type="button" onclick="toggleLineComment()" title="Comentar/Descomentar línea (Ctrl+/)">💬 #</button>
          <button type="button" onclick="insertFromToolbar('&lt;-')" title="Insertar &lt;- (Alt + -)">&lt;-</button>
          <button type="button" onclick="insertFromToolbar('|&gt;')" title="Insertar |&gt; (Alt + Shift + M)">|&gt;</button>
          <button id="promoteBtn" type="button" class="warn hidden" onclick="promoteScratchpad()" title="Guardar nota implícita en R/*.xr">📂 Guardar en R/…</button>
          <button class="primary" onclick="saveEditor()" title="Ctrl/Cmd + S">💾 Guardar</button>
          <button type="button" onclick="formatAndLintEditor()" title="Alinear código y aplicar autofixes lintr (Alt + Shift + F)">✨ Alinear + Lintr</button>
          <button onclick="runCells('all')">▶ Celdas</button>
          <button type="button" class="danger stop-btn" onclick="stopComputation()" title="Detener cómputo en curso (Ctrl+C)">⏹ Parar</button>
        </div>
      </div>
      <div id="bufferTabs" class="buf-tabs"></div>
      <div id="statusMsg" class="sub">Ctrl+Enter: línea · Ctrl+Shift+Enter: Source · Alt+-: &lt;- · Alt+Shift+M: |&gt;</div>
      <div class="code-shell">
        <div id="lineGutter" class="line-gutter" aria-hidden="true">1</div>
        <div class="code-stage">
          <pre id="editorHighlight" class="code-layer code-hl" aria-hidden="true"></pre>
          <textarea id="editor" class="code-layer code-input" spellcheck="false" autocomplete="off" autocapitalize="off" wrap="off"></textarea>
        </div>
      </div>
      <div>
        <div class="sub" style="margin-bottom:4px;">Diagnósticos estáticos (<code>xr.diagnostic.v1</code>)</div>
        <pre id="diags" class="console" style="max-height:115px;">[]</pre>
      </div>
    </section>

    <!-- Q3: Top-Right · Entorno & DataFrames Inferidos -->
    <section class="panel">
      <div class="panel-head">
        <h3>3 · Entorno (PROMSXP-safe) &amp; DataFrames Inferidos</h3>
        <span id="workerGen" class="badge">worker gen 0</span>
      </div>
      <div class="row">
        <span class="sub">Explorar tabla:</span>
        <button type="button" onclick="loadDataSlice('mtcars', 0)">🔍 mtcars</button>
        <button type="button" onclick="loadDataSlice('iris', 0)">🔍 iris</button>
        <div id="envViewButtons" class="row"></div>
      </div>
      <div class="sub">Esquemas inferidos automáticamente (sin anotaciones forzadas):</div>
      <pre id="inferredTypes" class="console" style="max-height:135px;">[]</pre>
      <div class="sub">.GlobalEnv vivo en xr-worker (sin forzar promesas):</div>
      <pre id="liveEnv" class="console" style="max-height:135px;">[]</pre>
    </section>

    <!-- Q2: Bottom-Left · Consola Interactiva xr> + Co-Scientist IA -->
    <section class="panel">
      <div class="panel-head">
        <h3>2 · Consola Interactiva <code>xr&gt;</code> &amp; Co-Scientist IA</h3>
        <div class="row">
          <button onclick="runReplQuick('View(mtcars)')">View(mtcars)</button>
          <button onclick="runReplQuick('plot(mtcars$wt, mtcars$mpg, main = &quot;MPG vs WT&quot;, pch = 19, col = &quot;teal&quot;)')">Plot Demo</button>
          <button onclick="presetAi('genera un codigo que sume dos matrices aleatorias de 3x3')">Preset: Matrices 3x3</button>
          <button type="button" class="danger stop-btn" onclick="stopComputation()" title="Detener cómputo en curso (Ctrl+C)">⏹ Parar</button>
          <button type="button" onclick="clearConsole()" title="Limpiar consola como en bash (Ctrl+L)">🧹 Limpiar</button>
        </div>
      </div>
      <pre id="consoleOutput" class="console">Listo. Prueba `xr&gt;` abajo (ej. `View(mtcars)`, `head(mtcars)`, `plot(1:10, (1:10)^2)`) o pregunta al Co-Scientist IA.</pre>
      <div class="row">
        <span class="badge">xr&gt;</span>
        <input id="replInput" class="grow" placeholder="Consola xr>: ej. View(mtcars) | head(mtcars, 5) | plot(mtcars$wt, mtcars$mpg)" />
        <button class="primary" onclick="sendRepl()">Evaluar xr&gt;</button>
        <button type="button" class="danger stop-btn" onclick="stopComputation()" title="Detener cómputo en curso (Ctrl+C)">⏹ Parar</button>
        <button type="button" onclick="clearConsole()" title="Limpiar consola como en bash (Ctrl+L)">🧹 Limpiar</button>
      </div>
      <div id="hitlBanner" class="row hidden"></div>
      <div class="row">
        <button id="voiceBtn" title="Dictar por voz">🎙️</button>
        <label class="badge" title="HumanInTheLoop approval gate"><input id="hitlToggle" type="checkbox" onchange="toggleHitlMode(this.checked)" /> 🛡️ HITL</label>
        <input id="intentInput" class="grow" placeholder="Co-Scientist IA: ej. 'genera un codigo que sume dos matrices aleatorias de 3x3'" />
        <button class="primary" onclick="askAgent(false)">🤖 Enviar a IA</button>
      </div>
    </section>

    <!-- Q4: Bottom-Right · Ventana con Pestañas: Plots | Datos | Paquetes CRAN | Audit & IA -->
    <section class="panel">
      <div class="panel-head">
        <h3>4 · Salida Científica &amp; Empaquetado</h3>
        <div class="row">
          <button id="tabBtn-plots" class="tab active" onclick="switchTab('plots')">📈 Plots (<span id="plotCount">0</span>)</button>
          <button id="tabBtn-data" class="tab" onclick="switchTab('data')">🗂️ Datos</button>
          <button id="tabBtn-packages" class="tab" onclick="switchTab('packages')">📦 Paquetes CRAN</button>
          <button id="tabBtn-worktrees" class="tab" onclick="switchTab('worktrees');refreshWorktrees();">🌿 Worktrees IA</button>
          <button id="tabBtn-audit" class="tab" onclick="switchTab('audit')">🔗 Audit &amp; IA</button>
        </div>
      </div>

      <!-- Tab: Plots -->
      <div id="tab-plots" style="display:flex;flex-direction:column;gap:8px;flex:1;">
        <div class="row">
          <button onclick="stepPlot(-1)">◀ Anterior</button>
          <button onclick="stepPlot(1)">Siguiente ▶</button>
          <span id="plotLabel" class="sub">Sin gráficos todavía</span>
          <button onclick="downloadCurrentPlot()">⬇ Descargar SVG</button>
        </div>
        <div id="plotStage" class="plot-stage">
          <span style="color:#475569;font-size:var(--sub-font);">Ejecuta <code>plot(...)</code> o <code>hist(...)</code> en la consola <code>xr&gt;</code> para ver gráficos vectoriales SVG aquí.</span>
        </div>
      </div>

      <!-- Tab: Datos Paginados (View(df) <= 500 filas) -->
      <div id="tab-data" class="hidden" style="display:flex;flex-direction:column;gap:8px;flex:1;">
        <div class="row">
          <input id="dataBindingInput" value="mtcars" placeholder="DataFrame o Matrix (ej. mtcars)" style="width:160px;" />
          <button class="primary" onclick="loadDataSlice(null, 0)">🔍 Ver Tabla</button>
          <button onclick="stepDataPage(-1)">◀ Pág Anterior</button>
          <button onclick="stepDataPage(1)">Pág Siguiente ▶</button>
        </div>
        <div id="dataMeta" class="sub">Haz clic en '🔍 Ver Tabla' o ejecuta <code>View(mtcars)</code> en <code>xr&gt;</code>.</div>
        <div class="data-wrap"><table id="dataTable" class="data-table"></table></div>
      </div>

      <!-- Tab: Paquetes CRAN -->
      <div id="tab-packages" class="hidden" style="display:flex;flex-direction:column;gap:8px;flex:1;">
        <div class="row">
          <button class="primary" onclick="packageCran(false)">📦 Transpilar CRAN (.R)</button>
          <button class="warn" onclick="packageCran(true)">🗜️ Build .tar.gz (R CMD build)</button>
          <button type="button" onclick="runCranCheck()">✅ R CMD check --as-cran</button>
          <button onclick="askAgentPrompt('revisa diagnósticos y verifica el lockfile')">🔒 Check + xr.lock</button>
        </div>
        <pre id="pkgReport" class="console" style="max-height:240px;">Sin build CRAN ejecutado todavía en esta sesión.</pre>
      </div>

      <!-- Tab: Worktrees IA -->
      <div id="tab-worktrees" class="hidden" style="display:flex;flex-direction:column;gap:8px;flex:1;">
        <div class="row">
          <input id="wtAgentId" value="agent-refactor" placeholder="agent_id" style="width:140px;" />
          <input id="wtPrompt" class="grow" value="refactoriza multi-archivo" placeholder="Instrucción en worktree aislado..." />
          <button type="button" onclick="createWorktreeSandbox()">🌿 Crear Worktree</button>
          <button type="button" class="primary" onclick="runInWorktreeSandbox()">🤖 Ejecutar IA</button>
          <button type="button" onclick="diffWorktreeSandbox()">🔍 Ver Diff</button>
          <button type="button" class="warn" onclick="promoteWorktreeSandbox()">⬆️ Promover a Proyecto</button>
        </div>
        <pre id="worktreeList" class="console" style="max-height:95px;">[]</pre>
        <pre id="wtOutput" class="console" style="max-height:145px;">Sin actividad en worktrees todavía.</pre>
      </div>

      <!-- Tab: Audit SHA-256, Proveniencia & Componentes IA -->
      <div id="tab-audit" class="hidden" style="display:flex;flex-direction:column;gap:8px;flex:1;">
        <div class="row">
          <button class="primary" onclick="handleProvenance(false)">🧬 Exportar .xr-provenance.json</button>
          <button onclick="handleProvenance(true)">✔ Verificar Proveniencia</button>
        </div>
        <pre id="provReport" class="console" style="max-height:90px;">Sin manifiesto .xr-provenance.json exportado en esta sesión.</pre>
        <div id="chainStatus" class="sub">Verificando cadena SHA-256...</div>
        <pre id="audit" class="console" style="max-height:115px;">[]</pre>
        <div id="cards" class="cards"></div>
      </div>
    </section>
  </main>

  <script>__UI_JS__</script>
</body>
</html>
"#;
