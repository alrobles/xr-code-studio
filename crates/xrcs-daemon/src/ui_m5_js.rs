//! M5 client-side JS helpers: `R CMD check --as-cran`, `.xr/library/`, `git worktree` sandboxes,
//! `HumanInTheLoop` live approval queue, and push-to-talk STT (`M5`).

pub const UI_M5_JS: &str = r#"
    let hitlPollTimer = null;
    let lastHitlPromptId = null;

    async function runCranCheck() {
      document.getElementById('statusMsg').textContent = 'Ejecutando R CMD check --as-cran...';
      const res = await fetch('/api/package/cran-check', {
        method: 'POST', headers: postHeaders(), body: '{}'
      });
      const txt = await res.text();
      let passed = false;
      try {
        const parsed = JSON.parse(txt);
        passed = Boolean(res.ok && parsed.passed_zero_errors_warnings);
      } catch (_) {}
      window.__keepCranReport = true;
      document.getElementById('pkgReport').textContent = txt;
      switchTab('packages');
      document.getElementById('statusMsg').textContent = passed ? 'R CMD check --as-cran OK' : 'CRAN check falló';
      await refresh();
    }

    async function toggleHitlMode(enabled) {
      const mode = enabled ? 'web_approval_queue' : 'disabled';
      await fetch('/api/hitl/mode', {
        method: 'POST', headers: postHeaders(),
        body: JSON.stringify({ mode })
      });
      if (enabled && !hitlPollTimer) {
        hitlPollTimer = setInterval(pollHitlPending, 900);
      } else if (!enabled && hitlPollTimer) {
        clearInterval(hitlPollTimer);
        hitlPollTimer = null;
        lastHitlPromptId = null;
        const box = document.getElementById('hitlBanner');
        if (box) box.classList.add('hidden');
      }
      document.getElementById('statusMsg').textContent = enabled ? 'HITL activo (cola de aprobación)' : 'HITL desactivado';
    }

    async function pollHitlPending() {
      const box = document.getElementById('hitlBanner');
      if (!box) return;
      const res = await fetch('/api/hitl/pending', { headers: authHeaders() });
      if (!res.ok) return;
      const data = await res.json();
      if (!data.pending || !data.pending.length) {
        lastHitlPromptId = null;
        box.classList.add('hidden');
        return;
      }
      const p = data.pending[0];
      if (lastHitlPromptId === p.id && !box.classList.contains('hidden')) {
        return;
      }
      lastHitlPromptId = p.id;
      box.classList.remove('hidden');
      box.innerHTML = `<span>🛡️ HITL: ${escHtml(p.prompt)}</span>` +
        `<button class="primary" data-hitl-id="${escHtml(p.id)}" data-ok="1">✓ Aprobar</button>` +
        `<button class="danger" data-hitl-id="${escHtml(p.id)}" data-ok="0">✕ Rechazar</button>`;
      box.querySelectorAll('button[data-hitl-id]').forEach(btn => {
        btn.onclick = async () => {
          await fetch('/api/hitl/decide', {
            method: 'POST', headers: postHeaders(),
            body: JSON.stringify({ id: btn.dataset.hitlId, approved: btn.dataset.ok === '1' })
          });
          await pollHitlPending();
        };
      });
    }

    async function refreshWorktrees() {
      const el = document.getElementById('worktreeList');
      if (!el) return;
      const res = await fetch('/api/worktree/list', { headers: authHeaders() });
      if (!res.ok) return;
      const list = await res.json();
      el.textContent = JSON.stringify(list, null, 2);
    }

    async function createWorktreeSandbox() {
      const id = (document.getElementById('wtAgentId').value || 'agent-1').trim();
      const res = await fetch('/api/worktree/create', {
        method: 'POST', headers: postHeaders(),
        body: JSON.stringify({ agent_id: id })
      });
      document.getElementById('wtOutput').textContent = await res.text();
      await refreshWorktrees();
    }

    async function runInWorktreeSandbox() {
      const id = (document.getElementById('wtAgentId').value || 'agent-1').trim();
      const prompt = (document.getElementById('wtPrompt').value || 'refactoriza multi-archivo').trim();
      const res = await fetch('/api/worktree/run', {
        method: 'POST', headers: postHeaders(),
        body: JSON.stringify({ agent_id: id, prompt, voice: false })
      });
      document.getElementById('wtOutput').textContent = await res.text();
    }

    async function diffWorktreeSandbox() {
      const id = (document.getElementById('wtAgentId').value || 'agent-1').trim();
      const res = await fetch('/api/worktree/diff', {
        method: 'POST', headers: postHeaders(),
        body: JSON.stringify({ agent_id: id })
      });
      document.getElementById('wtOutput').textContent = await res.text();
    }

    async function promoteWorktreeSandbox() {
      const id = (document.getElementById('wtAgentId').value || 'agent-1').trim();
      const res = await fetch('/api/worktree/promote', {
        method: 'POST', headers: postHeaders(),
        body: JSON.stringify({ agent_id: id })
      });
      document.getElementById('wtOutput').textContent = await res.text();
      await refresh();
    }

    async function removeWorktreeSandbox() {
      const id = (document.getElementById('wtAgentId').value || 'agent-1').trim();
      const res = await fetch('/api/worktree/remove', {
        method: 'POST', headers: postHeaders(),
        body: JSON.stringify({ agent_id: id })
      });
      document.getElementById('wtOutput').textContent = await res.text();
      await refreshWorktrees();
    }

    const UI_I18N = {
      en: {
        use_model: 'Use Model', q1_title: '1 · .xr Editor & Scratchpad',
        run_line: '▶ Line/Sel', add_cell: '# %% +Cell', save_to_r: '📂 Save to R/…',
        save: '💾 Save', format_lint: '✨ Align + Lintr', run_cells: '▶ Cells',
        stop: '⏹ Stop', diags_label: 'Static diagnostics (xr.diagnostic.v1)',
        q3_title: '3 · Environment (PROMSXP-safe) & Inferred DataFrames',
        explore_table: 'Explore table:', inferred_label: 'Automatically inferred schemas (zero forced annotations):',
        live_env_label: 'Live .GlobalEnv in xr-worker (without forcing promises):',
        q2_title: '2 · Interactive Console xr> & AI Co-Scientist',
        preset_3x3: 'Preset: 3x3 Matrices', clear: '🧹 Clear', eval_repl: 'Eval xr>',
        send_ai: '🤖 Send to AI', q4_title: '4 · Scientific Output & Packaging',
        tab_data: '🗂️ Data', tab_packages: '📦 CRAN Packages', tab_worktrees: '🌿 AI Worktrees',
        prev_plot: '◀ Prev', next_plot: 'Next ▶', dl_svg: '⬇ Download SVG',
        view_table: '🔍 View Table', prev_page: '◀ Prev Page', next_page: 'Next Page ▶',
        transpile_cran: '📦 Transpile CRAN (.R)', check_lock: '🔒 Check + xr.lock',
        wt_create: '🌿 Create Worktree', wt_run: '🤖 Run AI', wt_diff: '🔍 View Diff',
        wt_promote: '⬆️ Promote to Project', prov_export: '🧬 Export .xr-provenance.json',
        prov_verify: '✔ Verify Provenance',
        repl_ph: 'xr> console: e.g. View(mtcars) | head(mtcars, 5) | plot(mtcars$wt, mtcars$mpg)',
        intent_ph: "AI Co-Scientist: e.g. 'generate code that sums two random 3x3 matrices'"
      },
      es: {
        use_model: 'Usar Modelo', q1_title: '1 · Editor .xr & Bloc Implícito',
        run_line: '▶ Línea/Sel', add_cell: '# %% +Celda', save_to_r: '📂 Guardar en R/…',
        save: '💾 Guardar', format_lint: '✨ Alinear + Lintr', run_cells: '▶ Celdas',
        stop: '⏹ Parar', diags_label: 'Diagnósticos estáticos (xr.diagnostic.v1)',
        q3_title: '3 · Entorno (PROMSXP-safe) & DataFrames Inferidos',
        explore_table: 'Explorar tabla:', inferred_label: 'Esquemas inferidos automáticamente (sin anotaciones forzadas):',
        live_env_label: '.GlobalEnv vivo en xr-worker (sin forzar promesas):',
        q2_title: '2 · Consola Interactiva xr> & Co-Scientist IA',
        preset_3x3: 'Preset: Matrices 3x3', clear: '🧹 Limpiar', eval_repl: 'Evaluar xr>',
        send_ai: '🤖 Enviar a IA', q4_title: '4 · Salida Científica & Empaquetado',
        tab_data: '🗂️ Datos', tab_packages: '📦 Paquetes CRAN', tab_worktrees: '🌿 Worktrees IA',
        prev_plot: '◀ Anterior', next_plot: 'Siguiente ▶', dl_svg: '⬇ Descargar SVG',
        view_table: '🔍 Ver Tabla', prev_page: '◀ Pág Anterior', next_page: 'Pág Siguiente ▶',
        transpile_cran: '📦 Transpilar CRAN (.R)', check_lock: '🔒 Check + xr.lock',
        wt_create: '🌿 Crear Worktree', wt_run: '🤖 Ejecutar IA', wt_diff: '🔍 Ver Diff',
        wt_promote: '⬆️ Promover a Proyecto', prov_export: '🧬 Exportar .xr-provenance.json',
        prov_verify: '✔ Verificar Proveniencia',
        repl_ph: 'Consola xr>: ej. View(mtcars) | head(mtcars, 5) | plot(mtcars$wt, mtcars$mpg)',
        intent_ph: "Co-Scientist IA: ej. 'genera un codigo que sume dos matrices aleatorias de 3x3'"
      }
    };

    function setUiLang(lang) {
      const dict = UI_I18N[lang] || UI_I18N.en;
      document.documentElement.lang = lang === 'es' ? 'es' : 'en';
      document.querySelectorAll('[data-i18n]').forEach((el) => {
        const k = el.getAttribute('data-i18n');
        if (dict[k]) el.textContent = dict[k];
      });
      document.querySelectorAll('[data-i18n-placeholder]').forEach((el) => {
        const k = el.getAttribute('data-i18n-placeholder');
        if (dict[k]) el.placeholder = dict[k];
      });
    }

    Object.assign(window, {
      setUiLang,
      runCranCheck,
      toggleHitlMode,
      refreshWorktrees,
      createWorktreeSandbox,
      runInWorktreeSandbox,
      diffWorktreeSandbox,
      promoteWorktreeSandbox,
      removeWorktreeSandbox,
    });
"#;
