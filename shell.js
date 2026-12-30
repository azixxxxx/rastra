const MODELS = Object.assign(Object.create(null), {
  mistral: {
    id: 'mistral',
    short: '01 · MISTRAL',
    label: '01 · Mistral 5 Flash (max)',
    path: './mistral/index.html',
    dir: './mistral/',
  },
  step5: {
    id: 'step5',
    short: '02 · STEP 5',
    label: '02 · Step 5 (max)',
    path: './step5/index.html',
    dir: './step5/',
  },
  deepseek: {
    id: 'deepseek',
    short: '03 · DEEPSEEK',
    label: '03 · DeepSeek V4.1 Flash (max)',
    path: './deepseek/index.html',
    dir: './deepseek/',
  },
});

const ORDER = ['mistral', 'step5', 'deepseek'];
const STORAGE_KEY = 'rastra_bakeoff_model';

const blade = document.getElementById('blade');
const restoreBtn = document.getElementById('restore-btn');
const restoreLabel = document.getElementById('restore-label');
const infoBtn = document.getElementById('info-btn');
const infoDrawer = document.getElementById('info-drawer');
const infoClose = document.getElementById('info-close');
const infoActive = document.getElementById('info-active');
const infoDirect = document.getElementById('info-direct');
const standaloneLink = document.getElementById('standalone-link');
const hideBtn = document.getElementById('hide-btn');
const stage = document.getElementById('stage');
const tabs = Array.from(document.querySelectorAll('.tab'));

let viewport = document.getElementById('viewport');
let activeModel = null;
let barHidden = false;
let lastFocusBeforeDrawer = null;

function isValidModel(value) {
  return typeof value === 'string' && ORDER.includes(value);
}

function resolveInitialModel() {
  const params = new URLSearchParams(window.location.search);
  const queryModel = params.get('model');
  if (isValidModel(queryModel)) return queryModel;
  const hashModel = window.location.hash.replace(/^#/, '');
  if (isValidModel(hashModel)) return hashModel;
  try {
    const saved = window.localStorage.getItem(STORAGE_KEY);
    if (isValidModel(saved)) return saved;
  } catch (_) {}
  return 'mistral';
}

function safeInsetTop() {
  if (barHidden) return 0;
  return window.innerWidth <= 520 ? 52 : 64;
}

function postInset() {
  if (!viewport || !viewport.contentWindow) return;
  const targetOrigin = window.location.origin === 'null' ? '*' : window.location.origin;
  try {
    viewport.contentWindow.postMessage(
      {
        type: 'rastra-shell-inset',
        embedded: true,
        top: safeInsetTop(),
        model: activeModel || 'mistral',
      },
      targetOrigin
    );
  } catch (_) {}
}

function setInfoOpen(open) {
  const wasOpen = !infoDrawer.hidden;
  infoDrawer.hidden = !open;
  infoBtn.setAttribute('aria-expanded', String(open));
  if (open && !wasOpen) {
    const active = document.activeElement;
    lastFocusBeforeDrawer = active instanceof HTMLElement && active !== document.body ? active : infoBtn;
    infoClose.focus();
  } else if (!open && wasOpen) {
    const target = lastFocusBeforeDrawer && document.contains(lastFocusBeforeDrawer) ? lastFocusBeforeDrawer : infoBtn;
    if (target && !target.hidden) target.focus();
    lastFocusBeforeDrawer = null;
  }
}

function setBarHidden(hidden) {
  barHidden = hidden;
  blade.hidden = hidden;
  restoreBtn.hidden = !hidden;
  if (hidden) setInfoOpen(false);
  postInset();
}

// Recreating the iframe element avoids polluting window.history with duplicate
// iframe navigation entries, keeping Back/Forward strictly synced with ?model=.
function mountIframe(path, title) {
  const next = document.createElement('iframe');
  next.id = 'viewport';
  next.className = 'viewport';
  next.title = title;
  next.setAttribute('allow', 'clipboard-write');
  next.setAttribute('referrerpolicy', 'no-referrer');
  next.addEventListener('load', () => {
    postInset();
  });
  next.src = path;
  stage.replaceChildren(next);
  viewport = next;
}

function selectModel(id, pushHistory = true) {
  const safeId = isValidModel(id) ? id : 'mistral';
  const spec = MODELS[safeId];
  const changed = activeModel !== spec.id;
  activeModel = spec.id;

  tabs.forEach((btn) => {
    const isCurrent = btn.dataset.model === spec.id;
    btn.setAttribute('aria-current', isCurrent ? 'page' : 'false');
  });

  standaloneLink.href = spec.dir;
  infoDirect.href = spec.dir;
  infoActive.textContent = spec.label;
  restoreLabel.textContent = spec.short;
  document.title = `Rastra v2.4.2 — ${spec.label}`;

  if (changed) {
    mountIframe(spec.path, `Rastra Website — ${spec.label}`);
  }

  try {
    window.localStorage.setItem(STORAGE_KEY, spec.id);
  } catch (_) {}

  const url = new URL(window.location.href);
  const currentParam = url.searchParams.get('model');
  if (pushHistory && changed && currentParam !== spec.id) {
    url.searchParams.set('model', spec.id);
    url.hash = '';
    window.history.pushState({ model: spec.id }, '', url.toString());
  } else if (!pushHistory && currentParam !== spec.id) {
    url.searchParams.set('model', spec.id);
    url.hash = '';
    window.history.replaceState({ model: spec.id }, '', url.toString());
  }
}

function handleShortcut(key) {
  if (key === '1') selectModel(ORDER[0]);
  else if (key === '2') selectModel(ORDER[1]);
  else if (key === '3') selectModel(ORDER[2]);
  else if (key === 'i' || key === 'I') {
    if (barHidden) setBarHidden(false);
    setInfoOpen(infoDrawer.hidden);
  } else if (key === 'h' || key === 'H') {
    setBarHidden(!barHidden);
  } else if (key === 'Escape') {
    if (!infoDrawer.hidden) setInfoOpen(false);
  }
}

tabs.forEach((btn) => {
  btn.addEventListener('click', () => selectModel(btn.dataset.model));
});

infoBtn.addEventListener('click', () => setInfoOpen(infoDrawer.hidden));
infoClose.addEventListener('click', () => setInfoOpen(false));
hideBtn.addEventListener('click', () => setBarHidden(true));
restoreBtn.addEventListener('click', () => setBarHidden(false));

window.addEventListener('resize', () => {
  postInset();
});

window.addEventListener('popstate', () => {
  selectModel(resolveInitialModel(), false);
});

window.addEventListener('keydown', (event) => {
  if (event.repeat) return;
  const tag = event.target && event.target.tagName ? event.target.tagName.toLowerCase() : '';
  if (tag === 'input' || tag === 'textarea' || tag === 'select' || event.metaKey || event.ctrlKey || event.altKey) {
    return;
  }
  handleShortcut(event.key);
});

window.addEventListener('message', (event) => {
  if (!viewport || event.source !== viewport.contentWindow) return;
  if (window.location.origin !== 'null' && event.origin !== window.location.origin) return;
  const data = event.data;
  if (!data || typeof data !== 'object') return;
  if (data.type === 'rastra-shell-ready') {
    postInset();
  } else if (data.type === 'rastra-shell-key' && typeof data.key === 'string') {
    handleShortcut(data.key);
  }
});

selectModel(resolveInitialModel(), false);
