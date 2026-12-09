(() => {
  const QUICK_TAGS = [
    { id: 'ai-slop', label: 'AI slop' },
    { id: 'too-wordy', label: 'Too wordy' },
    { id: 'too-generic', label: 'Too generic' },
    { id: 'wrong-tone', label: 'Wrong tone' },
    { id: 'too-busy', label: 'Too busy' },
    { id: 'dizzying', label: 'Dizzying' },
    { id: 'off-brand', label: 'Off-brand' },
  ];

  const state = {
    theme: localStorage.getItem('tastelab:theme') === 'dark' ? 'dark' : 'light',
    narrowViewport: false,
    round: null,
    status: 'idle',
    activeIndex: 0, // 0..items.length - 1, or items.length for Summary
    feedback: null,
    saveTimer: null,
    profileScope: 'project',
    profileData: {
      user_path: '',
      user_content: '',
      project_path: '',
      project_content: '',
    },
  };

  const els = {
    roundTitle: document.getElementById('round-title'),
    ratedCounter: document.getElementById('rated-counter'),
    viewportToggle: document.getElementById('viewport-toggle'),
    themeToggle: document.getElementById('theme-toggle'),
    profileBtn: document.getElementById('profile-btn'),
    headerSubmitBtn: document.getElementById('header-submit-btn'),
    emptyState: document.getElementById('empty-state'),
    roundView: document.getElementById('round-view'),
    roundGoal: document.getElementById('round-goal'),
    itemStrip: document.getElementById('item-strip'),
    itemStage: document.getElementById('item-stage'),
    itemCategory: document.getElementById('item-category'),
    itemKindBadge: document.getElementById('item-kind-badge'),
    replayBtn: document.getElementById('replay-btn'),
    itemTitle: document.getElementById('item-title'),
    itemQuestion: document.getElementById('item-question'),
    stageViewport: document.getElementById('stage-viewport'),
    renderContainer: document.getElementById('render-container'),
    liveDiffs: document.getElementById('live-diffs'),
    tagBar: document.getElementById('tag-bar'),
    itemNote: document.getElementById('item-note'),
    saveIndicator: document.getElementById('save-indicator'),
    prevBtn: document.getElementById('prev-btn'),
    nextBtn: document.getElementById('next-btn'),
    summaryStage: document.getElementById('summary-stage'),
    submittedBanner: document.getElementById('submitted-banner'),
    summaryList: document.getElementById('summary-list'),
    overallNote: document.getElementById('overall-note'),
    submitRoundBtn: document.getElementById('submit-round-btn'),
    copySummaryBtn: document.getElementById('copy-summary-btn'),
    summaryCopyBtn: document.getElementById('summary-copy-btn'),
    drawerBackdrop: document.getElementById('drawer-backdrop'),
    profileDrawer: document.getElementById('profile-drawer'),
    drawerCloseBtn: document.getElementById('drawer-close-btn'),
    profilePath: document.getElementById('profile-path'),
    profileEditor: document.getElementById('profile-editor'),
    profileSaveBtn: document.getElementById('profile-save-btn'),
    profileStatus: document.getElementById('profile-status'),
  };

  function isSafeLocalhostUrl(raw) {
    try {
      const u = new URL(raw);
      return (
        u.protocol === 'http:' &&
        (u.hostname === 'localhost' || u.hostname === '127.0.0.1') &&
        u.port !== ''
      );
    } catch {
      return false;
    }
  }

  function clampHeight(h) {
    return Math.max(220, Math.min(720, Math.ceil(Number(h) || 320)));
  }

  function applyTheme() {
    document.documentElement.dataset.theme = state.theme;
    els.themeToggle.textContent = `Theme: ${state.theme === 'dark' ? 'Dark' : 'Light'}`;
    document.querySelectorAll('iframe.sketch-frame').forEach((frame) => {
      if (frame.contentWindow) {
        frame.contentWindow.postMessage({ type: 'tastelab:theme', theme: state.theme }, '*');
      }
    });
  }

  function applyViewport() {
    els.stageViewport.classList.toggle('narrow', state.narrowViewport);
    els.viewportToggle.textContent = state.narrowViewport
      ? 'Viewport: Narrow 520px'
      : 'Viewport: Full';
  }

  function createEmptyFeedback(round) {
    return {
      round_id: round.id,
      submitted_at: '',
      overall_note: '',
      items: round.items.map((it) => ({
        item_id: it.id,
        verdict: null,
        preferred_variant: null,
        tags: [],
        note: '',
        copy_edits: [],
      })),
    };
  }

  function normalizeFeedback(round, existing) {
    const base = createEmptyFeedback(round);
    if (!existing) return base;
    base.submitted_at = existing.submitted_at || '';
    base.overall_note = existing.overall_note || '';
    const byId = new Map((existing.items || []).map((it) => [it.item_id, it]));
    base.items = round.items.map((it) => {
      const prev = byId.get(it.id);
      return prev
        ? {
            item_id: it.id,
            verdict: prev.verdict || null,
            preferred_variant: prev.preferred_variant || null,
            tags: Array.isArray(prev.tags) ? prev.tags : [],
            note: prev.note || '',
            copy_edits: Array.isArray(prev.copy_edits) ? prev.copy_edits : [],
          }
        : {
            item_id: it.id,
            verdict: null,
            preferred_variant: null,
            tags: [],
            note: '',
            copy_edits: [],
          };
    });
    return base;
  }

  function currentItem() {
    if (!state.round) return null;
    return state.round.items[state.activeIndex] || null;
  }

  function feedbackFor(itemId) {
    if (!state.feedback) return null;
    return state.feedback.items.find((f) => f.item_id === itemId) || null;
  }

  function recordCopyEdit(itemId, edit) {
    const fb = feedbackFor(itemId);
    if (!fb) return;
    const idx = fb.copy_edits.findIndex(
      (e) => (e.variant_id || null) === (edit.variant_id || null) && e.slot_id === edit.slot_id
    );
    if (edit.before === edit.after) {
      if (idx !== -1) fb.copy_edits.splice(idx, 1);
    } else if (idx !== -1) {
      fb.copy_edits[idx] = edit;
    } else {
      fb.copy_edits.push(edit);
    }
    renderLiveDiffs();
    scheduleDraftSave();
  }

  function scheduleDraftSave() {
    if (!state.round || state.status === 'submitted') return;
    els.saveIndicator.textContent = 'Saving…';
    if (state.saveTimer) clearTimeout(state.saveTimer);
    state.saveTimer = setTimeout(async () => {
      try {
        await fetch(`/api/rounds/${encodeURIComponent(state.round.id)}/feedback`, {
          method: 'POST',
          headers: { 'Content-Type': 'application/json' },
          body: JSON.stringify(state.feedback),
        });
        els.saveIndicator.textContent = 'Draft saved';
      } catch {
        els.saveIndicator.textContent = 'Offline';
      }
    }, 300);
  }

  function updateHeader() {
    if (!state.round) {
      els.roundTitle.textContent = 'Waiting for round…';
      els.ratedCounter.hidden = true;
      els.headerSubmitBtn.hidden = true;
      return;
    }
    els.roundTitle.textContent = state.round.title;
    const rated = state.feedback.items.filter((i) => i.verdict !== null).length;
    els.ratedCounter.textContent = `${rated}/${state.round.items.length} rated`;
    els.ratedCounter.hidden = false;
    els.headerSubmitBtn.hidden = false;
    els.headerSubmitBtn.textContent =
      state.status === 'submitted' ? 'Submitted ✓' : 'Summary & Submit';
  }

  function renderStrip() {
    els.itemStrip.innerHTML = '';
    if (!state.round) return;
    state.round.items.forEach((item, idx) => {
      const fb = feedbackFor(item.id);
      const btn = document.createElement('button');
      btn.type = 'button';
      btn.className = `strip-pill${state.activeIndex === idx ? ' active' : ''}`;
      const dot = document.createElement('span');
      dot.className = `dot${fb && fb.verdict ? ` dot-${fb.verdict}` : ''}`;
      const label = document.createElement('span');
      label.textContent = `${idx + 1}. ${item.title}`;
      btn.append(dot, label);
      btn.addEventListener('click', () => {
        state.activeIndex = idx;
        renderActiveStage();
      });
      els.itemStrip.appendChild(btn);
    });

    const sumBtn = document.createElement('button');
    sumBtn.type = 'button';
    sumBtn.className = `strip-pill${state.activeIndex === state.round.items.length ? ' active' : ''}`;
    sumBtn.textContent = 'Summary & Submit';
    sumBtn.addEventListener('click', () => {
      state.activeIndex = state.round.items.length;
      renderActiveStage();
    });
    els.itemStrip.appendChild(sumBtn);
  }

  function createSandboxedSketchFrame(roundId, itemId, side) {
    const iframe = document.createElement('iframe');
    iframe.className = 'sketch-frame';
    iframe.setAttribute('sandbox', 'allow-scripts');
    iframe.dataset.itemId = itemId;
    if (side) iframe.dataset.side = side;
    const params = new URLSearchParams({ theme: state.theme });
    if (side) params.set('side', side);
    iframe.src = `/api/rounds/${encodeURIComponent(roundId)}/sketches/${encodeURIComponent(itemId)}?${params}`;
    return iframe;
  }

  function renderSketchStage(item) {
    els.renderContainer.innerHTML = '';
    const fb = feedbackFor(item.id);

    if (item.kind === 'ui' || item.kind === 'animation') {
      const card = document.createElement('div');
      card.className = 'frame-card';
      const iframe = createSandboxedSketchFrame(state.round.id, item.id, null);
      card.appendChild(iframe);
      els.renderContainer.appendChild(card);
    } else if (item.kind === 'pair' && item.pair) {
      const grid = document.createElement('div');
      grid.className = 'pair-grid';
      [
        { side: 'left', key: 'left', label: item.pair.left_label, btnText: 'Prefer A' },
        { side: 'right', key: 'right', label: item.pair.right_label, btnText: 'Prefer B' },
      ].forEach((col) => {
        const card = document.createElement('div');
        card.className = 'frame-card';
        const header = document.createElement('div');
        header.className = 'pair-col-header';
        const span = document.createElement('span');
        span.textContent = col.label;
        const btn = document.createElement('button');
        btn.type = 'button';
        btn.className = `btn btn-xs prefer-btn${fb.preferred_variant === col.key ? ' selected' : ''}`;
        btn.textContent = col.btnText;
        btn.addEventListener('click', () => {
          fb.preferred_variant = fb.preferred_variant === col.key ? null : col.key;
          renderSketchStage(item);
          scheduleDraftSave();
        });
        header.append(span, btn);
        const iframe = createSandboxedSketchFrame(state.round.id, item.id, col.side);
        card.append(header, iframe);
        grid.appendChild(card);
      });
      els.renderContainer.appendChild(grid);
    } else if (item.kind === 'copy') {
      const grid = document.createElement('div');
      grid.className = 'copy-grid';
      (item.copy_variants || []).forEach((variant) => {
        const isPref = fb.preferred_variant === variant.id;
        const card = document.createElement('div');
        card.className = `copy-card${isPref ? ' preferred' : ''}`;

        const header = document.createElement('div');
        header.className = 'copy-card-header';
        const title = document.createElement('strong');
        title.textContent = variant.label;
        const prefBtn = document.createElement('button');
        prefBtn.type = 'button';
        prefBtn.className = `btn btn-xs prefer-btn${isPref ? ' selected' : ''}`;
        prefBtn.textContent = isPref ? 'Preferred ✓' : 'Prefer variant';
        prefBtn.addEventListener('click', () => {
          fb.preferred_variant = isPref ? null : variant.id;
          renderSketchStage(item);
          scheduleDraftSave();
        });
        header.append(title, prefBtn);

        const slotsWrap = document.createElement('div');
        slotsWrap.className = 'copy-slots';
        (variant.slots || []).forEach((slot) => {
          const existingEdit = fb.copy_edits.find(
            (e) => e.variant_id === variant.id && e.slot_id === slot.id
          );
          const wrap = document.createElement('div');
          const lbl = document.createElement('div');
          lbl.className = 'copy-slot-label';
          const lblSpan = document.createElement('span');
          lblSpan.textContent = slot.label;
          lbl.appendChild(lblSpan);

          const editor = document.createElement('div');
          editor.className = `copy-slot-editor${existingEdit ? ' edited' : ''}`;
          editor.contentEditable = 'true';
          editor.textContent = existingEdit ? existingEdit.after : slot.text;
          editor.addEventListener('keydown', (ev) => {
            if (ev.key === 'Enter' && !ev.shiftKey) {
              ev.preventDefault();
              editor.blur();
            }
          });
          editor.addEventListener('blur', () => {
            const after = (editor.textContent || '').trim();
            editor.classList.toggle('edited', after !== slot.text);
            recordCopyEdit(item.id, {
              variant_id: variant.id,
              slot_id: slot.id,
              label: slot.label,
              before: slot.text,
              after,
            });
          });

          wrap.append(lbl, editor);
          slotsWrap.appendChild(wrap);
        });

        card.append(header, slotsWrap);
        grid.appendChild(card);
      });
      els.renderContainer.appendChild(grid);
    } else if (item.kind === 'url') {
      const card = document.createElement('div');
      card.className = 'frame-card';
      if (item.url && isSafeLocalhostUrl(item.url)) {
        const bar = document.createElement('div');
        bar.className = 'url-bar';
        const urlSpan = document.createElement('span');
        urlSpan.textContent = item.url;
        const link = document.createElement('a');
        link.href = item.url;
        link.target = '_blank';
        link.rel = 'noopener noreferrer';
        link.textContent = 'Open in new tab ↗';
        bar.append(urlSpan, link);

        const iframe = document.createElement('iframe');
        iframe.className = 'sketch-frame';
        iframe.style.height = '520px';
        iframe.src = item.url;
        card.append(bar, iframe);
      } else {
        const err = document.createElement('p');
        err.style.padding = '16px';
        err.textContent = 'Blocked URL: only http://localhost:* and http://127.0.0.1:* are permitted.';
        card.appendChild(err);
      }
      els.renderContainer.appendChild(card);
    }
  }

  function renderLiveDiffs() {
    const item = currentItem();
    if (!item) {
      els.liveDiffs.hidden = true;
      return;
    }
    const fb = feedbackFor(item.id);
    if (!fb || fb.copy_edits.length === 0) {
      els.liveDiffs.hidden = true;
      els.liveDiffs.innerHTML = '';
      return;
    }
    els.liveDiffs.hidden = false;
    els.liveDiffs.innerHTML = '';
    const title = document.createElement('strong');
    title.textContent = 'Inline copy edits captured:';
    els.liveDiffs.appendChild(title);
    fb.copy_edits.forEach((ed) => {
      const row = document.createElement('div');
      row.className = 'diff-line';
      const prefix = ed.variant_id ? `[${ed.variant_id} · ${ed.label}] ` : `[${ed.label}] `;
      const pSpan = document.createElement('span');
      pSpan.textContent = prefix;
      const beforeSpan = document.createElement('span');
      beforeSpan.className = 'diff-before';
      beforeSpan.textContent = ed.before;
      const arrow = document.createTextNode(' → ');
      const afterSpan = document.createElement('span');
      afterSpan.className = 'diff-after';
      afterSpan.textContent = ed.after;
      row.append(pSpan, beforeSpan, arrow, afterSpan);
      els.liveDiffs.appendChild(row);
    });
  }

  function renderFeedbackControls(item) {
    const fb = feedbackFor(item.id);
    document.querySelectorAll('.verdict-btn').forEach((btn) => {
      btn.classList.toggle('active', fb.verdict === btn.dataset.verdict);
    });

    els.tagBar.innerHTML = '';
    QUICK_TAGS.forEach((tag) => {
      const pill = document.createElement('button');
      pill.type = 'button';
      const active = fb.tags.includes(tag.id);
      pill.className = `tag-pill${active ? ' active' : ''}`;
      pill.textContent = tag.label;
      pill.addEventListener('click', () => {
        if (fb.tags.includes(tag.id)) {
          fb.tags = fb.tags.filter((t) => t !== tag.id);
        } else {
          fb.tags.push(tag.id);
        }
        renderFeedbackControls(item);
        scheduleDraftSave();
      });
      els.tagBar.appendChild(pill);
    });

    els.itemNote.value = fb.note || '';
    els.prevBtn.disabled = state.activeIndex === 0;
    els.nextBtn.textContent =
      state.activeIndex === state.round.items.length - 1 ? 'Summary →' : 'Next →';
  }

  function renderSummaryStage() {
    els.submittedBanner.hidden = state.status !== 'submitted';
    els.submitRoundBtn.disabled = state.status === 'submitted';
    els.submitRoundBtn.textContent =
      state.status === 'submitted' ? 'Submitted to agent ✓' : 'Submit to agent';
    els.overallNote.value = state.feedback.overall_note || '';

    els.summaryList.innerHTML = '';
    state.round.items.forEach((item, idx) => {
      const fb = feedbackFor(item.id);
      const card = document.createElement('div');
      card.className = 'summary-card';
      card.addEventListener('click', () => {
        state.activeIndex = idx;
        renderActiveStage();
      });

      const top = document.createElement('div');
      top.className = 'summary-card-top';
      const left = document.createElement('strong');
      left.textContent = `${idx + 1}. ${item.title}`;
      const badge = document.createElement('span');
      badge.className = 'item-kind-badge';
      badge.textContent = fb.verdict ? fb.verdict.toUpperCase() : 'UNRATED';
      top.append(left, badge);
      card.appendChild(top);

      if (fb.preferred_variant) {
        const pv = document.createElement('div');
        pv.className = 'summary-meta';
        pv.textContent = `Preferred variant: ${fb.preferred_variant}`;
        card.appendChild(pv);
      }
      if (fb.tags.length > 0) {
        const tg = document.createElement('div');
        tg.className = 'summary-meta';
        tg.textContent = `Tags: ${fb.tags.join(', ')}`;
        card.appendChild(tg);
      }
      if (fb.note) {
        const nt = document.createElement('div');
        nt.className = 'summary-meta';
        nt.textContent = `Note: "${fb.note}"`;
        card.appendChild(nt);
      }
      fb.copy_edits.forEach((ed) => {
        const diff = document.createElement('div');
        diff.className = 'summary-meta';
        diff.textContent = `Copy edit (${ed.label}): "${ed.before}" → "${ed.after}"`;
        card.appendChild(diff);
      });

      els.summaryList.appendChild(card);
    });
  }

  function renderActiveStage() {
    updateHeader();
    if (!state.round) {
      els.emptyState.hidden = false;
      els.roundView.hidden = true;
      return;
    }
    els.emptyState.hidden = true;
    els.roundView.hidden = false;
    els.roundGoal.textContent = state.round.goal;
    renderStrip();

    const isSummary = state.activeIndex >= state.round.items.length;
    els.itemStage.hidden = isSummary;
    els.summaryStage.hidden = !isSummary;

    if (isSummary) {
      renderSummaryStage();
      return;
    }

    const item = currentItem();
    if (item.category) {
      els.itemCategory.textContent = item.category;
      els.itemCategory.hidden = false;
    } else {
      els.itemCategory.hidden = true;
    }
    els.itemKindBadge.textContent = item.kind;
    els.replayBtn.hidden = item.kind !== 'animation';
    els.itemTitle.textContent = item.title;
    els.itemQuestion.textContent = item.question;

    renderSketchStage(item);
    renderLiveDiffs();
    renderFeedbackControls(item);
  }

  function formatMarkdownSummary() {
    if (!state.round || !state.feedback) return '';
    const lines = [`# TasteLab Feedback: ${state.round.title}`, ''];
    state.round.items.forEach((item, idx) => {
      const fb = feedbackFor(item.id);
      lines.push(`## ${idx + 1}. ${item.title} (${fb.verdict || 'unrated'})`);
      if (fb.preferred_variant) lines.push(`- Preferred: ${fb.preferred_variant}`);
      if (fb.tags.length) lines.push(`- Tags: ${fb.tags.join(', ')}`);
      if (fb.note) lines.push(`- Note: ${fb.note}`);
      fb.copy_edits.forEach((ed) => {
        lines.push(`- Copy edit [${ed.label}]: "${ed.before}" -> "${ed.after}"`);
      });
      lines.push('');
    });
    if (state.feedback.overall_note) {
      lines.push('## Overall Note', state.feedback.overall_note);
    }
    return lines.join('\n');
  }

  async function submitRound() {
    if (!state.round || state.status === 'submitted') return;
    els.submitRoundBtn.disabled = true;
    els.submitRoundBtn.textContent = 'Submitting…';
    try {
      const res = await fetch(`/api/rounds/${encodeURIComponent(state.round.id)}/submit`, {
        method: 'POST',
        headers: { 'Content-Type': 'application/json' },
        body: JSON.stringify(state.feedback),
      });
      if (!res.ok) throw new Error('submit failed');
      state.status = 'submitted';
      state.activeIndex = state.round.items.length;
      renderActiveStage();
    } catch {
      els.submitRoundBtn.disabled = false;
      els.submitRoundBtn.textContent = 'Retry Submit to agent';
    }
  }

  async function loadRound(roundId) {
    const endpoint = roundId
      ? `/api/rounds/${encodeURIComponent(roundId)}`
      : '/api/rounds/latest';
    const res = await fetch(endpoint);
    if (!res.ok) return;
    const data = await res.json();
    if (!data.round) {
      state.round = null;
      state.feedback = null;
      state.status = 'idle';
      renderActiveStage();
      return;
    }
    state.round = data.round;
    state.status = data.status || 'pending';
    state.feedback = normalizeFeedback(data.round, data.feedback);
    state.activeIndex = state.status === 'submitted' ? data.round.items.length : 0;
    const nextUrl = `/?round=${encodeURIComponent(data.round.id)}`;
    if (window.location.search !== `?round=${encodeURIComponent(data.round.id)}`) {
      window.history.replaceState(null, '', nextUrl);
    }
    renderActiveStage();
  }

  async function openProfileDrawer() {
    els.drawerBackdrop.hidden = false;
    els.profileDrawer.hidden = false;
    els.profileStatus.textContent = 'Loading…';
    try {
      const res = await fetch('/api/profile');
      if (res.ok) {
        state.profileData = await res.json();
      }
      syncDrawerEditor();
      els.profileStatus.textContent = '';
    } catch {
      els.profileStatus.textContent = 'Failed to load profile';
    }
  }

  function syncDrawerEditor() {
    document.querySelectorAll('.drawer-tab').forEach((tab) => {
      tab.classList.toggle('active', tab.dataset.scope === state.profileScope);
    });
    if (state.profileScope === 'project') {
      els.profilePath.textContent = state.profileData.project_path || '.tastelab/taste.md';
      els.profileEditor.value = state.profileData.project_content || '';
    } else {
      els.profilePath.textContent = state.profileData.user_path || '~/.config/tastelab/taste.md';
      els.profileEditor.value = state.profileData.user_content || '';
    }
  }

  function closeProfileDrawer() {
    els.drawerBackdrop.hidden = true;
    els.profileDrawer.hidden = true;
  }

  async function saveActiveProfile() {
    const content = els.profileEditor.value;
    els.profileStatus.textContent = 'Saving…';
    try {
      const res = await fetch(`/api/profile/${state.profileScope}`, {
        method: 'PUT',
        headers: { 'Content-Type': 'application/json' },
        body: JSON.stringify({ content }),
      });
      if (!res.ok) throw new Error('save failed');
      if (state.profileScope === 'project') {
        state.profileData.project_content = content;
      } else {
        state.profileData.user_content = content;
      }
      els.profileStatus.textContent = 'Saved ✓';
    } catch {
      els.profileStatus.textContent = 'Save failed';
    }
  }

  els.themeToggle.addEventListener('click', () => {
    state.theme = state.theme === 'dark' ? 'light' : 'dark';
    localStorage.setItem('tastelab:theme', state.theme);
    applyTheme();
  });

  els.viewportToggle.addEventListener('click', () => {
    state.narrowViewport = !state.narrowViewport;
    applyViewport();
  });

  els.headerSubmitBtn.addEventListener('click', () => {
    if (!state.round) return;
    state.activeIndex = state.round.items.length;
    renderActiveStage();
  });

  els.replayBtn.addEventListener('click', () => {
    document.querySelectorAll('iframe.sketch-frame').forEach((frame) => {
      frame.src = frame.src;
    });
  });

  document.querySelectorAll('.verdict-btn').forEach((btn) => {
    btn.addEventListener('click', () => {
      const item = currentItem();
      if (!item) return;
      const fb = feedbackFor(item.id);
      const v = btn.dataset.verdict;
      fb.verdict = fb.verdict === v ? null : v;
      updateHeader();
      renderStrip();
      renderFeedbackControls(item);
      scheduleDraftSave();
    });
  });

  els.itemNote.addEventListener('input', () => {
    const item = currentItem();
    if (!item) return;
    feedbackFor(item.id).note = els.itemNote.value;
    scheduleDraftSave();
  });

  els.overallNote.addEventListener('input', () => {
    if (!state.feedback) return;
    state.feedback.overall_note = els.overallNote.value;
    scheduleDraftSave();
  });

  els.prevBtn.addEventListener('click', () => {
    if (state.activeIndex > 0) {
      state.activeIndex -= 1;
      renderActiveStage();
    }
  });

  els.nextBtn.addEventListener('click', () => {
    if (state.round && state.activeIndex < state.round.items.length) {
      state.activeIndex += 1;
      renderActiveStage();
    }
  });

  els.submitRoundBtn.addEventListener('click', submitRound);

  const handleCopySummary = async (btn) => {
    const md = formatMarkdownSummary();
    try {
      await navigator.clipboard.writeText(md);
      const prev = btn.textContent;
      btn.textContent = 'Copied!';
      setTimeout(() => {
        btn.textContent = prev;
      }, 1500);
    } catch {
      // Clipboard API unavailable
    }
  };
  els.copySummaryBtn.addEventListener('click', () => handleCopySummary(els.copySummaryBtn));
  els.summaryCopyBtn.addEventListener('click', () => handleCopySummary(els.summaryCopyBtn));

  els.profileBtn.addEventListener('click', openProfileDrawer);
  els.drawerCloseBtn.addEventListener('click', closeProfileDrawer);
  els.drawerBackdrop.addEventListener('click', closeProfileDrawer);
  els.profileSaveBtn.addEventListener('click', saveActiveProfile);

  document.querySelectorAll('.drawer-tab').forEach((tab) => {
    tab.addEventListener('click', () => {
      if (state.profileScope === 'project') {
        state.profileData.project_content = els.profileEditor.value;
      } else {
        state.profileData.user_content = els.profileEditor.value;
      }
      state.profileScope = tab.dataset.scope;
      els.profileStatus.textContent = '';
      syncDrawerEditor();
    });
  });

  window.addEventListener('message', (ev) => {
    const msg = ev.data;
    if (!msg || typeof msg !== 'object') return;
    if (msg.type === 'tastelab:resize' && msg.itemId) {
      document.querySelectorAll('iframe.sketch-frame').forEach((frame) => {
        const sameItem = frame.dataset.itemId === msg.itemId;
        const sameSide = (frame.dataset.side || null) === (msg.side || null);
        if (sameItem && sameSide) {
          frame.style.height = `${clampHeight(msg.height)}px`;
        }
      });
    } else if (msg.type === 'tastelab:copy_edit' && msg.itemId && msg.slotId) {
      recordCopyEdit(msg.itemId, {
        variant_id: null,
        slot_id: String(msg.slotId),
        label: String(msg.label || msg.slotId),
        before: String(msg.before ?? ''),
        after: String(msg.after ?? ''),
      });
    }
  });

  window.addEventListener('keydown', (ev) => {
    if (!state.round || !els.profileDrawer.hidden) return;
    const target = ev.target;
    if (
      target &&
      (target.tagName === 'TEXTAREA' ||
        target.tagName === 'INPUT' ||
        target.isContentEditable)
    ) {
      return;
    }
    if (ev.metaKey || ev.ctrlKey || ev.altKey) return;

    const key = ev.key.toLowerCase();
    const item = currentItem();
    if (item && (key === 'a' || key === 'm' || key === 'r')) {
      const map = { a: 'accept', m: 'maybe', r: 'reject' };
      const fb = feedbackFor(item.id);
      const v = map[key];
      fb.verdict = fb.verdict === v ? null : v;
      updateHeader();
      renderStrip();
      renderFeedbackControls(item);
      scheduleDraftSave();
    } else if (ev.key === 'ArrowLeft' && state.activeIndex > 0) {
      state.activeIndex -= 1;
      renderActiveStage();
    } else if (ev.key === 'ArrowRight' && state.activeIndex < state.round.items.length) {
      state.activeIndex += 1;
      renderActiveStage();
    }
  });

  function connectSse() {
    const es = new EventSource('/api/events');
    es.addEventListener('round_created', (ev) => {
      try {
        const payload = JSON.parse(ev.data);
        loadRound(payload.round_id);
      } catch {
        loadRound(null);
      }
    });
    es.addEventListener('round_submitted', (ev) => {
      try {
        const payload = JSON.parse(ev.data);
        if (state.round && state.round.id === payload.round_id) {
          state.status = 'submitted';
          renderActiveStage();
        }
      } catch {
        // ignore
      }
    });
    es.addEventListener('profile_updated', async () => {
      if (!els.profileDrawer.hidden) {
        const res = await fetch('/api/profile');
        if (res.ok) {
          state.profileData = await res.json();
          syncDrawerEditor();
        }
      }
    });
  }

  applyTheme();
  applyViewport();
  const initialRound = new URLSearchParams(window.location.search).get('round');
  loadRound(initialRound);
  connectSse();
})();
