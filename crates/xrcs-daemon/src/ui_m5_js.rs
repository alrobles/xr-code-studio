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

    Object.assign(window, {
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
