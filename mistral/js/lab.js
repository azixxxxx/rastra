// Rastra WebGL2 Lab — browser demonstration of Rastra's WGSL math (GLSL ES 3.00 ports).
// Two-pass pipeline: scene shader -> FBO texture -> FX post pass with draggable A/B wipe.
import { VERT, SCENE_FRAG, FX_FRAG } from './glsl.js';

const DPR_CAP = 2;

export function createLab(canvas, opts = {}) {
  const state = {
    scene: 0,          // 0 = Solar Corona, 1 = Bauhaus Kinetic Planes
    fx: 3,             // 0 ORIGINAL, 1 ASCII, 2 ISO EXTRUDE, 3 FLUTED GLASS, 4 DOT MATRIX
    density: 64,       // 16..96
    scale: 1.0,        // 0.6..1.8
    speed: 1.0,        // 0..2
    param: 0.5,        // FX secondary parameter 0..1
    wipe: 0.42,        // 0..1 A/B split position
    ab: true,
    paused: false,
    colorMix: 0.85,
  };

  const gl = canvas.getContext('webgl2', { antialias: false, alpha: false, depth: false, stencil: false, powerPreference: 'high-performance' });
  if (!gl) { opts.onFallback && opts.onFallback('webgl2-unavailable'); return null; }

  let destroyed = false;
  let rafId = 0;
  let visible = true;       // IntersectionObserver
  let tabVisible = !document.hidden;
  let time = 0;
  let lastTs = 0;
  let fps = 0;
  let frames = 0;
  let fpsTs = 0;
  let pointer = [0.5, 0.5];
  let reducedMotion = window.matchMedia('(prefers-reduced-motion: reduce)').matches;
  if (reducedMotion) state.paused = true;

  function compile(type, src) {
    const sh = gl.createShader(type);
    gl.shaderSource(sh, src);
    gl.compileShader(sh);
    if (!gl.getShaderParameter(sh, gl.COMPILE_STATUS)) {
      const log = gl.getShaderInfoLog(sh);
      gl.deleteShader(sh);
      throw new Error('shader compile: ' + log);
    }
    return sh;
  }

  function program(fragSrc) {
    const p = gl.createProgram();
    const vs = compile(gl.VERTEX_SHADER, VERT);
    const fs = compile(gl.FRAGMENT_SHADER, fragSrc);
    gl.attachShader(p, vs);
    gl.attachShader(p, fs);
    gl.linkProgram(p);
    gl.deleteShader(vs);
    gl.deleteShader(fs);
    if (!gl.getProgramParameter(p, gl.LINK_STATUS)) {
      throw new Error('program link: ' + gl.getProgramInfoLog(p));
    }
    return p;
  }

  let sceneProg, fxProg, sceneLoc, fxLoc, fbo, fboTex, fboW = 0, fboH = 0;
  const vao = gl.createVertexArray();

  try {
    sceneProg = program(SCENE_FRAG);
    fxProg = program(FX_FRAG);
  } catch (err) {
    opts.onFallback && opts.onFallback('shader-error', String(err && err.message || err));
    return null;
  }

  sceneLoc = {
    res: gl.getUniformLocation(sceneProg, 'u_res'),
    time: gl.getUniformLocation(sceneProg, 'u_time'),
    pointer: gl.getUniformLocation(sceneProg, 'u_pointer'),
    scale: gl.getUniformLocation(sceneProg, 'u_scale'),
    intensity: gl.getUniformLocation(sceneProg, 'u_intensity'),
    seed: gl.getUniformLocation(sceneProg, 'u_seed'),
    dpr: gl.getUniformLocation(sceneProg, 'u_dpr'),
    scene: gl.getUniformLocation(sceneProg, 'u_scene'),
  };
  fxLoc = {
    tex: gl.getUniformLocation(fxProg, 'u_tex'),
    res: gl.getUniformLocation(fxProg, 'u_res'),
    time: gl.getUniformLocation(fxProg, 'u_time'),
    px: gl.getUniformLocation(fxProg, 'u_px'),
    fx: gl.getUniformLocation(fxProg, 'u_fx'),
    density: gl.getUniformLocation(fxProg, 'u_density'),
    scale: gl.getUniformLocation(fxProg, 'u_scale'),
    param: gl.getUniformLocation(fxProg, 'u_param'),
    wipe: gl.getUniformLocation(fxProg, 'u_wipe'),
    ab: gl.getUniformLocation(fxProg, 'u_ab'),
    tint: gl.getUniformLocation(fxProg, 'u_tint'),
    colorMix: gl.getUniformLocation(fxProg, 'u_color_mix'),
  };

  function ensureFbo(w, h) {
    if (fbo && fboW === w && fboH === h) return;
    if (fboTex) gl.deleteTexture(fboTex);
    if (fbo) gl.deleteFramebuffer(fbo);
    fboTex = gl.createTexture();
    gl.bindTexture(gl.TEXTURE_2D, fboTex);
    gl.texImage2D(gl.TEXTURE_2D, 0, gl.RGBA8, w, h, 0, gl.RGBA, gl.UNSIGNED_BYTE, null);
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MIN_FILTER, gl.LINEAR);
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MAG_FILTER, gl.LINEAR);
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_S, gl.CLAMP_TO_EDGE);
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_T, gl.CLAMP_TO_EDGE);
    fbo = gl.createFramebuffer();
    gl.bindFramebuffer(gl.FRAMEBUFFER, fbo);
    gl.framebufferTexture2D(gl.FRAMEBUFFER, gl.COLOR_ATTACHMENT0, gl.TEXTURE_2D, fboTex, 0);
    gl.bindFramebuffer(gl.FRAMEBUFFER, null);
    fboW = w;
    fboH = h;
  }

  function resize() {
    const dpr = Math.min(window.devicePixelRatio || 1, DPR_CAP);
    const rect = canvas.getBoundingClientRect();
    const w = Math.max(2, Math.round(rect.width * dpr));
    const h = Math.max(2, Math.round(rect.height * dpr));
    if (canvas.width !== w || canvas.height !== h) {
      canvas.width = w;
      canvas.height = h;
    }
    ensureFbo(w, h);
    return dpr;
  }

  function accentTint() {
    const v = getComputedStyle(document.documentElement).getPropertyValue('--accent').trim();
    const m = v.match(/^#([0-9a-f]{6})$/i);
    if (!m) return [0.85, 0.37, 0.26];
    const n = parseInt(m[1], 16);
    return [((n >> 16) & 255) / 255, ((n >> 8) & 255) / 255, (n & 255) / 255];
  }

  function render(dpr) {
    const w = canvas.width;
    const h = canvas.height;

    // Pass 1: scene -> FBO
    gl.bindFramebuffer(gl.FRAMEBUFFER, fbo);
    gl.viewport(0, 0, w, h);
    gl.useProgram(sceneProg);
    gl.bindVertexArray(vao);
    gl.uniform2f(sceneLoc.res, w, h);
    gl.uniform1f(sceneLoc.time, time);
    gl.uniform2f(sceneLoc.pointer, pointer[0], pointer[1]);
    gl.uniform1f(sceneLoc.scale, state.scale);
    gl.uniform1f(sceneLoc.intensity, 1.0);
    gl.uniform1f(sceneLoc.seed, 0.0);
    gl.uniform1f(sceneLoc.dpr, dpr);
    gl.uniform1i(sceneLoc.scene, state.scene);
    gl.drawArrays(gl.TRIANGLES, 0, 3);

    // Pass 2: FX -> screen
    gl.bindFramebuffer(gl.FRAMEBUFFER, null);
    gl.viewport(0, 0, w, h);
    gl.useProgram(fxProg);
    gl.activeTexture(gl.TEXTURE0);
    gl.bindTexture(gl.TEXTURE_2D, fboTex);
    gl.uniform1i(fxLoc.tex, 0);
    gl.uniform2f(fxLoc.res, w, h);
    gl.uniform1f(fxLoc.time, time);
    gl.uniform1f(fxLoc.px, dpr);
    gl.uniform1i(fxLoc.fx, state.fx);
    gl.uniform1f(fxLoc.density, state.density);
    gl.uniform1f(fxLoc.scale, state.scale);
    gl.uniform1f(fxLoc.param, state.param);
    gl.uniform1f(fxLoc.wipe, state.wipe);
    gl.uniform1f(fxLoc.ab, state.ab ? 1 : 0);
    const tint = accentTint();
    gl.uniform3f(fxLoc.tint, tint[0], tint[1], tint[2]);
    gl.uniform1f(fxLoc.colorMix, state.colorMix);
    gl.drawArrays(gl.TRIANGLES, 0, 3);
    gl.bindVertexArray(null);
  }

  function renderOnce() {
    if (destroyed || !fbo) return;
    render(Math.min(window.devicePixelRatio || 1, DPR_CAP));
  }

  function renderIfPaused() {
    if (state.paused) renderOnce();
  }

  function syncLoop() {
    const run = !destroyed && !state.paused && visible && tabVisible;
    if (!run) {
      if (rafId) cancelAnimationFrame(rafId);
      rafId = 0;
      lastTs = 0;
      return;
    }
    if (!rafId) rafId = requestAnimationFrame(frame);
  }

  function frame(ts) {
    rafId = 0;
    if (destroyed || state.paused || !visible || !tabVisible) return;
    const dt = lastTs ? Math.min((ts - lastTs) / 1000, 0.1) : 0.016;
    lastTs = ts;
    time += dt * state.speed;

    frames++;
    if (!fpsTs) fpsTs = ts;
    if (ts - fpsTs >= 500) {
      fps = Math.round((frames * 1000) / (ts - fpsTs));
      frames = 0;
      fpsTs = ts;
      opts.onTelemetry && opts.onTelemetry({ fps, time, width: canvas.width, height: canvas.height });
    }

    render(Math.min(window.devicePixelRatio || 1, DPR_CAP));
    syncLoop();
  }

  // --- observers -----------------------------------------------------------
  const io = new IntersectionObserver((entries) => {
    for (const e of entries) visible = e.isIntersecting;
    lastTs = 0;
    syncLoop();
  }, { threshold: 0.02 });
  io.observe(canvas);

  const onVis = () => { tabVisible = !document.hidden; lastTs = 0; syncLoop(); };
  document.addEventListener('visibilitychange', onVis);

  const onResize = () => { if (destroyed) return; resize(); renderIfPaused(); };
  window.addEventListener('resize', onResize);

  canvas.addEventListener('webglcontextlost', (e) => {
    e.preventDefault();
    destroyed = true;
    if (rafId) cancelAnimationFrame(rafId);
    rafId = 0;
    io.disconnect();
    document.removeEventListener('visibilitychange', onVis);
    window.removeEventListener('resize', onResize);
    opts.onFallback && opts.onFallback('context-lost');
  });

  // --- pointer: move parallax + A/B wipe drag -------------------------------
  let dragging = false;
  function pointerPos(e) {
    const r = canvas.getBoundingClientRect();
    return [(e.clientX - r.left) / Math.max(r.width, 1), (e.clientY - r.top) / Math.max(r.height, 1)];
  }
  canvas.addEventListener('pointermove', (e) => {
    const [x, y] = pointerPos(e);
    pointer = [x, 1 - y];
    if (dragging && state.ab) {
      state.wipe = Math.min(1, Math.max(0, x));
      opts.onWipe && opts.onWipe(state.wipe);
      renderIfPaused();
    }
  });
  canvas.addEventListener('pointerdown', (e) => {
    if (!state.ab || destroyed) return;
    dragging = true;
    canvas.setPointerCapture(e.pointerId);
    const [x] = pointerPos(e);
    state.wipe = Math.min(1, Math.max(0, x));
    opts.onWipe && opts.onWipe(state.wipe);
    renderIfPaused();
  });
  const endDrag = () => { dragging = false; };
  canvas.addEventListener('pointerup', endDrag);
  canvas.addEventListener('pointercancel', endDrag);

  resize();
  renderOnce();
  syncLoop();

  return {
    state,
    setScene(i) { state.scene = i; renderIfPaused(); },
    setFx(i) { state.fx = i; renderIfPaused(); },
    setDensity(v) { state.density = v; renderIfPaused(); },
    setScale(v) { state.scale = v; renderIfPaused(); },
    setSpeed(v) { state.speed = v; renderIfPaused(); },
    setParam(v) { state.param = v; renderIfPaused(); },
    setWipe(v) { state.wipe = Math.min(1, Math.max(0, v)); opts.onWipe && opts.onWipe(state.wipe); renderIfPaused(); },
    nudgeWipe(d) { this.setWipe(state.wipe + d); },
    setAB(on) { state.ab = on; renderIfPaused(); },
    setPaused(p) { state.paused = p; lastTs = 0; syncLoop(); },
    reset() {
      state.scene = 0; state.fx = 3; state.density = 64; state.scale = 1.0;
      state.speed = 1.0; state.param = 0.5; state.wipe = 0.42; state.ab = true;
      state.paused = reducedMotion; time = 0; lastTs = 0;
      opts.onWipe && opts.onWipe(state.wipe);
      renderIfPaused();
      syncLoop();
    },
    renderOnce,
    getFps() { return fps; },
    getTime() { return time; },
    destroy() {
      destroyed = true;
      if (rafId) cancelAnimationFrame(rafId);
      rafId = 0;
      io.disconnect();
      document.removeEventListener('visibilitychange', onVis);
      window.removeEventListener('resize', onResize);
      gl.deleteProgram(sceneProg);
      gl.deleteProgram(fxProg);
      if (fbo) gl.deleteFramebuffer(fbo);
      if (fboTex) gl.deleteTexture(fboTex);
    },
  };
}
