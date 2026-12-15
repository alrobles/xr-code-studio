//! Client-side CodeMirror 6 editor, `xr.diagnostic.v1` inline linting,
//! context-aware `.xr` / R autocompletion, and RStudio shortcut helpers.

pub const UI_EDITOR_JS: &str = r#"
    let cmView = null;
    const editorProxy = {
      id: 'editor',
      get value() { return cmView ? cmView.state.doc.toString() : (document.getElementById('editor')?.value || ''); },
      set value(v) {
        const text = String(v ?? '');
        const raw = document.getElementById('editor');
        if (raw) raw.value = text;
        if (cmView && cmView.state.doc.toString() !== text) {
          cmView.dispatch({ changes: { from: 0, to: cmView.state.doc.length, insert: text } });
        }
      },
      get selectionStart() { return cmView ? cmView.state.selection.main.from : 0; },
      get selectionEnd() { return cmView ? cmView.state.selection.main.to : 0; },
      focus() { if (cmView) cmView.focus(); },
      setSelectionRange(a, b) {
        if (cmView) {
          const len = cmView.state.doc.length;
          cmView.dispatch({ selection: { anchor: Math.min(a, len), head: Math.min(b, len) } });
        }
      }
    };

    function getEditorElement() { return editorProxy; }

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
    }

    function adjustFontSize(delta) { applyFontSize(codeFontPx + delta); }

    function applyServerEditorSource(newSource) {
      if (typeof newSource !== 'string') return false;
      const changed = editorProxy.value !== newSource;
      if (changed) editorProxy.value = newSource;
      editorDirty = false;
      pushCm6Diagnostics((lastState && lastState.diagnostics) || []);
      return changed;
    }

    function pushCm6Diagnostics(diags) {
      if (!cmView || !window.CM6) return;
      const docLen = cmView.state.doc.length;
      const mapped = [];
      for (const d of (diags || [])) {
        const sp = d.primary_span || {};
        let from = Math.min(Math.max(0, Number(sp.byte_start ?? 0)), docLen);
        let to = Math.min(Math.max(from, Number(sp.byte_end ?? (from + 1))), docLen);
        if (from === to && to < docLen) to = from + 1;
        const sev = d.severity === 'error' ? 'error' : (d.severity === 'warning' ? 'warning' : 'info');
        const actions = [];
        for (const fix of (d.fixes || [])) {
          if (fix.edits && fix.edits.length > 0) {
            actions.push({
              name: fix.title || 'Apply fix',
              apply(view) {
                const changes = fix.edits.map(e => ({
                  from: Math.min(e.span?.byte_start ?? 0, view.state.doc.length),
                  to: Math.min(e.span?.byte_end ?? 0, view.state.doc.length),
                  insert: e.replacement ?? ''
                }));
                view.dispatch({ changes });
                editorDirty = true;
              }
            });
          }
        }
        mapped.push({ from, to, severity: sev, message: `[${d.code}] ${d.message}`, actions });
      }
      cmView.dispatch(window.CM6.setDiagnostics(cmView.state, mapped));
    }

    function xrStreamParser() {
      return {
        token(stream) {
          if (stream.eatSpace()) return null;
          if (stream.match(/^#\s*%%.*/)) return 'heading';
          if (stream.match(/^#.*/)) return 'comment';
          if (stream.match(/^"(?:\\.|[^"\\])*"/) || stream.match(/^'(?:\\.|[^'\\])*'/)) return 'string';
          if (stream.match(/^(<<-|<-|->>|->|\|>|<:|:::|::|%[^%\s]+%|~)/)) return 'operator';
          if (stream.match(/^!na\b/) || stream.match(/^(?:type|DataFrame|Matrix|Vector|List|Numeric|Integer|Character|Logical|Formula|Scoped|Dynamic)\b/)) return 'typeName';
          if (stream.match(/^(?:function|if|else|for|in|while|repeat|next|break|return|switch|library|require)\b/)) return 'keyword';
          if (stream.match(/^(?:TRUE|FALSE|NULL|Inf|NaN|NA_integer_|NA_real_|NA_character_|NA_complex_|NA)\b/)) return 'atom';
          if (stream.match(/^(?:0x[0-9a-fA-F]+|\d+(?:\.\d+)?(?:[eE][+-]?\d+)?L?)/)) return 'number';
          if (stream.match(/^[A-Za-z.][A-Za-z0-9_.]*(?=\s*\()/)) return 'function';
          stream.next();
          return null;
        }
      };
    }

    function xrCompletions(ctx) {
      const word = ctx.matchBefore(/[A-Za-z0-9_.!$:]*/);
      if (!word || (word.from === word.to && !ctx.explicit)) return null;
      const items = [
        { label: 'Numeric', type: 'type' },
        { label: 'Numeric!na', type: 'type' },
        { label: 'Integer', type: 'type' },
        { label: 'Integer!na', type: 'type' },
        { label: 'Logical', type: 'type' },
        { label: 'Character', type: 'type' },
        { label: 'DataFrame', type: 'type' },
        { label: 'Matrix', type: 'type' },
        { label: 'Formula', type: 'type' },
        { label: 'function', type: 'keyword' },
        { label: 'return', type: 'keyword' },
        { label: 'library', type: 'function' },
        { label: 'subset', type: 'function' },
      ];
      for (const b of ((lastState && lastState.env_bindings) || [])) {
        items.push({ label: b.name, type: 'variable', detail: b.annotation || '' });
      }
      for (const df of ((lastState && lastState.dataframes) || [])) {
        for (const col of (df.columns || [])) {
          items.push({ label: `${df.binding}$${col[0]}`, type: 'property', detail: col[1] });
        }
      }
      return { from: word.from, options: items, validFor: /^[A-Za-z0-9_.!$:]*$/ };
    }

    function initCodeMirror6() {
      const host = document.getElementById('cm6Mount');
      if (!host || !window.CM6 || cmView) return;
      const C = window.CM6;
      const xrLang = C.StreamLanguage.define(xrStreamParser());
      const xrHighlight = C.HighlightStyle.define([
        { tag: C.tags.keyword, color: '#c084fc', fontWeight: '600' },
        { tag: C.tags.operator, color: '#38bdf8', fontWeight: '600' },
        { tag: C.tags.typeName, color: '#fbbf24' },
        { tag: C.tags.string, color: '#4ade80' },
        { tag: C.tags.comment, color: '#64748b', fontStyle: 'italic' },
        { tag: C.tags.heading, color: '#22d3ee', fontWeight: '700' },
        { tag: C.tags.number, color: '#fb923c' },
        { tag: C.tags.atom, color: '#f472b6' },
      ]);
      const xrKeymap = C.keymap.of([
        { key: 'Alt--', run: () => { insertSmartOperator(editorProxy, '<-'); return true; } },
        { key: 'Alt-Shift-m', run: () => { insertSmartOperator(editorProxy, '|>'); return true; } },
        { key: 'Mod-Shift-m', run: () => { insertSmartOperator(editorProxy, '|>'); return true; } },
        { key: 'Mod-Enter', run: () => { runEditorLineOrSelection(); return true; } },
        { key: 'Mod-Shift-Enter', run: () => { sourceActiveBuffer(); return true; } },
        { key: 'Alt-Shift-f', run: () => { formatAndLintEditor(); return true; } },
        { key: 'Mod-s', run: () => { saveEditor(); return true; } },
        { key: 'Mod-/', run: () => { toggleLineComment(); return true; } },
      ]);
      const updateListener = C.EditorView.updateListener.of(u => {
        if (u.docChanged) editorDirty = true;
      });
      cmView = new C.EditorView({
        doc: '',
        parent: host,
        extensions: [
          C.lineNumbers(),
          C.highlightActiveLineGutter(),
          C.highlightActiveLine(),
          C.drawSelection(),
          C.history(),
          C.lintGutter(),
          C.linter(null),
          xrLang,
          C.syntaxHighlighting(xrHighlight),
          C.autocompletion({ override: [xrCompletions] }),
          xrKeymap,
          C.keymap.of([...C.defaultKeymap, ...C.historyKeymap]),
          updateListener,
        ],
      });
    }

    function insertSmartOperator(el, op) {
      if (el === editorProxy && cmView) {
        const s = cmView.state.selection.main.from;
        const e = cmView.state.selection.main.to;
        const doc = cmView.state.doc.toString();
        const before = doc.slice(0, s);
        const after = doc.slice(e);
        const lead = (before.length === 0 || /[ \t\n(\[{]$/.test(before)) ? '' : ' ';
        const trail = /^[ \t]/.test(after) ? '' : ' ';
        const text = `${lead}${op}${trail}`;
        cmView.dispatch({ changes: { from: s, to: e, insert: text }, selection: { anchor: s + text.length } });
        cmView.focus();
        editorDirty = true;
        return;
      }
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
    }

    let lastFocusedCodeEl = null;
    function insertFromToolbar(op) {
      const target = lastFocusedCodeEl || editorProxy;
      insertSmartOperator(target, op);
    }

    function insertCellDivider() {
      const pos = editorProxy.selectionStart;
      const before = editorProxy.value.slice(0, pos);
      const prefix = before.length === 0 || before.endsWith('\n') ? '' : '\n';
      const chunk = `${prefix}# %% cell\n`;
      if (cmView) {
        cmView.dispatch({ changes: { from: pos, to: pos, insert: chunk }, selection: { anchor: pos + chunk.length } });
        cmView.focus();
        editorDirty = true;
      }
    }

    function toggleLineComment() {
      if (cmView && window.CM6 && window.CM6.toggleComment) {
        window.CM6.toggleComment(cmView);
        cmView.focus();
        editorDirty = true;
      }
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

    window.xrcsMeasureTypingLatency = function(linesCount = 10000, editsCount = 100) {
      initCodeMirror6();
      const lines = [];
      for (let i = 0; i < linesCount; i++) lines.push(`v_${i} <: Numeric <- ${i}.0 + 1.0`);
      const bigDoc = lines.join('\n') + '\n';
      cmView.dispatch({ changes: { from: 0, to: cmView.state.doc.length, insert: bigDoc } });
      const samples = [];
      for (let k = 0; k < editsCount; k++) {
        const pos = Math.min(20 + (k % 10), cmView.state.doc.length);
        const t0 = performance.now();
        cmView.dispatch({ changes: { from: pos, to: pos, insert: 'x' }, selection: { anchor: pos + 1 } });
        cmView.coordsAtPos(pos + 1);
        samples.push(performance.now() - t0);
      }
      samples.sort((a, b) => a - b);
      const p50 = samples[Math.floor(samples.length * 0.50)] || 0;
      const p95 = samples[Math.min(samples.length - 1, Math.floor(samples.length * 0.95))] || 0;
      const max = samples[samples.length - 1] || 0;
      const domLines = document.querySelectorAll('#cm6Mount .cm-line').length;
      return { lines: linesCount, edits: editsCount, p50_ms: p50, p95_ms: p95, max_ms: max, rendered_dom_lines: domLines };
    };
"#;
