'use strict';

const PAD_SLOTS = [
  { voices: [['kick1', 'Kick 1', 36]] },
  { voices: [['kick2', 'Kick 2', 37]] },
  { voices: [['snare', 'Snare', 38]] },
  { voices: [['clap', 'Clap', 39]] },
  { voices: [['rim', 'Rim', 40], ['claves', 'Claves', 41]] },
  { voices: [['hat_closed', 'Cl Hat', 42]] },
  { voices: [['hat_open', 'Op Hat', 43]] },
  { voices: [['conga_high', 'Conga H', 44], ['tom_high', 'Tom Hi', 45]] },
  { voices: [['conga_low', 'Conga L', 46], ['tom_low', 'Tom Lo', 47]] },
  { voices: [['cymbal', 'Cymbal', 48], ['rev_cymbal', 'Rev Cym', 49]] },
  { voices: [['maracas', 'Maracas', 50], ['tambourine', 'Tamb', 51]] },
  { voices: [['zap', 'Zap', 52]] }
];

const VOICE_COLUMNS = [
  {
    slot: 0, title: 'Kick 1',
    knobs: [
      { key: 'kick1.impact', label: 'Impact' },
      { key: 'kick1.decay', label: 'Decay' },
      { key: 'kick1.pitch', label: 'Pitch' },
      { key: 'kick1.level', label: 'Level' }
    ]
  },
  {
    slot: 1, title: 'Kick 2',
    knobs: [
      { key: 'kick1.sweep', label: 'Sweep', bridge: 'Kick 1' },
      { key: 'kick2.decay', label: 'Decay' },
      { key: 'kick2.pitch', label: 'Pitch' },
      { key: 'kick2.level', label: 'Level' }
    ]
  },
  {
    slot: 2, title: 'Snare',
    knobs: [
      { key: 'snare.snap_tone', label: 'Snap Tone' },
      { key: 'snare.snap_decay', label: 'Snap Dec' },
      { key: 'snare.snap_level', label: 'Snap Lvl' },
      { key: 'snare.level', label: 'Level' }
    ]
  },
  {
    slot: 3, title: 'Clap',
    knobs: [
      { key: 'snare.drum_tone', label: 'Drum Tone', bridge: 'Snare' },
      { key: 'clap.decay', label: 'Decay' },
      { key: 'clap.tone', label: 'Tone' },
      { key: 'clap.level', label: 'Level' }
    ]
  },
  {
    slot: 4, title: 'Rim / Claves', hasType: true, spacers: 1,
    knobs: [
      { key: 'rim.tone', label: 'Rim Tone' },
      { key: 'rim.level', label: 'Level' }
    ]
  },
  {
    slot: 5, title: 'Closed Hat', spacers: 1,
    knobs: [
      { key: 'hat_closed.decay', label: 'Decay' },
      { key: 'hat_closed.pitch', label: 'Pitch' },
      { key: 'hat_closed.level', label: 'Level' }
    ]
  },
  {
    slot: 6, title: 'Open Hat', spacers: 1,
    knobs: [
      { key: 'hat_open.decay', label: 'Decay' },
      { key: 'hat_open.pitch', label: 'Pitch' },
      { key: 'hat_open.level', label: 'Level' }
    ]
  },
  {
    slot: 7, title: 'Tom Hi', hasType: true, spacers: 1,
    knobs: [
      { key: 'tom_hi.pitch', label: 'Pitch' },
      { key: 'tom_hi.level', label: 'Level' }
    ]
  },
  {
    slot: 8, title: 'Tom Low', hasType: true, spacers: 1,
    knobs: [
      { key: 'tom_lo.pitch', label: 'Pitch' },
      { key: 'tom_lo.level', label: 'Level' }
    ]
  },
  {
    slot: 9, title: 'Cymbal', hasType: true, spacers: 0,
    knobs: [
      { key: 'cymbal.decay', label: 'Decay' },
      { key: 'cymbal.tone', label: 'Tone' },
      { key: 'cymbal.level', label: 'Level' }
    ]
  },
  {
    slot: 10, title: 'Marac / Tamb', hasType: true, spacers: 0,
    knobs: [
      { key: 'tamb.decay', label: 'Tamb Dec' },
      { key: 'maracas_tamb.level', label: 'Level' }
    ]
  },
  {
    slot: 11, title: 'Zap', spacers: 0,
    knobs: [
      { key: 'zap.decay', label: 'Decay' },
      { key: 'zap.pitch', label: 'Pitch' },
      { key: 'zap.level', label: 'Level' }
    ]
  }
];

const PATCH_DEFAULTS = {
  'filter.cutoff': 0.78,
  'filter.resonance': 0.2,
  'filter.hpf': 0,
  'filter.bypass': 1,
  'master.volume': 0.8,
  'metro.volume': 0.5,
  'metro.on': 0
};
for (const col of VOICE_COLUMNS) {
  for (const k of col.knobs) {
    PATCH_DEFAULTS[k.key] = k.key.endsWith('.level') ? 0.78 : 0.5;
  }
}

const STEP_SUBS = [
  { group: 'A', div: '1/8', divKey: 'eighth' },
  { div: '1/8T', divKey: 'eighth_triplet' },
  { div: '1/16', divKey: 'sixteenth' },
  { div: '1/16T', divKey: 'sixteenth_triplet' },
  { group: 'B', div: '1/32', divKey: 'thirty_second' },
  {}, {}, {},
  { group: 'C' }, {}, {}, {},
  { group: 'D' }, {},
  { shiftLbl: 'Glob BPM' },
  { shiftLbl: 'Poly' }
];

const SEG7_GLYPHS = {
  '0': 0x3F, '1': 0x06, '2': 0x5B, '3': 0x4F, '4': 0x66,
  '5': 0x6D, '6': 0x7D, '7': 0x07, '8': 0x7F, '9': 0x6F,
  '-': 0x40, ' ': 0x00, 'A': 0x77, 'b': 0x7C, 'B': 0x7C,
  'C': 0x39, 'c': 0x58, 'd': 0x5E, 'E': 0x79, 'F': 0x71,
  'H': 0x76, 'L': 0x38, 'n': 0x54, 'o': 0x5C, 'P': 0x73,
  'r': 0x50, 'S': 0x6D, 't': 0x78, 'U': 0x3E
};
const SEG_POLYS = [
  '4,2 20,2 17,5 7,5',
  '21,3 23,6 21,16 18,14 19,6',
  '20,18 22,20 20,31 17,33 16,29 18,20',
  '5,32 16,32 19,35 3,35',
  '3,19 6,21 5,30 2,33 1,29',
  '4,4 7,7 6,15 3,17 2,14'
];
const SEG_G = '5,17 8,15 17,15 19,17 17,19 7,19';

let slotTypeIdx = Array(12).fill(0);
let focusVoice = 'kick1';
let lastState = null;
let savedPatterns = [];
let savedSongs = [];
let songDraft = [];
let stepPage = 0;
let autoFollow = true;
let panelMode = 'step'; // 'step' | 'bank' | 'ptrn' | 'song'
let activeBank = 0;
let shiftActive = false;
let lastStepMode = false;
let padActionMode = 'trigger'; // 'trigger' | 'mute' | 'solo'
let swingTrackMode = false;
let randTrackMode = false;
let sseOpen = false;
let hwData = null;
let hwSection = 'Controller';
let lastHwSynced = -1;
let lastHwFw = null;
let viewMode = window.innerWidth < 900 ? 'compact' : 'chassis';
let compactTab = 'transport';

let patchSheet = { ...PATCH_DEFAULTS };
let savedPatchSheet = { ...PATCH_DEFAULTS };
let patchSyncTimer = null;
let patchDirtyUntil = 0;
let segOverrideText = null;
let segOverrideTimer = null;
const knobHandles = {};

let localAudioEnabled = false;
let lastSeenHitSeq = null;
let localPadEchoQueue = [];

function activeSlotVoice(i) {
  const slot = PAD_SLOTS[i].voices;
  return slot[slotTypeIdx[i] % slot.length];
}

function showTransientDisplay(text) {
  segOverrideText = text;
  renderSeg7(text);
  clearTimeout(segOverrideTimer);
  segOverrideTimer = setTimeout(() => {
    segOverrideText = null;
    if (lastState) renderSeg7(lastState.bpm.toFixed(1));
  }, 1100);
}

function renderSeg7(raw) {
  const svg = document.getElementById('seg7Svg');
  if (!svg) return;
  const chars = [];
  for (let i = 0; i < raw.length; i++) {
    const ch = raw[i];
    if (ch === '.' && chars.length > 0) {
      chars[chars.length - 1].dp = true;
    } else {
      chars.push({ ch, dp: false });
    }
  }
  while (chars.length < 4) chars.unshift({ ch: ' ', dp: false });
  const tail = chars.slice(-4);
  let html = '';
  tail.forEach((cell, idx) => {
    const mask = SEG7_GLYPHS[cell.ch] || 0;
    const tx = idx * 32 + 2;
    html += `<g transform="translate(${tx},2)">`;
    for (let s = 0; s < 6; s++) {
      const on = (mask & (1 << s)) !== 0;
      html += `<polygon points="${SEG_POLYS[s]}" fill="${on ? '#ff3b30' : '#260b0a'}" />`;
    }
    const gOn = (mask & 0x40) !== 0;
    html += `<polygon points="${SEG_G}" fill="${gOn ? '#ff3b30' : '#260b0a'}" />`;
    html += `<circle cx="25" cy="33" r="2.2" fill="${cell.dp ? '#ff3b30' : '#260b0a'}" />`;
    html += '</g>';
  });
  svg.innerHTML = html;
}

function polarPt(cx, cy, r, deg) {
  const rad = ((deg - 90) * Math.PI) / 180;
  return [cx + r * Math.cos(rad), cy + r * Math.sin(rad)];
}

function arcPath(cx, cy, r, a0, a1) {
  const [x0, y0] = polarPt(cx, cy, r, a0);
  const [x1, y1] = polarPt(cx, cy, r, a1);
  const large = Math.abs(a1 - a0) > 180 ? 1 : 0;
  return `M ${x0.toFixed(1)} ${y0.toFixed(1)} A ${r} ${r} 0 ${large} 1 ${x1.toFixed(1)} ${y1.toFixed(1)}`;
}

function mountKnob(hostEl, cfg) {
  const size = cfg.size || 36;
  const cx = size / 2;
  const cy = size / 2;
  const rRing = size * 0.43;
  const rCap = size * 0.34;
  let value = cfg.value ?? cfg.defaultVal ?? 0.5;
  let ghost = cfg.ghost ?? null;

  const wrap = document.createElement('div');
  wrap.className = 'knob-wrap';
  wrap.title = `${cfg.label} (drag vertically · Shift=fine · double-click=reset)`;

  const ns = 'http://www.w3.org/2000/svg';
  const svg = document.createElementNS(ns, 'svg');
  svg.setAttribute('width', String(size));
  svg.setAttribute('height', String(size));
  svg.setAttribute('viewBox', `0 0 ${size} ${size}`);
  svg.classList.add('knob-svg');

  const bgArc = document.createElementNS(ns, 'path');
  bgArc.setAttribute('d', arcPath(cx, cy, rRing, -135, 135));
  bgArc.setAttribute('fill', 'none');
  bgArc.setAttribute('stroke', '#334155');
  bgArc.setAttribute('stroke-width', '2.5');
  bgArc.setAttribute('stroke-linecap', 'round');

  const valArc = document.createElementNS(ns, 'path');
  valArc.setAttribute('fill', 'none');
  valArc.setAttribute('stroke', cfg.accent || (cfg.patchKey ? '#38bdf8' : '#ff6b35'));
  valArc.setAttribute('stroke-width', '2.5');
  valArc.setAttribute('stroke-linecap', 'round');

  const cap = document.createElementNS(ns, 'circle');
  cap.setAttribute('cx', String(cx));
  cap.setAttribute('cy', String(cy));
  cap.setAttribute('r', String(rCap));
  cap.setAttribute('fill', cfg.whiteCap ? '#e2e8f0' : '#262b36');
  cap.setAttribute('stroke', cfg.whiteCap ? '#94a3b8' : '#475569');
  cap.setAttribute('stroke-width', '1.6');

  const ptr = document.createElementNS(ns, 'line');
  ptr.setAttribute('stroke', cfg.whiteCap ? '#0f172a' : '#f8fafc');
  ptr.setAttribute('stroke-width', '2');
  ptr.setAttribute('stroke-linecap', 'round');

  const ghostDot = document.createElementNS(ns, 'circle');
  ghostDot.setAttribute('r', '2.6');
  ghostDot.setAttribute('fill', '#38bdf8');
  ghostDot.setAttribute('stroke', '#09111a');
  ghostDot.setAttribute('stroke-width', '0.8');
  ghostDot.style.display = 'none';

  svg.append(bgArc, valArc, cap, ptr, ghostDot);

  const lbl = document.createElement('div');
  lbl.className = 'knob-lbl';
  lbl.textContent = cfg.label;
  const valEl = document.createElement('div');
  valEl.className = 'knob-val';
  wrap.append(svg, lbl, valEl);
  hostEl.appendChild(wrap);

  function clampVal(v) {
    const stepped = Math.round(v / cfg.step) * cfg.step;
    return Math.min(cfg.max, Math.max(cfg.min, Number(stepped.toFixed(3))));
  }

  function redraw() {
    const norm = (value - cfg.min) / (cfg.max - cfg.min || 1);
    const angle = -135 + norm * 270;
    valArc.setAttribute('d', norm > 0.005 ? arcPath(cx, cy, rRing, -135, angle) : '');
    const [px0, py0] = polarPt(cx, cy, rCap * 0.25, angle);
    const [px1, py1] = polarPt(cx, cy, rCap * 0.88, angle);
    ptr.setAttribute('x1', px0.toFixed(1));
    ptr.setAttribute('y1', py0.toFixed(1));
    ptr.setAttribute('x2', px1.toFixed(1));
    ptr.setAttribute('y2', py1.toFixed(1));
    valEl.textContent = cfg.format ? cfg.format(value) : `${Math.round(norm * 100)}%`;

    if (ghost !== null && Math.abs(value - ghost) > (cfg.max - cfg.min) * 0.025) {
      const gNorm = (ghost - cfg.min) / (cfg.max - cfg.min || 1);
      const [gx, gy] = polarPt(cx, cy, rRing, -135 + gNorm * 270);
      ghostDot.setAttribute('cx', gx.toFixed(1));
      ghostDot.setAttribute('cy', gy.toFixed(1));
      ghostDot.style.display = '';
      wrap.classList.add('diverged');
    } else {
      ghostDot.style.display = 'none';
      wrap.classList.remove('diverged');
    }
  }

  let dragStartY = 0;
  let dragStartVal = value;
  let dragging = false;

  wrap.addEventListener('pointerdown', (ev) => {
    ev.preventDefault();
    dragging = true;
    dragStartY = ev.clientY;
    dragStartVal = value;
    wrap.setPointerCapture(ev.pointerId);
  });

  wrap.addEventListener('pointermove', (ev) => {
    if (!dragging) return;
    const span = cfg.max - cfg.min;
    const sens = ev.shiftKey ? 0.2 : 1.0;
    const next = clampVal(dragStartVal + ((dragStartY - ev.clientY) / 110) * span * sens);
    if (next !== value) {
      value = next;
      redraw();
      if (cfg.onInput) cfg.onInput(value);
    }
  });

  const endDrag = () => {
    if (!dragging) return;
    dragging = false;
    if (cfg.onCommit) cfg.onCommit(value);
  };
  wrap.addEventListener('pointerup', endDrag);
  wrap.addEventListener('pointercancel', endDrag);

  wrap.addEventListener('wheel', (ev) => {
    ev.preventDefault();
    const dir = ev.deltaY < 0 ? 1 : -1;
    const next = clampVal(value + dir * cfg.step * (ev.shiftKey ? 1 : 2));
    if (next !== value) {
      value = next;
      redraw();
      if (cfg.onInput) cfg.onInput(value);
      if (cfg.onCommit) cfg.onCommit(value);
    }
  }, { passive: false });

  wrap.addEventListener('dblclick', () => {
    if (cfg.onDoubleClick) {
      cfg.onDoubleClick();
      return;
    }
    value = clampVal(cfg.defaultVal);
    redraw();
    if (cfg.onInput) cfg.onInput(value);
    if (cfg.onCommit) cfg.onCommit(value);
  });

  redraw();
  return {
    setValue(v, skipRedrawIfDragging) {
      if (skipRedrawIfDragging && dragging) return;
      value = clampVal(v);
      redraw();
    },
    setGhost(g) {
      ghost = g === undefined ? null : g;
      redraw();
    }
  };
}

function wireTouchStrip(el, kind) {
  if (!el) return;
  let activeVal = null;

  function resolveFromClientX(clientX) {
    const rect = el.getBoundingClientRect();
    const ratio = Math.min(0.999, Math.max(0, (clientX - rect.left) / (rect.width || 1)));
    const idx = Math.floor(ratio * 4);
    if (kind === 'roller') return [25, 50, 75, 100][idx];
    return idx + 1;
  }

  function sendZone(val) {
    if (val === activeVal) return;
    activeVal = val;
    if (kind === 'roller') {
      ctrl({ action: 'set_roller', value: val });
    } else {
      ctrl({ action: 'set_step_repeat', length: val });
    }
  }

  el.addEventListener('pointerdown', (ev) => {
    ev.preventDefault();
    el.setPointerCapture(ev.pointerId);
    sendZone(resolveFromClientX(ev.clientX));
  });
  el.addEventListener('pointermove', (ev) => {
    if (activeVal === null) return;
    sendZone(resolveFromClientX(ev.clientX));
  });
  const release = () => {
    if (activeVal === null) return;
    activeVal = null;
    if (kind === 'roller') {
      ctrl({ action: 'set_roller', value: 0 });
    } else {
      ctrl({ action: 'set_step_repeat', length: 0 });
    }
  };
  el.addEventListener('pointerup', release);
  el.addEventListener('pointercancel', release);
}

function setPatchKey(key, val, immediate = false) {
  patchSheet[key] = Number(val.toFixed(3));
  patchDirtyUntil = performance.now() + 400;
  if (window.DrumBruteSynth) window.DrumBruteSynth.applyPatchSheet(patchSheet);
  updatePatchDivergenceUI();
  clearTimeout(patchSyncTimer);
  patchSyncTimer = null;
  if (immediate) {
    ctrl({ action: 'set_patch_sheet', patch_sheet: patchSheet });
  } else {
    patchSyncTimer = setTimeout(() => {
      patchSyncTimer = null;
      ctrl({ action: 'set_patch_sheet', patch_sheet: patchSheet });
    }, 150);
  }
}

function togglePatchSwitch(key) {
  const next = patchSheet[key] >= 0.5 ? 0 : 1;
  setPatchKey(key, next, true);
  showTransientDisplay(`${key.split('.')[1].slice(0, 2).toUpperCase()}.${next ? 'on' : 'oF'}`);
}

function snapPatchToSaved() {
  clearTimeout(patchSyncTimer);
  patchSyncTimer = null;
  patchDirtyUntil = 0;
  patchSheet = { ...PATCH_DEFAULTS, ...savedPatchSheet };
  syncAllPatchKnobs();
  ctrl({ action: 'set_patch_sheet', patch_sheet: patchSheet });
  showTransientDisplay('SnAP');
}

async function toggleLocalAudio() {
  localAudioEnabled = !localAudioEnabled;
  if (localAudioEnabled) {
    lastSeenHitSeq = lastState ? (lastState.hit_seq || 0) : 0;
    localPadEchoQueue = [];
  }
  if (window.DrumBruteSynth) {
    await window.DrumBruteSynth.setEnabled(localAudioEnabled, patchSheet);
  }
  renderLocalAudioButtons();
  showTransientDisplay(localAudioEnabled ? 'AU.on' : 'AU.oF');
}

function renderLocalAudioButtons() {
  const desk = document.getElementById('localAudioBtn');
  const mob = document.getElementById('cLocalAudioBtn');
  if (desk) {
    desk.className = 'mini audio-toggle' + (localAudioEnabled ? ' active' : '');
    desk.textContent = localAudioEnabled ? '🔊 Local Preview: ON' : '🔇 Local Preview: OFF';
  }
  if (mob) {
    mob.className = 'big-btn audio-toggle' + (localAudioEnabled ? ' active' : '');
    mob.textContent = localAudioEnabled ? '🔊 Preview ON' : '🔇 Preview OFF';
  }
}

function processAudioHits(s) {
  const seqNum = Number(s.hit_seq || 0);
  if (lastSeenHitSeq === null) {
    lastSeenHitSeq = seqNum;
    return;
  }
  const hits = (s.recent_hits || []).filter((h) => h.seq > lastSeenHitSeq);
  lastSeenHitSeq = Math.max(lastSeenHitSeq, seqNum);
  if (!localAudioEnabled || !window.DrumBruteSynth || !hits.length) return;

  const now = performance.now();
  localPadEchoQueue = localPadEchoQueue.filter((e) => e.expiresAt > now);

  for (const h of hits) {
    if (h.source === 'pad') {
      const idx = localPadEchoQueue.findIndex((e) => e.voice === h.voice && e.vel === h.velocity);
      if (idx !== -1) {
        localPadEchoQueue.splice(idx, 1);
        continue;
      }
    }
    if (h.source === 'metro') {
      window.DrumBruteSynth.triggerMetro(h.velocity >= 110, patchSheet);
    } else {
      window.DrumBruteSynth.triggerVoice(h.voice, h.velocity, patchSheet);
    }
  }
}

function updatePatchDivergenceUI() {
  let diverged = false;
  for (const key of Object.keys(PATCH_DEFAULTS)) {
    const cur = patchSheet[key] ?? PATCH_DEFAULTS[key];
    const sav = savedPatchSheet[key] ?? PATCH_DEFAULTS[key];
    if (Math.abs(cur - sav) > 0.025) {
      diverged = true;
      break;
    }
  }
  const btn = document.getElementById('snapSavedBtn');
  const cBtn = document.getElementById('cSnapSavedBtn');
  if (btn) btn.hidden = !diverged;
  if (cBtn) cBtn.hidden = !diverged;
}

function syncAllPatchKnobs() {
  for (const [key, handle] of Object.entries(knobHandles)) {
    if (key.startsWith('patch:')) {
      const pk = key.slice(6);
      handle.setValue(patchSheet[pk] ?? PATCH_DEFAULTS[pk], true);
      handle.setGhost(savedPatchSheet[pk] ?? PATCH_DEFAULTS[pk]);
    }
  }
  const hpfOn = (patchSheet['filter.hpf'] ?? 0) >= 0.5;
  const bypOn = (patchSheet['filter.bypass'] ?? 1) >= 0.5;
  const metOn = (patchSheet['metro.on'] ?? 0) >= 0.5;
  const hpfBtn = document.getElementById('chHpfBtn');
  const bypBtn = document.getElementById('chBypassBtn');
  const metBtn = document.getElementById('chMetroBtn');
  if (hpfBtn) hpfBtn.querySelector('.led-dot').className = 'led-dot' + (hpfOn ? ' blue-on' : '');
  if (bypBtn) bypBtn.querySelector('.led-dot').className = 'led-dot' + (bypOn ? ' on' : '');
  if (metBtn) metBtn.className = 'hw-rect' + (metOn ? ' on' : '');
  if (window.DrumBruteSynth) window.DrumBruteSynth.applyPatchSheet(patchSheet);
  updatePatchDivergenceUI();
  renderCompactPatchList();
}

function initChassisControls() {
  knobHandles.rate = mountKnob(document.getElementById('rateKnobMount'), {
    size: 38, min: 40, max: 240, step: 0.5, defaultVal: 128, whiteCap: true,
    label: 'Rate / Fine',
    format: (v) => v.toFixed(1),
    onInput: (v) => showTransientDisplay(v.toFixed(1)),
    onCommit: (v) => ctrl({ action: 'set_bpm', bpm: v })
  });

  knobHandles.swing = mountKnob(document.getElementById('swingKnobMount'), {
    size: 38, min: 50, max: 75, step: 1, defaultVal: 50, whiteCap: true,
    label: 'Swing',
    format: (v) => `${Math.round(v)}%`,
    onInput: (v) => showTransientDisplay(`S.${Math.round(v)}`),
    onCommit: (v) => ctrl({ action: 'set_swing', swing: Math.round(v), voice: swingTrackMode ? focusVoice : undefined }),
    onDoubleClick: () => {
      if (swingTrackMode) ctrl({ action: 'set_swing', voice: focusVoice, clear: true });
      else ctrl({ action: 'set_swing', swing: 50 });
    }
  });

  knobHandles.rand = mountKnob(document.getElementById('randKnobMount'), {
    size: 38, min: 0, max: 100, step: 1, defaultVal: 0, whiteCap: true,
    label: 'Randomness',
    format: (v) => `${Math.round(v)}%`,
    onInput: (v) => showTransientDisplay(`r.${Math.round(v)}`),
    onCommit: (v) => ctrl({ action: 'set_randomness', randomness: Math.round(v), voice: randTrackMode ? focusVoice : undefined }),
    onDoubleClick: () => {
      if (randTrackMode) ctrl({ action: 'set_randomness', voice: focusVoice, clear: true });
      else ctrl({ action: 'set_randomness', randomness: 0 });
    }
  });

  const mountPatchKnob = (mountId, patchKey, label, size = 34) => {
    const el = document.getElementById(mountId);
    if (!el) return;
    knobHandles[`patch:${patchKey}`] = mountKnob(el, {
      size, min: 0, max: 1, step: 0.01,
      defaultVal: PATCH_DEFAULTS[patchKey],
      value: patchSheet[patchKey],
      ghost: savedPatchSheet[patchKey],
      patchKey,
      label,
      onInput: (v) => {
        showTransientDisplay(`P.${Math.round(v * 99)}`);
        setPatchKey(patchKey, v, false);
      },
      onCommit: (v) => setPatchKey(patchKey, v, true)
    });
  };

  mountPatchKnob('filterCutoffMount', 'filter.cutoff', 'Cutoff', 40);
  mountPatchKnob('filterResMount', 'filter.resonance', 'Resonance', 40);
  mountPatchKnob('masterVolMount', 'master.volume', 'Master Vol', 46);
  mountPatchKnob('metroVolMount', 'metro.volume', 'Metro Vol', 32);

  buildVoiceColumns();
  wireTouchStrip(document.getElementById('chassisRoller'), 'roller');
  wireTouchStrip(document.getElementById('compactRoller'), 'roller');
  wireTouchStrip(document.getElementById('chassisRepeat'), 'repeat');
  wireTouchStrip(document.getElementById('compactRepeat'), 'repeat');
}

function buildVoiceColumns() {
  const host = document.getElementById('voiceColumns');
  host.innerHTML = '';

  VOICE_COLUMNS.forEach((col) => {
    const el = document.createElement('div');
    el.className = 'vcol';

    const hdr = document.createElement('div');
    hdr.className = 'vcol-hdr';
    hdr.textContent = col.title;
    el.appendChild(hdr);

    const knobsBox = document.createElement('div');
    knobsBox.className = 'vcol-knobs';

    if (col.hasType) {
      const slot = PAD_SLOTS[col.slot].voices;
      const tb = document.createElement('div');
      tb.className = 'type-block';
      tb.innerHTML = `
        <div class="type-leds">
          <div class="type-led-row"><i id="tled-${col.slot}-0" class="led-dot"></i><span>${slot[0][1]}</span></div>
          <div class="type-led-row"><i id="tled-${col.slot}-1" class="led-dot"></i><span>${slot[1][1]}</span></div>
        </div>
        <button class="type-hw-btn" onclick="cycleSlotType(${col.slot})">Type</button>
      `;
      knobsBox.appendChild(tb);
    }

    for (let s = 0; s < (col.spacers || 0); s++) {
      const sp = document.createElement('div');
      sp.className = 'knob-spacer';
      knobsBox.appendChild(sp);
    }

    col.knobs.forEach((k) => {
      if (k.bridge) {
        const br = document.createElement('div');
        br.className = 'bridge-tag';
        br.textContent = `← ${k.bridge}`;
        knobsBox.appendChild(br);
      }
      const km = document.createElement('div');
      km.className = 'knob-host';
      knobsBox.appendChild(km);
      knobHandles[`patch:${k.key}`] = mountKnob(km, {
        size: 31, min: 0, max: 1, step: 0.01,
        defaultVal: PATCH_DEFAULTS[k.key],
        value: patchSheet[k.key],
        ghost: savedPatchSheet[k.key],
        patchKey: k.key,
        label: k.label,
        onInput: (v) => {
          showTransientDisplay(`P.${Math.round(v * 99)}`);
          setPatchKey(k.key, v, false);
        },
        onCommit: (v) => setPatchKey(k.key, v, true)
      });
    });

    el.appendChild(knobsBox);

    const msRow = document.createElement('div');
    msRow.className = 'pad-ms-row';
    msRow.innerHTML = `
      <button id="chS-${col.slot}" class="mini-ms" onclick="toggleSlotSolo(${col.slot})">S</button>
      <button id="chM-${col.slot}" class="mini-ms" onclick="toggleSlotMute(${col.slot})">M</button>
    `;
    el.appendChild(msRow);

    const pad = document.createElement('div');
    pad.id = `chPad-${col.slot}`;
    pad.className = 'pad-square';
    pad.addEventListener('pointerdown', (ev) => handlePadDown(col.slot, ev));
    el.appendChild(pad);

    host.appendChild(el);
  });
}

function cycleSlotType(i) {
  const slot = PAD_SLOTS[i].voices;
  slotTypeIdx[i] = (slotTypeIdx[i] + 1) % slot.length;
  focusVoice = activeSlotVoice(i)[0];
  if (lastState) renderStateDerived(lastState);
}

function toggleSlotMute(i) {
  ctrl({ action: 'toggle_mute', voice: activeSlotVoice(i)[0] });
}

function toggleSlotSolo(i) {
  ctrl({ action: 'toggle_solo', voice: activeSlotVoice(i)[0] });
}

function handlePadDown(slotIdx, ev) {
  const [voice] = activeSlotVoice(slotIdx);
  focusVoice = voice;
  if (padActionMode === 'mute') {
    ctrl({ action: 'toggle_mute', voice });
    return;
  }
  if (padActionMode === 'solo') {
    ctrl({ action: 'toggle_solo', voice });
    return;
  }
  let vel = 110;
  if (ev && ev.shiftKey) {
    vel = 127;
  } else if (ev && ev.currentTarget) {
    const rect = ev.currentTarget.getBoundingClientRect();
    const ratio = Math.min(1, Math.max(0, (ev.clientY - rect.top) / (rect.height || 1)));
    vel = Math.round(50 + ratio * 75);
  }
  if (localAudioEnabled && window.DrumBruteSynth) {
    window.DrumBruteSynth.triggerVoice(voice, vel, patchSheet);
    localPadEchoQueue.push({ voice, vel, expiresAt: performance.now() + 600 });
  }
  showTransientDisplay(`U.${vel}`);
  ctrl({ action: 'trigger_voice', voice, velocity: vel });
}

function toggleViewMode() {
  viewMode = viewMode === 'chassis' ? 'compact' : 'chassis';
  applyViewMode();
  if (lastState) renderStateDerived(lastState);
}

function applyViewMode() {
  const ch = document.getElementById('chassisView');
  const cm = document.getElementById('compactView');
  const btn = document.getElementById('viewToggleBtn');
  ch.hidden = viewMode !== 'chassis';
  cm.hidden = viewMode !== 'compact';
  btn.textContent = viewMode === 'chassis' ? '📱 Compact Gig Deck' : '🎛 Full Hardware Chassis';
}

function setCompactTab(tab) {
  compactTab = tab;
  for (const t of ['transport', 'pads', 'groove', 'patch']) {
    document.getElementById(`ctab-${t}`).className = 'ctab' + (tab === t ? ' active' : '');
    document.getElementById(`cpanel-${t}`).hidden = tab !== t;
  }
}

function playOrPause() {
  if (lastState && lastState.playing) {
    ctrl({ action: 'pause' });
  } else {
    ctrl({ action: 'play' });
  }
}

function cycleClockSource() {
  const order = ['internal', 'link', 'drumbrute'];
  const cur = lastState ? lastState.clock_source : 'internal';
  const next = order[(order.indexOf(cur) + 1) % order.length];
  ctrl({ action: 'set_clock_source', clock_source: next });
}

function setPanelMode(mode) {
  panelMode = mode;
  lastStepMode = false;
  if (lastState) renderStateDerived(lastState);
}

function toggleLastStepMode() {
  lastStepMode = !lastStepMode;
  if (lastState) renderStateDerived(lastState);
}

function toggleShiftMode() {
  shiftActive = !shiftActive;
  if (lastState) renderStateDerived(lastState);
}

function toggleAutoFollow() {
  autoFollow = !autoFollow;
  if (lastState) renderStateDerived(lastState);
}

function toggleCurrentTrackMode(which) {
  if (which === 'swing') swingTrackMode = !swingTrackMode;
  else randTrackMode = !randTrackMode;
  if (lastState) renderStateDerived(lastState);
}

function handleMuteButton() {
  if (shiftActive) {
    shiftActive = false;
    ctrl({ action: 'unmute_all' });
    return;
  }
  padActionMode = padActionMode === 'mute' ? 'trigger' : 'mute';
  if (lastState) renderStateDerived(lastState);
}

function handleSoloButton() {
  if (shiftActive) {
    shiftActive = false;
    ctrl({ action: 'clear_solo' });
    return;
  }
  padActionMode = padActionMode === 'solo' ? 'trigger' : 'solo';
  if (lastState) renderStateDerived(lastState);
}

function handleEraseButton() {
  if (shiftActive) {
    shiftActive = false;
    ctrl({ action: 'clear_pattern' });
  } else {
    ctrl({ action: 'clear_voice', voice: focusVoice });
  }
}

function copyActiveBar() {
  const from = stepPage;
  const to = (stepPage + 1) % 4;
  ctrl({ action: 'copy_bar', from_bar: from, to_bar: to });
}

function focusSavePattern() {
  const inp = document.getElementById('saveName');
  if (inp) {
    inp.scrollIntoView({ behavior: 'smooth', block: 'center' });
    inp.focus();
  }
}

function setStepPage(p) {
  stepPage = p;
  if (lastState) renderStateDerived(lastState);
}

function stepPageDelta(delta) {
  const maxPage = lastState ? Math.max(0, Math.floor((lastState.pattern_steps - 1) / 16)) : 0;
  stepPage = Math.min(maxPage, Math.max(0, stepPage + delta));
  if (lastState) renderStateDerived(lastState);
}

function applyState(s) {
  lastState = s;
  if (
    patchSyncTimer === null &&
    performance.now() >= patchDirtyUntil &&
    s.patch_sheet &&
    Object.keys(s.patch_sheet).length > 0
  ) {
    patchSheet = { ...PATCH_DEFAULTS, ...s.patch_sheet };
  }
  processAudioHits(s);
  renderStateDerived(s);
}

function renderStateDerived(s) {
  const focusStep = (s.polyrhythm && s.voice_steps && s.voice_steps[focusVoice] !== undefined)
    ? s.voice_steps[focusVoice]
    : (s.step_index ?? 0);
  const maxPage = Math.max(0, Math.floor((s.pattern_steps - 1) / 16));
  if (autoFollow && s.playing) {
    stepPage = Math.min(maxPage, Math.floor(focusStep / 16));
  } else if (stepPage > maxPage) {
    stepPage = maxPage;
  }

  const clockLabel = s.clock_source === 'internal'
    ? 'INT'
    : s.clock_source === 'link'
      ? `LINK (${s.link_peers})`
      : `DB→LINK (${s.link_peers})`;
  const stateLabel = s.playing ? 'PLAYING' : (s.paused ? 'PAUSED' : 'STOPPED');
  const recLabel = s.recording ? ' · REC' : '';
  const rollLabel = s.roller_division ? ` · ROLL:${s.roller_division}` : '';
  document.getElementById('meta').textContent = `${s.bpm.toFixed(1)} BPM · Bar ${s.bar}.${s.step_in_bar} · ${stateLabel} · ${clockLabel}${recLabel}${rollLabel}`;

  const songPill = document.getElementById('songPill');
  if (s.active_song) {
    songPill.hidden = false;
    songPill.textContent = `SONG: ${s.active_song.name} [${s.active_song.entry_index + 1}/${s.active_song.total_entries} · ${s.active_song.bars_remaining}b] ✕`;
    document.getElementById('activeSongStatus').textContent = `${s.active_song.name} (${s.active_song.bars_remaining} bars left)`;
  } else {
    songPill.hidden = true;
    document.getElementById('activeSongStatus').textContent = 'Idle';
  }

  document.getElementById('clk-internal').className = 'mini' + (s.clock_source === 'internal' ? ' active' : '');
  document.getElementById('clk-link').className = 'mini' + (s.clock_source === 'link' ? ' active' : '');
  document.getElementById('clk-drumbrute').className = 'mini' + (s.clock_source === 'drumbrute' ? ' active' : '');
  document.getElementById('syncHint').textContent = s.clock_source === 'drumbrute'
    ? 'HW Sync → INT'
    : s.clock_source === 'link'
      ? 'HW Sync → USB'
      : 'Internal 24 PPQN';

  if (!segOverrideText) renderSeg7(s.bpm.toFixed(1));
  document.getElementById('portInfo').textContent = s.midi_in_port
    ? (s.midi_in_port === s.midi_port ? `${s.midi_port} (IN+OUT)` : `${s.midi_port} + IN`)
    : s.midi_port;
  document.getElementById('midiMeta').textContent = `send_clock=${s.send_clock} · peers=${s.link_peers}`;
  document.getElementById('patName').textContent = `${s.pattern_name} (${s.pattern_steps}st)`;
  document.getElementById('queuedInfo').textContent = s.queued_pattern ? `(Next: ${s.queued_pattern})` : '';

  document.getElementById('chRecBtn').className = 'hw-trans rec-btn' + (s.recording ? ' on' : '');
  document.getElementById('chPlayBtn').className = 'hw-trans play-btn' + (s.playing ? ' on' : (s.paused ? ' paused' : ''));
  document.getElementById('led-int').className = 'led-dot' + (s.clock_source === 'internal' || s.clock_source === 'drumbrute' ? ' on' : '');
  document.getElementById('led-usb').className = 'led-dot' + (s.clock_source === 'link' ? ' blue-on' : '');
  document.getElementById('led-clk').className = 'led-dot' + (s.send_clock ? ' amber-on' : '');

  for (const m of ['song', 'bank', 'ptrn', 'step']) {
    document.getElementById(`mode-${m}`).className = 'hw-mode' + (panelMode === m ? ' active' : '');
  }
  document.getElementById('mode-accnt').className = 'hw-mode accnt' + (s.accent_paint ? ' active' : '');
  document.getElementById('chLastStepBtn').className = 'hw-rect' + (lastStepMode ? ' on' : '');
  document.getElementById('chAutoFollowBtn').className = 'hw-rect mini-hw' + (autoFollow ? ' on' : '');
  document.getElementById('chShiftBtn').className = 'shift-round' + (shiftActive ? ' on' : '');
  document.getElementById('chMuteBtn').className = 'hw-rect util-btn' + (padActionMode === 'mute' ? ' mode-on' : '');
  document.getElementById('chSoloBtn').className = 'hw-rect util-btn' + (padActionMode === 'solo' ? ' mode-on' : '');

  for (const len of [16, 32, 48, 64]) {
    document.getElementById(`len-${len}`).className = 'len-led-btn' + (s.pattern_steps === len ? ' active' : '');
  }

  const effSwing = swingTrackMode && s.voice_swing && s.voice_swing[focusVoice] !== undefined
    ? s.voice_swing[focusVoice]
    : s.swing;
  const effRand = randTrackMode && s.voice_randomness && s.voice_randomness[focusVoice] !== undefined
    ? s.voice_randomness[focusVoice]
    : s.randomness;

  if (knobHandles.rate) knobHandles.rate.setValue(s.bpm, true);
  if (knobHandles.swing) knobHandles.swing.setValue(effSwing, true);
  if (knobHandles.rand) knobHandles.rand.setValue(effRand, true);

  document.getElementById('chSwingTrackBtn').className = 'hw-led-btn' + (swingTrackMode ? ' on' : '');
  document.getElementById('chSwingTrackBtn').querySelector('.led-dot').className = 'led-dot' + (swingTrackMode ? ' red-on' : '');
  document.getElementById('chRandTrackBtn').className = 'hw-led-btn' + (randTrackMode ? ' on' : '');
  document.getElementById('chRandTrackBtn').querySelector('.led-dot').className = 'led-dot' + (randTrackMode ? ' red-on' : '');

  const ccTxt = `CC ${s.roller_cc ?? 9}`;
  const rollTxt = s.roller_division ? s.roller_division.toUpperCase() : 'OFF';
  document.getElementById('rollerCcLabel').textContent = ccTxt;
  document.getElementById('rollState').textContent = rollTxt;
  document.getElementById('rollTxBtn').className = 'mini' + (s.roller_tx_hw ? ' active' : '');

  for (const stripId of ['chassisRoller', 'compactRoller']) {
    const strip = document.getElementById(stripId);
    if (!strip) continue;
    for (const z of strip.querySelectorAll('.strip-zone')) {
      z.className = 'strip-zone' + (s.roller_division === z.dataset.div ? ' lit' : '');
    }
  }
  for (const repId of ['chassisRepeat', 'compactRepeat']) {
    const rep = document.getElementById(repId);
    if (!rep) continue;
    for (const z of rep.querySelectorAll('.rep-zone')) {
      z.className = 'rep-zone' + (s.step_repeat_len === Number(z.dataset.len) ? ' lit' : '');
    }
  }

  const voiceLen = s.polyrhythm && s.voice_lengths && s.voice_lengths[focusVoice]
    ? s.voice_lengths[focusVoice]
    : s.pattern_steps;
  document.getElementById('focusLenReadout').textContent =
    `Len: ${voiceLen}/${s.pattern_steps} · Div: ${divLabel(s.time_division)} · Swg: ${effSwing}% · Rnd: ${effRand}%${s.polyrhythm ? ' · POLY' : ''}`;

  let modeBanner = `STEP · Voice: ${focusVoice} · Page ${stepPage * 16 + 1}–${stepPage * 16 + 16}`;
  if (shiftActive) modeBanner = 'SHIFT ACTIVE · Click 1–5 for Time Div · 16 for Polyrhythm · Mute/Solo/Erase to Clear';
  else if (lastStepMode) modeBanner = `LAST STEP · Click step 1–${s.pattern_steps} to set length for ${focusVoice}`;
  else if (panelMode === 'bank') modeBanner = `BANK MODE · Select Bank A–D (Current: Bank ${String.fromCharCode(65 + activeBank)})`;
  else if (panelMode === 'ptrn') modeBanner = `PATTERN SLOTS · Bank ${String.fromCharCode(65 + activeBank)} Slots 1–16 (Click to Load)`;
  else if (panelMode === 'song') modeBanner = `SONG MODE · ${s.active_song ? `${s.active_song.name} (${s.active_song.bars_remaining}b left)` : 'Select song below'}`;
  document.getElementById('seqModeLabel').textContent = modeBanner;

  if ((s.hardware_synced ?? 0) !== lastHwSynced || (s.hardware_firmware || null) !== lastHwFw) {
    lastHwSynced = s.hardware_synced ?? 0;
    lastHwFw = s.hardware_firmware || null;
    document.getElementById('hwMeta').textContent = `${lastHwFw ? 'FW ' + lastHwFw + ' · ' : ''}${lastHwSynced}/43 synced`;
    document.getElementById('hwFwBadge').textContent = `FW: ${lastHwFw || '--'}`;
    if (hwData) loadHardware();
  }

  syncAllPatchKnobs();
  renderChassisSteps(s, focusStep, voiceLen);
  renderChassisPads(s);
  renderCompactView(s, focusStep, voiceLen, effSwing, effRand, ccTxt, rollTxt);
  renderMidiLog(s.recent_midi || []);

  const lines = Object.entries(s.pattern_notation).map(([k, v]) => `${k.padEnd(11)} ${v}`);
  document.getElementById('grid').textContent = lines.join('\n') || '(empty)';
}

function divLabel(d) {
  return { eighth: '1/8', eighth_triplet: '1/8T', sixteenth: '1/16', sixteenth_triplet: '1/16T', thirty_second: '1/32' }[d] || '1/16';
}

function renderChassisSteps(s, focusStep, voiceLen) {
  const host = document.getElementById('chassisSteps');
  const pat = s.pattern_notation[focusVoice] || '.'.repeat(s.pattern_steps);
  host.innerHTML = '';

  for (let i = 0; i < 16; i++) {
    const globalIdx = stepPage * 16 + i;
    const cell = document.createElement('div');
    cell.className = 'ch-step-cell' + (i > 0 && i % 4 === 0 ? ' grp-start' : '');

    const btn = document.createElement('button');
    const sub = STEP_SUBS[i] || {};
    let cls = 'ch-step-btn';
    if (i < 4) cls += ' grp-red';
    else if (i === 4 || i === 12 || i === 14) cls += ' grp-blue';

    let topTxt = String(globalIdx + 1);
    let botTxt = '';

    if (panelMode === 'bank') {
      if (i < 4) {
        topTxt = String.fromCharCode(65 + i);
        botTxt = 'BANK';
        if (activeBank === i) cls += ' mode-lit';
      } else {
        botTxt = '-';
        cls += ' dimmed';
      }
      btn.onclick = () => {
        if (i < 4) {
          activeBank = i;
          panelMode = 'ptrn';
          showTransientDisplay(`b.${String.fromCharCode(65 + i)}`);
          renderStateDerived(s);
        }
      };
    } else if (panelMode === 'ptrn') {
      const match = savedPatterns.find((p) => p.bank === activeBank && p.slot === i);
      topTxt = `${String.fromCharCode(65 + activeBank)}${i + 1}`;
      botTxt = match ? match.name.slice(0, 6) : 'empty';
      if (match) cls += ' mode-lit';
      btn.title = match ? `Load "${match.name}"` : `Empty slot ${topTxt}`;
      btn.onclick = () => {
        if (match) loadPatternByName(match.name);
        else {
          document.getElementById('saveBank').value = String(activeBank);
          document.getElementById('saveSlot').value = String(i);
          focusSavePattern();
        }
      };
    } else {
      const ch = globalIdx < pat.length ? pat[globalIdx] : '.';
      if (ch === 'o') cls += ' vel-o';
      else if (ch === 'x') cls += ' vel-x';
      else if (ch === 'X') cls += ' vel-X';
      if (s.playing && focusStep === globalIdx) cls += ' now';
      if (globalIdx >= voiceLen) cls += ' dimmed';
      if (s.polyrhythm && globalIdx + 1 === voiceLen) cls += ' last-end';
      botTxt = ch;

      btn.onclick = () => {
        if (shiftActive) {
          shiftActive = false;
          if (sub.divKey) {
            ctrl({ action: 'set_time_division', time_division: sub.divKey });
          } else if (i === 15) {
            ctrl({ action: 'toggle_polyrhythm' });
          } else {
            renderStateDerived(s);
          }
          return;
        }
        if (lastStepMode) {
          const targetLen = globalIdx + 1;
          const curCustom = s.voice_lengths && s.voice_lengths[focusVoice];
          lastStepMode = false;
          ctrl({ action: 'set_voice_last_step', voice: focusVoice, last_step: curCustom === targetLen ? 0 : targetLen });
          return;
        }
        ctrl({ action: s.accent_paint ? 'toggle_step' : 'cycle_step', voice: focusVoice, step: globalIdx });
      };
    }

    btn.className = cls;
    btn.innerHTML = `<div class="step-bar-led"></div><span>${topTxt}</span><small style="font-size:0.56rem;opacity:0.8;">${botTxt}</small>`;
    cell.appendChild(btn);

    const lbl = document.createElement('div');
    lbl.className = 'step-sub-lbl';
    const parts = [];
    if (sub.group) parts.push(`<strong>${sub.group}/${Math.floor(i / 4) + 1}</strong>`);
    if (sub.div) parts.push(`<span class="div-blue">${sub.div}</span>`);
    if (sub.shiftLbl) parts.push(`<span class="div-blue">${sub.shiftLbl}</span>`);
    lbl.innerHTML = parts.join(' ');
    cell.appendChild(lbl);

    host.appendChild(cell);
  }
}

function renderChassisPads(s) {
  const muted = new Set(s.muted_voices || []);
  const soloed = new Set(s.soloed_voices || []);
  const active = new Set(s.active_voices || []);

  PAD_SLOTS.forEach((slot, i) => {
    const [selectedVoice] = activeSlotVoice(i);
    const activeEntry = slot.voices.find(([v]) => active.has(v));
    const [displayVoice, displayLabel, displayNote] = activeEntry || activeSlotVoice(i);

    if (slot.voices.length > 1) {
      const idx = slotTypeIdx[i] % slot.voices.length;
      const l0 = document.getElementById(`tled-${i}-0`);
      const l1 = document.getElementById(`tled-${i}-1`);
      if (l0) l0.className = 'led-dot' + (idx === 0 ? ' on' : '');
      if (l1) l1.className = 'led-dot' + (idx === 1 ? ' on' : '');
    }

    const sb = document.getElementById(`chS-${i}`);
    const mb = document.getElementById(`chM-${i}`);
    if (sb) sb.className = 'mini-ms' + (soloed.has(selectedVoice) ? ' soloed' : '');
    if (mb) mb.className = 'mini-ms' + (muted.has(selectedVoice) ? ' muted' : '');

    const pad = document.getElementById(`chPad-${i}`);
    if (pad) {
      const isSuppressed = muted.has(displayVoice) || (soloed.size > 0 && !soloed.has(displayVoice));
      pad.className = 'pad-square'
        + (focusVoice === selectedVoice ? ' focus' : '')
        + (activeEntry ? ' hit' : '')
        + (soloed.has(displayVoice) ? ' soloed' : '')
        + (isSuppressed ? ' muted' : '');
      pad.innerHTML = `<span>${displayLabel}</span><small>#${displayNote}</small>`;
    }
  });
}

function renderCompactView(s, focusStep, voiceLen, effSwing, effRand, ccTxt, rollTxt) {
  document.getElementById('compactLedBpm').textContent = s.bpm.toFixed(1);
  document.getElementById('cRecBtn').className = 'big-btn' + (s.recording ? ' rec-on' : '');
  document.getElementById('cPauseBtn').className = 'big-btn' + (s.paused ? ' active' : '');
  document.getElementById('cPlayBtn').className = 'big-btn' + (s.playing ? ' play-on' : '');
  document.getElementById('cRollerCc').textContent = ccTxt;
  document.getElementById('cRollState').textContent = rollTxt;
  document.getElementById('cRollTxBtn').className = 'mini' + (s.roller_tx_hw ? ' active' : '');
  document.getElementById('cFocusLabel').textContent = focusVoice;
  document.getElementById('cAutoBtn').className = 'mini' + (autoFollow ? ' active' : '');
  document.getElementById('cAccentBtn').className = 'mini' + (s.accent_paint ? ' active' : '');

  for (let p = 0; p < 4; p++) {
    const b = document.getElementById(`cpg-${p}`);
    b.disabled = p * 16 >= s.pattern_steps;
    b.className = 'mini' + (stepPage === p ? ' active' : '');
  }

  const swEl = document.getElementById('cSwingSlider');
  if (document.activeElement !== swEl) {
    swEl.value = String(effSwing);
    document.getElementById('cSwingVal').textContent = `${effSwing}%`;
  }
  const rdEl = document.getElementById('cRandSlider');
  if (document.activeElement !== rdEl) {
    rdEl.value = String(effRand);
    document.getElementById('cRandVal').textContent = `${effRand}%`;
  }
  document.getElementById('cSwingTrackBtn').className = 'mini' + (swingTrackMode ? ' active' : '');
  document.getElementById('cRandTrackBtn').className = 'mini' + (randTrackMode ? ' active' : '');
  document.getElementById('cTimeDivSel').value = s.time_division || 'sixteenth';
  document.getElementById('cPolyBtn').className = 'mini' + (s.polyrhythm ? ' active' : '');

  const vlInp = document.getElementById('cVoiceLastStep');
  if (document.activeElement !== vlInp) {
    const custom = s.voice_lengths && s.voice_lengths[focusVoice];
    vlInp.max = String(s.pattern_steps || 64);
    vlInp.placeholder = String(s.pattern_steps || 16);
    vlInp.value = custom ? String(custom) : '';
  }

  const cSteps = document.getElementById('compactSteps');
  const pat = s.pattern_notation[focusVoice] || '.'.repeat(s.pattern_steps);
  cSteps.innerHTML = '';
  for (let i = 0; i < 16; i++) {
    const globalIdx = stepPage * 16 + i;
    const ch = globalIdx < pat.length ? pat[globalIdx] : '.';
    const b = document.createElement('button');
    b.className = 'cstep-btn'
      + (ch === 'o' ? ' vel-o' : ch === 'x' ? ' vel-x' : ch === 'X' ? ' vel-X' : '')
      + (s.playing && focusStep === globalIdx ? ' now' : '')
      + (globalIdx >= voiceLen ? ' dimmed' : '');
    b.innerHTML = `<span>${globalIdx + 1}</span><small>${ch}</small>`;
    b.onclick = () => ctrl({ action: s.accent_paint ? 'toggle_step' : 'cycle_step', voice: focusVoice, step: globalIdx });
    cSteps.appendChild(b);
  }

  const cPads = document.getElementById('compactPads');
  const muted = new Set(s.muted_voices || []);
  const soloed = new Set(s.soloed_voices || []);
  const active = new Set(s.active_voices || []);
  cPads.innerHTML = '';
  PAD_SLOTS.forEach((slot, i) => {
    const [selectedVoice] = activeSlotVoice(i);
    const activeEntry = slot.voices.find(([v]) => active.has(v));
    const [displayVoice, displayLabel, displayNote] = activeEntry || activeSlotVoice(i);

    const card = document.createElement('div');
    card.className = 'cpad-card';

    const hdr = document.createElement('div');
    hdr.className = 'pad-ms-row';
    if (slot.voices.length > 1) {
      const tb = document.createElement('button');
      tb.className = 'mini-ms';
      tb.textContent = 'Type';
      tb.onclick = () => cycleSlotType(i);
      hdr.appendChild(tb);
    }
    const sb = document.createElement('button');
    sb.className = 'mini-ms' + (soloed.has(selectedVoice) ? ' soloed' : '');
    sb.textContent = 'S';
    sb.onclick = () => toggleSlotSolo(i);
    const mb = document.createElement('button');
    mb.className = 'mini-ms' + (muted.has(selectedVoice) ? ' muted' : '');
    mb.textContent = 'M';
    mb.onclick = () => toggleSlotMute(i);
    hdr.append(sb, mb);
    card.appendChild(hdr);

    const pad = document.createElement('div');
    const isSuppressed = muted.has(displayVoice) || (soloed.size > 0 && !soloed.has(displayVoice));
    pad.className = 'pad-square'
      + (focusVoice === selectedVoice ? ' focus' : '')
      + (activeEntry ? ' hit' : '')
      + (soloed.has(displayVoice) ? ' soloed' : '')
      + (isSuppressed ? ' muted' : '');
    pad.innerHTML = `<span>${displayLabel}</span><small>#${displayNote}</small>`;
    pad.addEventListener('pointerdown', (ev) => handlePadDown(i, ev));
    card.appendChild(pad);
    cPads.appendChild(card);
  });
}

function renderCompactPatchList() {
  const host = document.getElementById('compactPatchList');
  if (!host || viewMode !== 'compact') return;
  host.innerHTML = '';
  for (const key of Object.keys(PATCH_DEFAULTS)) {
    const val = patchSheet[key] ?? PATCH_DEFAULTS[key];
    const sav = savedPatchSheet[key] ?? PATCH_DEFAULTS[key];
    const item = document.createElement('div');
    item.className = 'hw-item';
    const diff = Math.abs(val - sav) > 0.025;
    item.innerHTML = `<label><span>${key}</span><code>${Math.round(val * 100)}%${diff ? ` (saved ${Math.round(sav * 100)}%)` : ''}</code></label>`;
    const inp = document.createElement('input');
    inp.type = 'range';
    inp.min = '0';
    inp.max = '1';
    inp.step = '0.01';
    inp.value = String(val);
    inp.oninput = () => setPatchKey(key, Number(inp.value), false);
    inp.onchange = () => setPatchKey(key, Number(inp.value), true);
    item.appendChild(inp);
    host.appendChild(item);
  }
}

function onCompactSwingInput(v) { document.getElementById('cSwingVal').textContent = `${v}%`; }
function commitCompactSwing(v) { ctrl({ action: 'set_swing', swing: Number(v), voice: swingTrackMode ? focusVoice : undefined }); }
function onCompactRandInput(v) { document.getElementById('cRandVal').textContent = `${v}%`; }
function commitCompactRand(v) { ctrl({ action: 'set_randomness', randomness: Number(v), voice: randTrackMode ? focusVoice : undefined }); }

function renderMidiLog(entries) {
  const el = document.getElementById('midiLog');
  el.innerHTML = '';
  for (const e of [...entries].reverse()) {
    const row = document.createElement('div');
    row.className = 'midi-row';
    const tag = document.createElement('span');
    tag.className = `tag tag-${e.dir}`;
    tag.textContent = e.dir;
    const stp = document.createElement('span');
    stp.style.cssText = 'color:var(--muted);min-width:34px;';
    stp.textContent = e.step;
    const msg = document.createElement('span');
    msg.textContent = e.summary;
    row.append(tag, stp, msg);
    el.appendChild(row);
  }
  if (!entries.length) {
    el.innerHTML = '<div class="status" style="margin:0;">Waiting for MIDI or UI events...</div>';
  }
}

async function ctrl(payload) {
  const st = document.getElementById('promptStatus');
  try {
    const r = await fetch('/api/control', {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify(payload)
    });
    if (!r.ok) {
      let msg = `HTTP ${r.status}`;
      try {
        const err = await r.json();
        if (err && err.error) msg = err.error;
      } catch (_) {}
      st.textContent = `Control error: ${msg}`;
    } else {
      const snap = await r.json();
      applyState(snap);
      if (st.textContent.startsWith('Control error:')) st.textContent = 'Ready.';
    }
  } catch (e) {
    st.textContent = `Network error: ${e}`;
  }
}

async function refresh() {
  const r = await fetch('/api/state');
  applyState(await r.json());
}

function connectEvents() {
  const badge = document.getElementById('sseBadge');
  const es = new EventSource('/api/events');
  es.onopen = () => {
    sseOpen = true;
    badge.textContent = 'LIVE';
    badge.className = 'pill pill-live';
  };
  es.onmessage = (ev) => {
    try { applyState(JSON.parse(ev.data)); } catch (_) {}
  };
  es.onerror = () => {
    sseOpen = false;
    badge.textContent = 'RECONNECT';
    badge.className = 'pill pill-warn';
  };
}

function updateSavedDropdown(list, selectName) {
  savedPatterns = list;
  const sel = document.getElementById('savedList');
  const songPatSel = document.getElementById('songStepPat');
  const prev = selectName || sel.value;
  sel.innerHTML = '';
  songPatSel.innerHTML = '';
  if (!list.length) {
    const opt = document.createElement('option');
    opt.value = '';
    opt.textContent = '(no saved patterns)';
    sel.appendChild(opt);
    const opt2 = document.createElement('option');
    opt2.value = '';
    opt2.textContent = '(save a pattern first)';
    songPatSel.appendChild(opt2);
    if (lastState && panelMode === 'ptrn') renderStateDerived(lastState);
    return;
  }
  for (const p of list) {
    const slotTag = (p.bank !== null && p.bank !== undefined && p.slot !== null && p.slot !== undefined)
      ? ` [${String.fromCharCode(65 + p.bank)}${p.slot + 1}]`
      : '';
    const bpmTag = p.bpm ? ` · ${Number(p.bpm).toFixed(1)}` : '';
    const opt = document.createElement('option');
    opt.value = p.name;
    opt.textContent = `${p.name}${slotTag} (${p.steps}st${bpmTag})`;
    if (p.name === prev) opt.selected = true;
    sel.appendChild(opt);

    const opt2 = document.createElement('option');
    opt2.value = p.name;
    opt2.textContent = p.name;
    songPatSel.appendChild(opt2);
  }
  if (lastState && panelMode === 'ptrn') renderStateDerived(lastState);
}

async function loadSavedList(selectName) {
  try {
    const r = await fetch('/api/patterns');
    if (!r.ok) return;
    const data = await r.json();
    updateSavedDropdown(data.patterns || [], selectName);
  } catch (_) {}
}

async function saveCurrentPattern() {
  const input = document.getElementById('saveName');
  const st = document.getElementById('promptStatus');
  const name = input.value.trim();
  if (!name) {
    st.textContent = 'Enter a pattern name to save.';
    return;
  }
  const bankRaw = document.getElementById('saveBank').value;
  const slotRaw = document.getElementById('saveSlot').value;
  const body = { name, include_bpm: true, patch_sheet: patchSheet };
  if (bankRaw !== '' && slotRaw !== '') {
    body.bank = Number(bankRaw);
    body.slot = Number(slotRaw);
  }
  try {
    const r = await fetch('/api/patterns', {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify(body)
    });
    const data = await r.json();
    if (!r.ok) {
      st.textContent = `Save error: ${data.error || r.status}`;
      return;
    }
    input.value = '';
    savedPatchSheet = { ...PATCH_DEFAULTS, ...(data.saved.patch_sheet || patchSheet) };
    syncAllPatchKnobs();
    updateSavedDropdown(data.patterns || [], data.saved && data.saved.name);
    st.textContent = `Saved "${data.saved.name}".`;
  } catch (e) {
    st.textContent = `Network error: ${e}`;
  }
}

async function loadPatternByName(name) {
  const st = document.getElementById('promptStatus');
  if (!name) return;
  const transition = document.getElementById('transition').value;
  const apply_bpm = document.getElementById('applySavedBpm').checked;
  const sync_hardware = document.getElementById('syncHwLoad').checked;
  const meta = savedPatterns.find((p) => p.name === name);
  try {
    const r = await fetch(`/api/patterns/${encodeURIComponent(name)}/load`, {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify({ transition, apply_bpm, sync_hardware })
    });
    const data = await r.json();
    if (!r.ok) {
      st.textContent = `Load error: ${data.error || r.status}`;
      return;
    }
    if (meta) {
      clearTimeout(patchSyncTimer);
      patchSyncTimer = null;
      patchDirtyUntil = 0;
      savedPatchSheet = { ...PATCH_DEFAULTS, ...(meta.patch_sheet || {}) };
      patchSheet = { ...savedPatchSheet };
      syncAllPatchKnobs();
    }
    applyState(data);
    st.textContent = `Queued "${name}" (${transition}).`;
  } catch (e) {
    st.textContent = `Network error: ${e}`;
  }
}

function loadSelectedPattern() {
  loadPatternByName(document.getElementById('savedList').value);
}

async function deleteSelectedPattern() {
  const name = document.getElementById('savedList').value;
  const st = document.getElementById('promptStatus');
  if (!name) return;
  try {
    const r = await fetch(`/api/patterns/${encodeURIComponent(name)}`, { method: 'DELETE' });
    const data = await r.json();
    if (!r.ok) {
      st.textContent = `Delete error: ${data.error || r.status}`;
      return;
    }
    updateSavedDropdown(data.patterns || []);
    st.textContent = `Deleted "${name}".`;
  } catch (e) {
    st.textContent = `Network error: ${e}`;
  }
}

function addSongDraftStep() {
  const pattern = document.getElementById('songStepPat').value;
  const bars = Math.max(1, Number(document.getElementById('songStepBars').value) || 4);
  if (!pattern) return;
  songDraft.push({ pattern, bars });
  renderSongDraft();
}

function clearSongDraft() {
  songDraft = [];
  renderSongDraft();
}

function renderSongDraft() {
  const host = document.getElementById('songDraftList');
  host.innerHTML = '';
  if (!songDraft.length) {
    host.innerHTML = '<div class="status" style="margin:0;">Add pattern steps above to build a Song Chain.</div>';
    return;
  }
  songDraft.forEach((step, idx) => {
    const row = document.createElement('div');
    row.className = 'song-step-row';
    row.innerHTML = `<span>${idx + 1}. <strong>${step.pattern}</strong> × ${step.bars} bar(s)</span>`;
    const del = document.createElement('button');
    del.className = 'mini danger';
    del.textContent = '✕';
    del.onclick = () => { songDraft.splice(idx, 1); renderSongDraft(); };
    row.appendChild(del);
    host.appendChild(row);
  });
}

function updateSongsDropdown(songs, selectName) {
  savedSongs = songs;
  const sel = document.getElementById('savedSongsList');
  const prev = selectName || sel.value;
  sel.innerHTML = '';
  if (!songs.length) {
    const opt = document.createElement('option');
    opt.value = '';
    opt.textContent = '(no saved songs)';
    sel.appendChild(opt);
    return;
  }
  for (const sg of songs) {
    const totalBars = sg.steps.reduce((a, b) => a + b.bars, 0);
    const opt = document.createElement('option');
    opt.value = sg.name;
    opt.textContent = `${sg.name} (${sg.steps.length} steps · ${totalBars}b${sg.loop_song ? ' ↻' : ''})`;
    if (sg.name === prev) opt.selected = true;
    sel.appendChild(opt);
  }
}

async function loadSavedSongs(selectName) {
  try {
    const r = await fetch('/api/songs');
    if (!r.ok) return;
    const data = await r.json();
    updateSongsDropdown(data.songs || [], selectName);
  } catch (_) {}
}

async function saveSongChain() {
  const name = document.getElementById('songName').value.trim();
  const loop_song = document.getElementById('songLoop').checked;
  const st = document.getElementById('promptStatus');
  if (!name || !songDraft.length) {
    st.textContent = 'Enter a song name and at least 1 step.';
    return;
  }
  try {
    const r = await fetch('/api/songs', {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify({ name, steps: songDraft, loop_song })
    });
    const data = await r.json();
    if (!r.ok) {
      st.textContent = `Song save error: ${data.error || r.status}`;
      return;
    }
    updateSongsDropdown(data.songs || [], data.saved && data.saved.name);
    st.textContent = `Saved song "${data.saved.name}".`;
  } catch (e) {
    st.textContent = `Network error: ${e}`;
  }
}

async function playSelectedSong() {
  const name = document.getElementById('savedSongsList').value;
  const st = document.getElementById('promptStatus');
  if (!name) return;
  try {
    const r = await fetch(`/api/songs/${encodeURIComponent(name)}/play`, { method: 'POST' });
    const data = await r.json();
    if (!r.ok) {
      st.textContent = `Song play error: ${data.error || r.status}`;
      return;
    }
    applyState(data);
    st.textContent = `Playing song "${name}".`;
  } catch (e) {
    st.textContent = `Network error: ${e}`;
  }
}

async function deleteSelectedSong() {
  const name = document.getElementById('savedSongsList').value;
  const st = document.getElementById('promptStatus');
  if (!name) return;
  try {
    const r = await fetch(`/api/songs/${encodeURIComponent(name)}`, { method: 'DELETE' });
    const data = await r.json();
    if (!r.ok) {
      st.textContent = `Song delete error: ${data.error || r.status}`;
      return;
    }
    updateSongsDropdown(data.songs || []);
    st.textContent = `Deleted song "${name}".`;
  } catch (e) {
    st.textContent = `Network error: ${e}`;
  }
}

function exportLibrary() {
  window.location.href = '/api/library/export';
}

async function importLibraryFile(input) {
  const file = input.files && input.files[0];
  input.value = '';
  if (!file) return;
  const st = document.getElementById('promptStatus');
  const isPlainObj = (v) => v !== null && typeof v === 'object' && !Array.isArray(v);
  try {
    const text = await file.text();
    const parsed = JSON.parse(text);
    const hasPatterns = Object.prototype.hasOwnProperty.call(parsed || {}, 'patterns');
    const hasSongs = Object.prototype.hasOwnProperty.call(parsed || {}, 'songs');
    if (
      !isPlainObj(parsed) ||
      (!hasPatterns && !hasSongs) ||
      (hasPatterns && !isPlainObj(parsed.patterns)) ||
      (hasSongs && !isPlainObj(parsed.songs))
    ) {
      st.textContent = 'Import error: JSON must be an object containing a "patterns" and/or "songs" object.';
      return;
    }
    const r = await fetch('/api/library/import', {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify({
        patterns: hasPatterns ? parsed.patterns : {},
        songs: hasSongs ? parsed.songs : {},
        replace: false
      })
    });
    const data = await r.json();
    if (!r.ok) {
      st.textContent = `Import error: ${data.error || r.status}`;
      return;
    }
    updateSavedDropdown(data.patterns || []);
    updateSongsDropdown(data.songs || []);
    st.textContent = `Imported ${data.imported_patterns} patterns & ${data.imported_songs} songs.`;
  } catch (e) {
    st.textContent = `Import failed: ${e}`;
  }
}

async function sendPrompt() {
  const prompt = document.getElementById('prompt').value.trim();
  if (!prompt) return;
  const transition = document.getElementById('transition').value;
  const st = document.getElementById('promptStatus');
  st.textContent = 'Asking local LLM...';
  try {
    const r = await fetch('/api/prompt', {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify({ prompt, transition })
    });
    const data = await r.json();
    st.textContent = r.ok ? `Queued "${data.pattern}" (${transition})` : `Error: ${data.error}`;
    if (r.ok && data.state) applyState(data.state);
  } catch (e) {
    st.textContent = 'Network error: ' + e;
  }
  if (!sseOpen) await refresh();
}

function initDropdowns() {
  const pSel = document.getElementById('hwPattern');
  const sSel = document.getElementById('hwSong');
  const saveSlot = document.getElementById('saveSlot');
  pSel.innerHTML = '';
  sSel.innerHTML = '';
  for (let i = 0; i < 16; i++) {
    const po = document.createElement('option');
    po.value = String(i);
    po.textContent = `Ptrn ${i + 1}`;
    pSel.appendChild(po);

    const so = document.createElement('option');
    so.value = String(i);
    so.textContent = `Song ${i + 1}`;
    sSel.appendChild(so);

    const slotOpt = document.createElement('option');
    slotOpt.value = String(i);
    slotOpt.textContent = `Slot ${i + 1}`;
    saveSlot.appendChild(slotOpt);
  }
}

async function loadHardware() {
  try {
    const r = await fetch('/api/hardware');
    if (!r.ok) return;
    hwData = await r.json();
    renderHardwarePanel();
  } catch (_) {}
}

async function syncHardware() {
  const st = document.getElementById('promptStatus');
  try {
    const r = await fetch('/api/hardware/sync', { method: 'POST' });
    if (r.ok) {
      st.textContent = 'Reading firmware & 43 SysEx parameters from DrumBrute...';
      setTimeout(loadHardware, 300);
    }
  } catch (e) {
    st.textContent = `Hardware sync error: ${e}`;
  }
}

async function writeHwParam(param, value) {
  const st = document.getElementById('promptStatus');
  try {
    const r = await fetch('/api/hardware/param', {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify({ param, value })
    });
    const data = await r.json();
    if (!r.ok) {
      st.textContent = `SysEx error: ${data.error || r.status}`;
      return;
    }
    if (hwData) {
      hwData.values = data.values;
      hwData.synced_count = data.synced_count;
    }
    st.textContent = `Sent SysEx: ${data.label}`;
  } catch (e) {
    st.textContent = `Network error: ${e}`;
  }
}

async function recallHwPattern() {
  const bank = Number(document.getElementById('hwBank').value);
  const pattern = Number(document.getElementById('hwPattern').value);
  const st = document.getElementById('promptStatus');
  try {
    const r = await fetch('/api/hardware/program', {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify({ bank, pattern })
    });
    const data = await r.json();
    st.textContent = r.ok ? `Sent HW Bank ${String.fromCharCode(65 + bank)} Pattern ${pattern + 1} (CC0+PC)` : `Recall error: ${data.error || r.status}`;
  } catch (e) {
    st.textContent = `Network error: ${e}`;
  }
}

async function recallHwSong() {
  const song = Number(document.getElementById('hwSong').value);
  const st = document.getElementById('promptStatus');
  try {
    const r = await fetch('/api/hardware/program', {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify({ song })
    });
    const data = await r.json();
    st.textContent = r.ok ? `Sent HW Song ${song + 1} (0xF3)` : `Recall error: ${data.error || r.status}`;
  } catch (e) {
    st.textContent = `Network error: ${e}`;
  }
}

function renderHardwarePanel() {
  if (!hwData) return;
  const sections = ['Controller', 'Global', 'Roller', 'Transport', 'Drum Map'];
  const tabs = document.getElementById('hwTabs');
  tabs.innerHTML = '';
  for (const sec of sections) {
    const btn = document.createElement('button');
    btn.className = 'mini' + (hwSection === sec ? ' active' : '');
    btn.textContent = sec;
    btn.onclick = () => { hwSection = sec; renderHardwarePanel(); };
    tabs.appendChild(btn);
  }

  const grid = document.getElementById('hwGrid');
  grid.innerHTML = '';
  const values = hwData.values || {};
  for (const spec of (hwData.specs || [])) {
    if (spec.section !== hwSection) continue;
    const item = document.createElement('div');
    item.className = 'hw-item';
    const lbl = document.createElement('label');
    lbl.innerHTML = `<span>${spec.name}</span><code>${spec.hex}</code>`;
    item.appendChild(lbl);

    const curVal = values[String(spec.param)];
    if (spec.kind === 'enum') {
      const sel = document.createElement('select');
      if (curVal === undefined) {
        const ph = document.createElement('option');
        ph.value = '';
        ph.textContent = '(unsynced)';
        ph.selected = true;
        sel.appendChild(ph);
      }
      for (const ch of spec.choices) {
        const opt = document.createElement('option');
        opt.value = String(ch.value);
        opt.textContent = ch.label;
        if (curVal !== undefined && Number(curVal) === ch.value) opt.selected = true;
        sel.appendChild(opt);
      }
      sel.onchange = () => {
        if (sel.value !== '') writeHwParam(spec.param, Number(sel.value));
      };
      item.appendChild(sel);
    } else {
      const inp = document.createElement('input');
      inp.type = 'number';
      inp.min = String(spec.min ?? 0);
      inp.max = String(spec.max ?? 127);
      inp.placeholder = curVal === undefined ? `${spec.min ?? 0}..${spec.max ?? 127}` : '';
      if (curVal !== undefined) inp.value = String(curVal);
      inp.onchange = () => {
        const v = Number(inp.value);
        if (!Number.isNaN(v)) writeHwParam(spec.param, v);
      };
      item.appendChild(inp);
    }
    grid.appendChild(item);
  }
}

initDropdowns();
initChassisControls();
applyViewMode();
renderLocalAudioButtons();
renderSongDraft();
refresh();
loadSavedList();
loadSavedSongs();
loadHardware();
connectEvents();
