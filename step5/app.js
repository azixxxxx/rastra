import { ShaderLab } from './lab.js';

const $ = (selector, root = document) => root.querySelector(selector);
const $$ = (selector, root = document) => [...root.querySelectorAll(selector)];
const THEMES = ['twilight_slate', 'morning_mist', 'limestone_braun', 'blueprint_fog', 'celadon_sage'];
const THEME_COLORS = { twilight_slate: '#262A30', morning_mist: '#ECEEF0', limestone_braun: '#E8E3DA', blueprint_fog: '#DDE4EC', celadon_sage: '#DFE5DF' };
const reducedMotion = matchMedia('(prefers-reduced-motion: reduce)').matches;

/* Parent comparison-shell contract. */
const embedded = window.parent !== window;
const isSameOrigin = window.location.origin !== 'null';
const targetOrigin = isSameOrigin ? window.location.origin : '*';
if (embedded) window.parent.postMessage({ type: 'rastra-shell-ready' }, targetOrigin);
window.addEventListener('message', (event) => {
  if (!embedded || event.source !== window.parent) return;
  if (isSameOrigin && event.origin !== window.location.origin) return;
  const data = event.data;
  if (!data || data.type !== 'rastra-shell-inset') return;
  const rawTop = data.embedded === false ? 0 : Number(data.top);
  const safeTop = Number.isFinite(rawTop) ? Math.min(120, Math.max(0, rawTop)) : 0;
  document.documentElement.style.setProperty('--shell-safe-top', `${safeTop}px`);
});
window.addEventListener('keydown', (event) => {
  if (!embedded || event.metaKey || event.ctrlKey || event.altKey) return;
  const target = event.target;
  if (target instanceof Element && target.closest('input, textarea, select, [contenteditable="true"]')) return;
  if (['1','2','3','i','h','Escape'].includes(event.key)) window.parent.postMessage({ type: 'rastra-shell-key', key: event.key }, targetOrigin);
});
requestAnimationFrame(() => { if (embedded) window.parent.postMessage({ type: 'rastra-shell-ready' }, targetOrigin); });

/* Persistent architectural themes with a native View Transition when available. */
function readTheme() {
  try {
    const value = localStorage.getItem('rastra_step5_theme');
    return THEMES.includes(value) ? value : 'twilight_slate';
  } catch (error) {
    console.warn('Theme storage is unavailable; using Twilight Slate.', error);
    return 'twilight_slate';
  }
}
function commitTheme(theme) {
  if (!THEMES.includes(theme)) return;
  document.documentElement.dataset.theme = theme;
  $('meta[name="theme-color"]').setAttribute('content', THEME_COLORS[theme]);
  $$('[data-theme-value]').forEach((button) => button.setAttribute('aria-pressed', String(button.dataset.themeValue === theme)));
  try { localStorage.setItem('rastra_step5_theme', theme); }
  catch (error) { console.warn('Theme choice could not be persisted.', error); }
}
function setTheme(theme) {
  if (!THEMES.includes(theme) || document.documentElement.dataset.theme === theme) return;
  commitTheme(theme);
}
commitTheme(readTheme());
$$('[data-theme-value]').forEach((button) => button.addEventListener('click', () => setTheme(button.dataset.themeValue)));

/* Real local discovery index. Crops come only from the staged Rastra artwork. */
const LIBRARY = [
  { title: 'Dessau Composition', source: 'SHADERS', category: 'BAUHAUS', resolution: 'NATIVE', aspect: 'SQUARE', color: 'WARM', image: '../showcase/shaders-strip-bauhaus.jpg', size: '426% auto', position: '2.5% 84%', cropAspect: '16 / 10', dots: ['#D95F43','#2653B8','#E4C55B'] },
  { title: 'Topo Blueprint Cad', source: 'SHADERS', category: 'DRAFTING', resolution: 'NATIVE', aspect: 'SQUARE', color: 'COOL', image: '../showcase/shaders-strip-bauhaus.jpg', size: '426% auto', position: '34.2% 84%', cropAspect: '16 / 10', dots: ['#2653B8','#DDE4EC','#8FA8CC'] },
  { title: 'Terracotta Dunes', source: 'SHADERS', category: 'ORGANIC', resolution: 'NATIVE', aspect: 'SQUARE', color: 'WARM', image: '../showcase/shaders-strip-bauhaus.jpg', size: '426% auto', position: '65.8% 84%', cropAspect: '16 / 10', dots: ['#B97145','#E5C59D','#854528'] },
  { title: 'Nebula', source: 'SHADERS', category: 'COSMOS', resolution: 'NATIVE', aspect: 'SQUARE', color: 'COOL', image: '../showcase/shaders-strip-bauhaus.jpg', size: '426% auto', position: '97.5% 84%', cropAspect: '16 / 10', dots: ['#315A88','#17263D','#A66654'] },
  { title: 'Original / Solar Corona', source: 'GALLERY', category: 'BASE', resolution: '1080P+', aspect: '16:10', color: 'WARM', image: '../showcase/fx-gallery-bauhaus.jpg', size: '426% 244%', position: '2.5% 24%', cropAspect: '16 / 10', dots: ['#D99A65','#191B20','#F1DEB0'] },
  { title: 'ASCII Matrix', source: 'GALLERY', category: 'GRID', resolution: '1080P+', aspect: '16:10', color: 'MONO', image: '../showcase/fx-gallery-bauhaus.jpg', size: '426% 244%', position: '34.2% 24%', cropAspect: '16 / 10', dots: ['#D8CDB8','#17191D','#8E8577'] },
  { title: 'Iso Extrude', source: 'GALLERY', category: 'GEO', resolution: '1080P+', aspect: '16:10', color: 'MONO', image: '../showcase/fx-gallery-bauhaus.jpg', size: '426% 244%', position: '65.8% 24%', cropAspect: '16 / 10', dots: ['#D2C5AD','#15171B','#746C60'] },
  { title: 'Halftone Print', source: 'GALLERY', category: 'PRINT', resolution: '1080P+', aspect: '16:10', color: 'MONO', image: '../showcase/fx-gallery-bauhaus.jpg', size: '426% 244%', position: '97.5% 24%', cropAspect: '16 / 10', dots: ['#D6CDBD','#181A1D','#7C766C'] },
  { title: 'Fluted Glass', source: 'GALLERY', category: 'GLASS', resolution: '1080P+', aspect: '16:10', color: 'WARM', image: '../showcase/fx-gallery-bauhaus.jpg', size: '426% 244%', position: '2.5% 96%', cropAspect: '16 / 10', dots: ['#D3B992','#17191D','#F0DEC0'] },
  { title: 'Risograph', source: 'GALLERY', category: 'PRINT', resolution: '1080P+', aspect: '16:10', color: 'WARM', image: '../showcase/fx-gallery-bauhaus.jpg', size: '426% 244%', position: '34.2% 96%', cropAspect: '16 / 10', dots: ['#E47B4C','#2A1C1B','#F0C08C'] },
  { title: 'Pixel Sort', source: 'GALLERY', category: 'GLITCH', resolution: '1080P+', aspect: '16:10', color: 'MONO', image: '../showcase/fx-gallery-bauhaus.jpg', size: '426% 244%', position: '65.8% 96%', cropAspect: '16 / 10', dots: ['#B9A68F','#111318','#6B6055'] },
  { title: 'Topography', source: 'GALLERY', category: 'GEO', resolution: '1080P+', aspect: '16:10', color: 'MONO', image: '../showcase/fx-gallery-bauhaus.jpg', size: '426% 244%', position: '97.5% 96%', cropAspect: '16 / 10', dots: ['#CDBA99','#16181C','#7C6F5F'] },
  { title: 'Studio / Twilight Slate', source: 'GALLERY', category: 'INTERFACE', resolution: '1080P+', aspect: '16:9', color: 'COOL', image: '../showcase/screen-studio-twilight.jpg', size: 'cover', position: '50% 50%', dots: ['#1B3440','#78B7B0','#D95F43'] },
  { title: 'Library / Celadon Sage', source: 'GALLERY', category: 'INTERFACE', resolution: '1080P+', aspect: '16:9', color: 'COOL', image: '../showcase/screen-library-celadon.jpg', size: 'cover', position: '50% 50%', dots: ['#DFE5DF','#899D89','#857218'] },
  { title: 'Displays / Blueprint Fog', source: 'GALLERY', category: 'INTERFACE', resolution: '1080P+', aspect: '16:9', color: 'COOL', image: '../showcase/screen-displays-blueprint.jpg', size: 'cover', position: '50% 50%', dots: ['#DDE4EC','#2653B8','#8296AC'] },
  { title: 'Studio / Limestone Braun', source: 'GALLERY', category: 'INTERFACE', resolution: '1080P+', aspect: '16:9', color: 'WARM', image: '../showcase/screen-studio-limestone.jpg', size: 'cover', position: '50% 50%', dots: ['#E8E3DA','#AE5018','#8C9C9B'] },
].map((item) => ({ ...item, purity: 'SFW' }));

const filters = { source: 'ALL', resolution: 'ALL', aspect: 'ALL', color: 'ALL', purity: 'SFW', query: '' };
const libraryGrid = $('#library-grid');
const libraryEmpty = $('#library-empty');

function matches(item) {
  if (filters.source !== 'ALL' && item.source !== filters.source) return false;
  if (filters.resolution !== 'ALL' && item.resolution !== filters.resolution) return false;
  if (filters.aspect !== 'ALL' && item.aspect !== filters.aspect) return false;
  if (filters.color !== 'ALL' && item.color !== filters.color) return false;
  if (filters.purity !== item.purity) return false;
  const query = filters.query.trim().toLowerCase();
  return !query || `${item.title} ${item.source} ${item.category}`.toLowerCase().includes(query);
}
function syncFilterButtons() {
  $$('[data-source]').forEach((button) => {
    const active = button.dataset.source === filters.source;
    button.classList.toggle('is-active', active);
    button.setAttribute('aria-pressed', String(active));
  });
  $$('[data-filter]').forEach((group) => {
    $$('[data-value]', group).forEach((button) => {
      const active = button.dataset.value === filters[group.dataset.filter];
      button.classList.toggle('is-active', active);
      button.setAttribute('aria-pressed', String(active));
    });
  });
}
function renderLibrary() {
  const entries = LIBRARY.filter(matches);
  libraryGrid.innerHTML = entries.map((item) => {
    const index = LIBRARY.indexOf(item);
    return `<button type="button" class="library-card" data-card="${index}" aria-label="Inspect ${item.title}">
      <div class="library-art" style="--art:url('${item.image}');background-size:${item.size};background-position:${item.position}"><span>${item.source} / ${item.category}</span></div>
      <div class="library-card-copy"><strong>${item.title}</strong><small>${item.resolution} · ${item.aspect} · SFW</small><div class="card-foot"><span>INSPECT +</span><span class="color-dots">${item.dots.map((dot) => `<i style="--dot:${dot}"></i>`).join('')}</span></div></div>
    </button>`;
  }).join('');
  $('#library-count').textContent = `${entries.length} ${entries.length === 1 ? 'ENTRY' : 'ENTRIES'} / LOCAL FIELD GUIDE`;
  libraryEmpty.hidden = entries.length > 0;
  if (!entries.length) {
    const remote = ['WALLHAVEN','WEBB/ESO','ANIME','ALPHA'].includes(filters.source);
    $('#empty-copy').textContent = remote
      ? `${filters.source} is a live connector inside Rastra. This local field guide intentionally does not mirror remote results or require an API key.`
      : 'No staged release artwork or curated shader matches this intersection. Clear the filters to return to the complete local guide.';
  }
  syncFilterButtons();
}
function resetLibrary() {
  Object.assign(filters, { source: 'ALL', resolution: 'ALL', aspect: 'ALL', color: 'ALL', purity: 'SFW', query: '' });
  $('#library-search').value = '';
  renderLibrary();
}
$$('[data-source]').forEach((button) => button.addEventListener('click', () => { filters.source = button.dataset.source; renderLibrary(); }));
$$('[data-filter]').forEach((group) => {
  $$('[data-value]', group).forEach((button) => button.addEventListener('click', () => { filters[group.dataset.filter] = button.dataset.value; renderLibrary(); }));
});
$('#library-search').addEventListener('input', (event) => { filters.query = event.target.value; renderLibrary(); });
$('#library-reset').addEventListener('click', resetLibrary);
$('#empty-reset').addEventListener('click', resetLibrary);
renderLibrary();

/* Authentic 98-FX Explorer (bp-core/src/effects.rs + bp-ui/src/state.rs). */
const FX_RAW = `1|ascii|ASCII MATRIX|GRID|0|SCALE,DENSITY,MIX|1
9|matrix_rain|MATRIX RAIN|GRID|1|SCALE,DENSITY,GLOW
5|braille_led|BRAILLE LED|GRID|0|SCALE,DENSITY,MIX
8|pixel_art|PIXEL MOSAIC|GRID|0|CELL,LEVELS,MIX
31|lego|LEGO BRICKS|GRID|0|STUD,BEVEL,SHINE
32|disco|DISCO TILES|GRID|1|GLINT,SHIFT,CELL
33|animated_ascii|ASCII WAVE|GRID|1|WAVE,GLOW,CELL
34|shape_dots|SHAPE DOTS|GRID|0|SIZE,BOOST,SOFT
35|shape_cross|SHAPE CROSS|GRID|0|SIZE,BOOST,SOFT
36|shape_diagonal|DIAGONAL|GRID|0|SIZE,BOOST,SOFT
37|shape_diamond|DIAMOND|GRID|0|SIZE,BOOST,SOFT
38|shape_lines|SHAPE LINES|GRID|0|SIZE,BOOST,SOFT
39|shape_mixed|SHAPE MIXED|GRID|0|SIZE,BOOST,SOFT
40|hex_mosaic|HEX MOSAIC|GRID|0|CELL,GROUT,MIX
41|led_matrix|LED MATRIX|GRID|0|PITCH,BLOOM,MASK
2|halftone|HALFTONE|PRINT|0|DOT,DENSITY,MIX|3
3|bayer_dither|BAYER DITHER|PRINT|0|SCALE,LEVELS,MIX
7|blue_noise_dither|BLUE NOISE|PRINT|0|SCALE,LEVELS,MIX
4|retro_quantize|RETRO QUANTIZE|PRINT|0|LEVELS,DITHER,MIX
42|cmyk_drops|CMYK DROPS|PRINT|0|SCREEN,INK,PAPER
43|comic|COMIC BOOK|PRINT|0|INK,BANDS,DOTS
44|crosshatch|CROSSHATCH|PRINT|0|STROKE,LAYERS,PAPER
45|cyanotype|CYANOTYPE|PRINT|0|EXPOS,PAPER,DEEP
46|engraving|ENGRAVING|PRINT|0|LINES,WARP,INK
47|mezzotint|MEZZOTINT|PRINT|0|GRAIN,DEPTH,PAPER
48|pointillize|POINTILLIZE|PRINT|0|DAB,JITTER,COLOR
49|risograph|RISOGRAPH|PRINT|0|OFFSET,GRAIN,INK
50|sketch|PENCIL SKETCH|PRINT|0|EDGE,SHADE,PAPER
51|stippling|STIPPLING|PRINT|0|DOTS,CONTRAST,PAPER
52|warhol|WARHOL POP|PRINT|0|BANDS,SAT,EDGE
53|woodblock|WOODBLOCK|PRINT|0|CARVE,GRAIN,INK
22|kaleidoscope|KALEIDOSCOPE|GEO|1|SEGS,SPIN,ZOOM
54|droste|DROSTE SPIRAL|GEO|1|TWIST,SCALE,ZOOM
55|flow_field|FLOW FIELD|GEO|1|CURL,TRAIL,MIX
56|forms|BAUHAUS FORMS|GEO|0|GRID,SHARP,MIX
57|iso_extrude|ISO EXTRUDE|GEO|0|HEIGHT,GRID,LIGHT|2
58|lattice|LATTICE MESH|GEO|0|WEAVE,WIDTH,DEPTH
59|low_poly|LOW POLY|GEO|0|CELLS,FACET,EDGE
60|neon_grid|NEON GRID|GEO|1|GRID,GLOW,HORIZ
61|schematic|SCHEMATIC|GEO|0|EDGE,GRID,BLUE
62|specimen|SPECIMEN LAB|GEO|0|GRID,MARKS,TONE
63|topography|TOPOGRAPHY|GEO|0|BANDS,WIDTH,TINT
64|truchet|TRUCHET TILES|GEO|0|TILES,WIDTH,GLOW
14|gaussian_blur|GAUSSIAN BLUR|GLASS|0|RADIUS,SOFT,MIX
15|frosted_glass|FROSTED GLASS|GLASS|0|JITTER,BLUR,SHEEN
16|tilt_shift|TILT-SHIFT|GLASS|0|FOCUS,BAND,BLUR
17|radial_blur|RADIAL BLUR|GLASS|0|AMOUNT,CENTER,MIX
65|fluted_glass|FLUTED GLASS|GLASS|0|RIBS,REFRACT,SPEC|4
66|glass_orb|GLASS ORB|GLASS|0|RADIUS,IOR,FRESNEL
67|vitrine|VITRINE GLASS|GLASS|0|PANES,BEVEL,GLARE
91|motion_blur|MOTION BLUR|GLASS|0|LENGTH,ANGLE,STREAK
18|bloom|BLOOM|LIGHT|0|GLOW,THRESH,SOFT
19|halation|HALATION|LIGHT|0|AURA,RADIUS,WARM
20|orton_glow|ORTON GLOW|LIGHT|0|MIX,RADIUS,SOFT
10|duotone|DUOTONE|LIGHT|0|MIX,SHADOW,LIGHT
11|posterize|POSTERIZE|LIGHT|0|LEVELS,SMOOTH,MIX
13|thermal|THERMAL|LIGHT|0|MIX,GAIN,SHIFT
68|anaglyph_3d|ANAGLYPH 3D|LIGHT|0|SHIFT,FOCUS,MIX
69|dreamdust|DREAMDUST|LIGHT|1|DUST,HAZE,SPARK
70|edge_glow|EDGE GLOW|LIGHT|0|EDGE,AURA,BASE
71|gradient_map|GRADIENT MAP|LIGHT|0|CURVE,SHIFT,MIX
72|light_wind|LIGHT WIND|LIGHT|1|STREAK,ANGLE,GLOW
73|prism|PRISM SPECTRUM|LIGHT|0|SPREAD,FACET,GLOW
74|warpbloom|WARPBLOOM|LIGHT|1|WARP,BLOOM,PULSE
12|ink_sobel|INK / SOBEL|PAINT|0|EDGE,PAPER,MIX
75|chrome|LIQUID CHROME|PAINT|0|CYCLE,RELIEF,MIX
76|crystallize|CRYSTALLIZE|PAINT|0|CELLS,BEVEL,SHINE
77|emboss|METAL EMBOSS|PAINT|0|DEPTH,ANGLE,COLOR
78|marble|VEINED MARBLE|PAINT|0|VEINS,WARP,GLOSS
79|molten_metal|MOLTEN METAL|PAINT|1|FLOW,HEAT,SHINE
80|oil_paint|OIL PAINT|PAINT|0|BRUSH,RELIEF,SAT
81|thin_film|THIN-FILM|PAINT|1|SHIFT,SPEC,MIX
82|watercolor|WATERCOLOR|PAINT|0|WASH,EDGE,PAPER
83|waves|SURFACE WAVES|PAINT|1|AMP,FREQ,CREST
23|vhs|VHS TRACKING|GLITCH|1|TRACK,BLEED,NOISE
24|glitch|DIGITAL GLITCH|GLITCH|1|TEAR,SHIFT,RATE
84|beacon|RADAR BEACON|GLITCH|1|SWEEP,EDGE,DECAY
85|datamosh|DATAMOSH|GLITCH|1|BLOCK,DRIFT,SMEAR
86|digital_distortion|DIGITAL DISTORT|GLITCH|1|CORRUPT,RGB,BANDS
87|forensics|FORENSICS|GLITCH|0|GAIN,GRID,MIX
88|lofi|LOFI FILM|GLITCH|0|FADE,WARM,SOFT
89|pixel_sort|PIXEL SORT|GLITCH|0|THRESH,SPAN,ANGLE
90|scanline|SCANLINE|GLITCH|0|PITCH,DEPTH,GLOW
21|liquid_refraction|LIQUID REFRACT|WARP|1|AMP,DISP,FLOW
92|pinch|RADIAL PINCH|WARP|0|AMOUNT,RADIUS,PRISM
93|polar|POLAR COORDS|WARP|0|ZOOM,CURVE,ROTATE
94|ripple|WATER RIPPLE|WARP|1|FREQ,AMP,PRISM
95|shear|WAVE SHEAR|WARP|0|SLANT,WAVE,PRISM
96|smudge|PAINT SMUDGE|WARP|0|LENGTH,SWAY,ANGLE
97|spherize|SPHERIZE LENS|WARP|0|POWER,RADIUS,PRISM
98|twirl|VORTEX TWIRL|WARP|0|ANGLE,RADIUS,FALL
99|zigzag|ZIGZAG WAVE|WARP|0|AMP,FREQ,PRISM
25|living_scene|LIVING PHOTO|LIVE|1|DEPTH,MOTION,MIX
26|water_flow|WATER FLOW|LIVE|1|FLOW,RIPPLE,MIX
27|sunbeams|SUNBEAMS|LIVE|1|RAYS,ANGLE,GLOW
28|breeze|BREEZE|LIVE|1|SWAY,SPEED,MIX
29|particles|PARTICLES|LIVE|1|DENSITY,DRIFT,GLOW
30|twinkle|TWINKLE|LIVE|1|SPARK,RATE,GLOW`;

const FX_CATALOG = FX_RAW.split('\n').map((row) => {
  const [code, slug, label, category, animated, params, labFx] = row.split('|');
  return { code: Number(code), slug, label, category, animated: animated === '1', params: params.split(','), labFx: labFx ? Number(labFx) : null };
});
const fxFilters = { category: 'ALL', query: '', expanded: false };
const fxGrid = $('#fx-grid');
const fxEmpty = $('#fx-empty');
const fxScroll = $('#fx-scroll');
const fxExpandBtn = $('#fx-expand');

function matchesFx(item) {
  if (fxFilters.category !== 'ALL' && item.category !== fxFilters.category) return false;
  const q = fxFilters.query.trim().toLowerCase();
  if (!q) return true;
  const hay = `${String(item.code).padStart(2, '0')} ${item.slug} ${item.label} ${item.category} ${item.params.join(' ')} ${item.animated ? 'animated live' : 'static'}`.toLowerCase();
  return hay.includes(q);
}
function renderFxExplorer() {
  const items = FX_CATALOG.filter(matchesFx);
  const animatedCount = items.filter((item) => item.animated).length;
  fxGrid.innerHTML = items.map((item) => {
    const code = String(item.code).padStart(2, '0');
    const labAction = item.labFx ? `<button type="button" class="fx-try" data-try-fx="${item.labFx}" aria-label="Load ${item.label} in Live GPU Lab">TRY IN LAB ↑</button>` : '';
    return `<article class="fx-item">
      <div class="fx-item-top">
        <span class="fx-code">#${code}</span>
        <span class="fx-cat">${item.category}</span>
        <span class="fx-motion${item.animated ? ' is-live' : ''}">${item.animated ? 'ANIM' : 'STATIC'}</span>
      </div>
      <h3>${item.label}</h3>
      <code class="fx-slug">${item.slug}</code>
      <div class="fx-item-foot">
        <span class="fx-params">${item.params.join(' · ')}</span>
        ${labAction}
      </div>
    </article>`;
  }).join('');
  $('#fx-count').textContent = `${items.length} / ${FX_CATALOG.length} ACTIVE WGSL MODES · ${animatedCount} ANIMATED · ${items.length - animatedCount} STATIC`;
  fxScroll.hidden = items.length === 0;
  fxEmpty.hidden = items.length > 0;
  fxScroll.classList.toggle('is-expanded', fxFilters.expanded);
  fxExpandBtn.setAttribute('aria-pressed', String(fxFilters.expanded));
  fxExpandBtn.textContent = fxFilters.expanded ? 'COMPACT VIEW' : 'EXPAND ALL';
  $$('[data-fx-cat]').forEach((button) => {
    const active = button.dataset.fxCat === fxFilters.category;
    button.classList.toggle('is-active', active);
    button.setAttribute('aria-pressed', String(active));
  });
}
function resetFx() {
  fxFilters.category = 'ALL';
  fxFilters.query = '';
  $('#fx-search').value = '';
  renderFxExplorer();
}
$$('[data-fx-cat]').forEach((button) => button.addEventListener('click', () => { fxFilters.category = button.dataset.fxCat; renderFxExplorer(); }));
$('#fx-search').addEventListener('input', (event) => { fxFilters.query = event.target.value; renderFxExplorer(); });
$('#fx-reset').addEventListener('click', resetFx);
$('#fx-empty-reset').addEventListener('click', resetFx);
fxExpandBtn.addEventListener('click', () => { fxFilters.expanded = !fxFilters.expanded; renderFxExplorer(); });
fxGrid.addEventListener('click', (event) => {
  const trigger = event.target.closest('[data-try-fx]');
  if (!trigger || !lab) return;
  lab.setFx(Number(trigger.dataset.tryFx));
  $('#lab').scrollIntoView({ behavior: reducedMotion ? 'auto' : 'smooth', block: 'center' });
});
renderFxExplorer();

/* Sprite-aware image inspection. */
const lightbox = $('#lightbox');
const lightboxImage = $('#lightbox-image');
const lightboxCrop = $('#lightbox-crop');
const lightboxToggle = $('#lightbox-toggle');
let lightboxTrigger = null;
let lightboxState = null;

function applyLightboxView() {
  if (!lightboxState) return;
  const { src, caption, indexLabel, crop, showFull } = lightboxState;
  const useCrop = Boolean(crop) && !showFull;
  lightboxCrop.hidden = !useCrop;
  lightboxImage.hidden = useCrop;
  if (useCrop) {
    lightboxCrop.style.backgroundImage = `url('${src}')`;
    lightboxCrop.style.backgroundSize = crop.size;
    lightboxCrop.style.backgroundPosition = crop.position;
    lightboxCrop.style.aspectRatio = crop.aspect || '16 / 10';
    lightboxCrop.setAttribute('aria-label', caption);
  } else {
    lightboxImage.src = src;
    lightboxImage.alt = caption;
  }
  lightboxToggle.hidden = !crop;
  if (crop) {
    lightboxToggle.textContent = showFull ? 'VIEW CARD CROP' : 'VIEW FULL SHEET';
    lightboxToggle.setAttribute('aria-pressed', String(showFull));
  }
  $('#lightbox-caption').textContent = showFull && crop ? `${caption} (Viewing full release contact sheet.)` : caption;
  $('#lightbox-index').textContent = indexLabel || 'IMAGE INSPECTION / RASTRA v2.4.2';
}

function openLightbox(src, caption, trigger, options = {}) {
  lightboxTrigger = trigger || document.activeElement;
  lightboxState = { src, caption, indexLabel: options.indexLabel, crop: options.crop || null, showFull: false };
  lightboxImage.style.viewTransitionName = 'none';
  const sourceImage = !options.crop && lightboxTrigger instanceof Element ? lightboxTrigger.querySelector('img') : null;
  const update = () => {
    if (sourceImage) sourceImage.style.viewTransitionName = 'none';
    if (!options.crop) lightboxImage.style.viewTransitionName = 'rastra-inspection';
    applyLightboxView();
    if (!lightbox.open) lightbox.showModal();
  };
  if (sourceImage) sourceImage.style.viewTransitionName = 'rastra-inspection';
  if (document.startViewTransition && !reducedMotion && sourceImage) {
    const transition = document.startViewTransition(update);
    transition.finished.catch((error) => console.warn('Image inspection transition was superseded.', error)).finally(() => { lightboxImage.style.viewTransitionName = ''; });
  } else update();
}
function closeLightbox() {
  const targetImage = !lightboxState?.crop && lightboxTrigger instanceof Element ? lightboxTrigger.querySelector('img') : null;
  const update = () => {
    lightboxImage.style.viewTransitionName = 'none';
    if (lightbox.open) lightbox.close();
    if (targetImage) targetImage.style.viewTransitionName = 'rastra-inspection';
  };
  if (document.startViewTransition && !reducedMotion && targetImage) {
    const transition = document.startViewTransition(update);
    transition.finished.catch((error) => console.warn('Image inspection transition was superseded.', error)).finally(() => {
      if (targetImage) targetImage.style.viewTransitionName = '';
      lightboxImage.style.viewTransitionName = '';
    });
  } else update();
}
lightboxToggle.addEventListener('click', () => {
  if (!lightboxState || !lightboxState.crop) return;
  lightboxState.showFull = !lightboxState.showFull;
  applyLightboxView();
});
$$('[data-inspect]').forEach((button) => button.addEventListener('click', () => openLightbox(button.dataset.inspect, button.dataset.caption, button)));
libraryGrid.addEventListener('click', (event) => {
  const card = event.target.closest('[data-card]');
  if (!card) return;
  const item = LIBRARY[Number(card.dataset.card)];
  const isSprite = item.size !== 'cover';
  openLightbox(
    item.image,
    `${item.title} — ${item.source} / ${item.category} · ${item.resolution} · ${item.aspect}. Authentic staged Rastra release artwork.`,
    card,
    {
      indexLabel: `${item.source} / ${item.category} — ${item.title.toUpperCase()}`,
      crop: isSprite ? { size: item.size, position: item.position, aspect: item.cropAspect || '16 / 10' } : null,
    },
  );
});
$('#lightbox-close').addEventListener('click', closeLightbox);
lightbox.addEventListener('click', (event) => { if (event.target === lightbox) closeLightbox(); });
lightbox.addEventListener('cancel', (event) => { event.preventDefault(); closeLightbox(); });
lightbox.addEventListener('close', () => { if (lightboxTrigger instanceof HTMLElement) lightboxTrigger.focus(); });

/* Download verification tabs and honest clipboard feedback. */
const verifyTabs = $$('[data-verify]');
function selectVerify(platform) {
  verifyTabs.forEach((tab) => {
    const active = tab.dataset.verify === platform;
    tab.classList.toggle('is-active', active);
    tab.setAttribute('aria-selected', String(active));
    tab.tabIndex = active ? 0 : -1;
  });
  $('#verify-macos').hidden = platform !== 'macos';
  $('#verify-windows').hidden = platform !== 'windows';
}
verifyTabs.forEach((tab, index) => {
  tab.addEventListener('click', () => selectVerify(tab.dataset.verify));
  tab.addEventListener('keydown', (event) => {
    let next = index;
    if (event.key === 'ArrowRight') next = (index + 1) % verifyTabs.length;
    else if (event.key === 'ArrowLeft') next = (index + verifyTabs.length - 1) % verifyTabs.length;
    else if (event.key === 'Home') next = 0;
    else if (event.key === 'End') next = verifyTabs.length - 1;
    else return;
    event.preventDefault();
    selectVerify(verifyTabs[next].dataset.verify);
    verifyTabs[next].focus();
  });
});
selectVerify('macos');
$$('[data-copy]').forEach((button) => button.addEventListener('click', async () => {
  const text = button.dataset.copy;
  let copied = false;
  try {
    await navigator.clipboard.writeText(text);
    copied = true;
  } catch (error) {
    const area = document.createElement('textarea');
    area.value = text;
    area.setAttribute('readonly', '');
    area.style.position = 'fixed';
    area.style.opacity = '0';
    document.body.append(area);
    area.select();
    try { copied = document.execCommand('copy'); }
    catch (fallbackError) { console.warn('Clipboard access was denied.', fallbackError); }
    area.remove();
  }
  const defaultLabel = button.dataset.copyLabel || 'COPY CHECKSUM COMMAND';
  button.textContent = copied ? 'COPIED ✓' : 'COPY DENIED';
  $('#verify-status').textContent = copied ? `Copied: ${text}` : 'Clipboard permission was denied. Select the command above and copy it manually.';
  setTimeout(() => { button.textContent = defaultLabel; }, 1800);
}));

const lab = new ShaderLab();
window.__rastraSite = {
  get theme() { return document.documentElement.dataset.theme; },
  setTheme,
  getFilters: () => ({ ...filters }),
  resetLibrary,
  entries: LIBRARY.length,
  fxCount: FX_CATALOG.length,
  getFxFilters: () => ({ ...fxFilters }),
  resetFx,
};
