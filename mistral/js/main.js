// Rastra v2.4.2 product site — UI logic + shell integration contract.
import { createLab } from './lab.js';
import { SHADERS, SCHOOLS, FX_CATS } from './catalog.js';

/* ============================ shell contract ============================ */
const shellOrigin = location.origin;
const canValidateShellOrigin = shellOrigin !== 'null';
const parentOrigin = canValidateShellOrigin ? shellOrigin : '*';
if (window.parent !== window) {
  window.parent.postMessage({ type: 'rastra-shell-ready' }, parentOrigin);
}
window.addEventListener('message', (event) => {
  if (event.source !== window.parent) return;
  if (canValidateShellOrigin && event.origin !== shellOrigin) return;
  const d = event.data;
  if (d && typeof d === 'object' && d.type === 'rastra-shell-inset' && typeof d.top === 'number' && Number.isFinite(d.top)) {
    const top = Math.min(120, Math.max(0, d.top));
    document.documentElement.style.setProperty('--shell-safe-top', `${top}px`);
  }
});
window.addEventListener('keydown', (event) => {
  const tag = (event.target && event.target.tagName ? event.target.tagName : '').toLowerCase();
  if (tag === 'input' || tag === 'textarea' || tag === 'select' || event.metaKey || event.ctrlKey || event.altKey) return;
  if (['1', '2', '3', 'i', 'h', 'Escape'].includes(event.key) && window.parent !== window) {
    window.parent.postMessage({ type: 'rastra-shell-key', key: event.key }, parentOrigin);
  }
});

/* ============================ theme system ============================ */
const THEMES = [
  { id: 'twilight', name: '01 TWILIGHT SLATE', pol: 'DARK · CORAL-VERMILION', ground: '#262A30', glassHex: '#343A43', glassA: 0.62, glassStrong: 'rgba(38,42,48,0.88)', ink: '#EAECEF', muted: '#A4ADBA', accent: '#D95F43', accentInk: '#DE745B', lineUI: '#727983', line: '#6A727E' },
  { id: 'mist', name: '02 MORNING MIST', pol: 'LIGHT · BAUHAUS VERMILION', ground: '#ECEEF0', glassHex: '#F7F9FA', glassA: 0.68, glassStrong: 'rgba(247,249,250,0.92)', ink: '#16181A', muted: '#5A626A', accent: '#C83820', accentInk: '#C4371F', lineUI: '#7E858C', line: '#A8B0B8' },
  { id: 'limestone', name: '03 LIMESTONE BRAUN', pol: 'LIGHT · BURNT OCHRE', ground: '#E8E3DA', glassHex: '#F4EFE6', glassA: 0.72, glassStrong: 'rgba(244,239,230,0.93)', ink: '#1D1B18', muted: '#686056', accent: '#AE5018', accentInk: '#A24A16', lineUI: '#888177', line: '#AEA596' },
  { id: 'blueprint', name: '04 BLUEPRINT FOG', pol: 'LIGHT · BAUHAUS COBALT', ground: '#DDE4EC', glassHex: '#EAF0F6', glassA: 0.66, glassStrong: 'rgba(234,240,246,0.92)', ink: '#141D28', muted: '#4E6074', accent: '#2653B8', accentInk: '#2653B8', lineUI: '#728192', line: '#90A2B6' },
  { id: 'celadon', name: '05 CELADON SAGE', pol: 'LIGHT · MUTED BRASS', ground: '#DFE5DF', glassHex: '#EFF3EF', glassA: 0.68, glassStrong: 'rgba(239,243,239,0.92)', ink: '#18201B', muted: '#546258', accent: '#857218', accentInk: '#746315', lineUI: '#77837A', line: '#92A094' },
];
const THEME_KEY = 'rastra-site-theme';

function hexToRgb(hex) {
  const n = parseInt(hex.slice(1), 16);
  return [(n >> 16) & 255, (n >> 8) & 255, n & 255];
}
function relLum(rgb) {
  const [r, g, b] = rgb.map((c) => {
    const s = c / 255;
    return s <= 0.04045 ? s / 12.92 : Math.pow((s + 0.055) / 1.055, 2.4);
  });
  return 0.2126 * r + 0.7152 * g + 0.0722 * b;
}
function contrastHex(a, b) {
  const la = relLum(hexToRgb(a));
  const lb = relLum(hexToRgb(b));
  return (Math.max(la, lb) + 0.05) / (Math.min(la, lb) + 0.05);
}
function compositeHex(fgHex, alpha, bgHex) {
  const f = hexToRgb(fgHex);
  const b = hexToRgb(bgHex);
  const c = f.map((v, i) => Math.round(v * alpha + b[i] * (1 - alpha)));
  return '#' + c.map((v) => v.toString(16).padStart(2, '0')).join('').toUpperCase();
}

let lab = null;
function setTheme(id, persist = true) {
  const t = THEMES.find((x) => x.id === id) || THEMES[0];
  document.documentElement.dataset.theme = t.id;
  if (persist) { try { localStorage.setItem(THEME_KEY, t.id); } catch (_) {} }
  document.querySelectorAll('.swatch').forEach((b) => b.setAttribute('aria-pressed', String(b.dataset.themeSet === t.id)));
  document.querySelectorAll('.theme-card').forEach((b) => b.setAttribute('aria-pressed', String(b.dataset.themeCard === t.id)));
  if (lab && lab.state.paused) lab.renderOnce();
}

function buildThemeCards() {
  const grid = document.getElementById('theme-grid');
  if (!grid) return;
  for (const t of THEMES) {
    const glassComp = compositeHex(t.glassHex, t.glassA, t.ground);
    const rows = [
      ['INK / GLASS', contrastHex(t.ink, glassComp), 7],
      ['MUTED / GLASS', contrastHex(t.muted, glassComp), 4.5],
      ['ACCENT / GROUND', contrastHex(t.accent, t.ground), 3],
      ['LINE-UI / GROUND', contrastHex(t.lineUI, t.ground), 3],
    ];
    const card = document.createElement('button');
    card.type = 'button';
    card.className = 'theme-card';
    card.dataset.themeCard = t.id;
    card.setAttribute('aria-pressed', 'false');
    card.setAttribute('aria-label', `Apply theme ${t.name}`);
    card.style.cssText = `--card-ground:${t.ground};--card-glass:${t.glassHex}${Math.round(t.glassA * 255).toString(16).padStart(2, '0')};--card-glass-strong:${t.glassStrong};--card-ink:${t.ink};--card-muted:${t.muted};--card-accent:${t.accent};--card-accent-ink:${t.accentInk};--card-line:${t.lineUI};`;
    const ratioRows = rows.map(([k, v, min]) =>
      `<div><span>${k}</span><b class="${v >= min ? 'pass' : ''}">${v.toFixed(2)}:1 ${v >= min ? 'PASS' : 'FAIL'}</b></div>`
    ).join('');
    card.innerHTML = `
      <span class="theme-card-top" aria-hidden="true">
        <span class="tc-glass"></span><span class="tc-accent"></span>
        <span class="tc-ink"></span><span class="tc-muted"></span>
      </span>
      <span class="theme-card-body">
        <span class="theme-card-name">${t.name}</span>
        <span class="theme-card-pol">${t.pol}</span>
        <span class="theme-card-ratios">${ratioRows}</span>
      </span>`;
    card.addEventListener('click', () => setTheme(t.id));
    grid.appendChild(card);
  }
}

/* ============================ live lab ============================ */
const SCENE_NAMES = ['SOLAR CORONA', 'DESSAU PLANES'];
const FX_NAMES = ['ORIGINAL', 'ASCII', 'ISO EXTRUDE', 'FLUTED GLASS', 'DOT MATRIX'];

function initLab() {
  const canvas = document.getElementById('gl');
  const fallbackImg = document.getElementById('hero-fallback');
  const fallbackNote = document.getElementById('slab-fallback-note');
  const wipeLine = document.getElementById('wipe-line');
  const wipeRead = document.getElementById('wipe-read');
  const teleFps = document.getElementById('tele-fps');
  const slabRes = document.getElementById('slab-res');
  const slabTitle = document.getElementById('slab-title');
  const density = document.getElementById('sl-density');
  const scale = document.getElementById('sl-scale');
  const speed = document.getElementById('sl-speed');
  const outDensity = document.getElementById('out-density');
  const outScale = document.getElementById('out-scale');
  const outSpeed = document.getElementById('out-speed');
  const btnAB = document.getElementById('btn-ab');
  const btnPause = document.getElementById('btn-pause');
  const btnReset = document.getElementById('btn-reset');
  const bladePause = document.getElementById('blade-pause');

  function showFallback(reason) {
    document.getElementById('studio').classList.add('is-fallback');
    canvas.hidden = true;
    canvas.tabIndex = -1;
    fallbackImg.hidden = false;
    wipeLine.hidden = true;
    document.querySelectorAll('#fx-slab button, #fx-slab input, #blade-pause').forEach((el) => { el.disabled = true; });
    const liveNote = document.querySelector('#fx-slab .slab-note:not(.slab-fallback-note)');
    if (liveNote) liveNote.hidden = true;
    const msg = reason === 'context-lost'
      ? 'GRAPHICS CONTEXT LOST — SHOWING ARCHIVAL v2.4.2 RENDER. RELOAD TO RESTART THE LAB.'
      : 'WEBGL2 UNAVAILABLE IN THIS BROWSER — SHOWING ARCHIVAL v2.4.2 RENDER. THE LIVE LAB REQUIRES WEBGL2.';
    fallbackNote.textContent = msg;
    fallbackNote.hidden = false;
    teleFps.textContent = 'LAB OFFLINE';
    slabRes.textContent = 'WEBGL2 OFFLINE';
    wipeRead.textContent = 'A/B UNAVAILABLE';
  }

  function syncWipe(w) {
    wipeLine.style.left = `${(w * 100).toFixed(2)}%`;
    wipeRead.textContent = `BEFORE · ${Math.round(w * 100)}% · AFTER`;
  }
  function syncAB() {
    const on = lab ? lab.state.ab : true;
    btnAB.setAttribute('aria-pressed', String(on));
    wipeLine.hidden = !on || canvas.hidden;
  }
  function syncPause() {
    const p = lab ? lab.state.paused : false;
    btnPause.setAttribute('aria-pressed', String(p));
    btnPause.textContent = p ? '[ RESUME ]' : '[ PAUSE ]';
    bladePause.setAttribute('aria-pressed', String(p));
    bladePause.innerHTML = p ? '&#9654;' : '&#10074;&#10074;';
  }
  function syncTitle() {
    if (!lab) return;
    slabTitle.textContent = `${SCENE_NAMES[lab.state.scene]} · ${FX_NAMES[lab.state.fx]}`;
    density.disabled = lab.state.fx === 0;
    density.title = lab.state.fx === 0 ? 'Density applies to FX modes; ORIGINAL is a clean pass-through' : '';
  }
  function syncSliders() {
    if (!lab) return;
    density.value = String(lab.state.density);
    outDensity.textContent = String(lab.state.density);
    scale.value = String(Math.round(lab.state.scale * 100));
    outScale.textContent = `${lab.state.scale.toFixed(2)}×`;
    speed.value = String(Math.round(lab.state.speed * 100));
    outSpeed.textContent = `${lab.state.speed.toFixed(2)}×`;
    document.querySelectorAll('#seg-scene .seg-btn').forEach((b) => b.setAttribute('aria-pressed', String(+b.dataset.scene === lab.state.scene)));
    document.querySelectorAll('#seg-fx .seg-btn').forEach((b) => b.setAttribute('aria-pressed', String(+b.dataset.fx === lab.state.fx)));
  }

  lab = createLab(canvas, {
    onFallback: showFallback,
    onWipe: syncWipe,
    onTelemetry: (t) => {
      teleFps.textContent = `${t.fps} FPS`;
      slabRes.textContent = `${t.width}×${t.height} · ${t.fps} FPS`;
    },
  });

  if (!lab) { syncAB(); return; }

  canvas.tabIndex = 0;
  canvas.addEventListener('keydown', (e) => {
    if (e.key === 'ArrowLeft') { lab.nudgeWipe(-0.02); e.preventDefault(); }
    else if (e.key === 'ArrowRight') { lab.nudgeWipe(0.02); e.preventDefault(); }
  });

  document.querySelectorAll('#seg-scene .seg-btn').forEach((b) =>
    b.addEventListener('click', () => { lab.setScene(+b.dataset.scene); syncTitle(); syncSliders(); }));
  document.querySelectorAll('#seg-fx .seg-btn').forEach((b) =>
    b.addEventListener('click', () => { lab.setFx(+b.dataset.fx); syncTitle(); syncSliders(); }));

  density.addEventListener('input', () => { lab.setDensity(+density.value); outDensity.textContent = density.value; });
  scale.addEventListener('input', () => { lab.setScale(+scale.value / 100); outScale.textContent = `${(+scale.value / 100).toFixed(2)}×`; });
  speed.addEventListener('input', () => { lab.setSpeed(+speed.value / 100); outSpeed.textContent = `${(+speed.value / 100).toFixed(2)}×`; });

  btnAB.addEventListener('click', () => { lab.setAB(!lab.state.ab); syncAB(); });
  const togglePause = () => { lab.setPaused(!lab.state.paused); syncPause(); };
  btnPause.addEventListener('click', togglePause);
  bladePause.addEventListener('click', togglePause);
  btnReset.addEventListener('click', () => { lab.reset(); syncSliders(); syncTitle(); syncAB(); syncPause(); syncWipe(lab.state.wipe); });

  syncWipe(lab.state.wipe);
  syncAB();
  syncPause();
  syncTitle();
  syncSliders();
}

/* ============================ FX explorer ============================ */
function initFxExplorer() {
  const chipsEl = document.getElementById('fx-chips');
  const listEl = document.getElementById('fx-list');
  const countEl = document.getElementById('fx-count');
  const emptyEl = document.getElementById('fx-empty');
  const resetBtn = document.getElementById('fx-reset');
  if (!chipsEl || !listEl) return;

  const cats = ['ALL', ...Object.keys(FX_CATS)];
  let active = 'ALL';
  let query = '';

  const searchRow = document.createElement('label');
  searchRow.className = 'search-row';
  searchRow.style.marginBottom = '12px';
  searchRow.innerHTML = '<span class="slab-k">SEARCH</span>';
  const input = document.createElement('input');
  input.type = 'search';
  input.placeholder = 'Filter modes · e.g. glass, pixel, ascii';
  input.autocomplete = 'off';
  input.spellcheck = false;
  input.setAttribute('aria-label', 'Search FX modes');
  searchRow.appendChild(input);
  const resetAlways = document.createElement('button');
  resetAlways.type = 'button';
  resetAlways.className = 'btn btn-small';
  resetAlways.textContent = '[ RESET ]';
  resetAlways.setAttribute('aria-label', 'Reset FX filters');
  searchRow.appendChild(resetAlways);
  chipsEl.parentElement.insertBefore(searchRow, chipsEl.nextSibling);

  function resetAll() { active = 'ALL'; query = ''; input.value = ''; render(); }

  function render() {
    chipsEl.querySelectorAll('.chip').forEach((c) => c.setAttribute('aria-pressed', String(c.dataset.cat === active)));
    const rows = [];
    for (const cat of Object.keys(FX_CATS)) {
      if (active !== 'ALL' && cat !== active) continue;
      for (const mode of FX_CATS[cat]) {
        if (query && !mode.toLowerCase().includes(query) && !cat.toLowerCase().includes(query)) continue;
        rows.push([mode, cat]);
      }
    }
    listEl.innerHTML = rows.map(([mode, cat], i) =>
      `<li><div class="fx-row"><span class="row-idx">${String(i + 1).padStart(2, '0')}</span><span class="row-name">${mode}</span><span class="row-tag">${cat}</span></div></li>`
    ).join('');
    const total = Object.values(FX_CATS).reduce((n, arr) => n + arr.length, 0);
    countEl.textContent = `${rows.length} / ${total} REPRESENTATIVE MODES SHOWN · 98 ACTIVE FX TOTAL · FILTER: ${active}${query ? ` · SEARCH: "${query}"` : ''}`;
    emptyEl.hidden = rows.length > 0;
  }

  for (const cat of cats) {
    const b = document.createElement('button');
    b.type = 'button';
    b.className = 'chip';
    b.dataset.cat = cat;
    b.textContent = cat;
    b.setAttribute('aria-pressed', String(cat === active));
    b.addEventListener('click', () => { active = cat; render(); });
    chipsEl.appendChild(b);
  }
  input.addEventListener('input', () => { query = input.value.trim().toLowerCase(); render(); });
  resetBtn.addEventListener('click', () => { resetAll(); input.focus(); });
  resetAlways.addEventListener('click', () => { resetAll(); input.focus(); });
  render();
}

/* ============================ library explorer ============================ */
function initLibrary() {
  const tabsEl = document.getElementById('lib-tabs');
  const purityEl = document.getElementById('lib-purity');
  const schoolsEl = document.getElementById('lib-schools');
  const listEl = document.getElementById('lib-list');
  const countEl = document.getElementById('lib-count');
  const emptyEl = document.getElementById('lib-empty');
  const emptyMsg = document.getElementById('lib-empty-msg');
  const resetBtn = document.getElementById('lib-reset');
  const searchInput = document.getElementById('lib-search');
  const searchClear = document.getElementById('lib-search-clear');
  const detail = document.getElementById('lib-detail');
  const detailId = document.getElementById('lib-detail-id');
  const detailName = document.getElementById('lib-detail-name');
  const detailAbout = document.getElementById('lib-detail-about');
  if (!tabsEl || !listEl) return;

  const TABS = ['ALL', 'GALLERY', 'WALLHAVEN', 'WEBB/ESO', 'ANIME', 'ALPHA', 'SHADERS'];
  const NETWORK_TABS = new Set(['WALLHAVEN', 'WEBB/ESO', 'ANIME', 'ALPHA']);
  const PURITY = ['SFW', 'SKETCHY', 'NSFW'];
  const state = { tab: 'ALL', purity: 'SFW', school: 'ALL', query: '' };
  let selected = null;

  function clearDetail() {
    selected = null;
    detail.hidden = true;
    detailId.textContent = '';
    detailName.textContent = '';
    detailAbout.textContent = '';
  }

  function baseSet() {
    if (NETWORK_TABS.has(state.tab)) return null; // network source: honest empty state
    if (state.tab === 'GALLERY') return SHADERS.filter((s) => !s[3]);
    return SHADERS; // ALL / SHADERS index the local WGSL catalog
  }

  function render() {
    tabsEl.querySelectorAll('.chip').forEach((c) => c.setAttribute('aria-pressed', String(c.dataset.tab === state.tab)));
    purityEl.querySelectorAll('.chip').forEach((c) => c.setAttribute('aria-pressed', String(c.dataset.purity === state.purity)));
    schoolsEl.querySelectorAll('.chip').forEach((c) => c.setAttribute('aria-pressed', String(c.dataset.school === state.school)));

    const base = baseSet();
    let rows = [];
    let emptyReason = '';
    if (base === null) {
      emptyReason = `NETWORK SOURCE "${state.tab}" CONNECTS IN THE DESKTOP APP (OPTIONAL BYOK). THIS BROWSER DEMO INDEXES THE 95 LOCAL BUILT-IN WGSL SPECS ONLY.`;
    } else if (state.purity !== 'SFW') {
      emptyReason = `NO LOCAL ENTRIES AT PURITY "${state.purity}" — ALL 95 BUILT-IN SPECS ARE SFW. NETWORK SOURCES REQUIRE THE DESKTOP APP.`;
    } else {
      rows = base.filter((s) => {
        if (state.school !== 'ALL' && SCHOOLS[s[2]] !== state.school) return false;
        if (state.query) {
          const hay = `${s[0]} ${s[1]} ${SCHOOLS[s[2]]} ${s[4]}`.toLowerCase();
          if (!hay.includes(state.query)) return false;
        }
        return true;
      });
      if (!rows.length) emptyReason = 'NO ENTRIES MATCH THE ACTIVE FILTERS.';
    }

    if (selected && !rows.includes(selected)) clearDetail();

    listEl.innerHTML = rows.map((s, i) =>
      `<li><button type="button" class="lib-row" data-idx="${SHADERS.indexOf(s)}" aria-current="${s === selected ? 'true' : 'false'}">
        <span class="row-idx">${String(i + 1).padStart(2, '0')}</span>
        <span class="row-name">${s[1]}</span>
        <span class="row-tag">${SCHOOLS[s[2]]}${s[3] ? ' · COMMUNITY' : ''}</span>
      </button></li>`
    ).join('');

    const scope = base === null ? '0' : String(rows.length);
    countEl.textContent = `${scope} / 95 LOCAL SPECS · SOURCE: ${state.tab} · PURITY: ${state.purity} · SCHOOL: ${state.school}${state.query ? ` · SEARCH: "${state.query}"` : ''}`;
    emptyEl.hidden = rows.length > 0;
    if (rows.length === 0) emptyMsg.textContent = emptyReason;

    listEl.querySelectorAll('.lib-row').forEach((btn) =>
      btn.addEventListener('click', () => {
        listEl.querySelectorAll('.lib-row').forEach((b) => b.setAttribute('aria-current', 'false'));
        btn.setAttribute('aria-current', 'true');
        const s = SHADERS[+btn.dataset.idx];
        selected = s;
        detailId.textContent = `${s[0]} · ${SCHOOLS[s[2]]}${s[3] ? ' · COMMUNITY' : ' · BUILT-IN'}`;
        detailName.textContent = s[1];
        detailAbout.textContent = s[4];
        detail.hidden = false;
      }));
  }

  function chip(label, datasetKey, datasetVal, group, onPick) {
    const b = document.createElement('button');
    b.type = 'button';
    b.className = 'chip';
    b.dataset[datasetKey] = datasetVal;
    b.textContent = label;
    b.setAttribute('aria-pressed', 'false');
    b.addEventListener('click', onPick);
    group.appendChild(b);
    return b;
  }

  for (const t of TABS) chip(t, 'tab', t, tabsEl, () => { state.tab = t; render(); });
  for (const p of PURITY) chip(p, 'purity', p, purityEl, () => { state.purity = p; render(); });
  chip('ALL', 'school', 'ALL', schoolsEl, () => { state.school = 'ALL'; render(); });
  for (const s of SCHOOLS) chip(s, 'school', s, schoolsEl, () => { state.school = s; render(); });

  searchInput.addEventListener('input', () => { state.query = searchInput.value.trim().toLowerCase(); render(); });
  searchClear.addEventListener('click', () => { searchInput.value = ''; state.query = ''; render(); searchInput.focus(); });
  function resetAll() {
    state.tab = 'ALL'; state.purity = 'SFW'; state.school = 'ALL'; state.query = '';
    searchInput.value = '';
    clearDetail();
    render();
  }
  const resetAlways = document.createElement('button');
  resetAlways.type = 'button';
  resetAlways.className = 'btn btn-small';
  resetAlways.textContent = '[ RESET ]';
  resetAlways.setAttribute('aria-label', 'Reset all library filters');
  document.querySelector('.lib-controls').appendChild(resetAlways);
  resetAlways.addEventListener('click', resetAll);
  resetBtn.addEventListener('click', resetAll);
  render();
}

/* ============================ lightbox ============================ */
function initLightbox() {
  const box = document.getElementById('lightbox');
  const img = document.getElementById('lightbox-img');
  const caption = document.getElementById('lightbox-caption');
  const closeBtn = document.getElementById('lightbox-close');
  if (!box) return;
  const triggers = Array.from(document.querySelectorAll('.zoom-btn'));
  let index = -1;
  let lastFocus = null;

  function show(i) {
    index = (i + triggers.length) % triggers.length;
    const t = triggers[index];
    img.src = t.dataset.zoom;
    img.alt = t.dataset.zoomAlt || '';
    caption.textContent = `${String(index + 1).padStart(2, '0')} / ${String(triggers.length).padStart(2, '0')} · ${t.dataset.zoomAlt || ''}`;
  }
  function open(i) {
    if (box.hidden) lastFocus = document.activeElement;
    show(i);
    box.hidden = false;
    closeBtn.focus();
  }
  function close() {
    if (box.hidden) return;
    const target = lastFocus;
    lastFocus = null;
    box.hidden = true;
    img.src = '';
    index = -1;
    if (target && target.isConnected && target.focus) target.focus();
  }
  triggers.forEach((t, i) => t.addEventListener('click', () => open(i)));
  closeBtn.addEventListener('click', close);
  box.addEventListener('click', (e) => { if (e.target === box) close(); });
  window.addEventListener('keydown', (e) => {
    if (box.hidden) return;
    if (e.key === 'Escape') { e.preventDefault(); close(); }
    else if (e.key === 'ArrowRight') { e.preventDefault(); show(index + 1); }
    else if (e.key === 'ArrowLeft') { e.preventDefault(); show(index - 1); }
    else if (e.key === 'Tab') { e.preventDefault(); closeBtn.focus(); }
  });
}

/* ============================ copy buttons ============================ */
function initCopy() {
  document.querySelectorAll('.copy-btn').forEach((btn) => {
    btn.addEventListener('click', async () => {
      const src = document.getElementById(btn.dataset.copy);
      if (!src) return;
      const text = src.textContent;
      let ok = false;
      try { await navigator.clipboard.writeText(text); ok = true; }
      catch (_) {
        const ta = document.createElement('textarea');
        ta.value = text;
        ta.style.position = 'fixed';
        ta.style.opacity = '0';
        document.body.appendChild(ta);
        ta.select();
        try { ok = document.execCommand('copy'); } catch (_) {}
        ta.remove();
      }
      const prev = btn.textContent;
      btn.textContent = ok ? '[ COPIED ]' : '[ SELECT + COPY ]';
      setTimeout(() => { btn.textContent = prev; }, 1400);
    });
  });
}

/* ============================ zone nav state ============================ */
function initZoneNav() {
  const sections = Array.from(document.querySelectorAll('main section[id]'));
  const links = Array.from(document.querySelectorAll('.tab[data-zone], .zone-rail a[data-zone]'));
  if (!sections.length || !links.length) return;
  let ticking = false;
  function update() {
    ticking = false;
    const line = window.innerHeight * 0.42;
    let current = sections[0].id;
    for (const s of sections) {
      if (s.getBoundingClientRect().top <= line) current = s.id;
    }
    links.forEach((a) => a.setAttribute('aria-current', String(a.dataset.zone === current)));
  }
  function onScroll() {
    if (!ticking) { ticking = true; requestAnimationFrame(update); }
  }
  window.addEventListener('scroll', onScroll, { passive: true });
  window.addEventListener('resize', onScroll);
  update();
}

/* ============================ boot ============================ */
function boot() {
  let saved = null;
  try { saved = localStorage.getItem(THEME_KEY); } catch (_) {}
  setTheme(saved || 'twilight', false);

  document.querySelectorAll('.swatch').forEach((b) =>
    b.addEventListener('click', () => setTheme(b.dataset.themeSet)));

  buildThemeCards();
  initLab();
  initFxExplorer();
  initLibrary();
  initLightbox();
  initCopy();
  initZoneNav();
  setTheme(document.documentElement.dataset.theme || 'twilight', false);
}

boot();
