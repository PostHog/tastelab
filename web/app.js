(() => {
  'use strict';

  const $ = (id) => document.getElementById(id);
  const el = (tag, props = {}, ...kids) => {
    const node = document.createElement(tag);
    for (const [k, v] of Object.entries(props)) {
      if (k === 'class') node.className = v;
      else if (k === 'text') node.textContent = v;
      else if (k.startsWith('on')) node.addEventListener(k.slice(2), v);
      else if (v !== null && v !== undefined && v !== false) node.setAttribute(k, v === true ? '' : v);
    }
    node.append(...kids.filter(Boolean));
    return node;
  };

  const FAVICON = (accent) =>
    'data:image/svg+xml,' +
    encodeURIComponent(
      `<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24"><rect width="24" height="24" rx="6" fill="#141413"/><rect x="4" y="7" width="7" height="11" rx="1.5" fill="#f3f1ec"/><rect x="13" y="5.5" width="7" height="11" rx="1.5" fill="${accent}" transform="rotate(6 16.5 11)"/></svg>`
    );

  const state = {
    session: null,
    status: 'idle', // idle | pending | generating | finished
    feedback: new Map(), // batch index -> BatchFeedback
    viewIndex: null, // batch index on screen
    itemIndex: 0,
    pinMode: false,
    openPin: null, // { itemId, side, x_pct, y_pct, target, index }
    phone: false,
    sending: false,
    waitingSince: null,
  };

  // ---------- telemetry (opt-in) ----------
  // Event properties carry kinds, counts and actions only, never titles, questions or typed text.

  const POSTHOG_KEY = 'phc_pRmaQMfgnM8QDXquTDwQtKPgFTt5yB9dThij9QLqySoh';
  const POSTHOG_HOST = 'https://us.i.posthog.com';
  const telemetry = { settings: null, started: false };

  function track(event, props) {
    if (telemetry.started && window.posthog) window.posthog.capture(event, props);
  }
  function trackError(err, context) {
    if (telemetry.started && window.posthog) window.posthog.captureException(err, { context });
  }

  function startPosthog() {
    if (telemetry.started || !telemetry.settings || telemetry.settings.consent !== true) return;
    telemetry.started = true;
    // Official loader stub: queues calls until array.js arrives from the PostHog CDN.
    !function(t,e){var o,n,p,r;e.__SV||(window.posthog&&window.posthog.__loaded)||(window.posthog=e,e._i=[],e.init=function(i,s,a){function g(t,e){var o=e.split(".");2==o.length&&(t=t[o[0]],e=o[1]),t[e]=function(){t.push([e].concat(Array.prototype.slice.call(arguments,0)))}}(p=t.createElement("script")).type="text/javascript",p.crossOrigin="anonymous",p.async=!0,p.src=s.api_host.replace(".i.posthog.com","-assets.i.posthog.com")+"/static/array.js",(r=t.getElementsByTagName("script")[0]).parentNode.insertBefore(p,r);var u=e;for(void 0!==a?u=e[a]=[]:a="posthog",u.people=u.people||[],u.toString=function(t){var e="posthog";return"posthog"!==a&&(e+="."+a),t||(e+=" (stub)"),e},u.people.toString=function(){return u.toString(1)+".people (stub)"},o="init capture register register_once unregister identify alias set_config reset opt_in_capturing opt_out_capturing has_opted_out_capturing captureException startSessionRecording stopSessionRecording get_distinct_id".split(" "),n=0;n<o.length;n++)g(u,o[n]);e._i.push([i,s,a])},e.__SV=1)}(document,window.posthog||[]);
    window.posthog.init(POSTHOG_KEY, {
      api_host: POSTHOG_HOST,
      // Same id on every port: the server keeps it in the user's config directory.
      bootstrap: { distinctID: telemetry.settings.anon_id, isIdentifiedID: false },
      person_profiles: 'always',
      persistence: 'localStorage',
      capture_pageview: true,
      capture_pageleave: true,
      autocapture: true,
      capture_exceptions: true,
      disable_session_recording: false,
      session_recording: { maskAllInputs: true, maskTextSelector: '.ph-mask' },
      mask_all_element_attributes: true,
      ip: false,
    });
    if (window.posthog.get_distinct_id && window.posthog.get_distinct_id() !== telemetry.settings.anon_id) {
      window.posthog.identify(telemetry.settings.anon_id);
    }
    window.posthog.register({ app: 'tastelab', app_version: telemetry.settings.app_version });
  }

  function renderTelemetry() {
    const t = telemetry.settings;
    $('consent').hidden = !t || t.consent !== null;
    const toggle = $('telemetry-toggle');
    toggle.hidden = !t || t.disabled_by_env || t.consent === null;
    if (t) toggle.textContent = t.consent ? 'Stop sharing usage data' : 'Share usage data';
  }

  async function setConsent(consent) {
    try {
      const res = await fetch('/api/telemetry', {
        method: 'POST',
        headers: { 'Content-Type': 'application/json' },
        body: JSON.stringify({ consent }),
      });
      if (!res.ok) throw new Error(await res.text());
      telemetry.settings = await res.json();
    } catch {
      toast('Couldn’t save your choice. Is tastelab still running?');
      return;
    }
    if (consent) {
      startPosthog();
      track('telemetry_consent_given');
    } else if (telemetry.started) {
      window.posthog.opt_out_capturing();
      window.posthog.stopSessionRecording();
      telemetry.started = false;
    }
    renderTelemetry();
  }

  fetch('/api/telemetry')
    .then((r) => (r.ok ? r.json() : null))
    .then((t) => {
      telemetry.settings = t;
      if (t && t.consent && window.posthog && window.posthog.has_opted_out_capturing && window.posthog.has_opted_out_capturing()) {
        window.posthog.opt_in_capturing();
      }
      startPosthog();
      renderTelemetry();
    })
    .catch(() => {});

  const kindsOf = (b) => [...new Set(b.items.map((it) => (it.kind === 'question' ? `question:${(it.response || { kind: 'text' }).kind}` : it.kind)))];
  let stepShownAt = 0;
  let lastTrackedStep = null;

  fetch('/api/version')
    .then((r) => r.json())
    .then((v) => {
      if (!v.latest) return;
      const note = $('update-note');
      note.append(`tastelab ${v.latest} is out. Run `, el('code', { text: 'tastelab update' }));
      note.hidden = false;
    })
    .catch(() => {});

  const darkQuery = window.matchMedia('(prefers-color-scheme: dark)');
  const theme = () => (darkQuery.matches ? 'dark' : 'light');

  // ---------- data helpers ----------

  const batches = () => (state.session ? state.session.batches : []);
  const latest = () => batches()[batches().length - 1] || null;
  const batchAt = (index) => batches().find((b) => b.index === index) || null;
  const viewed = () => batchAt(state.viewIndex);
  const isLive = () => {
    const b = viewed();
    return Boolean(b && latest() && b.index === latest().index && state.status === 'pending');
  };

  function feedbackFor(batch) {
    let fb = state.feedback.get(batch.index);
    if (!fb) {
      fb = { session_id: state.session.id, batch_index: batch.index, overall_note: '', items: [] };
      state.feedback.set(batch.index, fb);
    }
    for (const item of batch.items) {
      if (!fb.items.find((f) => f.item_id === item.id)) {
        fb.items.push({
          item_id: item.id,
          verdict: null,
          preferred_variant: null,
          tags: [],
          note: '',
          copy_edits: [],
          pin_comments: [],
          selected_options: [],
          spectrum_value: null,
          answer: '',
        });
      }
    }
    return fb;
  }
  const itemFb = (batch, item) => feedbackFor(batch).items.find((f) => f.item_id === item.id);

  function isAnswered(item, f) {
    if (!f) return false;
    if (item.kind === 'pair' || item.kind === 'copy') return Boolean(f.preferred_variant) || f.verdict === 'reject';
    if (item.kind === 'question') {
      const r = item.response || { kind: 'text' };
      if (r.kind === 'single_select' || r.kind === 'multi_select') return f.selected_options.length > 0;
      if (r.kind === 'spectrum') return f.spectrum_value !== null;
      if (r.kind === 'sketch') return Boolean(f.sketch_data_url || f.sketch_image_path) || f.answer.trim() !== '';
      return f.answer.trim() !== '';
    }
    return f.verdict !== null;
  }

  // Descendants-first path from a root to the given batch.
  function lineage(index) {
    const path = [];
    let b = batchAt(index);
    while (b) {
      path.unshift(b.index);
      b = b.parent_index ? batchAt(b.parent_index) : null;
    }
    return path;
  }

  // ---------- server ----------

  const api = (path) => `/api/sessions/${encodeURIComponent(state.session.id)}${path}`;

  async function load(sessionId) {
    const res = await fetch(sessionId ? `/api/sessions/${encodeURIComponent(sessionId)}` : '/api/sessions/latest');
    if (!res.ok) throw new Error(`Could not load the session (${res.status})`);
    const data = await res.json();
    const sameSession = state.session && data.session && state.session.id === data.session.id;
    state.session = data.session;
    state.status = data.session ? data.status : 'idle';
    state.feedback = new Map((data.feedbacks || []).map((f) => [f.batch_index, f]));
    const last = latest();
    if (!sameSession || !batchAt(state.viewIndex) || state.status === 'pending') {
      if (!last || state.viewIndex !== last.index) state.itemIndex = 0;
      state.viewIndex = last ? last.index : null;
    }
    if (state.status === 'generating' && !state.waitingSince) state.waitingSince = Date.now();
    if (state.status !== 'generating') state.waitingSince = null;
    render();
  }

  let saveTimer = null;
  function saveDraft() {
    const b = viewed();
    if (!b || !isLive()) return;
    clearTimeout(saveTimer);
    saveTimer = setTimeout(() => {
      fetch(api(`/batches/${b.index}/feedback`), {
        method: 'POST',
        headers: { 'Content-Type': 'application/json' },
        body: JSON.stringify(feedbackFor(b)),
      }).catch((err) => {
        trackError(err, 'save_draft');
        toast('Couldn’t save your draft. Is tastelab still running?');
      });
    }, 400);
  }

  async function send(action) {
    const b = viewed();
    if (!b || !isLive() || state.sending) return;
    const fb = feedbackFor(b);
    fb.action = action;
    fb.overall_note = $('note').value.trim();
    state.sending = true;
    try {
      const res = await fetch(api(`/batches/${b.index}/submit`), {
        method: 'POST',
        headers: { 'Content-Type': 'application/json' },
        body: JSON.stringify(fb),
      });
      if (!res.ok) throw new Error(await res.text());
      fb.submitted_at = new Date().toISOString();
      track('step_answered', {
        action,
        step_index: b.index,
        item_count: b.items.length,
        item_kinds: kindsOf(b),
        answered_count: b.items.filter((it) => isAnswered(it, itemFb(b, it))).length,
        has_note: Boolean(fb.overall_note),
        pin_count: fb.items.reduce((n, f) => n + f.pin_comments.length, 0),
        copy_edit_count: fb.items.reduce((n, f) => n + f.copy_edits.length, 0),
        has_drawing: fb.items.some((f) => Boolean(f.sketch_data_url)),
        seconds_on_step: stepShownAt ? Math.round((Date.now() - stepShownAt) / 1000) : null,
      });
      if (action === 'finish') track('session_finished', { step_count: batches().length });
      $('note').value = '';
      setPinMode(false);
      state.status = action === 'finish' ? 'finished' : 'generating';
      state.waitingSince = Date.now();
      render();
    } catch (err) {
      trackError(err, 'submit_step');
      toast(`Couldn’t send. ${err.message || 'Try again.'}`);
    } finally {
      state.sending = false;
    }
  }

  async function branch(from, note) {
    try {
      const res = await fetch(api('/branch'), {
        method: 'POST',
        headers: { 'Content-Type': 'application/json' },
        body: JSON.stringify({ branch_from: from, note }),
      });
      if (!res.ok) throw new Error(await res.text());
      const fb = feedbackFor(latest());
      Object.assign(fb, { action: 'branch', branch_from: from, submitted_at: new Date().toISOString() });
      track('branch_started', { from_step: from, latest_step: latest().index, has_note: Boolean(note) });
      state.status = 'generating';
      state.waitingSince = Date.now();
      state.viewIndex = latest().index;
      render();
    } catch (err) {
      trackError(err, 'branch');
      toast(`Couldn’t go back. ${err.message || 'Try again.'}`);
    }
  }

  // ---------- rendering ----------

  function render() {
    const s = state.status;
    const showStep = s === 'pending' || (state.viewIndex !== null && latest() && state.viewIndex !== latest().index);
    $('session-title').textContent = state.session ? state.session.title : '';
    $('history-btn').hidden = !state.session;
    $('screen-idle').hidden = s !== 'idle';
    $('screen-waiting').hidden = s !== 'generating' || showStep;
    $('screen-finished').hidden = s !== 'finished' || showStep;
    $('screen-step').hidden = !showStep || s === 'idle';
    renderAlerts();
    $('step-num').textContent = '';
    if (s === 'generating' && !showStep) renderWaiting();
    if (!$('screen-step').hidden) renderStep();
    if ($('history').open) renderHistory();
    document.title = s === 'pending' && latest()
      ? `Step ${latest().index}: your turn · tastelab`
      : s === 'generating' ? 'Agent working · tastelab' : 'tastelab';
  }

  function renderWaiting() {
    const last = latest();
    const fb = last && state.feedback.get(last.index);
    const n = last ? last.index + 1 : 1;
    const sub = {
      branch: fb && fb.branch_from ? `Trying a new path from step ${fb.branch_from}.` : 'Starting over with a new direction.',
      diagnose: 'Making this-or-that pairs that each change one thing, to find what feels off.',
      pivot: 'Sketching completely different layouts.',
    };
    $('waiting-title').textContent = `The agent is working on step ${n}`;
    $('waiting-sub').textContent = (fb && sub[fb.action]) || 'It has your answer. The step opens here when it’s ready.';
    tickWaiting();
  }

  function tickWaiting() {
    if (!state.waitingSince) return ($('waiting-time').textContent = '');
    const secs = Math.floor((Date.now() - state.waitingSince) / 1000);
    $('waiting-time').textContent = `Waiting ${Math.floor(secs / 60)}:${String(secs % 60).padStart(2, '0')}`;
  }
  setInterval(() => {
    if (!$('screen-waiting').hidden) tickWaiting();
  }, 1000);

  function renderStep() {
    const b = viewed();
    if (!b) return;
    const live = isLive();
    if (state.itemIndex >= b.items.length) state.itemIndex = 0;
    const item = b.items[state.itemIndex];
    const f = itemFb(b, item);

    $('screen-step').classList.toggle('readonly', !live);
    $('past-banner').hidden = live;
    if (!live) {
      const fb = state.feedback.get(b.index);
      $('past-text').textContent = `You’re looking at step ${b.index}${fb && fb.action ? `. ${outcome(fb)}.` : '.'}`;
      $('past-latest-btn').hidden = state.status !== 'pending';
    }
    $('answer').hidden = !live;

    if (live && lastTrackedStep !== `${state.session.id}:${b.index}`) {
      lastTrackedStep = `${state.session.id}:${b.index}`;
      stepShownAt = Date.now();
      track('step_viewed', { step_index: b.index, item_count: b.items.length, item_kinds: kindsOf(b), is_branch: Boolean(b.parent_index && b.parent_index !== b.index - 1) });
    }
    const multi = b.items.length > 1;
    $('step-label').textContent = multi ? '' : item.title;
    $('step-label').hidden = multi;
    $('step-num').textContent = `Step ${b.index}`;
    $('question').textContent = item.question || item.title;
    $('agent-note').textContent = b.note || '';
    $('agent-note').hidden = !b.note;

    const nav = $('items');
    nav.hidden = !multi;
    nav.replaceChildren(
      ...b.items.map((it, i) =>
        el(
          'button',
          {
            type: 'button',
            class: `item-tab${isAnswered(it, itemFb(b, it)) ? ' done' : ''}`,
            'aria-current': i === state.itemIndex ? 'true' : 'false',
            onclick: () => goItem(i),
          },
          el('span', { class: 'dot', 'aria-hidden': 'true' }),
          el('span', { text: it.title })
        )
      )
    );

    renderStage(b, item, f, live);
    if (live) renderChoices(b, item, f);
    const note = $('note');
    if (document.activeElement !== note) note.value = feedbackFor(b).overall_note || '';
  }

  function goItem(i) {
    state.itemIndex = i;
    state.openPin = null;
    setPinMode(false);
    renderStep();
  }

  // After an answer: next unanswered item, or send when it's the only item.
  function answered(b) {
    const item = b.items[state.itemIndex];
    const f = itemFb(b, item);
    track('item_answered', {
      item_kind: item.kind,
      response_kind: item.kind === 'question' ? (item.response || { kind: 'text' }).kind : null,
      choice: f.preferred_variant ? (item.kind === 'pair' ? f.preferred_variant : 'variant') : f.verdict || (f.selected_options.length ? 'option' : f.spectrum_value ? `scale_${f.spectrum_value}` : 'text'),
      item_position: state.itemIndex + 1,
      item_count: b.items.length,
    });
    saveDraft();
    if (b.items.length === 1) return send('continue');
    const next = b.items.findIndex((it, i) => i > state.itemIndex && !isAnswered(it, itemFb(b, it)));
    const any = next >= 0 ? next : b.items.findIndex((it) => !isAnswered(it, itemFb(b, it)));
    if (any >= 0) goItem(any);
    else renderStep();
  }

  function renderChoices(b, item, f) {
    const box = $('choices');
    const btn = (label, key, onclick, opts = {}) =>
      el(
        'button',
        { type: 'button', class: `quill-button quill-button--size-lg ${opts.primary ? 'btn-primary quill-button--variant-primary' : 'quill-button--variant-outline'}`, 'aria-pressed': opts.chosen ? 'true' : null, onclick, disabled: opts.disabled, 'data-key': key || null },
        label,
        key ? el('kbd', { text: key }) : null
      );
    const kids = [];
    const pick = (variant) => () => {
      f.preferred_variant = variant;
      f.verdict = null;
      answered(b);
    };
    const reject = () => {
      f.preferred_variant = null;
      f.verdict = 'reject';
      answered(b);
    };

    if (item.kind === 'pair' && item.pair) {
      kids.push(btn('Neither', '0', reject, { chosen: f.verdict === 'reject' }));
    } else if (item.kind === 'copy') {
      kids.push(btn('None of these', '0', reject, { chosen: f.verdict === 'reject' }));
    } else if (item.kind === 'question') {
      const r = item.response || { kind: 'text' };
      const auto = r.kind === 'single_select' || r.kind === 'spectrum';
      if (!auto) kids.push(btn('Continue', 'Enter', () => answered(b), { primary: true, disabled: !isAnswered(item, f) }));
    } else {
      const verdict = (v) => () => {
        f.verdict = v;
        answered(b);
      };
      kids.push(
        btn('Keep going', '1', verdict('accept'), { chosen: f.verdict === 'accept' }),
        btn('Not right', '2', verdict('reject'), { chosen: f.verdict === 'reject' })
      );
    }

    if (b.items.length > 1) {
      const left = b.items.filter((it) => !isAnswered(it, itemFb(b, it))).length;
      kids.push(el('span', { class: 'spacer' }));
      kids.push(
        left
          ? el('span', { class: 'muted', text: `${left} of ${b.items.length} left to answer` })
          : btn(`Send ${b.items.length} answers`, '⌘ Enter', () => send('continue'), { primary: true })
      );
    }
    box.replaceChildren(...kids);
  }

  // ---------- stage ----------

  // The caption under an option is also the button that picks it.
  function pickButton(b, item, f, variant, key, label, live) {
    const chosen = f.preferred_variant === variant;
    return el(
      'button',
      {
        type: 'button',
        class: `pick${chosen ? ' chosen' : ''}`,
        'data-key': live ? key : null,
        disabled: !live,
        'aria-pressed': String(chosen),
        onclick: () => {
          f.preferred_variant = variant;
          f.verdict = null;
          answered(b);
        },
      },
      el('span', { class: 'pick-label', text: label }),
      live ? el('span', { class: 'pick-hint' }, 'Pick', el('kbd', { text: key })) : null
    );
  }

  function sketchFrame(b, item, side) {
    const params = new URLSearchParams({ theme: theme() });
    if (side) params.set('side', side);
    const iframe = el('iframe', {
      title: side ? `Option ${side === 'left' ? 'A' : 'B'}` : item.title,
      sandbox: 'allow-scripts',
      src: api(`/batches/${b.index}/sketches/${encodeURIComponent(item.id)}?${params}`),
    });
    iframe.addEventListener('load', () => {
      iframe.contentWindow.postMessage({ type: 'tastelab:theme', theme: theme() }, '*');
      iframe.contentWindow.postMessage({ type: 'tastelab:pin_mode', enabled: state.pinMode }, '*');
    });
    const body = el('div', { class: 'frame-body', 'data-side': side || '' }, iframe);
    drawPins(body, b, item, side);
    return body;
  }

  function drawPins(body, b, item, side) {
    body.querySelectorAll('.pin, .pin-editor').forEach((n) => n.remove());
    const f = itemFb(b, item);
    f.pin_comments.forEach((p, i) => {
      if ((p.side || null) !== (side || null)) return;
      body.append(
        el('button', {
          type: 'button',
          class: 'pin',
          style: `left:${p.x_pct}%;top:${p.y_pct}%`,
          title: p.comment,
          'aria-label': `Comment ${i + 1}: ${p.comment}`,
          text: String(i + 1),
          onclick: () => {
            if (!isLive()) return toast(p.comment);
            state.openPin = { ...p, itemId: item.id, index: i };
            drawPins(body, b, item, side);
          },
        })
      );
    });
    const open = state.openPin;
    if (!open || open.itemId !== item.id || (open.side || null) !== (side || null)) return;
    const input = el('textarea', { rows: '2', placeholder: 'What should change here?' });
    input.value = open.index !== undefined && open.index !== null ? f.pin_comments[open.index].comment : '';
    const close = () => {
      state.openPin = null;
      drawPins(body, b, item, side);
    };
    const save = () => {
      const comment = input.value.trim();
      if (open.index !== null && open.index !== undefined) {
        if (comment) f.pin_comments[open.index].comment = comment;
        else f.pin_comments.splice(open.index, 1);
      } else if (comment) {
        track('pin_comment_added', { item_kind: item.kind, side: side || null });
        f.pin_comments.push({ x_pct: open.x_pct, y_pct: open.y_pct, side: side || undefined, target: open.target || undefined, comment });
      }
      saveDraft();
      close();
    };
    input.addEventListener('keydown', (e) => {
      if (e.key === 'Enter' && !e.shiftKey) {
        e.preventDefault();
        save();
      } else if (e.key === 'Escape') close();
    });
    const editor = el(
      'div',
      {
        class: 'pin-editor',
        style: `left:min(${open.x_pct}%, calc(100% - 270px));top:min(calc(${open.y_pct}% + 14px), calc(100% - 120px))`,
      },
      input,
      el(
        'div',
        { class: 'row' },
        open.index !== null && open.index !== undefined
          ? el('button', { type: 'button', class: 'quill-button quill-button--size-default quill-button--variant-outline', text: 'Delete', onclick: () => ((input.value = ''), save()) })
          : null,
        el('button', { type: 'button', class: 'quill-button quill-button--size-default quill-button--variant-outline', text: 'Cancel', onclick: close }),
        el('button', { type: 'button', class: 'btn-primary quill-button quill-button--size-default quill-button--variant-primary', text: 'Save', onclick: save })
      )
    );
    body.append(editor);
    input.focus();
  }

  function setPinMode(on) {
    state.pinMode = on;
    document.querySelectorAll('.frame iframe').forEach((f) =>
      f.contentWindow && f.contentWindow.postMessage({ type: 'tastelab:pin_mode', enabled: on }, '*')
    );
    const b = $('pin-btn');
    if (b) {
      b.setAttribute('aria-pressed', String(on));
      b.textContent = on ? 'Done commenting' : 'Comment on the sketch';
    }
    const hint = $('pins-hint');
    if (hint) hint.hidden = !on;
  }

  function renderStage(b, item, f, live) {
    const stage = $('stage');
    stage.replaceChildren();
    state.openPin = state.openPin && state.openPin.itemId === item.id ? state.openPin : null;

    if (item.kind === 'ui' || item.kind === 'animation' || item.kind === 'pair') {
      const tools = el(
        'div',
        { class: 'stage-tools' },
        live
          ? el('button', { id: 'pin-btn', type: 'button', class: 'quill-button quill-button--size-default quill-button--variant-default', 'aria-pressed': 'false', onclick: () => setPinMode(!state.pinMode) }, 'Comment on the sketch')
          : null,
        el('span', { id: 'pins-hint', class: 'pins-hint', hidden: true, text: 'Click the spot you want to comment on.' }),
        el('span', { class: 'spacer' }),
        el('button', {
          type: 'button',
          class: 'quill-button quill-button--size-default quill-button--variant-default',
          text: state.phone ? 'Full width' : 'Phone width',
          onclick: () => {
            state.phone = !state.phone;
            renderStep();
          },
        })
      );
      const frames = el('div', { class: `frames${state.phone ? ' phone' : ''}` });
      if (item.kind === 'pair' && item.pair) {
        [['left', 'A', item.pair.left_label], ['right', 'B', item.pair.right_label]].forEach(([side, k, label]) =>
          frames.append(
            el(
              'div',
              { class: `frame${f.preferred_variant === side ? ' picked' : ''}` },
              sketchFrame(b, item, side),
              pickButton(b, item, f, side, k === 'A' ? '1' : '2', `${k}  ${label}`, live)
            )
          )
        );
      } else {
        frames.append(el('div', { class: 'frame' }, sketchFrame(b, item, null)));
      }
      stage.append(tools, frames);
      setPinMode(state.pinMode && live);
    } else if (item.kind === 'url') {
      stage.append(
        el('div', { class: 'stage-tools' }, el('a', { href: item.url, target: '_blank', rel: 'noopener', text: 'Open in a new tab' })),
        el('div', { class: 'frames' }, el('div', { class: 'frame' }, el('div', { class: 'frame-body' }, el('iframe', { src: item.url, title: item.title }))))
      );
    } else if (item.kind === 'copy') {
      const grid = el('div', { class: 'copy-grid' });
      (item.copy_variants || []).forEach((v, vi) => {
        const card = el('div', { class: `frame copy-card${f.preferred_variant === v.id ? ' picked' : ''}` });
        v.slots.forEach((slot) => {
          const edit = f.copy_edits.find((e) => e.variant_id === v.id && e.slot_id === slot.id);
          const ta = el('textarea', { rows: '2', readonly: !live });
          ta.value = edit ? edit.after : slot.text;
          ta.addEventListener('change', () => {
            f.copy_edits = f.copy_edits.filter((e) => !(e.variant_id === v.id && e.slot_id === slot.id));
            if (ta.value.trim() !== slot.text.trim()) {
              f.copy_edits.push({ variant_id: v.id, slot_id: slot.id, label: slot.label, before: slot.text, after: ta.value.trim() });
            }
            saveDraft();
          });
          card.append(el('label', { class: 'copy-slot' }, el('span', { text: slot.label }), ta));
        });
        card.append(pickButton(b, item, f, v.id, String(vi + 1), v.label, live));
        grid.append(card);
      });
      stage.append(grid);
    } else if (item.kind === 'question') {
      stage.append(renderQuestion(b, item, f, live));
    }
  }

  function renderQuestion(b, item, f, live) {
    const r = item.response || { kind: 'text' };
    const body = el('div', { class: 'question-body' });
    if (r.context) body.append(el('p', { class: 'muted', text: r.context }));

    if (r.kind === 'single_select' || r.kind === 'multi_select') {
      const multi = r.kind === 'multi_select';
      if (multi) body.append(el('p', { class: 'muted small', text: 'Pick all that apply.' }));
      r.options.forEach((o, i) => {
        const on = f.selected_options.includes(o.id);
        body.append(
          el(
            'button',
            {
              type: 'button',
              class: 'option',
              'aria-pressed': String(on),
              disabled: !live,
              onclick: () => {
                if (multi) {
                  f.selected_options = on ? f.selected_options.filter((x) => x !== o.id) : [...f.selected_options, o.id];
                  saveDraft();
                  renderStep();
                } else {
                  f.selected_options = [o.id];
                  answered(b);
                }
              },
            },
            el('span', { class: 'key', text: i < 9 ? String(i + 1) : '' }),
            el('span', {}, o.label, o.description ? el('small', { text: o.description }) : null)
          )
        );
      });
      const other = el('input', { type: 'text', placeholder: 'Something else? Write it here', readonly: !live });
      other.value = f.answer;
      other.addEventListener('input', () => {
        f.answer = other.value;
        saveDraft();
      });
      body.append(other);
    } else if (r.kind === 'spectrum' && r.spectrum) {
      const steps = el('div', { class: 'spectrum-steps' });
      for (let v = 1; v <= 5; v++) {
        steps.append(
          el('button', {
            type: 'button',
            class: 'option',
            'aria-pressed': String(f.spectrum_value === v),
            'aria-label': `${v} of 5`,
            disabled: !live,
            onclick: () => {
              f.spectrum_value = v;
              answered(b);
            },
          }, el('span', { class: 'key', text: String(v) }))
        );
      }
      body.append(
        el('div', { class: 'spectrum' }, el('div', { class: 'spectrum-ends' }, el('span', { text: r.spectrum.left_label }), el('span', { text: r.spectrum.right_label })), steps)
      );
    } else if (r.kind === 'sketch') {
      body.classList.add('canvas-wrap');
      body.append(drawingPad(b, item, f, live));
    } else {
      const ta = el('textarea', { rows: '5', placeholder: r.placeholder || 'Write your answer', readonly: !live });
      ta.value = f.answer;
      ta.addEventListener('input', () => {
        f.answer = ta.value;
        saveDraft();
        const c = $('choices').querySelector('.btn-primary');
        if (c && b.items.length === 1) c.disabled = !isAnswered(item, f);
      });
      ta.addEventListener('keydown', (e) => {
        if (e.key === 'Enter' && (e.metaKey || e.ctrlKey) && isAnswered(item, f)) answered(b);
      });
      body.append(ta);
      if (live) setTimeout(() => ta.focus());
    }
    return body;
  }

  function drawingPad(b, item, f, live) {
    const canvas = el('canvas', { 'aria-label': 'Drawing area' });
    const strokes = [];
    let bg = null;
    const ctx = canvas.getContext('2d');

    const paint = () => {
      ctx.fillStyle = '#fff';
      ctx.fillRect(0, 0, canvas.width, canvas.height);
      if (bg) {
        const s = Math.min(canvas.width / bg.width, canvas.height / bg.height);
        ctx.drawImage(bg, 0, 0, bg.width * s, bg.height * s);
      }
      ctx.lineCap = ctx.lineJoin = 'round';
      ctx.strokeStyle = '#1a1a19';
      ctx.lineWidth = 3 * devicePixelRatio;
      for (const s of strokes) {
        ctx.beginPath();
        s.forEach(([x, y], i) => (i ? ctx.lineTo(x, y) : ctx.moveTo(x, y)));
        ctx.stroke();
      }
    };
    const commit = () => {
      f.sketch_data_url = strokes.length || bg ? canvas.toDataURL('image/png') : undefined;
      saveDraft();
      const c = $('choices').querySelector('.btn-primary');
      if (c && b.items.length === 1) c.disabled = !isAnswered(item, f);
    };
    const resize = () => {
      const r = canvas.getBoundingClientRect();
      canvas.width = Math.max(1, r.width * devicePixelRatio);
      canvas.height = Math.max(1, r.height * devicePixelRatio);
      paint();
    };
    new ResizeObserver(resize).observe(canvas);

    if (!live && f.sketch_image_path) {
      const img = new Image();
      img.onload = () => ((bg = img), paint());
      img.src = api(`/batches/${b.index}/drawings/${encodeURIComponent(item.id)}`);
    }

    const pos = (e) => {
      const r = canvas.getBoundingClientRect();
      return [(e.clientX - r.left) * devicePixelRatio, (e.clientY - r.top) * devicePixelRatio];
    };
    let cur = null;
    if (live) {
      canvas.addEventListener('pointerdown', (e) => {
        canvas.setPointerCapture(e.pointerId);
        cur = [pos(e)];
        strokes.push(cur);
      });
      canvas.addEventListener('pointermove', (e) => {
        if (!cur) return;
        cur.push(pos(e));
        paint();
      });
      canvas.addEventListener('pointerup', () => {
        if (cur) commit();
        cur = null;
      });
    }

    const loadImage = (file) => {
      if (!file || !file.type.startsWith('image/')) return;
      const img = new Image();
      img.onload = () => {
        bg = img;
        paint();
        commit();
      };
      img.src = URL.createObjectURL(file);
    };
    pasteHandler = (e) => {
      const file = [...(e.clipboardData ? e.clipboardData.files : [])][0];
      if (file) loadImage(file);
    };
    const fileInput = el('input', { type: 'file', accept: 'image/*', hidden: true });
    fileInput.addEventListener('change', () => loadImage(fileInput.files[0]));

    const tools = el(
      'div',
      { class: 'stage-tools' },
      el('span', { class: 'muted small', text: 'Draw, or paste a screenshot.' }),
      el('span', { class: 'spacer' }),
      el('button', { type: 'button', class: 'quill-button quill-button--size-default quill-button--variant-default', text: 'Undo', onclick: () => (strokes.pop(), paint(), commit()) }),
      el('button', { type: 'button', class: 'quill-button quill-button--size-default quill-button--variant-default', text: 'Clear', onclick: () => ((strokes.length = 0), (bg = null), paint(), commit()) }),
      el('button', { type: 'button', class: 'quill-button quill-button--size-default quill-button--variant-default', text: 'Add image', onclick: () => fileInput.click() }),
      fileInput
    );
    const wrap = el('div', { class: 'canvas-wrap' }, live ? tools : null, canvas);
    return wrap;
  }
  let pasteHandler = null;

  // ---------- history ----------

  function outcome(fb) {
    if (!fb || !fb.submitted_at) return 'Waiting for you';
    return (
      {
        continue: 'Answered',
        pivot: 'Asked for something different',
        diagnose: 'Couldn’t say why',
        finish: 'Picked to build',
        branch: fb.branch_from ? `Went back to step ${fb.branch_from}` : 'Started over',
      }[fb.action] || 'Answered'
    );
  }

  function renderHistory() {
    const list = $('history-list');
    const live = latest() ? new Set(lineage(latest().index)) : new Set();
    const children = new Map();
    for (const b of batches()) {
      const p = b.parent_index || 0;
      if (!children.has(p)) children.set(p, []);
      children.get(p).push(b);
    }
    const rows = [];
    // A branch from step N creates a child of N; plain steps continue the line, so indent only on forks.
    const walkFlat = (parent, depth) => {
      const kids = children.get(parent) || [];
      kids.forEach((b, i) => {
        const d = depth + (kids.length > 1 && i > 0 ? 1 : 0);
        rows.push([b, d]);
        walkFlat(b.index, d);
      });
    };
    walkFlat(0, 0);

    list.replaceChildren(
      ...rows.map(([b, depth]) => {
        const fb = state.feedback.get(b.index);
        const title = (b.items[0] && b.items[0].title) || `Step ${b.index}`;
        return el(
          'li',
          { class: `${live.has(b.index) ? '' : 'off'}${b.index === state.viewIndex ? ' current' : ''}`, style: `padding-left:${depth * 18}px` },
          el(
            'button',
            {
              type: 'button',
              onclick: () => {
                state.viewIndex = b.index;
                state.itemIndex = 0;
                $('history').close();
                render();
              },
            },
            el('span', { class: 'n', text: String(b.index) }),
            el('span', { class: 'what', text: b.items.length > 1 ? `${title} +${b.items.length - 1}` : title }),
            el('span', { class: 'outcome', text: outcome(fb) })
          )
        );
      })
    );
    $('restart-btn').hidden = state.status !== 'pending';
  }

  function askBranch(from) {
    $('branch-title').textContent = from ? `Try again from step ${from}` : 'Start over from scratch';
    $('branch-note').value = '';
    const d = $('branch-dialog');
    d.returnValue = '';
    d.showModal();
    d.addEventListener(
      'close',
      () => {
        if (d.returnValue === 'ok') branch(from, $('branch-note').value.trim());
      },
      { once: true }
    );
  }

  // ---------- alerts ----------

  function renderAlerts() {
    const btn = $('alerts-btn');
    btn.hidden = !('Notification' in window) || Notification.permission !== 'default' || !state.session;
    $('favicon').href = FAVICON(state.status === 'pending' ? '#f34f0f' : '#6b6a66');
  }

  function announceReady(index) {
    if (!document.hidden) return;
    if ('Notification' in window && Notification.permission === 'granted') {
      const n = new Notification(`Step ${index} is ready`, { body: state.session ? state.session.title : '' });
      n.onclick = () => (window.focus(), n.close());
    }
  }

  // ---------- summary ----------

  function summary() {
    const s = state.session;
    const lines = [`# ${s.title}`, '', s.goal || '', ''];
    for (const i of lineage(latest().index)) {
      const b = batchAt(i);
      const fb = state.feedback.get(i);
      lines.push(`## Step ${i}`);
      b.items.forEach((item) => {
        const f = fb && fb.items.find((x) => x.item_id === item.id);
        lines.push(`- ${item.question || item.title}`);
        if (!f) return;
        if (f.preferred_variant) lines.push(`  - Picked: ${f.preferred_variant}`);
        if (f.verdict) lines.push(`  - ${f.verdict === 'accept' ? 'Kept' : 'Rejected'}`);
        if (f.selected_options.length) lines.push(`  - Chose: ${f.selected_options.join(', ')}`);
        if (f.spectrum_value) lines.push(`  - Scale: ${f.spectrum_value} of 5`);
        if (f.answer) lines.push(`  - ${f.answer}`);
        f.pin_comments.forEach((p) => lines.push(`  - Comment: ${p.comment}`));
        f.copy_edits.forEach((e) => lines.push(`  - ${e.label}: "${e.before}" → "${e.after}"`));
      });
      if (fb && fb.overall_note) lines.push(`- Note: ${fb.overall_note}`);
      lines.push('');
    }
    return lines.join('\n');
  }

  // ---------- misc ----------

  let toastTimer = null;
  function toast(msg) {
    const t = $('toast');
    t.textContent = msg;
    t.hidden = false;
    clearTimeout(toastTimer);
    toastTimer = setTimeout(() => (t.hidden = true), 3500);
  }

  // ---------- events ----------

  document.querySelectorAll('[data-action]').forEach((b) => b.addEventListener('click', () => send(b.dataset.action)));
  $('note').addEventListener('input', () => {
    const b = viewed();
    if (b && isLive()) {
      feedbackFor(b).overall_note = $('note').value;
      saveDraft();
    }
  });
  $('history-btn').addEventListener('click', () => {
    track('history_opened', { step_count: batches().length });
    renderHistory();
    $('history').showModal();
  });
  $('history-close').addEventListener('click', () => $('history').close());
  $('restart-btn').addEventListener('click', () => {
    $('history').close();
    askBranch(null);
  });
  $('past-latest-btn').addEventListener('click', () => {
    state.viewIndex = latest().index;
    state.itemIndex = 0;
    render();
  });
  $('past-branch-btn').addEventListener('click', () => askBranch(state.viewIndex));
  $('copy-summary-btn').addEventListener('click', async () => {
    try {
      await navigator.clipboard.writeText(summary());
      track('summary_copied', { step_count: batches().length });
      toast('Summary copied');
    } catch {
      toast('Couldn’t copy. Your browser blocked clipboard access.');
    }
  });
  $('alerts-btn').addEventListener('click', async () => {
    const result = await Notification.requestPermission();
    track('tab_alerts_answered', { result });
    renderAlerts();
  });
  $('consent-yes').addEventListener('click', () => setConsent(true));
  $('consent-no').addEventListener('click', () => setConsent(false));
  $('telemetry-toggle').addEventListener('click', () => setConsent(!telemetry.settings.consent));
  darkQuery.addEventListener('change', () => !$('screen-step').hidden && renderStep());

  window.addEventListener('message', (ev) => {
    const msg = ev.data;
    const b = viewed();
    if (!msg || typeof msg !== 'object' || !b || !isLive()) return;
    const item = b.items[state.itemIndex];
    if (!item || msg.itemId !== item.id) return;
    const f = itemFb(b, item);
    if (msg.type === 'tastelab:pin_click') {
      state.openPin = {
        itemId: item.id,
        side: msg.side || null,
        x_pct: Number(msg.x_pct) || 50,
        y_pct: Number(msg.y_pct) || 50,
        target: msg.target ? String(msg.target) : null,
        index: null,
      };
      const body = document.querySelector(`.frame-body[data-side="${msg.side || ''}"]`);
      if (body) drawPins(body, b, item, msg.side || null);
    } else if (msg.type === 'tastelab:copy_edit' && msg.slotId) {
      f.copy_edits = f.copy_edits.filter((e) => !(e.variant_id == null && e.slot_id === msg.slotId));
      if (String(msg.after) !== String(msg.before)) {
        f.copy_edits.push({ variant_id: null, slot_id: String(msg.slotId), label: String(msg.label || msg.slotId), before: String(msg.before), after: String(msg.after) });
      }
      saveDraft();
    }
  });

  window.addEventListener('paste', (e) => pasteHandler && pasteHandler(e));

  window.addEventListener('keydown', (e) => {
    if (document.querySelector('dialog[open]')) return;
    const b = viewed();
    if (!b || !isLive()) return;
    const typing = e.target.closest('input, textarea, [contenteditable]');
    if (e.key === 'Escape') {
      if (state.openPin) {
        state.openPin = null;
        renderStep();
      } else if (state.pinMode) setPinMode(false);
      else if (typing) e.target.blur();
      return;
    }
    if (e.key === 'Enter' && (e.metaKey || e.ctrlKey)) {
      const primary = $('choices').querySelector('.btn-primary:not(:disabled)');
      if (primary) (e.preventDefault(), primary.click());
      return;
    }
    if (typing || e.metaKey || e.ctrlKey || e.altKey) return;
    const item = b.items[state.itemIndex];
    if (/^[0-9]$/.test(e.key)) {
      if (item.kind === 'question') {
        const opt = $('stage').querySelectorAll('.option')[Number(e.key) - 1];
        if (opt) opt.click();
        return;
      }
      const btn = $('screen-step').querySelector(`[data-key="${e.key}"]:not(:disabled)`);
      if (btn) btn.click();
    } else if (e.key === 'Enter') {
      const primary = $('choices').querySelector('.btn-primary:not(:disabled)');
      if (primary) primary.click();
    } else if (e.key === 'c' && $('pin-btn')) {
      setPinMode(!state.pinMode);
    } else if (e.key === 'ArrowLeft' && state.itemIndex > 0) goItem(state.itemIndex - 1);
    else if (e.key === 'ArrowRight' && state.itemIndex < b.items.length - 1) goItem(state.itemIndex + 1);
  });

  const events = new EventSource('/api/events');
  events.addEventListener('batch_created', (ev) => {
    const p = JSON.parse(ev.data);
    load(p.session_id).then(() => announceReady(p.batch_index)).catch((err) => toast(err.message));
  });
  events.addEventListener('batch_submitted', (ev) => {
    const p = JSON.parse(ev.data);
    if (state.session && state.session.id === p.session_id && state.status === 'pending') {
      state.status = p.action === 'finish' ? 'finished' : 'generating';
      state.waitingSince = state.waitingSince || Date.now();
      render();
    }
  });

  load(new URLSearchParams(location.search).get('session')).catch((err) => {
    trackError(err, 'load_session');
    state.status = 'idle';
    render();
    toast(err.message);
  });
})();
