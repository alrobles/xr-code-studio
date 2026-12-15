//! Client-side editor, typography scaling, syntax highlighting, and RStudio shortcut helpers.

pub const UI_EDITOR_JS: &str = r#"
    function applyFontSize(px) {
      const clamped = Math.max(13, Math.min(24, Number(px) || 16));
      codeFontPx = clamped;
      const root = document.documentElement.style;
      root.setProperty('--code-font', `${clamped}px`);
      root.setProperty('--code-lh', `${Math.round(clamped * 1.56)}px`);
      root.setProperty('--mono-font', `${Math.max(12.5, clamped - 1.5)}px`);
      root.setProperty('--ui-font', `${Math.max(13.5, clamped - 1)}px`);
      root.setProperty('--ctrl-font', `${Math.max(13, clamped - 2)}px`);
      root.setProperty('--sub-font', `${Math.max(12.5, clamped - 2.5)}px`);
      root.setProperty('--badge-font', `${Math.max(11.5, clamped - 3.5)}px`);
      root.setProperty('--h3-font', `${Math.max(15, clamped + 0.5)}px`);
      root.setProperty('--brand-font', `${Math.max(16, clamped + 2)}px`);
      const pill = document.getElementById('fontSizePill');
      if (pill) pill.textContent = `${clamped}px`;
      if (window.localStorage) window.localStorage.setItem('xrcs_code_font_px', String(clamped));
      syncEditorHighlight();
    }

    function adjustFontSize(delta) {
      applyFontSize(codeFontPx + delta);
    }

    function applyServerEditorSource(newSource) {
      const ed = document.getElementById('editor');
      if (!ed || typeof newSource !== 'string') return false;
      const changed = ed.value !== newSource;
      if (changed) {
        const prevScroll = ed.scrollTop;
        const wasFocused = document.activeElement === ed;
        const pos = Math.min(ed.selectionStart ?? newSource.length, newSource.length);
        ed.value = newSource;
        if (wasFocused) ed.setSelectionRange(pos, pos);
        ed.scrollTop = prevScroll;
      }
      editorDirty = false;
      syncEditorHighlight();
      return changed;
    }

    function escHtml(s) {
      return String(s)
        .replace(/&/g, '&amp;')
        .replace(/</g, '&lt;')
        .replace(/>/g, '&gt;')
        .replace(/"/g, '&quot;')
        .replace(/'/g, '&#39;');
    }

    const XR_TOK_RE = /(#\s*%%[^\n]*|#[^\n]*|"(?:\\.|[^"\\])*"|'(?:\\.|[^'\\])*'|<<-|<-|->>|->|\|>|<:|:::|::|%[^%\s]+%|~|!na\b|\b(?:function|if|else|for|in|while|repeat|next|break|return|switch|library|require)\b|\b(?:TRUE|FALSE|NULL|Inf|NaN|NA_integer_|NA_real_|NA_character_|NA_complex_|NA)\b|\b(?:type|DataFrame|Matrix|Vector|List|Numeric|Integer|Character|Logical|Formula|Scoped|Dynamic)\b|\b(?:0x[0-9a-fA-F]+|\d+(?:\.\d+)?(?:[eE][+-]?\d+)?L?)\b|\b([A-Za-z.][A-Za-z0-9_.]*)(?=\s*\())/g;

    function highlightXr(code) {
      let html = '';
      let last = 0;
      XR_TOK_RE.lastIndex = 0;
      for (const m of code.matchAll(XR_TOK_RE)) {
        const idx = m.index;
        if (idx > last) html += escHtml(code.slice(last, idx));
        const tok = m[0];
        let cls = 'tok-fn';
        if (tok.startsWith('#')) cls = /^#\s*%%/.test(tok) ? 'tok-cell' : 'tok-com';
        else if (tok.startsWith('"') || tok.startsWith("'")) cls = 'tok-str';
        else if (/^(<<-|<-|->>|->|\|>|<:|:::|::|%[^%\s]+%|~)$/.test(tok)) cls = 'tok-op';
        else if (/^(function|if|else|for|in|while|repeat|next|break|return|switch|library|require)$/.test(tok)) cls = 'tok-kw';
        else if (/^(TRUE|FALSE|NULL|Inf|NaN|NA_integer_|NA_real_|NA_character_|NA_complex_|NA)$/.test(tok)) cls = 'tok-lit';
        else if (/^(!na|type|DataFrame|Matrix|Vector|List|Numeric|Integer|Character|Logical|Formula|Scoped|Dynamic)$/.test(tok)) cls = 'tok-ty';
        else if (/^(0x|\d)/.test(tok)) cls = 'tok-num';
        html += `<span class="${cls}">${escHtml(tok)}</span>`;
        last = idx + tok.length;
      }
      if (last < code.length) html += escHtml(code.slice(last));
      if (code.endsWith('\n')) html += ' ';
      return html;
    }

    function syncEditorHighlight() {
      const ed = document.getElementById('editor');
      const hl = document.getElementById('editorHighlight');
      const gutter = document.getElementById('lineGutter');
      if (!ed || !hl || !gutter) return;
      const code = ed.value;
      hl.innerHTML = highlightXr(code);
      hl.scrollTop = ed.scrollTop;
      hl.scrollLeft = ed.scrollLeft;

      const lineSev = {};
      for (const d of (lastState && lastState.diagnostics) || []) {
        const ln = d.primary_span && d.primary_span.utf8_1based && d.primary_span.utf8_1based.start_line;
        if (!ln) continue;
        if (d.severity === 'error' || !lineSev[ln]) lineSev[ln] = d.severity;
      }
      const totalLines = Math.max(1, code.split('\n').length);
      let gHtml = '';
      for (let i = 1; i <= totalLines; i++) {
        const sev = lineSev[i];
        const cls = sev === 'error' ? 'lg-err' : (sev === 'warning' ? 'lg-warn' : '');
        gHtml += cls ? `<span class="${cls}">${i}</span>\n` : `${i}\n`;
      }
      gutter.innerHTML = gHtml;
      gutter.scrollTop = ed.scrollTop;
    }

    function insertSmartOperator(el, op) {
      if (!el) return;
      const start = el.selectionStart ?? el.value.length;
      const end = el.selectionEnd ?? el.value.length;
      const before = el.value.slice(0, start);
      const after = el.value.slice(end);
      const lead = (before.length === 0 || /[ \t\n(\[{]$/.test(before)) ? '' : ' ';
      const trail = /^[ \t]/.test(after) ? '' : ' ';
      const text = `${lead}${op}${trail}`;
      el.value = before + text + after;
      const pos = start + text.length;
      el.focus();
      el.setSelectionRange(pos, pos);
      if (el.id === 'editor') {
        editorDirty = true;
        syncEditorHighlight();
      }
    }

    let lastFocusedCodeEl = null;
    function insertFromToolbar(op) {
      const target = lastFocusedCodeEl || document.getElementById('editor');
      insertSmartOperator(target, op);
    }

    function insertCellDivider() {
      const ed = document.getElementById('editor');
      const pos = ed.selectionStart ?? ed.value.length;
      const before = ed.value.slice(0, pos);
      const prefix = before.length === 0 || before.endsWith('\n') ? '' : '\n';
      const chunk = `${prefix}# %% celda\n`;
      ed.value = before + chunk + ed.value.slice(pos);
      const next = pos + chunk.length;
      ed.focus();
      ed.setSelectionRange(next, next);
      editorDirty = true;
      syncEditorHighlight();
    }

    function toggleLineComment() {
      const ed = document.getElementById('editor');
      const s = ed.selectionStart ?? 0;
      const e = ed.selectionEnd ?? 0;
      const ls = ed.value.lastIndexOf('\n', Math.max(0, s - 1)) + 1;
      let le = ed.value.indexOf('\n', e);
      if (le === -1) le = ed.value.length;
      const block = ed.value.slice(ls, le);
      const lines = block.split('\n');
      const allCommented = lines.every(l => /^\s*#/.test(l));
      const updated = lines.map(l => allCommented ? l.replace(/^(\s*)#\s?/, '$1') : `# ${l}`).join('\n');
      ed.value = ed.value.slice(0, ls) + updated + ed.value.slice(le);
      ed.focus();
      ed.setSelectionRange(ls, ls + updated.length);
      editorDirty = true;
      syncEditorHighlight();
    }

    function handleRStudioShortcuts(e, el) {
      const isAssign = e.altKey && !e.ctrlKey && !e.metaKey && !e.shiftKey &&
        (e.key === '-' || e.key === '–' || e.code === 'Minus' || e.code === 'NumpadSubtract');
      if (isAssign) { e.preventDefault(); insertSmartOperator(el, '<-'); return true; }
      const isPipe = (((e.altKey && !e.ctrlKey && !e.metaKey) || ((e.ctrlKey || e.metaKey) && !e.altKey)) &&
        e.shiftKey && (e.code === 'KeyM' || e.key === 'm' || e.key === 'M'));
      if (isPipe) { e.preventDefault(); insertSmartOperator(el, '|>'); return true; }
      return false;
    }
"#;
