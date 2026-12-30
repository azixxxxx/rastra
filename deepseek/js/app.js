/* ═══════════════════════════════════════════════════════════════════
   Rastra v2.4.2 — site controller
   Shell contract · theme engine · WebGL2 lab wiring · explorers
   ═══════════════════════════════════════════════════════════════════ */

import { SHADERS, SCHOOLS, FX } from './data.js';
import { ShaderLab } from './lab.js';

const $ = (sel, root = document) => root.querySelector(sel);
const $$ = (sel, root = document) => Array.from(root.querySelectorAll(sel));
const root = document.documentElement;
const reduceMotion = window.matchMedia('(prefers-reduced-motion: reduce)');

/* ─────────────────────────── 1 · SHELL CONTRACT ─────────────────────── */
const embedded = window.parent && window.parent !== window;
const postTarget = window.location.origin === 'null' ? '*' : window.location.origin;

function postToShell(msg) {
  if (!embedded) return;
  try { window.parent.postMessage(msg, postTarget); } catch (e) { /* cross-origin parent: ignore */ }
}

window.addEventListener('message', (event) => {
  if (!embedded || event.source !== window.parent) return;
  if (window.location.origin !== 'null' && event.origin !== window.location.origin) return;
  const data = event.data;
  if (!data || typeof data !== 'object') return;
  if (data.type === 'rastra-shell-inset') {
    const top = Number.isFinite(data.top) ? Math.min(120, Math.max(0, data.top)) : 0;
    root.style.setProperty('--shell-safe-top', top + 'px');
  }
});

window.addEventListener('keydown', (event) => {
  const el = event.target;
  const tag = el && el.tagName ? el.tagName.toLowerCase() : '';
  if (tag === 'input' || tag === 'textarea' || tag === 'select' || (el && el.isContentEditable)) return;
  if (event.metaKey || event.ctrlKey || event.altKey) return;
  const key = event.key;
  if (!['1', '2', '3', 'i', 'I', 'h', 'H', 'Escape'].includes(key)) return;
  if (key === 'Escape' && closeLocalOverlays()) return;
  postToShell({ type: 'rastra-shell-key', key });
});

function closeLocalOverlays() {
  let closed = false;
  const lb = $('#lightbox');
  if (lb && lb.open) { lb.close(); closed = true; }
  const dr = $('#nav-drawer');
  if (dr && !dr.hidden) { setDrawer(false); closed = true; }
  return closed;
}

/* ─────────────────────────── 2 · THEME ENGINE ───────────────────────── */
const THEMES = {
  twilight: { name: '01 Twilight Slate', ground: '#262A30', glass: ['#343A43', 0.62], ink: '#EAECEF', muted: '#A4ADBA', accent: '#D95F43', ctl: ['#EAECEF', 0.50] },
  mist: { name: '02 Morning Mist', ground: '#ECEEF0', glass: ['#F7F9FA', 0.68], ink: '#16181A', muted: '#5A626A', accent: '#C83820', ctl: ['#16181A', 0.50] },
  limestone: { name: '03 Limestone Braun', ground: '#E8E3DA', glass: ['#F4EFE6', 0.72], ink: '#1D1B18', muted: '#686056', accent: '#AE5018', ctl: ['#1D1B18', 0.50] },
  blueprint: { name: '04 Blueprint Fog', ground: '#DDE4EC', glass: ['#EAF0F6', 0.66], ink: '#141D28', muted: '#4E6074', accent: '#2653B8', ctl: ['#141D28', 0.50] },
  celadon: { name: '05 Celadon Sage', ground: '#DFE5DF', glass: ['#EFF3EF', 0.68], ink: '#18201B', muted: '#546258', accent: '#857218', ctl: ['#18201B', 0.50] },
};

function hexToRgb(hex) {
  const h = hex.replace('#', '');
  return [parseInt(h.slice(0, 2), 16), parseInt(h.slice(2, 4), 16), parseInt(h.slice(4, 6), 16)];
}
function composite(fgHex, alpha, bgRgb) {
  const f = hexToRgb(fgHex);
  return [
    f[0] * alpha + bgRgb[0] * (1 - alpha),
    f[1] * alpha + bgRgb[1] * (1 - alpha),
    f[2] * alpha + bgRgb[2] * (1 - alpha),
  ];
}
function relLum(rgb) {
  const f = rgb.map((v) => {
    const c = v / 255;
    return c <= 0.04045 ? c / 12.92 : Math.pow((c + 0.055) / 1.055, 2.4);
  });
  return 0.2126 * f[0] + 0.7152 * f[1] + 0.0722 * f[2];
}
function contrast(a, b) {
  const la = relLum(a);
  const lb = relLum(b);
  return (Math.max(la, lb) + 0.05) / (Math.min(la, lb) + 0.05);
}
function themeRatios(id) {
  const t = THEMES[id];
  const ground = hexToRgb(t.ground);
  const glass = composite(t.glass[0], t.glass[1], ground);
  const ctl = composite(t.ctl[0], t.ctl[1], glass);
  return {
    ink: contrast(hexToRgb(t.ink), glass),
    muted: contrast(hexToRgb(t.muted), glass),
    accent: contrast(hexToRgb(t.accent), glass),
    ctl: contrast(ctl, glass),
  };
}

function paintRatios() {
  $$('[data-ratio]').forEach((el) => {
    const id = el.dataset.ratio;
    const r = themeRatios(id);
    el.textContent = `INK ${r.ink.toFixed(1)}:1 · MUTED ${r.muted.toFixed(1)}:1 · UI ${r.ctl.toFixed(1)}:1`;
    el.title = `${THEMES[id].name} — primary ink ${r.ink.toFixed(2)}:1, muted ink ${r.muted.toFixed(2)}:1, control border ${r.ctl.toFixed(2)}:1, accent ${r.accent.toFixed(2)}:1 (composited glass over ground)`;
  });
}

let currentTheme = root.getAttribute('data-theme') || 'twilight';
if (!THEMES[currentTheme]) currentTheme = 'twilight';

function applyTheme(id, persist) {
  if (!THEMES[id]) return;
  currentTheme = id;
  root.setAttribute('data-theme', id);
  $$('.sw').forEach((b) => b.setAttribute('aria-pressed', String(b.dataset.theme === id)));
  $$('.tcard').forEach((b) => b.setAttribute('aria-pressed', String(b.dataset.theme === id)));
  const meta = $('meta[name="theme-color"]');
  if (meta) meta.setAttribute('content', THEMES[id].ground);
  if (persist) { try { localStorage.setItem('rastra_site_theme', id); } catch (e) { /* storage blocked */ } }
}

function setTheme(id) {
  if (id === currentTheme) return;
  const run = () => applyTheme(id, true);
  if (document.startViewTransition && !reduceMotion.matches) {
    try {
      const vt = document.startViewTransition(run);
      if (vt) {
        if (vt.finished && typeof vt.finished.catch === 'function') vt.finished.catch(() => {});
        if (vt.ready && typeof vt.ready.catch === 'function') vt.ready.catch(() => {});
      }
      return;
    } catch (e) { /* fall through to an instant switch */ }
  }
  run();
}

$$('.sw').forEach((b) => b.addEventListener('click', () => setTheme(b.dataset.theme)));
$$('.tcard').forEach((b) => b.addEventListener('click', () => setTheme(b.dataset.theme)));
applyTheme(currentTheme, false);
paintRatios();

/* ─────────────────────────── 3 · NAV & SPINE ────────────────────────── */
const navDrawer = $('#nav-drawer');
const navToggle = $('#nav-toggle');

function setDrawer(open) {
  navDrawer.hidden = !open;
  navToggle.setAttribute('aria-expanded', String(open));
  navToggle.textContent = open ? 'CLOSE ×' : 'INDEX';
}
navToggle.addEventListener('click', () => setDrawer(navDrawer.hidden));
$$('#nav-drawer a').forEach((a) => a.addEventListener('click', () => setDrawer(false)));
document.addEventListener('click', (e) => {
  if (navDrawer.hidden) return;
  if (navDrawer.contains(e.target) || navToggle.contains(e.target)) return;
  setDrawer(false);
});

const NAV_LABELS = {
  lab: '00 / LAB', themes: '01 / THEMES', fx: '02 / FX', library: '03 / LIBRARY',
  screens: '04 / SCREENS', telemetry: '05 / PERF', install: '06 / INSTALL',
};
const sections = ['lab', 'themes', 'fx', 'library', 'screens', 'telemetry', 'install']
  .map((id) => document.getElementById(id)).filter(Boolean);

function markActive(id) {
  $$('.nav-a').forEach((a) => a.classList.toggle('is-on', a.dataset.nav === id));
  const lbl = $('#spine-label');
  if (lbl) lbl.textContent = NAV_LABELS[id] || '00 / LAB';
}

if ('IntersectionObserver' in window) {
  const spy = new IntersectionObserver((entries) => {
    entries.forEach((en) => { if (en.isIntersecting) markActive(en.target.id); });
  }, { rootMargin: '-46% 0px -50% 0px', threshold: 0 });
  sections.forEach((s) => spy.observe(s));
}
markActive('lab');

const spineFill = $('#spine-fill');
let scrollQueued = false;
function updateProgress() {
  scrollQueued = false;
  const max = Math.max(1, document.documentElement.scrollHeight - window.innerHeight);
  const p = Math.min(1, Math.max(0, window.scrollY / max));
  if (spineFill) spineFill.style.setProperty('--p', p.toFixed(3));
}
window.addEventListener('scroll', () => {
  if (scrollQueued) return;
  scrollQueued = true;
  requestAnimationFrame(updateProgress);
}, { passive: true });
updateProgress();

/* ─────────────────────────── 4 · WEBGL2 SHADER LAB ──────────────────── */
const canvas = $('#lab-canvas');
const fallback = $('#lab-fallback');
const labNote = $('#lab-note');
const pauseBtn = $('#lab-pause');
const speedEl = $('#s-speed');
const scaleEl = $('#s-scale');
const densEl = $('#s-density');
const speedOut = $('#o-speed');
const scaleOut = $('#o-scale');
const densOut = $('#o-density');
const frameOut = $('#lab-frame');
const resOut = $('#lab-res');
const stateOut = $('#lab-state');
const abFxName = $('#ab-fx-name');
const abEl = $('#ab');
const abTags = $('#ab-tags');
const heroStage = $('#hero-stage');

const FX_NAMES = ['ORIGINAL', 'ASCII', 'FLUTED GLASS', 'HALFTONE'];
const DEFAULT_FX = 1;
let lab = null;
let statsStamp = 0;

function setNote(text) {
  if (!labNote) return;
  labNote.textContent = text;
  labNote.hidden = !text;
}

function setLabControlsDisabled(disabled) {
  [pauseBtn, $('#lab-reset'), speedEl, scaleEl, densEl, ...$$('[data-fx]'), ...$$('[data-source]')].forEach((el) => {
    if (el) el.disabled = disabled;
  });
}

function showFallback(message) {
  if (fallback) fallback.hidden = false;
  if (abEl) abEl.hidden = true;
  if (abTags) abTags.hidden = true;
  if (heroStage) heroStage.classList.add('is-fallback');
  setLabControlsDisabled(true);
  if (stateOut) stateOut.textContent = 'FALLBACK';
  if (frameOut) frameOut.textContent = 'NO WEBGL2';
  if (resOut) resOut.textContent = 'STILL FRAME';
  setNote(message || 'WebGL2 is unavailable in this browser — showing a static Apple Metal render instead.');
}

function hideFallback() {
  if (fallback) fallback.hidden = true;
  if (abEl) abEl.hidden = false;
  if (abTags) abTags.hidden = false;
  if (heroStage) heroStage.classList.remove('is-fallback');
  setLabControlsDisabled(false);
  if (stateOut) stateOut.textContent = 'LIVE';
  setNote('');
}

function formatFallbackMsg(reason) {
  const detail = reason && reason !== 'WebGL2 unavailable' ? ' (' + reason + ')' : '';
  return 'WebGL2 unavailable' + detail + ' — static Solar Corona fallback active; shader controls disabled.';
}

if (canvas) {
  try {
    lab = new ShaderLab(canvas, {
      onStats: (s) => {
        const now = performance.now();
        if (statsStamp && now - statsStamp < 120) return;
        statsStamp = now;
        if (frameOut) frameOut.textContent = s.paused ? 'FRAME PAUSED' : 'FRAME ' + s.ms.toFixed(1) + ' ms';
        if (resOut) resOut.textContent = s.w + '×' + s.h + ' · ' + s.dpr.toFixed(2) + '×';
      },
      onState: (st) => {
        if (st.failed) showFallback(formatFallbackMsg(st.message));
        else if (st.restored) hideFallback();
      },
    });
  } catch (err) {
    showFallback(formatFallbackMsg(err && err.message ? err.message : String(err)));
  }
}
if (lab && lab.failed) showFallback(formatFallbackMsg(lab.error || 'unsupported'));

const LIGHT = window.matchMedia('(min-width: 900px)');
function syncOffset() {
  if (!lab) return;
  const wide = LIGHT.matches;
  if (lab.state.source === 0) lab.setOffset(wide ? 0.092 : 0, wide ? 0.012 : 0);
  else lab.setOffset(wide ? 0.058 : 0, 0);
}
syncOffset();
LIGHT.addEventListener('change', syncOffset);

if (lab) {
  if (reduceMotion.matches) {
    lab.setReduceMotion(true);
    if (pauseBtn) { pauseBtn.textContent = 'PLAY'; pauseBtn.setAttribute('aria-pressed', 'true'); }
    if (stateOut) stateOut.textContent = 'PAUSED';
    setNote('Reduced motion preference detected — the plate is frozen at a still frame. Press PLAY to animate.');
  }
  reduceMotion.addEventListener('change', (e) => {
    lab.setReduceMotion(e.matches);
    if (e.matches) {
      if (pauseBtn) { pauseBtn.textContent = 'PLAY'; pauseBtn.setAttribute('aria-pressed', 'true'); }
      if (stateOut) stateOut.textContent = 'PAUSED';
    }
  });

  if ('IntersectionObserver' in window && heroStage) {
    const vis = new IntersectionObserver((entries) => {
      entries.forEach((en) => lab.setVisible(en.isIntersecting));
    }, { threshold: 0.01 });
    vis.observe(heroStage);
  }
  document.addEventListener('visibilitychange', () => lab._sync());
  window.addEventListener('resize', () => lab.redraw());
}

function setPaused(p) {
  if (!lab) return;
  if (!p) lab.reduceMotion = false;
  lab.setPaused(p);
  if (pauseBtn) {
    pauseBtn.textContent = p ? 'PLAY' : 'PAUSE';
    pauseBtn.setAttribute('aria-pressed', String(p));
  }
  if (stateOut) stateOut.textContent = p ? 'PAUSED' : 'LIVE';
  setNote('');
}

if (pauseBtn) {
  pauseBtn.addEventListener('click', () => {
    if (!lab) return;
    setPaused(!lab.state.paused);
  });
}

function readSliders() {
  if (speedOut && speedEl) speedOut.textContent = (Number(speedEl.value) / 100).toFixed(2);
  if (scaleOut && scaleEl) scaleOut.textContent = (Number(scaleEl.value) / 100).toFixed(2);
  if (densOut && densEl) densOut.textContent = (Number(densEl.value) / 100).toFixed(2);
}
readSliders();

if (speedEl) speedEl.addEventListener('input', () => {
  const v = Number(speedEl.value) / 100;
  if (speedOut) speedOut.textContent = v.toFixed(2);
  if (lab) lab.setSpeed(v);
});
if (scaleEl) scaleEl.addEventListener('input', () => {
  const v = Number(scaleEl.value) / 100;
  if (scaleOut) scaleOut.textContent = v.toFixed(2);
  if (lab) lab.setScale(v);
});
if (densEl) densEl.addEventListener('input', () => {
  const v = Number(densEl.value) / 100;
  if (densOut) densOut.textContent = v.toFixed(2);
  if (lab) lab.setDensity(v);
});

function setActiveFx(id) {
  $$('[data-fx]').forEach((x) => {
    const on = Number(x.dataset.fx) === id;
    x.classList.toggle('is-on', on);
    x.setAttribute('aria-pressed', String(on));
  });
  if (abFxName) abFxName.textContent = FX_NAMES[id] || 'FX';
  if (lab) lab.setFx(id);
}

$$('[data-fx]').forEach((b) => b.addEventListener('click', () => {
  setActiveFx(Number(b.dataset.fx));
}));
setActiveFx(DEFAULT_FX);

$$('[data-source]').forEach((b) => b.addEventListener('click', () => {
  const id = Number(b.dataset.source);
  $$('[data-source]').forEach((x) => {
    const on = x === b;
    x.classList.toggle('is-on', on);
    x.setAttribute('aria-pressed', String(on));
  });
  const meta = $('#lab-src-meta');
  if (meta) meta.textContent = id === 0 ? 'KERNEL 11' : 'KERNEL 14';
  if (lab) lab.setSource(id);
  syncOffset();
}));

/* A/B split wipe — pointer + keyboard */
let splitPct = 50;
function setSplit(pct, focusable) {
  splitPct = Math.min(100, Math.max(0, pct));
  if (heroStage) heroStage.style.setProperty('--split', splitPct.toFixed(2) + '%');
  if (abEl) {
    abEl.setAttribute('aria-valuenow', String(Math.round(splitPct)));
    abEl.setAttribute('aria-valuetext', Math.round(splitPct) + ' percent source, ' + Math.round(100 - splitPct) + ' percent effect');
  }
  if (lab) lab.setSplit(splitPct / 100);
  if (focusable) abEl.focus();
}
setSplit(50);

if (abEl && heroStage) {
  let dragging = false;
  const fromPointer = (clientX) => {
    const r = heroStage.getBoundingClientRect();
    setSplit(((clientX - r.left) / Math.max(r.width, 1)) * 100);
  };
  abEl.addEventListener('pointerdown', (e) => {
    dragging = true;
    abEl.setPointerCapture(e.pointerId);
    fromPointer(e.clientX);
    e.preventDefault();
  });
  abEl.addEventListener('pointermove', (e) => {
    if (!dragging) return;
    fromPointer(e.clientX);
  });
  const endDrag = (e) => {
    if (!dragging) return;
    dragging = false;
    try { abEl.releasePointerCapture(e.pointerId); } catch (err) { /* pointer already released */ }
  };
  abEl.addEventListener('pointerup', endDrag);
  abEl.addEventListener('pointercancel', endDrag);
  abEl.addEventListener('keydown', (e) => {
    const step = e.shiftKey ? 10 : 2;
    if (e.key === 'ArrowLeft') { setSplit(splitPct - step); e.preventDefault(); }
    else if (e.key === 'ArrowRight') { setSplit(splitPct + step); e.preventDefault(); }
    else if (e.key === 'Home') { setSplit(0); e.preventDefault(); }
    else if (e.key === 'End') { setSplit(100); e.preventDefault(); }
  });
}

const resetBtn = $('#lab-reset');
if (resetBtn) resetBtn.addEventListener('click', () => {
  if (speedEl) speedEl.value = '100';
  if (scaleEl) scaleEl.value = '100';
  if (densEl) densEl.value = '52';
  readSliders();
  if (lab) lab.reset();
  setActiveFx(DEFAULT_FX);
  $$('[data-source]').forEach((x) => {
    const on = x.dataset.source === '0';
    x.classList.toggle('is-on', on);
    x.setAttribute('aria-pressed', String(on));
  });
  const meta = $('#lab-src-meta');
  if (meta) meta.textContent = 'KERNEL 11';
  setSplit(50);
  syncOffset();
  setNote('');
});

/* ─────────────────────────── 5 · FX EXPLORER ────────────────────────── */
const fxState = { cat: 'all', q: '', limit: 40 };
const fxList = $('#fx-list');
const fxCount = $('#fx-count');
const fxEmpty = $('#fx-empty');
const fxMore = $('#fx-more');
const fxMoreWrap = fxMore ? fxMore.parentElement : null;

function renderFx() {
  if (!fxList) return;
  const q = fxState.q.trim().toLowerCase();
  const rows = [];
  FX.forEach(([slug, name, cat], i) => {
    if (fxState.cat !== 'all' && cat !== fxState.cat) return;
    if (q && !(name.toLowerCase().includes(q) || slug.includes(q) || cat.includes(q))) return;
    rows.push({ n: i + 1, slug, name, cat });
  });
  const shown = rows.slice(0, fxState.limit);
  fxList.innerHTML = shown.map((r) => (
    `<li class="fx-item"><span class="fx-no">${String(r.n).padStart(2, '0')}</span>` +
    `<span class="fx-n">${r.name}</span><span class="fx-cat">${r.cat.toUpperCase()}</span></li>`
  )).join('');
  if (fxCount) fxCount.textContent = rows.length + ' / ' + FX.length;
  const isEmpty = rows.length === 0;
  if (fxEmpty) fxEmpty.hidden = !isEmpty;
  fxList.hidden = isEmpty;
  if (fxMore && fxMoreWrap) {
    const more = rows.length > shown.length;
    fxMoreWrap.hidden = !more;
    fxMore.textContent = 'SHOW ALL ' + rows.length + ' MODES';
  }
}

function setFxCat(cat) {
  fxState.cat = cat;
  fxState.limit = 40;
  $$('#fx-cats .chip').forEach((b) => {
    const on = b.dataset.cat === cat;
    b.classList.toggle('is-on', on);
    b.setAttribute('aria-pressed', String(on));
  });
  renderFx();
}
$$('#fx-cats .chip').forEach((b) => b.addEventListener('click', () => setFxCat(b.dataset.cat)));

const fxQ = $('#fx-q');
if (fxQ) fxQ.addEventListener('input', () => { fxState.q = fxQ.value; fxState.limit = 40; renderFx(); });

function clearFx() {
  fxState.q = '';
  if (fxQ) fxQ.value = '';
  setFxCat('all');
}
const fxClear = $('#fx-clear');
if (fxClear) fxClear.addEventListener('click', clearFx);
const fxEmptyClear = $('#fx-empty-clear');
if (fxEmptyClear) fxEmptyClear.addEventListener('click', () => { clearFx(); if (fxQ) fxQ.focus(); });
if (fxMore) fxMore.addEventListener('click', () => { fxState.limit = FX.length; renderFx(); });
renderFx();

/* ─────────────────────────── 6 · LIBRARY EXPLORER ───────────────────── */
const SHOT_COLORS = ['#18202a', '#2ec7ad', '#3d8fbd', '#d95e42'];
const LIB = SHADERS.map((s, i) => ({
  idx: i,
  name: s[0],
  school: s[1],
  colors: [s[2], s[3], s[4], s[5]],
  id: s[6],
  src: 'shaders',
  res: 3,
  resLabel: 'NATIVE 4K+',
  purity: 'sfw',
  meta: SCHOOLS[codeToSchool(s[1])] || s[1].toUpperCase(),
}));
LIB.push({
  idx: 95,
  name: 'JWST Cosmic Cliffs (Carina Nebula)',
  school: 'gallery',
  colors: SHOT_COLORS,
  id: 'jwst-cosmic-cliffs-4k',
  src: 'gallery',
  res: 1,
  resLabel: '1920×1111',
  purity: 'sfw',
  meta: 'NASA/STScI · CC-BY-4.0 · BUNDLED OPEN CATALOG',
});
function codeToSchool(code) {
  const map = {
    cosmos: 'CelestialNebula',
    monolith: 'LightMonoliths',
    silk: 'SilkFabric',
    draft: 'BlueprintCadence',
    bauhaus: 'KineticBauhaus',
    optics: 'OpticsLiquidGlass',
    terrain: 'TopographyDunes',
    horizon: 'AtmosphericHorizons',
    print: 'PrintMinerals',
    organic: 'MinimalistOrganic',
  };
  return map[code] || '';
}

const libState = { src: 'all', res: 'any', purity: 'sfw', q: '', limit: 24 };
const libGrid = $('#lib-grid');
const libCount = $('#lib-count');
const libEmpty = $('#lib-empty');
const libMore = $('#lib-more');
const libMoreWrap = libMore ? libMore.parentElement : null;
const RES_RANK = { any: 0, '1080': 1, '2k': 2, '4k': 3 };

const REMOTE_COPY = {
  wallhaven: 'WALLHAVEN is a live feed. The desktop app queries Wallhaven over the network behind a 2 GiB LRU cache, with an optional BYOK key for 18+ results. This static page ships offline, so the tab is honestly empty.',
  webb: 'WEBB/ESO is a live feed of NASA/ESA astrophotography. The desktop app fetches it over the network; this static page ships offline, so the tab is honestly empty.',
  anime: 'ANIME aggregates Konachan and related feeds through Rastra\'s Rust catalog connector. It needs the desktop app\'s network stack, so this static page is honestly empty.',
  alpha: 'ALPHA is a live AlphaCoders connector. It requires the desktop app\'s network stack and an optional BYOK key, so this static page is honestly empty.',
};

function libFilter() {
  const q = libState.q.trim().toLowerCase();
  const rank = RES_RANK[libState.res] || 0;
  return LIB.filter((it) => {
    if (libState.src !== 'all' && it.src !== libState.src) return false;
    if (libState.purity !== 'sfw' && it.purity !== libState.purity) return false;
    if (it.res < rank) return false;
    if (q && !(it.name.toLowerCase().includes(q) || it.id.includes(q) || it.meta.toLowerCase().includes(q) || it.school.includes(q))) return false;
    return true;
  });
}

function libEmptyCopy() {
  if (libState.purity !== 'sfw') {
    return ['NON-SFW IS FAIL-CLOSED', 'Rastra ships with zero non-SFW items: the bundled catalog is SFW and the persistent <code>NonSfwLedger</code> keeps it that way. <code>SKETCHY</code> and <code>NSFW</code> feeds are opt-in and need the desktop app plus BYOK for Wallhaven 18+ and AlphaCoders.'];
  }
  if (REMOTE_COPY[libState.src]) {
    return [libState.src.toUpperCase() + ' · LIVE FEED REQUIRES THE DESKTOP APP', REMOTE_COPY[libState.src]];
  }
  return ['NOTHING MATCHES THIS FILTER', 'No bundled entry survives the current source, resolution and search combination. Clear the filter to return to the full offline catalog.'];
}

function renderLib() {
  if (!libGrid) return;
  const rows = libFilter();
  const shown = rows.slice(0, libState.limit);
  libGrid.innerHTML = shown.map((it, i) => (
    `<li class="lib-item"><span class="lib-plate"><i class="p${(it.idx) % 4}" style="--p0:${it.colors[0]};--p1:${it.colors[1]};--p2:${it.colors[2]};--p3:${it.colors[3]}"></i></span>` +
    `<span class="lib-meta"><span class="lib-no">${String(it.idx).padStart(2, '0')} · ${it.resLabel}</span>` +
    `<span class="lib-n">${it.name}</span><span class="lib-s">${it.meta}</span></span></li>`
  )).join('');
  if (libCount) libCount.textContent = rows.length + ' / ' + LIB.length;
  const isEmpty = rows.length === 0;
  if (libEmpty) {
    libEmpty.hidden = !isEmpty;
    if (isEmpty) {
      const [k, c] = libEmptyCopy();
      $('#lib-empty-k').textContent = k;
      $('#lib-empty-c').innerHTML = c;
    }
  }
  libGrid.hidden = isEmpty;
  if (libMore && libMoreWrap) {
    const more = rows.length > shown.length;
    libMoreWrap.hidden = !more;
    libMore.textContent = 'SHOW ' + Math.min(24, rows.length - shown.length) + ' MORE OF ' + rows.length;
  }
}

function setLibSrc(src) {
  libState.src = src;
  libState.limit = 24;
  $$('#lib-tabs .tab').forEach((b) => {
    const on = b.dataset.src === src;
    b.classList.toggle('is-on', on);
    b.setAttribute('aria-selected', String(on));
  });
  renderLib();
}
$$('#lib-tabs .tab').forEach((b) => b.addEventListener('click', () => setLibSrc(b.dataset.src)));

function setSeg(container, attr, value) {
  $$('[' + attr + ']', container).forEach((b) => {
    const on = b.getAttribute(attr) === value;
    b.classList.toggle('is-on', on);
    b.setAttribute('aria-pressed', String(on));
  });
}
$$('#lib-res .seg-b').forEach((b) => b.addEventListener('click', () => {
  libState.res = b.dataset.res;
  libState.limit = 24;
  setSeg($('#lib-res'), 'data-res', libState.res);
  renderLib();
}));
$$('#lib-purity .seg-b').forEach((b) => b.addEventListener('click', () => {
  libState.purity = b.dataset.purity;
  libState.limit = 24;
  setSeg($('#lib-purity'), 'data-purity', libState.purity);
  renderLib();
}));

const libQ = $('#lib-q');
if (libQ) libQ.addEventListener('input', () => { libState.q = libQ.value; libState.limit = 24; renderLib(); });

function clearLib() {
  libState.q = '';
  libState.res = 'any';
  libState.purity = 'sfw';
  if (libQ) libQ.value = '';
  setSeg($('#lib-res'), 'data-res', 'any');
  setSeg($('#lib-purity'), 'data-purity', 'sfw');
  setLibSrc('all');
}
const libClear = $('#lib-clear');
if (libClear) libClear.addEventListener('click', clearLib);
const libEmptyClear = $('#lib-empty-clear');
if (libEmptyClear) libEmptyClear.addEventListener('click', () => { clearLib(); if (libQ) libQ.focus(); });
if (libMore) libMore.addEventListener('click', () => { libState.limit += 24; renderLib(); });
renderLib();

/* ─────────────────────────── 7 · SCREENS & LIGHTBOX ─────────────────── */
const SHOTS = [
  {
    src: '../showcase/screen-studio-twilight.jpg',
    title: '01 · STUDIO / TWILIGHT SLATE',
    cap: 'Full-bleed Metal preview, unboxed Swiss index, collapsible <code>SAVED</code> drawer and the <code>5×2</code> FX matrix with pinned <code>CLEAR</code> at slot 0.',
    alt: 'Rastra Studio view in Twilight Slate with full-bleed preview and a sharp 0px effects slab.',
  },
  {
    src: '../showcase/screen-studio-limestone.jpg',
    title: '02 · STUDIO / LIMESTONE BRAUN',
    cap: '1-to-1 light-theme layout invariance: same blades, same <code>0 px</code> geometry, same <code>+</code> registration ticks, with contrast re-balanced by <code>ensure_contrast_color()</code>.',
    alt: 'Rastra Studio view in Limestone Braun showing identical layout to the dark theme.',
  },
  {
    src: '../showcase/screen-library-celadon.jpg',
    title: '03 · LIBRARY / CELADON SAGE',
    cap: 'Full-bleed virtualized 4-column masonry wall with seven source tabs, one-click <code>SFW | SKETCHY | NSFW</code> purity and the floating filter blade.',
    alt: 'Rastra Library masonry wall in Celadon Sage with a floating filter blade.',
  },
  {
    src: '../showcase/screen-library-twilight.jpg',
    title: '04 · LIBRARY / TWILIGHT SLATE',
    cap: 'Dark architectural default with <code>GALLERY | WALLHAVEN | WEBB/ESO | ANIME | ALPHA | SHADERS</code> tabs and hardware-downscaled thumbnails.',
    alt: 'Rastra Library masonry wall in Twilight Slate.',
  },
  {
    src: '../showcase/screen-displays-blueprint.jpg',
    title: '05 · DISPLAYS / BLUEPRINT FOG',
    cap: 'Monitor topology, <code>TARGET / FIT / RENDER SCALE</code> segmented controls, fullscreen and battery auto-pause, <code>LAUNCH AT LOGIN</code> and the five-theme stack.',
    alt: 'Rastra Displays and Themes overlay in Blueprint Fog with a monitor schematic.',
  },
];
const shotImg = $('#shot-img');
const shotCap = $('#shot-cap');
const shotTitle = $('#shot-title');
let shotIndex = 0;

function setShot(i) {
  const s = SHOTS[i];
  if (!s) return;
  shotIndex = i;
  if (shotImg) { shotImg.src = s.src; shotImg.alt = s.alt; }
  if (shotCap) shotCap.innerHTML = '<b>' + s.title + '</b> — ' + s.cap;
  $$('#screens-tabs .tab').forEach((b) => {
    const on = Number(b.dataset.shot) === i;
    b.classList.toggle('is-on', on);
    b.setAttribute('aria-selected', String(on));
  });
}
$$('#screens-tabs .tab').forEach((b) => b.addEventListener('click', () => setShot(Number(b.dataset.shot))));

const lightbox = $('#lightbox');
const lbImg = $('#lightbox-img');
const lbTitle = $('#lightbox-title');
const lbCap = $('#lightbox-cap');
function openLightbox() {
  if (!lightbox) return;
  const s = SHOTS[shotIndex];
  lbImg.src = s.src;
  lbImg.alt = s.alt;
  lbTitle.textContent = s.title;
  lbCap.innerHTML = s.cap;
  if (typeof lightbox.showModal === 'function') lightbox.showModal();
  else lightbox.setAttribute('open', '');
}
const zoomBtn = $('#shot-zoom');
if (zoomBtn) zoomBtn.addEventListener('click', openLightbox);
const lbClose = $('#lightbox-close');
if (lbClose) lbClose.addEventListener('click', () => lightbox.close());
if (lightbox) lightbox.addEventListener('click', (e) => { if (e.target === lightbox) lightbox.close(); });

/* ─────────────────────────── 8 · COPY BUTTONS ───────────────────────── */
$$('.copy').forEach((btn) => {
  btn.addEventListener('click', async () => {
    const text = btn.dataset.copy || '';
    let ok = false;
    try {
      if (navigator.clipboard && navigator.clipboard.writeText) {
        await navigator.clipboard.writeText(text);
        ok = true;
      }
    } catch (e) { ok = false; }
    if (!ok) {
      const ta = document.createElement('textarea');
      ta.value = text;
      ta.setAttribute('readonly', '');
      ta.style.position = 'fixed';
      ta.style.opacity = '0';
      document.body.appendChild(ta);
      ta.select();
      try { ok = document.execCommand('copy'); } catch (e) { ok = false; }
      document.body.removeChild(ta);
    }
    const prev = btn.textContent;
    btn.textContent = ok ? 'COPIED' : 'SELECT';
    btn.classList.toggle('is-copied', ok);
    setTimeout(() => { btn.textContent = prev; btn.classList.remove('is-copied'); }, 1400);
  });
});

/* ─────────────────────────── 9 · QA / SHELL HOOKS ───────────────────── */
window.__rastra = {
  setTheme,
  lab,
  getState() {
    return {
      theme: currentTheme,
      ratios: themeRatios(currentTheme),
      fx: lab ? { ...lab.state } : null,
      frames: lab ? lab.frames : 0,
      digest: lab ? lab.digest : 0,
      failed: lab ? lab.failed : true,
      split: splitPct,
      fxFilter: { ...fxState },
      libFilter: { ...libState },
      embedded,
    };
  },
};

postToShell({ type: 'rastra-shell-ready' });
