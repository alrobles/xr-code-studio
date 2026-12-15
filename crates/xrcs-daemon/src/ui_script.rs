//! Client-side JavaScript controller for the 4-quadrant `xr-code-studio` Web UI.

pub const UI_JS: &str = r#"
    const XRCS_TOKEN = "__XRCS_TOKEN__";
    let lastState = null;
    let plotIndex = -1;
    let currentPlotUrl = null;
    let dataOffset = 0;
    let dataBinding = 'mtcars';
    let consoleLog = [];
    let consoleHydrated = false;
    let cmdHistory = [];
    let cmdHistIdx = -1;
    let editorDirty = false;
    let lastActiveBufferId = null;
    let codeFontPx = 16;
    const activeAborts = new Set();
    let busyCount = 0;

    function beginBusy(statusText) {
      busyCount++;
      const ctrl = new AbortController();
      activeAborts.add(ctrl);
      for (const b of document.querySelectorAll('.stop-btn')) b.classList.add('busy');
      if (statusText) document.getElementById('statusMsg').textContent = statusText;
      return ctrl;
    }

    function endBusy(ctrl) {
      activeAborts.delete(ctrl);
      busyCount = Math.max(0, busyCount - 1);
      if (busyCount === 0) {
        for (const b of document.querySelectorAll('.stop-btn')) b.classList.remove('busy');
      }
    }

    function authHeaders() {
      const h = {};
      if (XRCS_TOKEN) h['X-XRCS-Token'] = XRCS_TOKEN;
      return h;
    }

    function postHeaders() {
      const h = { 'Content-Type': 'application/json' };
      if (XRCS_TOKEN) h['X-XRCS-Token'] = XRCS_TOKEN;
      return h;
    }

    function switchTab(name) {
      for (const t of ['plots', 'data', 'packages', 'worktrees', 'audit']) {
        document.getElementById(`tab-${t}`).classList.toggle('hidden', t !== name);
        document.getElementById(`tabBtn-${t}`).classList.toggle('active', t === name);
      }
    }

    async function refresh() {
      const [res, auditRes] = await Promise.all([
        fetch('/api/state', { headers: authHeaders() }),
        fetch('/api/audit', { headers: authHeaders() })
      ]);
      lastState = await res.json();
      const auditData = await auditRes.json();
      const ai = lastState.active_ai || {};
      const engine = ai.endpoint || (ai.kind === 'deterministic_offline' ? 'static' : ai.kind);
      document.getElementById('projPill').textContent = `📁 ${lastState.xrproj_file || 'project.xrproj'}`;
      document.getElementById('activeModelPill').textContent = `🤖 Modelo Activo: ${engine} · ${ai.model || 'xr-static-v1'}`;
      document.getElementById('meta').textContent =
        `${lastState.active_file} | ${lastState.timings.total_us} µs | ${lastState.diagnostics.length} diag(s)`;
      document.getElementById('workerGen').textContent = `worker gen ${lastState.worker_generation}`;

      renderBufferTabs();
      const isScratch = (lastState.active_buffer_id || '').startsWith('scratch:');
      document.getElementById('promoteBtn').classList.toggle('hidden', !isScratch);

      const ed = document.getElementById('editor');
      if (!editorDirty || lastState.active_buffer_id !== lastActiveBufferId) {
        applyServerEditorSource(lastState.source);
        lastActiveBufferId = lastState.active_buffer_id;
      } else {
        syncEditorHighlight();
      }
      document.getElementById('inferredTypes').textContent = JSON.stringify({
        dataframes: lastState.dataframes,
        env_bindings: lastState.env_bindings
      }, null, 2);
      renderLiveEnv();
      document.getElementById('diags').textContent = JSON.stringify(lastState.diagnostics, null, 2);
      if (lastState.last_package_report && !window.__keepCranReport) {
        document.getElementById('pkgReport').textContent = JSON.stringify(lastState.last_package_report, null, 2);
      }
      if (lastState.last_data_page) {
        renderDataPage(lastState.last_data_page);
      }
      const plots = lastState.plots || [];
      document.getElementById('plotCount').textContent = plots.length;
      if (plots.length > 0 && (plotIndex < 0 || plotIndex >= plots.length)) {
        plotIndex = plots.length - 1;
      }
      renderPlot();
      const v = auditData.verification;
      document.getElementById('chainStatus').textContent =
        `Sesión: ${auditData.session_id} · Cadena SHA-256: ${v.valid ? 'VERIFICADA' : 'ALTERADA'} (${v.entries_checked} eventos · head ${v.head_sha256.slice(0, 12)})`;
      document.getElementById('audit').textContent = JSON.stringify(auditData.entries.slice(-5), null, 2);
      renderCards(lastState.components);
      if (!consoleHydrated) {
        consoleHydrated = true;
        const hist = lastState.repl_history || [];
        if (hist.length > 0) {
          for (const entry of hist) {
            const code = entry.input || '';
            if (code && cmdHistory[cmdHistory.length - 1] !== code) cmdHistory.push(code);
            const plotNote = entry.plots_created ? `\n📈 ${entry.plots_created} gráfico(s) SVG capturado(s)` : '';
            const out = `${entry.stdout || ''}${entry.stderr || ''}${plotNote}`;
            consoleLog.push(formatReplTurn(code, out));
          }
          cmdHistIdx = cmdHistory.length;
          flushConsoleDom();
        }
      }
    }

    function renderBufferTabs() {
      const strip = document.getElementById('bufferTabs');
      const bufs = (lastState && lastState.buffers) || [];
      strip.innerHTML = '';
      for (const b of bufs) {
        const el = document.createElement('div');
        el.className = 'buf-tab' + (b.id === lastState.active_buffer_id ? ' active' : '');
        const icon = b.kind === 'scratchpad' ? '📝 ' : '📄 ';
        const lbl = document.createElement('span');
        lbl.textContent = icon + b.title;
        lbl.onclick = () => switchBuffer(b.id);
        el.appendChild(lbl);
        if (bufs.length > 1) {
          const x = document.createElement('span');
          x.className = 'x-close';
          x.textContent = '×';
          x.title = 'Cerrar pestaña';
          x.onclick = (ev) => { ev.stopPropagation(); closeBuffer(b.id); };
          el.appendChild(x);
        }
        strip.appendChild(el);
      }
      const addBtn = document.createElement('button');
      addBtn.type = 'button';
      addBtn.textContent = '+ Nota';
      addBtn.title = 'Nuevo bloc de notas implícito (.xr)';
      addBtn.onclick = newScratchpad;
      strip.appendChild(addBtn);
    }

    function renderLiveEnv() {
      const env = (lastState && lastState.live_env) || [];
      document.getElementById('liveEnv').textContent = JSON.stringify(env, null, 2);
      const quick = document.getElementById('envViewButtons');
      quick.innerHTML = '';
      const seen = new Set();
      for (const b of env) {
        if (b.kind && (b.kind.includes('data.frame') || b.kind.includes('matrix'))) {
          seen.add(b.name);
        }
      }
      for (const df of (lastState && lastState.dataframes) || []) seen.add(df.binding);
      for (const name of [...seen].slice(0, 6)) {
        const btn = document.createElement('button');
        btn.type = 'button';
        btn.textContent = `🔍 ${name}`;
        btn.onclick = () => loadDataSlice(name, 0);
        quick.appendChild(btn);
      }
    }

    async function flushUnsavedEditor() {
      if (!editorDirty) return;
      const source = document.getElementById('editor').value;
      const res = await fetch('/api/editor/update', {
        method: 'POST', headers: postHeaders(),
        body: JSON.stringify({ source })
      });
      if (res.ok) {
        const view = await res.json();
        applyServerEditorSource(view.source);
        lastActiveBufferId = view.active_buffer_id;
      }
    }

    async function switchBuffer(bufferId) {
      await flushUnsavedEditor();
      await fetch('/api/buffer/switch', {
        method: 'POST', headers: postHeaders(),
        body: JSON.stringify({ buffer_id: bufferId })
      });
      editorDirty = false;
      await refresh();
    }

    async function newScratchpad() {
      await flushUnsavedEditor();
      await fetch('/api/buffer/new-scratch', {
        method: 'POST', headers: postHeaders(), body: '{}'
      });
      editorDirty = false;
      await refresh();
    }

    async function closeBuffer(bufferId) {
      if (lastState && bufferId === lastState.active_buffer_id) {
        await flushUnsavedEditor();
      }
      await fetch('/api/buffer/close', {
        method: 'POST', headers: postHeaders(),
        body: JSON.stringify({ buffer_id: bufferId })
      });
      await refresh();
    }

    async function promoteScratchpad() {
      await flushUnsavedEditor();
      const target = prompt('Guardar bloc de notas en R/ (ej. R/utils.xr):', 'R/notes.xr');
      if (!target) return;
      const res = await fetch('/api/buffer/promote', {
        method: 'POST', headers: postHeaders(),
        body: JSON.stringify({ scratch_id: lastState.active_buffer_id, target_rel_path: target })
      });
      editorDirty = false;
      document.getElementById('statusMsg').textContent = res.ok ? `Guardado en ${target}` : await res.text();
      await refresh();
    }

    async function loadDataSlice(bindingName, offset) {
      dataBinding = (bindingName || document.getElementById('dataBindingInput').value || 'mtcars').trim();
      dataOffset = Math.max(0, offset || 0);
      document.getElementById('dataBindingInput').value = dataBinding;
      const res = await fetch('/api/data/slice', {
        method: 'POST', headers: postHeaders(),
        body: JSON.stringify({ binding: dataBinding, offset: dataOffset, limit: 100 })
      });
      if (!res.ok) {
        document.getElementById('dataMeta').textContent = `Error: ${await res.text()}`;
        switchTab('data');
        return;
      }
      const page = await res.json();
      renderDataPage(page);
      switchTab('data');
    }

    function stepDataPage(delta) {
      const next = Math.max(0, dataOffset + delta * 100);
      loadDataSlice(dataBinding, next);
    }

    function renderDataPage(page) {
      if (!page) return;
      dataBinding = page.binding;
      dataOffset = page.offset;
      document.getElementById('dataBindingInput').value = page.binding;
      document.getElementById('dataMeta').textContent =
        `${page.binding}: filas ${page.offset + 1}..${page.offset + page.rows.length} de ${page.total_rows} (${page.total_cols} cols) · ${page.query_us} µs · ${page.transport}`;
      const tbl = document.getElementById('dataTable');
      const head = (page.columns || []).map(c => `<th>${escHtml(c.name)} <span class="sub">(${escHtml(c.r_class)})</span></th>`).join('');
      const body = (page.rows || []).map(r => `<tr>${r.map(v => `<td>${escHtml(v)}</td>`).join('')}</tr>`).join('');
      tbl.innerHTML = `<thead><tr>${head}</tr></thead><tbody>${body}</tbody>`;
    }

    async function handleProvenance(verify) {
      const res = await fetch('/api/provenance', {
        method: 'POST', headers: postHeaders(),
        body: JSON.stringify({ verify })
      });
      const txt = await res.text();
      document.getElementById('provReport').textContent = txt;
      document.getElementById('statusMsg').textContent = res.ok
        ? (verify ? 'Proveniencia verificada' : '.xr-provenance.json exportado')
        : 'Error en proveniencia';
      await refresh();
    }

    function renderPlot() {
      const plots = (lastState && lastState.plots) || [];
      const stage = document.getElementById('plotStage');
      const label = document.getElementById('plotLabel');
      if (!plots.length) { label.textContent = 'Sin gráficos todavía'; return; }
      const p = plots[plotIndex] || plots[plots.length - 1];
      label.textContent = `Plot #${p.id}/${plots.length} (${p.source_label}) · ${p.file_path}`;
      if (currentPlotUrl) URL.revokeObjectURL(currentPlotUrl);
      const blob = new Blob([p.svg || ''], { type: 'image/svg+xml' });
      currentPlotUrl = URL.createObjectURL(blob);
      stage.innerHTML = '';
      const img = document.createElement('img');
      img.alt = `xr plot #${p.id}`;
      img.style.maxWidth = '100%';
      img.style.maxHeight = '265px';
      img.src = currentPlotUrl;
      stage.appendChild(img);
    }

    function stepPlot(delta) {
      const plots = (lastState && lastState.plots) || [];
      if (!plots.length) return;
      plotIndex = (plotIndex + delta + plots.length) % plots.length;
      renderPlot();
    }

    function downloadCurrentPlot() {
      const plots = (lastState && lastState.plots) || [];
      if (!plots.length) return;
      const p = plots[plotIndex] || plots[plots.length - 1];
      const blob = new Blob([p.svg], { type: 'image/svg+xml' });
      const a = document.createElement('a');
      a.href = URL.createObjectURL(blob);
      a.download = `xr_plot_${p.id}.svg`;
      a.click();
    }

    function renderCards(comps) {
      const root = document.getElementById('cards');
      root.innerHTML = '';
      for (const c of comps) {
        const div = document.createElement('div');
        div.className = 'card';
        const ep = c.ai_binding && c.ai_binding.endpoint ? c.ai_binding.endpoint : 'offline';
        const model = c.ai_binding && c.ai_binding.model ? c.ai_binding.model : '';
        const kind = c.ai_binding && c.ai_binding.kind ? c.ai_binding.kind : '';
        div.innerHTML = `
          <div style="display:flex;justify-content:space-between;align-items:center;">
            <strong>${escHtml(c.title)}</strong>
            <span class="badge">${escHtml(kind)}</span>
          </div>
          <div class="sub">${escHtml(c.id)} · ${escHtml(ep)} / <code>${escHtml(model)}</code></div>`;
        root.appendChild(div);
      }
    }

    async function applyGlobalModel() {
      const [kind, endpointRaw, model] = document.getElementById('globalModelPreset').value.split('|');
      const endpoint = endpointRaw || null;
      const res = await fetch('/api/bind-ai', {
        method: 'POST', headers: postHeaders(),
        body: JSON.stringify({
          component: 'all',
          profile: { id: `global-${kind}`, label: `${endpoint || kind}:${model}`, kind, endpoint, model, api_key_env: kind === 'paid_cloud_us' ? 'AI_API_KEY' : null }
        })
      });
      const txt = await res.text();
      document.getElementById('statusMsg').textContent = res.ok ? `Modelo: ${model}` : `Error: ${txt}`;
      await refresh();
    }

    async function saveEditor() {
      const source = document.getElementById('editor').value;
      const res = await fetch('/api/editor/update', {
        method: 'POST', headers: postHeaders(),
        body: JSON.stringify({ source })
      });
      if (res.ok) {
        const view = await res.json();
        applyServerEditorSource(view.source);
        lastActiveBufferId = view.active_buffer_id;
        document.getElementById('statusMsg').textContent = `Analizado y guardado: ${view.active_file}`;
      } else {
        document.getElementById('statusMsg').textContent = `Error al guardar: ${await res.text()}`;
      }
      await refresh();
    }

    async function formatAndLintEditor() {
      const source = document.getElementById('editor').value;
      const res = await fetch('/api/editor/format-lint', {
        method: 'POST', headers: postHeaders(),
        body: JSON.stringify({ source })
      });
      if (res.ok) {
        const view = await res.json();
        const rewrote = applyServerEditorSource(view.source);
        lastActiveBufferId = view.active_buffer_id;
        document.getElementById('statusMsg').textContent = rewrote
          ? `✨ Archivo reescrito y alineado: ${view.active_file}`
          : `✨ Alineado + Lintr OK: ${view.active_file}`;
      } else {
        document.getElementById('statusMsg').textContent = `Error al alinear: ${await res.text()}`;
      }
      await refresh();
    }

    function presetAi(text) { document.getElementById('intentInput').value = text; }

    async function sendRepl() {
      const input = document.getElementById('replInput');
      const code = input.value.trim();
      if (!code) return;
      input.value = '';
      await runReplQuick(code);
    }

    async function runReplQuick(code) {
      if (code && cmdHistory[cmdHistory.length - 1] !== code) cmdHistory.push(code);
      cmdHistIdx = cmdHistory.length;
      const ctrl = beginBusy('Evaluando xr>...');
      try {
        const res = await fetch('/api/worker/repl', {
          method: 'POST', headers: postHeaders(), signal: ctrl.signal,
          body: JSON.stringify({ code })
        });
        if (!res.ok) {
          appendConsoleHtml(formatReplTurn(code, `Error: ${await res.text()}`));
          document.getElementById('statusMsg').textContent = 'Error en xr>';
          return;
        }
        const data = await res.json();
        const rep = data.repl || {};
        const plotNote = rep.plots_created ? `\n📈 ${rep.plots_created} gráfico(s) SVG capturado(s)` : '';
        const out = `${rep.stdout || ''}${rep.stderr || ''}${plotNote}`;
        appendConsoleHtml(formatReplTurn(code, out));
        if (rep.plots_created) {
          plotIndex = (data.plots_count || 1) - 1;
          switchTab('plots');
        } else if (/^\s*(utils::)?View\s*\(/.test(code)) {
          switchTab('data');
        }
        document.getElementById('statusMsg').textContent = 'Listo';
        await refresh();
      } catch (err) {
        if (!err || err.name !== 'AbortError') {
          appendConsoleHtml(formatReplTurn(code, `Error: ${err}`));
          document.getElementById('statusMsg').textContent = 'Error en xr>';
        }
      } finally {
        endBusy(ctrl);
      }
    }

    async function askAgent(voice = false) {
      const prompt = document.getElementById('intentInput').value.trim();
      if (!prompt) return;
      await askAgentPrompt(prompt, voice);
    }

    async function askAgentPrompt(prompt, voice = false) {
      const ctrl = beginBusy('Ejecutando IA...');
      try {
        const res = await fetch('/api/agent', {
          method: 'POST', headers: postHeaders(), signal: ctrl.signal,
          body: JSON.stringify({ prompt, voice, component: null })
        });
        if (!res.ok) {
          appendConsoleHtml(escHtml(await res.text()));
          document.getElementById('statusMsg').textContent = 'Error en IA';
          return;
        }
        const data = await res.json();
        const entries = data.executed_entries || [];
        if (entries.some(e => e.component === 'editor.buffer' && e.tool_name !== 'editor_inspect')) {
          editorDirty = false;
        }
        const tools = entries.map(e => `- ${e.tool_name}: ${e.result_summary}`).join('\n');
        appendConsoleHtml(escHtml(`🤖 ${data.provider?.endpoint || ''} / ${data.provider?.model || ''}\n${data.reply}\n\n${tools}`));
        document.getElementById('statusMsg').textContent = `IA completada (${entries.length} acciones)`;
        await refresh();
      } catch (err) {
        if (!err || err.name !== 'AbortError') {
          appendConsoleHtml(escHtml(`Error IA: ${err}`));
          document.getElementById('statusMsg').textContent = 'Error en IA';
        }
      } finally {
        endBusy(ctrl);
      }
    }

    async function packageCran(tarball) {
      document.getElementById('statusMsg').textContent = tarball ? 'Construyendo .tar.gz...' : 'Transpilando CRAN...';
      const res = await fetch('/api/package', {
        method: 'POST', headers: postHeaders(),
        body: JSON.stringify({ tarball })
      });
      const txt = await res.text();
      document.getElementById('pkgReport').textContent = txt;
      switchTab('packages');
      document.getElementById('statusMsg').textContent = res.ok ? 'Paquete CRAN listo' : 'Error CRAN';
      await refresh();
    }

    async function runCells(cellId) {
      await flushUnsavedEditor();
      const ctrl = beginBusy(`Ejecutando celdas (${cellId})...`);
      try {
        const res = await fetch('/api/worker/run-cell', {
          method: 'POST', headers: postHeaders(), signal: ctrl.signal,
          body: JSON.stringify({ cell_id: cellId })
        });
        const data = await res.json();
        const msg = res.ok
          ? `▶ Celdas ('${cellId}'):\n${data.result_summary || ''}`
          : `Error worker: ${JSON.stringify(data)}`;
        appendConsoleHtml(escHtml(msg));
        document.getElementById('statusMsg').textContent = res.ok ? 'Celdas completadas' : 'Error en celdas';
        await refresh();
      } catch (err) {
        if (!err || err.name !== 'AbortError') {
          appendConsoleHtml(escHtml(`Error worker: ${err}`));
          document.getElementById('statusMsg').textContent = 'Error en celdas';
        }
      } finally {
        endBusy(ctrl);
      }
    }

    async function stopComputation() {
      for (const ctrl of activeAborts) ctrl.abort();
      activeAborts.clear();
      document.getElementById('statusMsg').textContent = 'Deteniendo cómputo...';
      const res = await fetch('/api/worker/stop', { method: 'POST', headers: postHeaders(), body: '{}' });
      if (res.ok) {
        const info = await res.json();
        let note = '⏹ Sin cómputo activo en el worker.';
        if (info.mode === 'sigint_preserved_env') {
          note = '⏹ Cómputo detenido (SIGINT · entorno .GlobalEnv preservado).';
        } else if (info.mode === 'sigkill_restarted_worker') {
          note = `⏹ Worker reiniciado tras SIGKILL (gen ${info.worker_generation}).`;
        }
        appendConsoleHtml(`<span class="tok-lit">${escHtml(note)}</span>`);
        document.getElementById('statusMsg').textContent = note;
      } else {
        document.getElementById('statusMsg').textContent = `Error al detener: ${await res.text()}`;
      }
      await refresh();
    }

    function formatReplTurn(code, outText) {
      const cmdLines = String(code).split('\n').map((ln, idx) => {
        const prompt = idx === 0
          ? '<span class="tok-op">xr&gt;</span> '
          : '<span class="sub">+  </span> ';
        return `${prompt}${highlightXr(ln)}`;
      }).join('\n');
      const cleaned = String(outText || '').replace(/\n+$/, '');
      return cleaned ? `${cmdLines}\n${escHtml(cleaned)}` : cmdLines;
    }

    function flushConsoleDom() {
      const outEl = document.getElementById('consoleOutput');
      if (!outEl) return;
      outEl.innerHTML = consoleLog.join('\n\n');
      outEl.scrollTop = outEl.scrollHeight;
    }

    function appendConsoleHtml(blockHtml) {
      consoleHydrated = true;
      consoleLog.push(blockHtml);
      if (consoleLog.length > 300) {
        consoleLog = consoleLog.slice(-300);
      }
      flushConsoleDom();
    }

    async function clearConsole() {
      consoleLog = [];
      consoleHydrated = true;
      const outEl = document.getElementById('consoleOutput');
      if (outEl) outEl.textContent = '';
      const repl = document.getElementById('replInput');
      if (repl) repl.focus();
      document.getElementById('statusMsg').textContent = 'Consola limpiada (Ctrl+L)';
      await fetch('/api/worker/clear-repl', { method: 'POST', headers: postHeaders(), body: '{}' });
    }

    async function sourceActiveBuffer() {
      const ed = document.getElementById('editor');
      const code = ed.value.trim();
      if (code) await runReplQuick(code);
    }

    async function runEditorLineOrSelection() {
      const ed = document.getElementById('editor');
      const start = ed.selectionStart ?? 0;
      const end = ed.selectionEnd ?? 0;
      let snippet = '';
      if (end > start) {
        snippet = ed.value.slice(start, end).trim();
      } else {
        const lineStart = ed.value.lastIndexOf('\n', Math.max(0, start - 1)) + 1;
        let lineEnd = ed.value.indexOf('\n', start);
        if (lineEnd === -1) lineEnd = ed.value.length;
        snippet = ed.value.slice(lineStart, lineEnd).trim();
        let nextPos = Math.min(ed.value.length, lineEnd + 1);
        while (nextPos < ed.value.length && (ed.value[nextPos] === '\n' || ed.value[nextPos] === '\r')) {
          nextPos++;
        }
        ed.setSelectionRange(nextPos, nextPos);
      }
      if (snippet) await runReplQuick(snippet);
    }

    window.addEventListener('keydown', (e) => {
      if (e.ctrlKey && !e.altKey && !e.metaKey && !e.shiftKey &&
          (e.code === 'KeyL' || e.key === 'l' || e.key === 'L')) {
        e.preventDefault();
        e.stopPropagation();
        clearConsole();
      }
    }, true);

    const editorEl = document.getElementById('editor');
    const replEl = document.getElementById('replInput');
    editorEl.addEventListener('focus', () => { lastFocusedCodeEl = editorEl; });
    editorEl.addEventListener('input', () => { editorDirty = true; syncEditorHighlight(); });
    editorEl.addEventListener('scroll', () => {
      const hl = document.getElementById('editorHighlight');
      const gutter = document.getElementById('lineGutter');
      if (hl) { hl.scrollTop = editorEl.scrollTop; hl.scrollLeft = editorEl.scrollLeft; }
      if (gutter) gutter.scrollTop = editorEl.scrollTop;
    });
    replEl.addEventListener('focus', () => { lastFocusedCodeEl = replEl; });

    editorEl.addEventListener('keydown', (e) => {
      if (handleRStudioShortcuts(e, editorEl)) return;
      if ((e.ctrlKey || e.metaKey) && e.shiftKey && e.key === 'Enter') {
        e.preventDefault(); sourceActiveBuffer(); return;
      }
      if ((e.ctrlKey || e.metaKey) && !e.shiftKey && e.key === 'Enter') {
        e.preventDefault(); runEditorLineOrSelection(); return;
      }
      if ((e.ctrlKey || e.metaKey) && e.shiftKey && (e.code === 'KeyI' || e.key === 'I')) {
        e.preventDefault(); insertCellDivider(); return;
      }
      if ((e.ctrlKey || e.metaKey) && (e.key === '/' || (e.shiftKey && (e.code === 'KeyC' || e.key === 'C')))) {
        e.preventDefault(); toggleLineComment(); return;
      }
      if ((e.ctrlKey || e.metaKey) && !e.shiftKey && (e.key === 'l' || e.key === 'L')) {
        e.preventDefault(); clearConsole(); return;
      }
      if ((e.ctrlKey || e.metaKey) && !e.shiftKey && (e.key === 's' || e.key === 'S')) {
        e.preventDefault(); saveEditor(); return;
      }
      if (e.altKey && e.shiftKey && (e.code === 'KeyF' || e.key === 'f' || e.key === 'F')) {
        e.preventDefault(); formatAndLintEditor(); return;
      }
      if (e.key === 'Tab' && !e.ctrlKey && !e.metaKey && !e.altKey) {
        e.preventDefault();
        const s = editorEl.selectionStart ?? 0;
        const end = editorEl.selectionEnd ?? 0;
        editorEl.value = editorEl.value.slice(0, s) + '  ' + editorEl.value.slice(end);
        editorEl.setSelectionRange(s + 2, s + 2);
        editorDirty = true;
        syncEditorHighlight();
      }
    });

    replEl.addEventListener('keydown', (e) => {
      if (handleRStudioShortcuts(e, replEl)) return;
      if (e.ctrlKey && !e.altKey && !e.metaKey && !e.shiftKey &&
          (e.code === 'KeyC' || e.key === 'c' || e.key === 'C') &&
          replEl.selectionStart === replEl.selectionEnd) {
        if (busyCount > 0) {
          e.preventDefault();
          stopComputation();
          return;
        }
        if (replEl.value.length > 0) {
          e.preventDefault();
          appendConsoleHtml(formatReplTurn(replEl.value + '^C', ''));
          replEl.value = '';
          cmdHistIdx = cmdHistory.length;
          return;
        }
      }
      if ((e.ctrlKey || e.metaKey) && !e.shiftKey && (e.key === 'l' || e.key === 'L')) {
        e.preventDefault(); clearConsole(); return;
      }
      if (e.key === 'ArrowUp' && cmdHistory.length > 0) {
        e.preventDefault();
        cmdHistIdx = Math.max(0, cmdHistIdx - 1);
        replEl.value = cmdHistory[cmdHistIdx] || '';
        return;
      }
      if (e.key === 'ArrowDown' && cmdHistory.length > 0) {
        e.preventDefault();
        cmdHistIdx = Math.min(cmdHistory.length, cmdHistIdx + 1);
        replEl.value = cmdHistIdx < cmdHistory.length ? cmdHistory[cmdHistIdx] : '';
        return;
      }
      if (e.key === 'Enter') sendRepl();
    });
    document.getElementById('intentInput').addEventListener('keydown', (e) => {
      if (e.key === 'Enter') askAgent(false);
    });

    const voiceBtn = document.getElementById('voiceBtn');
    const SpeechRec = window.SpeechRecognition || window.webkitSpeechRecognition;
    if (SpeechRec) {
      voiceBtn.onclick = () => {
        const rec = new SpeechRec();
        rec.lang = 'es-MX';
        rec.onresult = (e) => {
          document.getElementById('intentInput').value = e.results[0][0].transcript;
          document.getElementById('statusMsg').textContent = 'Voz transcrita: pulsa 🤖 Enviar a IA';
        };
        rec.start();
      };
    } else {
      voiceBtn.title = 'Web Speech API no disponible en este navegador';
    }
    Object.assign(window, {
      adjustFontSize,
      applyGlobalModel,
      runEditorLineOrSelection,
      sourceActiveBuffer,
      insertCellDivider,
      toggleLineComment,
      insertFromToolbar,
      promoteScratchpad,
      saveEditor,
      formatAndLintEditor,
      runCells,
      stopComputation,
      loadDataSlice,
      stepDataPage,
      runReplQuick,
      presetAi,
      clearConsole,
      sendRepl,
      askAgent,
      askAgentPrompt,
      switchTab,
      stepPlot,
      downloadCurrentPlot,
      packageCran,
      handleProvenance,
    });
    const savedFont = window.localStorage ? window.localStorage.getItem('xrcs_code_font_px') : null;
    applyFontSize(savedFont || 16);
    refresh();
"#;
