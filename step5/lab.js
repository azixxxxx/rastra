// Rastra browser lab: hand-written GLSL ES 3.00 study of the project's WGSL math.
// References: shaders/solar_corona.wgsl, shaders/kernels/k14_bauhaus_planes.wgsl,
// shaders/fx/modes/{animated_ascii,iso_extrude,fluted_glass}.wgsl.

const VERT = `#version 300 es
precision highp float;
out vec2 vUv;
void main() {
  vec2 p = vec2(float((gl_VertexID << 1) & 2), float(gl_VertexID & 2));
  vUv = p;
  gl_Position = vec4(p * 2.0 - 1.0, 0.0, 1.0);
}`;

const FRAG = `#version 300 es
precision highp float;
in vec2 vUv;
out vec4 fragColor;
uniform vec2 uResolution;
uniform vec2 uPointer;
uniform float uTime;
uniform float uScale;
uniform float uDensity;
uniform float uSplit;
uniform int uShader;
uniform int uFx;

const float PI = 3.14159265359;
const float TAU = 6.28318530718;

float hash12(vec2 p) {
  vec3 p3 = fract(vec3(p.x, p.y, p.x) * 0.1031);
  p3 += dot(p3, p3.yzx + 33.33);
  return fract((p3.x + p3.y) * p3.z);
}
vec2 hash22(vec2 p) {
  vec3 p3 = fract(vec3(p.x, p.y, p.x) * vec3(0.1031, 0.1030, 0.0973));
  p3 += dot(p3, p3.yzx + 33.33);
  return fract((p3.xx + p3.yz) * p3.zy);
}
float sstep(float a, float b, float x) {
  float lo = min(a,b), hi = max(a,b);
  float u = clamp((x-lo)/max(hi-lo,1e-6),0.0,1.0);
  return u*u*(3.0-2.0*u);
}
float aaFill(float d) { return 1.0-sstep(-0.55,0.55,d/max(fwidth(d),1e-5)); }
float aaLine(float d) { return 1.0-sstep(0.45,1.55,abs(d)/max(fwidth(d),1e-5)); }
float gridLine(float x) { float d=abs(fract(x-0.5)-0.5); return 1.0-sstep(0.44,0.56,d/max(fwidth(x),1e-5)); }
mat2 rot(float a) { float c=cos(a),s=sin(a); return mat2(c,-s,s,c); }
float sdBox(vec2 p, vec2 b) { vec2 d=abs(p)-b; return length(max(d,0.0))+min(max(d.x,d.y),0.0); }
float sdCircle(vec2 p,float r) { return length(p)-r; }
float segDist(vec2 p,vec2 a,vec2 b) { vec2 pa=p-a,ba=b-a; float h=clamp(dot(pa,ba)/dot(ba,ba),0.0,1.0); return length(pa-ba*h); }
vec2 coord(vec2 uv) { return (uv*uResolution-0.5*uResolution)/min(uResolution.x,uResolution.y); }
float noise(vec2 p) {
  vec2 i=floor(p),f=fract(p); vec2 u=f*f*f*(f*(f*6.0-15.0)+10.0);
  return mix(mix(hash12(i),hash12(i+vec2(1,0)),u.x),mix(hash12(i+vec2(0,1)),hash12(i+vec2(1,1)),u.x),u.y);
}
vec2 grad(vec2 c) { float h=hash12(c)*TAU; return vec2(cos(h),sin(h)); }
float snoise(vec2 p) {
  const float K1=0.366025404,K2=0.211324865;
  vec2 i=floor(p+vec2((p.x+p.y)*K1)); vec2 a=p-i+((i.x+i.y)*K2);
  vec2 o=step(a.yx,a.xy); vec2 b=a-o+K2; vec2 c=a-1.0+2.0*K2;
  vec3 h=max(vec3(0.5)-vec3(dot(a,a),dot(b,b),dot(c,c)),vec3(0));
  vec3 n=h*h*h*h*vec3(dot(a,grad(i)),dot(b,grad(i+o)),dot(c,grad(i+vec2(1))));
  return clamp((n.x+n.y+n.z)*70.0,-1.0,1.0);
}
float fbm3(vec2 p) {
  float acc=0.0,amp=0.54;
  for(int i=0;i<3;i++){acc+=amp*(snoise(p)*0.5+0.5);p=mat2(1.82,-0.78,0.78,1.82)*p+vec2(5.3,2.7);amp*=0.48;}
  return clamp(acc,0.0,1.0);
}
float luma(vec3 c) { return dot(c,vec3(0.2126,0.7152,0.0722)); }
vec3 aces(vec3 x) { return clamp((x*(2.51*x+0.03))/(x*(2.43*x+0.59)+0.14),0.0,1.0); }
float ign(vec2 p) { return fract(52.9829189*fract(dot(p,vec2(0.06711056,0.00583715)))); }
vec3 finish(vec3 col,vec2 uv) {
  col=max(col,0.0); vec3 ex=max(col-0.90,0.0); col=min(col,0.90+0.10*ex/(ex+0.12));
  vec2 px=floor(uv*uResolution); col+=(ign(px)-ign(px+vec2(17,31)))/255.0;
  return clamp(col,0.0,1.0);
}

vec3 solar(vec2 uv) {
  float t=uTime;
  vec2 p=coord(uv)*uScale+(uPointer-0.5)*0.03;
  float r=length(p),ang=atan(p.y,p.x),radius=0.21;
  vec2 cs=vec2(cos(ang),sin(ang));
  float rays1=snoise(cs*3.2+vec2(t*0.12,-t*0.09))*0.5+0.5;
  float rays2=snoise(cs*6.5-vec2(t*0.18,r*3.4))*0.5+0.5;
  float rays=rays1*0.65+rays2*0.35;
  float outR=max(r-radius,0.0);
  float corona=exp(-outR*(5.2-rays*1.75))*sstep(radius-0.012,radius+0.020,r);
  float inner=exp(-abs(r-radius)*52.0),disc=aaFill(r-radius);
  float vig=1.0-sstep(0.25,1.05,length(coord(uv)));
  vec3 col=vec3(0.052,0.058,0.072)*(0.86+0.14*vig);
  col+=vec3(0.86,0.36,0.22)*pow(max(corona,0.0),1.35)*0.92;
  col+=vec3(0.97,0.84,0.58)*(inner*0.88+pow(max(corona,0.0),2.35)*0.58);
  vec2 pv=p+vec2(1e-5,0.0),pdir=pv/max(length(pv),1e-6);
  float crescent=sstep(0.15,0.95,dot(pdir,vec2(0.6,-0.7)))*sstep(radius*0.72,radius,r);
  col=mix(col,vec3(0.052,0.058,0.072)*0.48+vec3(0.32,0.24,0.20)*crescent*0.18,clamp(disc*0.97,0.0,1.0));
  col+=vec3(0.97,0.84,0.58)*aaLine(r-(radius+0.17))*0.24;
  return finish(aces(col*1.12),uv);
}

vec3 bauhaus(vec2 uv) {
  float t=uTime;
  vec2 p=coord(uv)*uScale;
  vec3 col=vec3(0.88,0.86,0.81);
  float bg=max(gridLine(p.x*12.0),gridLine(p.y*12.0));
  col=mix(col,vec3(0.12,0.13,0.15),clamp(bg*0.12,0.0,0.25));
  vec2 cp=vec2(0.14*sin(t*0.48),0.09*cos(t*0.36));
  float circle=aaFill(sdCircle(p-cp,0.21));
  col=mix(col,vec3(0.80,0.29,0.18),clamp(circle*0.86,0.0,0.92));
  vec2 so=vec2(-0.19+0.08*cos(t*0.32),0.07*sin(t*0.42));
  float square=aaFill(sdBox(rot(t*0.18+0.17)*(p-so),vec2(0.155)));
  col=mix(col,vec3(0.10,0.27,0.67),clamp(square*0.82,0.0,0.90));
  vec2 bo=vec2(0.21-0.07*sin(t*0.28),-0.14+0.06*cos(t*0.35));
  float bar=aaFill(sdBox(rot(-t*0.14+0.52)*(p-bo),vec2(0.22,0.078)));
  col=mix(col,vec3(0.90,0.64,0.16),clamp(bar*0.84,0.0,0.90));
  float frame=aaLine(sdBox(p,vec2(0.42,0.34)));
  float ring=aaLine(sdCircle(p-cp,0.25));
  col=mix(col,vec3(0.12,0.13,0.15),clamp(max(frame*0.42,ring*0.35),0.0,0.65));
  return finish(col,uv);
}

vec3 base(vec2 uv) { return uShader==1?bauhaus(uv):solar(uv); }

float glyph(int id,vec2 p,float rx,float ry,float sw) {
  float d=100.0;
  if(id==1) d=length(p-vec2(0.0,ry*0.42))-sw*1.25;
  else if(id==2) d=min(length(p-vec2(0.0,-ry*0.36)),length(p-vec2(0.0,ry*0.36)))-sw;
  else if(id==3) d=segDist(p,vec2(-rx,0),vec2(rx,0))-sw;
  else if(id==4) d=min(segDist(p,vec2(-rx,-ry*0.28),vec2(rx,-ry*0.28)),segDist(p,vec2(-rx,ry*0.28),vec2(rx,ry*0.28)))-sw;
  else if(id==5) d=min(segDist(p,vec2(-rx,0),vec2(rx,0)),segDist(p,vec2(0,-ry),vec2(0,ry)))-sw;
  else if(id==6) d=min(segDist(p,vec2(-rx,-ry),vec2(rx,ry)),segDist(p,vec2(-rx,ry),vec2(rx,-ry)))-sw;
  else if(id==7) d=min(min(segDist(p,vec2(-rx,-ry),vec2(rx,ry)),segDist(p,vec2(-rx,ry),vec2(rx,-ry))),segDist(p,vec2(0,-ry),vec2(0,ry)))-sw;
  else if(id==8) d=min(min(segDist(p,vec2(-rx*0.36,-ry),vec2(-rx*0.36,ry)),segDist(p,vec2(rx*0.36,-ry),vec2(rx*0.36,ry))),min(segDist(p,vec2(-rx,-ry*0.3),vec2(rx,-ry*0.3)),segDist(p,vec2(-rx,ry*0.3),vec2(rx,ry*0.3))))-sw;
  else if(id==9) { float ro=min(rx*0.86,ry*0.76),ri=ro*0.42; d=min(abs(length(p)-ro),abs(length(p)-ri))-sw; d=min(d,segDist(p,vec2(ri,-ri*0.5),vec2(ro*0.92,ri*0.7))-sw); }
  else if(id==10) d=segDist(p,vec2(0,-ry),vec2(0,ry))-sw;
  return d;
}

vec3 asciiFx(vec3 src,vec2 uv) {
  float cellW=clamp((uResolution.x/max(uDensity,16.0))*1.08,7.0,30.0);
  vec2 cell=vec2(cellW,cellW*1.38),grid=uv*uResolution/cell,cid=floor(grid),local=fract(grid)-0.5;
  vec2 cu=(cid+0.5)*cell/uResolution,q=cell*0.35/uResolution;
  float l0=luma(base(cu)),l1=luma(base(cu+vec2(-q.x,-q.y))),l2=luma(base(cu+vec2(q.x,-q.y))),l3=luma(base(cu+vec2(-q.x,q.y))),l4=luma(base(cu+vec2(q.x,q.y)));
  float gx=(l2+l4)-(l1+l3),gy=(l3+l4)-(l1+l2),edge=clamp(length(vec2(gx,gy))*0.707,0.0,1.0);
  float mean=l0*0.36+(l1+l2+l3+l4)*0.16;
  float drive=clamp(max(mean,max(l0,max(l1,l2)))*0.86+edge*0.14,0.0,1.0);
  float wave=0.5+0.5*sin(cid.x*0.14-cid.y*0.22+drive*4.2-uTime*2.8);
  int id=int(clamp(floor(drive*8.6+0.8+wave*1.1),1.0,9.0));
  vec2 p=local*cell; float rx=cell.x*0.36,ry=cell.y*0.35,sw=clamp(0.56+cellW*0.032,0.48,1.35);
  float mask=(1.0-sstep(-0.46,0.46,glyph(id,p,rx,ry,sw)))*sstep(0.03,0.15,mean+edge*0.18);
  vec3 ink=mix(vec3(0.92,0.86,0.74),src*1.3,sstep(0.35,0.9,drive));
  return mix(src*0.10,ink,mask*0.96);
}

vec3 isoFx(vec3 src,vec2 uv) {
  float cell=clamp(mix(18.0,8.5,(uDensity-32.0)/96.0)/uScale,6.0,26.0);
  vec2 px=uv*uResolution,q=px/cell;
  float row=floor(q.y);
  vec2 cid=vec2(floor(q.x+mod(row,2.0)*0.5),row),local=fract(q+vec2(mod(row,2.0)*0.5,0.0));
  vec2 cu=(cid+vec2(0.5-mod(row,2.0)*0.5,0.5))*cell/uResolution;
  vec3 s=base(clamp(cu,0.0,1.0)); float lum=luma(s),h=(0.06+pow(lum,1.2)*0.70)/uScale;
  float x=abs(local.x-0.5),topY=local.y-0.5+h;
  float diamond=abs(x)+abs(topY)-0.47;
  float aa=max(fwidth(diamond),0.012);
  float top=1.0-sstep(-aa,aa,diamond);
  float wall=(1.0-sstep(-aa,aa,diamond+h*0.95))*sstep(0.0,0.08,local.y-topY);
  vec3 ground=vec3(0.010,0.013,0.022);
  vec3 topCol=s*vec3(1.10,1.06,1.01);
  vec3 wallCol=s*mix(vec3(0.68,0.72,0.80),vec3(0.28,0.34,0.46),step(0.5,local.x));
  vec3 col=mix(ground,wallCol,wall); col=mix(col,topCol,top);
  float rim=aaLine(diamond)*top; return col+vec3(0.26,0.28,0.31)*rim*0.35;
}

vec3 halftoneFx(vec3 src,vec2 uv) {
  float pitch=clamp(mix(12.0,5.5,(uDensity-32.0)/96.0)/uScale,4.0,18.0);
  vec2 p=rot(0.2618)*uv*uResolution/max(pitch,1.0);
  vec2 cid=floor(p),local=fract(p)-0.5;
  float lum=luma(base((cid+0.5)*pitch/uResolution));
  float radius=sqrt(max(1.0-lum,0.0))*0.52;
  float d=length(local)-radius,aa=max(fwidth(d),0.02),dotMask=1.0-sstep(-aa,aa,d);
  vec3 paper=vec3(0.91,0.85,0.73),ink=vec3(0.055,0.065,0.08);
  return mix(paper,ink,dotMask);
}

vec3 flutedFx(vec3 src,vec2 uv) {
  float pitch=clamp(mix(42.0,17.0,(uDensity-32.0)/96.0)*uScale,12.0,58.0);
  float fc=uv.x*uResolution.x/pitch+sin(uTime*0.58)*0.32;
  float local=fract(fc),u=local*2.0-1.0,nx=sign(u)*pow(abs(u),1.64)*0.92,nz=sqrt(max(1.0-nx*nx,0.08));
  float bend=max(0.0,nz-nx*nx*0.52),off=nx*(7.5+10.0*bend)/uResolution.x;
  vec2 st=(uv-0.5)/vec2(uResolution.x/uResolution.y,1.0)+0.5;
  vec3 c=base(clamp(st-vec2(off,0.0),0.001,0.999));
  float flank=1.0-nz,disp=off*(0.16+0.36*flank);
  c.r=base(clamp(st-vec2(off+disp,0.0),0.001,0.999)).r;
  c.b=base(clamp(st-vec2(off-disp,0.0),0.001,0.999)).b;
  float seam=sstep(0.94,0.995,abs(u)); c*=1.0-seam*0.38;
  float light=-0.54+sin(uTime*1.12)*0.74;
  float spec=pow(max(dot(normalize(vec3(nx,0.0,nz)),normalize(vec3(light,-0.22,0.78)+vec3(0,0,1))),0.0),72.0);
  return clamp(c+vec3(0.93,0.975,1.0)*spec*0.46*(0.22+0.78*sstep(0.025,0.46,luma(c)))*(1.0-seam*0.85),0.0,1.0);
}

vec3 applyFx(vec3 src,vec2 uv) {
  if(uFx==1) return asciiFx(src,uv);
  if(uFx==2) return isoFx(src,uv);
  if(uFx==3) return halftoneFx(src,uv);
  if(uFx==4) return flutedFx(src,uv);
  return src;
}
void main() {
  vec3 original=base(vUv),after=applyFx(original,vUv);
  float edge=uSplit+fwidth(vUv.x)*0.5;
  float side=sstep(edge-0.001,edge+0.001,vUv.x);
  fragColor=vec4(mix(original,after,side),1.0);
}`;

const $ = (selector, root = document) => root.querySelector(selector);
const $$ = (selector, root = document) => [...root.querySelectorAll(selector)];
const clamp = (n, min, max) => Math.min(max, Math.max(min, n));

export class ShaderLab {
  constructor() {
    this.root = $('#lab');
    this.canvas = $('#gl-canvas');
    this.stage = $('#lab-stage');
    this.fallback = $('#lab-fallback');
    this.status = $('#lab-status');
    this.fpsOut = $('#lab-fps');
    this.frameOut = $('#frame-readout');
    this.wipeLine = $('#wipe-line');
    this.wipeLabels = $$('.wipe-label', this.stage);
    this.topline = $('.stage-topline', this.stage);
    this.controls = $$('.lab-controls button, .lab-controls input', this.root);
    this.pauseButton = $('#pause-button');
    this.reduced = matchMedia('(prefers-reduced-motion: reduce)').matches;
    this.state = { shader: 0, fx: 4, speed: 1, density: 64, scale: 1, split: 55, paused: this.reduced };
    this.time = 0;
    this.frame = 0;
    this.last = 0;
    this.fpsStart = 0;
    this.fpsFrames = 0;
    this.visible = true;
    this.lost = false;
    this.raf = 0;
    this.pointer = [0.5, 0.5];
    this.initGL();
    this.bind();
    this.syncReadouts();
    this.observer = new IntersectionObserver(([entry]) => {
      this.visible = entry.isIntersecting;
      this.syncAnimation();
    }, { threshold: 0.04 });
    this.observer.observe(this.stage);
    document.addEventListener('visibilitychange', () => this.syncAnimation());
    this.canvas.addEventListener('webglcontextlost', (event) => {
      event.preventDefault();
      this.lost = true;
      cancelAnimationFrame(this.raf);
      this.showFallback('CONTEXT LOST / RELOAD TO RESTORE');
    });
    this.canvas.addEventListener('webglcontextrestored', () => {
      this.lost = false;
      this.initGL();
      this.hideFallback();
      this.syncAnimation();
    });
    this.resizeObserver = new ResizeObserver(() => this.resize());
    this.resizeObserver.observe(this.stage);
    window.addEventListener('resize', () => this.resize());
    this.resize();
    this.render();
    this.syncAnimation();
    window.__rastraLab = this;
  }

  initGL() {
    const gl = this.canvas.getContext('webgl2', { alpha: false, antialias: false, depth: false, stencil: false, powerPreference: 'high-performance', preserveDrawingBuffer: true });
    this.gl = gl;
    if (!gl) {
      this.showFallback('WEBGL2 UNAVAILABLE / STATIC ARTWORK');
      return;
    }
    const compile = (type, source) => {
      const shader = gl.createShader(type);
      gl.shaderSource(shader, source);
      gl.compileShader(shader);
      if (!gl.getShaderParameter(shader, gl.COMPILE_STATUS)) {
        const message = gl.getShaderInfoLog(shader);
        gl.deleteShader(shader);
        throw new Error(message);
      }
      return shader;
    };
    try {
      const program = gl.createProgram();
      const vs = compile(gl.VERTEX_SHADER, VERT);
      const fs = compile(gl.FRAGMENT_SHADER, FRAG);
      gl.attachShader(program, vs);
      gl.attachShader(program, fs);
      gl.linkProgram(program);
      if (!gl.getProgramParameter(program, gl.LINK_STATUS)) throw new Error(gl.getProgramInfoLog(program));
      gl.deleteShader(vs);
      gl.deleteShader(fs);
      this.program = program;
      gl.useProgram(program);
      this.uniforms = Object.fromEntries(['uResolution','uPointer','uTime','uScale','uDensity','uSplit','uShader','uFx'].map((name) => [name, gl.getUniformLocation(program, name)]));
      gl.disable(gl.DEPTH_TEST);
      gl.disable(gl.BLEND);
      this.hideFallback();
    } catch (error) {
      console.error('Rastra lab shader initialization failed:', error);
      this.showFallback('SHADER UNAVAILABLE / STATIC ARTWORK');
    }
  }

  bind() {
    $$('[data-shader]').forEach((button) => button.addEventListener('click', () => this.setShader(Number(button.dataset.shader))));
    $$('[data-fx]').forEach((button) => button.addEventListener('click', () => this.setFx(Number(button.dataset.fx))));
    ['speed','density','scale'].forEach((key) => {
      $('#' + key).addEventListener('input', (event) => this.setParam(key, Number(event.target.value)));
    });
    $('#wipe').addEventListener('input', (event) => this.setSplit(Number(event.target.value)));
    this.pauseButton.addEventListener('click', () => this.togglePause());
    $('#reset-button').addEventListener('click', () => this.reset());
    const move = (event) => {
      const rect = this.stage.getBoundingClientRect();
      this.pointer = [clamp((event.clientX - rect.left) / rect.width, 0, 1), clamp((event.clientY - rect.top) / rect.height, 0, 1)];
      if (this.state.paused) this.render();
    };
    this.stage.addEventListener('pointermove', move);
    this.stage.addEventListener('pointerleave', () => { this.pointer = [0.5, 0.5]; if (this.state.paused) this.render(); });
    let dragging = false;
    const setFromPointer = (event) => {
      const rect = this.stage.getBoundingClientRect();
      this.setSplit(Math.round(clamp((event.clientX - rect.left) / rect.width, 0, 1) * 100));
    };
    this.wipeLine.addEventListener('pointerdown', (event) => {
      if (!this.gl || this.lost) return;
      dragging = true;
      this.wipeLine.setPointerCapture(event.pointerId);
      setFromPointer(event);
      event.preventDefault();
    });
    this.wipeLine.addEventListener('pointermove', (event) => { if (dragging) setFromPointer(event); });
    const endDrag = (event) => {
      dragging = false;
      if (this.wipeLine.hasPointerCapture(event.pointerId)) this.wipeLine.releasePointerCapture(event.pointerId);
    };
    this.wipeLine.addEventListener('pointerup', endDrag);
    this.wipeLine.addEventListener('pointercancel', endDrag);
    this.wipeLine.addEventListener('keydown', (event) => {
      if (!this.gl || this.lost) return;
      let value = this.state.split;
      if (event.key === 'ArrowLeft' || event.key === 'ArrowDown') value -= event.shiftKey ? 10 : 2;
      else if (event.key === 'ArrowRight' || event.key === 'ArrowUp') value += event.shiftKey ? 10 : 2;
      else if (event.key === 'Home') value = 0;
      else if (event.key === 'End') value = 100;
      else return;
      event.preventDefault();
      this.setSplit(value);
    });
  }

  syncReadouts() {
    $('#shader-readout').textContent = this.state.shader === 1 ? 'DESSAU BAUHAUS' : 'SOLAR CORONA';
    $('#fx-readout').textContent = ['CLEAN / ORIGINAL','ASCII MATRIX','ISO EXTRUDE','HALFTONE PRINT','FLUTED GLASS'][this.state.fx];
    $('#speed-output').textContent = this.state.speed.toFixed(2) + '×';
    $('#density-output').textContent = String(Math.round(this.state.density));
    $('#scale-output').textContent = this.state.scale.toFixed(2) + '×';
    const pct = Math.round(this.state.split);
    const fxPct = 100 - pct;
    const valueText = `${pct}% original, ${fxPct}% processed FX`;
    $('#wipe-output').textContent = pct + '%';
    const wipeInput = $('#wipe');
    wipeInput.value = String(this.state.split);
    wipeInput.setAttribute('aria-valuetext', valueText);
    this.wipeLine.style.left = this.state.split + '%';
    this.wipeLine.setAttribute('aria-valuenow', String(pct));
    this.wipeLine.setAttribute('aria-valuetext', valueText);
    $$('[data-shader]').forEach((button) => {
      const active = Number(button.dataset.shader) === this.state.shader;
      button.classList.toggle('is-active', active);
      button.setAttribute('aria-pressed', String(active));
    });
    $$('[data-fx]').forEach((button) => {
      const active = Number(button.dataset.fx) === this.state.fx;
      button.classList.toggle('is-active', active);
      button.setAttribute('aria-pressed', String(active));
    });
    this.pauseButton.textContent = this.state.paused ? '▶ RESUME' : 'Ⅱ PAUSE';
    this.pauseButton.setAttribute('aria-pressed', String(this.state.paused));
  }

  setShader(value) { this.state.shader = value ? 1 : 0; this.syncReadouts(); this.render(); }
  setFx(value) { this.state.fx = clamp(value, 0, 4); this.syncReadouts(); this.render(); }
  setParam(key, value) {
    if (key === 'density') value = clamp(value, 32, 128);
    else value = clamp(value, key === 'speed' ? 0 : 0.6, key === 'speed' ? 2 : 1.8);
    this.state[key] = value;
    $('#' + key).value = String(value);
    this.syncReadouts();
    this.render();
  }
  setSplit(value) { this.state.split = clamp(value, 0, 100); this.syncReadouts(); this.render(); }
  togglePause() { this.state.paused = !this.state.paused; this.syncReadouts(); this.syncAnimation(); if (!this.state.paused) this.render(); }
  reset() {
    Object.assign(this.state, { shader: 0, fx: 4, speed: 1, density: 64, scale: 1, split: 55, paused: this.reduced });
    this.time = 0;
    this.frame = 0;
    ['speed','density','scale'].forEach((key) => { $('#' + key).value = String(this.state[key]); });
    this.syncReadouts();
    this.render();
    this.syncAnimation();
  }
  resize() {
    if (!this.gl) return;
    const dpr = Math.min(devicePixelRatio || 1, 2);
    const width = Math.max(1, Math.round(this.stage.clientWidth * dpr));
    const height = Math.max(1, Math.round(this.stage.clientHeight * dpr));
    if (this.canvas.width !== width || this.canvas.height !== height) {
      this.canvas.width = width;
      this.canvas.height = height;
      this.gl.viewport(0, 0, width, height);
      this.render();
    }
  }
  render() {
    if (!this.gl || !this.program || this.lost) return;
    const gl = this.gl, u = this.uniforms;
    gl.useProgram(this.program);
    gl.uniform2f(u.uResolution, this.canvas.width, this.canvas.height);
    gl.uniform2f(u.uPointer, this.pointer[0], this.pointer[1]);
    gl.uniform1f(u.uTime, this.time);
    gl.uniform1f(u.uScale, this.state.scale);
    gl.uniform1f(u.uDensity, this.state.density);
    gl.uniform1f(u.uSplit, this.state.split / 100);
    gl.uniform1i(u.uShader, this.state.shader);
    gl.uniform1i(u.uFx, this.state.fx);
    gl.drawArrays(gl.TRIANGLES, 0, 3);
    this.frame++;
    this.frameOut.textContent = 'FRAME ' + String(this.frame).padStart(6, '0');
  }
  tick = (now) => {
    if (!this.last) this.last = now;
    const delta = Math.min((now - this.last) / 1000, 0.1);
    this.last = now;
    this.time += delta * this.state.speed;
    this.render();
    this.fpsFrames++;
    if (!this.fpsStart) this.fpsStart = now;
    if (now - this.fpsStart >= 700) {
      const fps = Math.round(this.fpsFrames * 1000 / (now - this.fpsStart));
      this.fpsOut.textContent = fps >= 1 ? fps + ' FPS' : '<1 FPS';
      this.fpsStart = now;
      this.fpsFrames = 0;
    }
    this.raf = requestAnimationFrame(this.tick);
  };
  syncAnimation() {
    const shouldRun = !!this.gl && !this.lost && this.visible && !document.hidden && !this.state.paused;
    this.status.textContent = this.lost ? 'CONTEXT LOST' : this.state.paused ? 'PAUSED' : !this.visible || document.hidden ? 'PAUSED / HIDDEN' : 'LIVE';
    if (shouldRun && !this.raf) {
      this.last = 0;
      this.fpsStart = 0;
      this.fpsFrames = 0;
      this.raf = requestAnimationFrame(this.tick);
    } else if (!shouldRun && this.raf) {
      cancelAnimationFrame(this.raf);
      this.raf = 0;
      this.fpsOut.textContent = '— FPS';
    }
  }
  showFallback(message) {
    this.root.classList.add('is-fallback');
    this.fallback.hidden = false;
    this.fallback.querySelector('span').textContent = message;
    this.wipeLine.hidden = true;
    this.wipeLine.tabIndex = -1;
    this.wipeLabels.forEach((el) => { el.hidden = true; });
    if (this.topline) this.topline.hidden = true;
    this.controls.forEach((el) => {
      el.disabled = true;
      el.setAttribute('aria-disabled', 'true');
    });
    this.status.textContent = message.split(' / ')[0];
    this.fpsOut.textContent = 'STATIC';
  }
  hideFallback() {
    this.root.classList.remove('is-fallback');
    this.fallback.hidden = true;
    this.wipeLine.hidden = false;
    this.wipeLine.tabIndex = 0;
    this.wipeLabels.forEach((el) => { el.hidden = false; });
    if (this.topline) this.topline.hidden = false;
    this.controls.forEach((el) => {
      el.disabled = false;
      el.removeAttribute('aria-disabled');
    });
  }
  getState() {
    return { ...this.state, frame: this.frame, time: this.time, webgl: !!this.gl && !!this.program && !this.lost, visible: this.visible, hidden: document.hidden, width: this.canvas.width, height: this.canvas.height };
  }
}
