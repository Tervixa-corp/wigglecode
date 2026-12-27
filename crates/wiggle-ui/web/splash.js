// Tervixa Wiggle — Morphing Vector & Caret Startup Splash + Seamless Workspace Dock
// Ported cleanly to native ESM from agon-agent splash choreography without the demo window;
// coordinates real Engine, Skills, MCP & Workspace preloading in the background, then
// shrinks the [icon] wiggle lockup directly into the live topbar pill while blending the workspace in.

import {
  BRACE_HALVES,
  BRACE_L,
  BRACE_R,
  BRACE_W,
  DOT,
  INK,
  LETTER_STROKES,
  OUTLINE_L,
  OUTLINE_R,
  TILE,
  VOLT,
  VOLT_RGB,
  W_D,
  W_POLY,
  W_PTS,
  W_STROKE,
  WORDMARK_VB_W,
  WORDMARK_W,
  WORDMARK_LETTERS_W,
  W_LETTER_X0,
  XH,
  morphPts,
  pathD,
  pointAt,
} from './brand.js';

// ------------------------------------------------------------------ easing
const linear = (p) => p;
const inQuad = (p) => p * p;
const outCubic = (p) => 1 - Math.pow(1 - p, 3);
const inCubic = (p) => p * p * p;
const inOutQuad = (p) => (p < 0.5 ? 2 * p * p : 1 - Math.pow(-2 * p + 2, 2) / 2);
const inOutCubic = (p) => (p < 0.5 ? 4 * p * p * p : 1 - Math.pow(-2 * p + 2, 3) / 2);
const inOutQuart = (p) => (p < 0.5 ? 8 * p * p * p * p : 1 - Math.pow(-2 * p + 2, 4) / 2);
const inOutSine = (p) => -(Math.cos(Math.PI * p) - 1) / 2;
const outExpo = (p) => (p >= 1 ? 1 : 1 - Math.pow(2, -10 * p));
const outBack =
  (s = 1.70158) =>
  (p) =>
    1 + (s + 1) * Math.pow(p - 1, 3) + s * Math.pow(p - 1, 2);
const clamp01 = (v) => (v < 0 ? 0 : v > 1 ? 1 : v);
const lerp = (a, b, p) => a + (b - a) * p;

// ------------------------------------------------------------------ deterministic timeline
const DEFAULTS = {
  opacity: { v: 1, u: '' },
  x: { v: 0, u: 'px' },
  y: { v: 0, u: 'px' },
  scale: { v: 1, u: '' },
  scaleX: { v: 1, u: '' },
  scaleY: { v: 1, u: '' },
  rotate: { v: 0, u: 'deg' },
  blur: { v: 0, u: 'px' },
  brightness: { v: 1, u: '' },
  dash: { v: 0, u: '' },
  letterSpacing: { v: 0, u: 'em' },
};
const TRANSFORM_PROPS = ['x', 'y', 'rotate', 'scale', 'scaleX', 'scaleY'];
const round4 = (v) => Math.round(v * 1e4) / 1e4;

function parseVal(v, def) {
  if (typeof v === 'number') return { v, u: def.u };
  const m = /^(-?[\d.]+)(.*)$/.exec(String(v).trim());
  return m ? { v: parseFloat(m[1]), u: m[2] } : def;
}

function evalProp(tweens, t, def) {
  let v = tweens.length ? tweens[0].from : def;
  for (let i = 0; i < tweens.length; i += 1) {
    const tw = tweens[i];
    if (t < tw.t0) break;
    if (t >= tw.t1) {
      v = tw.to;
      continue;
    }
    const p = (t - tw.t0) / (tw.t1 - tw.t0);
    const e = tw.ease(p);
    v = { v: tw.from.v + (tw.to.v - tw.from.v) * e, u: p >= 1 ? tw.to.u : tw.from.u };
    break;
  }
  return v;
}

class Timeline {
  constructor() {
    this.targets = new Map();
  }

  target(el) {
    let tg = this.targets.get(el);
    if (!tg) {
      tg = { el, isSvg: el instanceof SVGElement, tweens: new Map(), custom: [], cache: {} };
      this.targets.set(el, tg);
    }
    return tg;
  }

  insert(list, tw) {
    list.push(tw);
    list.sort((a, b) => a.t0 - b.t0);
  }

  fromTo(el, props, t0, t1, ease = outCubic) {
    const tg = this.target(el);
    for (const k of Object.keys(props)) {
      const pair = props[k];
      if (!pair) continue;
      const list = tg.tweens.get(k) || [];
      this.insert(list, {
        t0,
        t1,
        from: parseVal(pair[0], DEFAULTS[k]),
        to: parseVal(pair[1], DEFAULTS[k]),
        ease,
      });
      tg.tweens.set(k, list);
    }
  }

  to(el, props, t0, t1, ease = outCubic) {
    const tg = this.target(el);
    for (const k of Object.keys(props)) {
      const value = props[k];
      if (value === undefined) continue;
      const list = tg.tweens.get(k) || [];
      const prev = list.length ? list[list.length - 1].to : DEFAULTS[k];
      this.insert(list, { t0, t1, from: prev, to: parseVal(value, DEFAULTS[k]), ease });
      tg.tweens.set(k, list);
    }
  }

  set(el, props, t) {
    this.to(el, props, t, t, linear);
  }

  custom(el, fn) {
    this.target(el).custom.push(fn);
  }

  render(t, clockT = t) {
    for (const tg of this.targets.values()) {
      const st = tg.el.style;
      const applyStyle = (k, v) => {
        if (tg.cache[k] !== v) {
          tg.cache[k] = v;
          st.setProperty(k, v);
        }
      };
      const vals = {};
      let hasT = false;
      for (const [prop, tweens] of tg.tweens) {
        vals[prop] = evalProp(tweens, t, DEFAULTS[prop]);
        if (!hasT && TRANSFORM_PROPS.includes(prop)) hasT = true;
      }
      if (hasT) {
        const x = vals.x || DEFAULTS.x;
        const y = vals.y || DEFAULTS.y;
        const r = vals.rotate || DEFAULTS.rotate;
        const s = vals.scale || DEFAULTS.scale;
        const sx = vals.scaleX || DEFAULTS.scaleX;
        const sy = vals.scaleY || DEFAULTS.scaleY;
        const tr = tg.isSvg
          ? `translate(${round4(x.v)}${x.u}, ${round4(y.v)}${y.u})`
          : `translate3d(${round4(x.v)}${x.u}, ${round4(y.v)}${y.u}, 0)`;
        applyStyle('transform', `${tr} rotate(${round4(r.v)}deg) scale(${round4(s.v * sx.v)}, ${round4(s.v * sy.v)})`);
      }
      if (vals.opacity) applyStyle('opacity', String(round4(vals.opacity.v)));
      if (vals.blur || vals.brightness) {
        const parts = [];
        if (vals.blur && vals.blur.v > 0.02) parts.push(`blur(${round4(vals.blur.v)}px)`);
        if (vals.brightness && Math.abs(vals.brightness.v - 1) > 0.001) {
          parts.push(`brightness(${round4(vals.brightness.v)})`);
        }
        applyStyle('filter', parts.length ? parts.join(' ') : 'none');
      }
      if (vals.dash) applyStyle('stroke-dashoffset', String(round4(vals.dash.v)));
      if (vals.letterSpacing) applyStyle('letter-spacing', `${round4(vals.letterSpacing.v)}em`);
      for (const fn of tg.custom) fn(t, clockT, tg.el);
    }
  }

  clear() {
    this.targets.clear();
  }
}

// ------------------------------------------------------------------ timing & layout
const T = {
  caretIn: 0.04,
  typeStart: 0.22,
  typeEnd: 0.92,
  promptOut: 1.02,
  penToW: 1.04,
  wDraw: [1.22, 2.08],
  braceDraw: [2.0, 2.28],
  morph: [2.3, 2.8],
  tileFade: [2.42, 2.84],
  shine: [2.82, 3.26],
  wiggle: [3.04, 3.7],
  glide: [3.54, 4.1],
  letters: [3.9, 5.62],
  tagline: 5.52,
  byline: 6.02,
  sweep: [6.56, 7.38],
  hold: 7.42,
};
const LEAD_IN_BOOT = 0.7;
const LEAD_IN_REPLAY = 0.22;
const CURTAIN_FADE_LEAD = 0.26;
const CURTAIN_FADE_TAIL = 0.14;
const OPEN_DUR = 0.96;

const HERO = { cx: 960, cy: 520, size: 340 };
const U = HERO.size / 256;
const LOCK = 0.7;
const K = (HERO.size * LOCK) / 256;
const LOCKUP_W = WORDMARK_W * K;
const LOCK_Y = 470;
const TILE_LEFT = 960 - LOCKUP_W / 2;
const TILE_TOP = LOCK_Y - (TILE.size / 2) * K;
const WRAP_DX = TILE_LEFT - TILE.x * K + (HERO.size * LOCK) / 2 - HERO.cx;
const WRAP_DY = LOCK_Y - HERO.cy;
const LETTERS = { left: TILE_LEFT, top: TILE_TOP, w: WORDMARK_VB_W * K, h: 240 * K };
const LETTERS_START_X = TILE_LEFT + W_LETTER_X0 * K;
const LETTERS_WIDTH_PX = WORDMARK_LETTERS_W * K;

const toHero = (p) => [HERO.cx + (p[0] - 128) * U, HERO.cy + (p[1] - 128) * U];
const toLock = (p) => [LETTERS.left + p[0] * K, LETTERS.top + p[1] * K];

// ------------------------------------------------------------------ prompt typing
const PROMPT = '> open my workspace';
const TYPED = PROMPT.slice(1);
const hash = (i) => {
  const s = Math.sin(i * 12.9898 + 4.1414) * 43758.5453;
  return s - Math.floor(s);
};
const weights = TYPED.split('').map((ch, i) => (ch === ' ' ? 1.3 : 0.72 + 0.56 * hash(i)));
const wsum = weights.reduce((a, b) => a + b, 0);
const TYPE_TIMES = [];
{
  let acc = 0;
  for (let i = 0; i < weights.length; i += 1) {
    TYPE_TIMES.push(T.typeStart + (acc / wsum) * (T.typeEnd - T.typeStart));
    acc += weights[i];
  }
}
const typedCount = (t) => {
  let n = 0;
  while (n < TYPE_TIMES.length && TYPE_TIMES[n] <= t) n += 1;
  return n;
};

// ------------------------------------------------------------------ wordmark pen plan
const SEQ = (() => {
  const plan = [
    ['w', 0.24, 0, inOutQuad],
    ['i-stem', 0.11, 0.03, inOutQuad],
    ['i-dot', 0.08, 0.03, linear],
    ['g1-bowl', 0.19, 0.03, inOutSine],
    ['g1-stem', 0.16, 0.03, inOutQuad],
    ['g2-bowl', 0.19, 0.03, inOutSine],
    ['g2-stem', 0.16, 0.03, inOutQuad],
    ['l-stem', 0.09, 0.03, inOutQuad],
    ['e-bar', 0.07, 0.03, inOutQuad],
    ['e-arc', 0.2, 0, inOutSine],
  ];
  let curT = T.letters[0];
  return plan.map(([id, dur, gap, ease]) => {
    curT += gap;
    const stroke = LETTER_STROKES.find((s) => s.id === id);
    const item = stroke
      ? { id, t0: curT, t1: curT + dur, poly: stroke.poly, start: stroke.pts[0], end: stroke.pts[stroke.pts.length - 1], ease }
      : { id, t0: curT, t1: curT + dur, poly: null, start: [DOT.x, DOT.y], end: [DOT.x, DOT.y], ease };
    curT += dur;
    return item;
  });
})();
const SEQ_END = SEQ[SEQ.length - 1].t1;

const BAR = { w: 3, h: 38 };
const PEN = { w: 11, h: 11 };
const PROMPT_Y = 540;
const REST = { x: LETTERS.left + WORDMARK_W * K + 17, y: LETTERS.top + XH.cy * K };
const penEase = inOutSine;

function getCaretState(t, clockT, promptLeft, cw) {
  const promptEnd = promptLeft + PROMPT.length * cw + 5;
  const bar = (x, y, o = 1) => ({ x, y, w: BAR.w, h: BAR.h, o, g: 0.3 * o });
  const dot = (x, y, o = 1, s = 1) => ({ x, y, w: PEN.w * s, h: PEN.h * s, o, g: o });

  if (t < T.penToW) {
    const n = typedCount(t);
    const glide = n > 0 ? outCubic(clamp01((t - TYPE_TIMES[n - 1]) / 0.045)) : 0;
    const c = Math.max(0, n - 1 + glide);
    const appear = outExpo(clamp01((t - T.caretIn) / 0.24));
    const press = clamp01((t - (T.typeEnd + 0.03)) / 0.1);
    const squash = press > 0 && press < 1 ? 1 - 0.42 * Math.sin(Math.PI * press) : 1;
    return { x: promptLeft + (1 + c) * cw + 5, y: PROMPT_Y, w: BAR.w, h: BAR.h * appear * squash, o: appear, g: 0.3 * appear };
  }
  if (t < T.wDraw[0]) {
    const p = clamp01((t - T.penToW) / (T.wDraw[0] - T.penToW));
    const m = inOutCubic(p);
    const a = toHero(W_PTS[0]);
    return { x: lerp(promptEnd, a[0], p), y: lerp(PROMPT_Y, a[1], p), w: lerp(BAR.w, PEN.w, m), h: lerp(BAR.h, PEN.h, m), o: 1, g: lerp(0.3, 1, m) };
  }
  if (t < T.wDraw[1]) {
    const p = penEase(clamp01((t - T.wDraw[0]) / (T.wDraw[1] - T.wDraw[0])));
    const [x, y] = toHero(pointAt(W_POLY, p));
    return dot(x, y);
  }
  if (t < T.wDraw[1] + 0.22) {
    const p = clamp01((t - T.wDraw[1]) / 0.22);
    const [x, y] = toHero(pointAt(W_POLY, 1));
    return dot(x, y, 1 - inQuad(p), 1 - 0.5 * p);
  }
  const first = SEQ[0];
  if (t < first.t0 - 0.14) return dot(0, 0, 0, 0.01);
  if (t < first.t0) {
    const p = clamp01((t - (first.t0 - 0.14)) / 0.14);
    const [x, y] = toLock(first.start);
    return dot(x, y, outCubic(p), lerp(0.35, 1, outBack()(p)));
  }
  for (let i = 0; i < SEQ.length; i += 1) {
    const s = SEQ[i];
    if (t < s.t0) {
      const prev = SEQ[i - 1];
      const p = inOutQuad(clamp01((t - prev.t1) / (s.t0 - prev.t1)));
      const a = toLock(prev.end);
      const b = toLock(s.start);
      return dot(lerp(a[0], b[0], p), lerp(a[1], b[1], p));
    }
    if (t < s.t1) {
      if (s.poly) {
        const p = s.ease(clamp01((t - s.t0) / (s.t1 - s.t0)));
        const [x, y] = toLock(pointAt(s.poly, p));
        return dot(x, y);
      }
      const p = clamp01((t - s.t0) / (s.t1 - s.t0));
      const [x, y] = toLock(s.start);
      return dot(x, y, 1, 1 + 0.55 * Math.sin(Math.PI * p));
    }
  }
  if (t < SEQ_END + 0.2) {
    const p = inOutCubic(clamp01((t - SEQ_END) / 0.2));
    const a = toLock(SEQ[SEQ.length - 1].end);
    return { x: lerp(a[0], REST.x, p), y: lerp(a[1], REST.y, p), w: lerp(PEN.w, BAR.w, p), h: lerp(PEN.h, BAR.h, p), o: 1, g: lerp(1, 0.3, p) };
  }
  const ph = Math.max(0, clockT - (SEQ_END + 0.2)) % 1.04;
  const o = ph < 0.5 ? 1 : ph < 0.56 ? 1 - (ph - 0.5) / 0.06 : ph < 0.98 ? 0 : (ph - 0.98) / 0.06;
  return bar(REST.x, REST.y, o);
}

// ------------------------------------------------------------------ backend boot state
const bootState = {
  ready: false,
  engineReady: false,
  envReady: false,
  workspaceReady: false,
  label: 'starting wiggle engine · loading skills & mcp',
  progress: 12,
};

const lastSnapCounts = { skills: 0, mcp: 0, providers: 0 };

window.__wiggleSyncSplashBoot = function syncSplashBoot(s) {
  if (!s) return;
  if (Array.isArray(s.skills)) lastSnapCounts.skills = s.skills.length;
  if (Array.isArray(s.mcpServers)) lastSnapCounts.mcp = s.mcpServers.length;
  if (Array.isArray(s.providers)) lastSnapCounts.providers = s.providers.length;
  if (typeof s.bootEngineReady === 'boolean') bootState.engineReady = s.bootEngineReady;
  if (typeof s.bootEnvReady === 'boolean') bootState.envReady = s.bootEnvReady;
  if (typeof s.bootWorkspaceReady === 'boolean') bootState.workspaceReady = s.bootWorkspaceReady;
  if (typeof s.bootReady === 'boolean') bootState.ready = s.bootReady;
  if (typeof s.bootStageLabel === 'string' && s.bootStageLabel.trim()) {
    bootState.label = s.bootStageLabel.trim();
  }
  if (typeof s.bootProgress === 'number') {
    bootState.progress = Math.max(0, Math.min(100, s.bootProgress));
  }
};

let activeStopFn = null;

function buildSplashDom(mount) {
  const strokesHtml = LETTER_STROKES.map(
    (s) =>
      `<path data-r="stroke" data-id="${s.id}" d="${s.d}" pathLength="1" stroke-dasharray="1 1" stroke-dashoffset="1" />`,
  ).join('');
  const bracesHtml = BRACE_HALVES.map(
    (d) =>
      `<path data-r="brace-half" d="${d}" stroke="${VOLT}" stroke-width="${BRACE_W}" pathLength="1" stroke-dasharray="1 1" stroke-dashoffset="1" />`,
  ).join('');
  const taglineWordsHtml = ['AI', 'coding', 'agent', 'workspace']
    .map((w, i) => `${i > 0 ? ' ' : ''}<span class="ws-word" data-r="word"><span>${w}</span></span>`)
    .join('');

  mount.innerHTML = `
    <div class="ws-backdrop" data-r="backdrop">
      <div class="ws-glow" data-r="glow"></div>
      <div class="ws-grid" data-r="grid"></div>
      <div class="ws-noise"></div>
    </div>
    <div class="ws-stage" data-r="stage">
      <div class="ws-prompt" data-r="prompt"><span class="ws-chev" data-r="chev">&gt;</span><span data-r="typed"></span><span class="ws-measure" data-r="measure">${PROMPT}</span></div>
      <div class="ws-lockup" data-r="lockup">
        <div class="ws-icon-wrap" data-r="wrap">
          <div class="ws-icon-wig" data-r="wig">
            <img class="ws-tile" data-r="tile" src="/assets/wiggle-icon.png" alt="wiggle" draggable="false" />
            <div class="ws-shine"><i data-r="shine"></i></div>
            <svg class="ws-icon-vec" viewBox="0 0 256 256" aria-hidden="true">
              <defs>
                <filter id="ws2-wglow" x="-40%" y="-40%" width="180%" height="180%">
                  <feGaussianBlur stdDeviation="7" />
                </filter>
                <filter id="ws2-bglow" x="-20%" y="-20%" width="140%" height="140%">
                  <feGaussianBlur stdDeviation="1.7" result="b" />
                  <feMerge>
                    <feMergeNode in="b" />
                    <feMergeNode in="SourceGraphic" />
                  </feMerge>
                </filter>
              </defs>
              <path
                data-r="w-glow"
                d="${W_D}"
                fill="none"
                stroke="#ffffff"
                stroke-width="${W_STROKE}"
                stroke-linecap="round"
                stroke-linejoin="round"
                pathLength="1"
                stroke-dasharray="1 1"
                stroke-dashoffset="1"
                filter="url(#ws2-wglow)"
              />
              <path
                data-r="w"
                d="${W_D}"
                fill="none"
                stroke="${INK}"
                stroke-width="${W_STROKE}"
                stroke-linecap="round"
                stroke-linejoin="round"
                pathLength="1"
                stroke-dasharray="1 1"
                stroke-dashoffset="1"
              />
              <g fill="none" stroke-linecap="round" stroke-linejoin="round" filter="url(#ws2-bglow)">
                ${bracesHtml}
                <path data-r="brace-morph" d="${pathD(BRACE_L)}" stroke="${VOLT}" stroke-width="${BRACE_W}" />
                <path data-r="brace-morph" d="${pathD(BRACE_R)}" stroke="${VOLT}" stroke-width="${BRACE_W}" />
              </g>
              <rect
                class="ws-ring"
                data-r="ring"
                x="${TILE.x}"
                y="${TILE.y}"
                width="${TILE.size}"
                height="${TILE.size}"
                rx="${TILE.r}"
                fill="none"
                stroke="#ffffff"
                stroke-width="1.3"
              />
            </svg>
          </div>
        </div>
        <svg
          class="ws-letters"
          data-r="letters"
          viewBox="0 0 ${WORDMARK_VB_W} 240"
          style="left:${LETTERS.left.toFixed(2)}px;top:${LETTERS.top.toFixed(2)}px;width:${LETTERS.w.toFixed(2)}px;height:${LETTERS.h.toFixed(2)}px"
          aria-hidden="true"
        >
          <defs>
            <filter id="ws2-lglow" x="-10%" y="-60%" width="120%" height="220%">
              <feGaussianBlur stdDeviation="5" />
            </filter>
          </defs>
          <mask id="ws2-sweep" maskUnits="userSpaceOnUse" x="-60" y="-60" width="${WORDMARK_VB_W + 120}" height="360">
            <rect data-r="sweep-band" x="-250" y="-60" width="170" height="360" fill="#fff" transform="skewX(-22)" />
          </mask>
          <g data-r="letters-glow" filter="url(#ws2-lglow)">
            <use href="#ws2-wm-strokes" />
          </g>
          <g data-r="letters-shine" filter="url(#ws2-lglow)" mask="url(#ws2-sweep)">
            <use href="#ws2-wm-strokes" />
          </g>
          <g id="ws2-wm-strokes" data-r="wm-strokes" fill="none" stroke="${INK}" stroke-width="${W_STROKE}" stroke-linecap="round" stroke-linejoin="round">
            ${strokesHtml}
          </g>
          <circle class="ws-dot" data-r="dot" cx="${DOT.x}" cy="${DOT.y}" r="${DOT.r}" fill="${INK}" />
        </svg>
      </div>
      <div class="ws-tagline" data-r="tagline">${taglineWordsHtml}</div>
      <div class="ws-byline" data-r="byline">
        <i data-r="by-rule"></i>
        <span data-r="by-text">BY <b>TERVIXA.CORP</b></span>
        <i data-r="by-rule"></i>
      </div>
      <div class="ws-pen-glow" data-r="pen-glow"></div>
      <div class="ws-caret" data-r="caret"></div>
    </div>
    <div class="ws-boot" data-r="boot">
      <div class="ws-boot-line">
        <span class="ws-boot-glyph" data-r="boot-glyph">&rsaquo;</span>
        <span data-r="boot-label">starting wiggle engine &middot; loading skills &amp; mcp</span>
      </div>
      <div class="ws-boot-bar">
        <div class="ws-boot-fill" data-r="boot-fill"></div>
      </div>
    </div>
    <div class="ws-curtain" data-r="curtain"></div>
  `;
}

function playSplash({ replay = false } = {}) {
  if (activeStopFn) {
    activeStopFn({ immediate: true });
    activeStopFn = null;
  }

  let mount = document.getElementById('wiggle-splash');
  if (!mount) {
    mount = document.createElement('div');
    mount.id = 'wiggle-splash';
    document.body.appendChild(mount);
  }
  mount.className = 'has-backdrop';
  mount.innerHTML = '';
  document.body.classList.remove('wiggle-splash-revealing', 'wiggle-splash-handoff');

  if (replay) {
    bootState.ready = true;
    bootState.engineReady = true;
    bootState.envReady = true;
    bootState.workspaceReady = true;
    bootState.progress = 100;
    bootState.label = `workspace ready · ${lastSnapCounts.skills} skills · ${lastSnapCounts.mcp} mcp · ${lastSnapCounts.providers} providers`;
  }

  window.__wiggleSplashActive = true;
  window.dispatchEvent(new CustomEvent('wiggle-splash-start', { detail: { replay } }));

  buildSplashDom(mount);

  const $ = (sel) => mount.querySelector(sel);
  const $$ = (sel) => Array.from(mount.querySelectorAll(sel));

  const backdrop = $('[data-r="backdrop"]');
  const stage = $('[data-r="stage"]');
  const glow = $('[data-r="glow"]');
  const grid = $('[data-r="grid"]');
  const prompt = $('[data-r="prompt"]');
  const chev = $('[data-r="chev"]');
  const typed = $('[data-r="typed"]');
  const measure = $('[data-r="measure"]');
  const caret = $('[data-r="caret"]');
  const penGlow = $('[data-r="pen-glow"]');
  const lockup = $('[data-r="lockup"]');
  const wrap = $('[data-r="wrap"]');
  const wig = $('[data-r="wig"]');
  const tile = $('[data-r="tile"]');
  const shine = $('[data-r="shine"]');
  const ring = $('[data-r="ring"]');
  const wPath = $('[data-r="w"]');
  const wGlow = $('[data-r="w-glow"]');
  const halves = $$('[data-r="brace-half"]');
  const morphs = $$('[data-r="brace-morph"]');
  const lettersGlow = $('[data-r="letters-glow"]');
  const shineLetters = $('[data-r="letters-shine"]');
  const sweepBand = $('[data-r="sweep-band"]');
  const wmStrokes = $('[data-r="wm-strokes"]');
  const strokeEls = $$('[data-r="stroke"]');
  const dot = $('[data-r="dot"]');
  const tagline = $('[data-r="tagline"]');
  const words = $$('[data-r="word"] > span');
  const byline = $('[data-r="byline"]');
  const byText = $('[data-r="by-text"]');
  const rules = $$('[data-r="by-rule"]');
  const bootWrap = $('[data-r="boot"]');
  const bootGlyph = $('[data-r="boot-glyph"]');
  const bootLabel = $('[data-r="boot-label"]');
  const bootFill = $('[data-r="boot-fill"]');
  const curtain = $('[data-r="curtain"]');

  // Scale 1920x1080 hero choreography to fit any viewport cleanly without clipping
  let stageScale = 1;
  const fitStage = () => {
    stageScale = Math.min(window.innerWidth / 1920, window.innerHeight / 1080);
    stage.style.transform = `scale(${stageScale.toFixed(6)})`;
    return stageScale;
  };
  fitStage();

  // Prompt metrics
  let fullW = measure.offsetWidth || 390;
  let cw = fullW / PROMPT.length;
  let promptLeft = (1920 - fullW) / 2;
  const refreshPromptMetrics = () => {
    const w = measure.offsetWidth;
    if (w > 40) {
      fullW = w;
      cw = fullW / PROMPT.length;
      promptLeft = (1920 - fullW) / 2;
      prompt.style.left = `${promptLeft.toFixed(2)}px`;
    }
  };
  refreshPromptMetrics();
  if (document.fonts) {
    document.fonts.ready.then(refreshPromptMetrics);
    document.fonts.load('400 34px "JetBrains Mono"').then(refreshPromptMetrics).catch(() => {});
  }

  // Deterministic timeline for intro phases (0 .. T.hold)
  const tl = new Timeline();

  // Background ambient glow + grid reveal
  tl.set(glow, { opacity: 0 }, 0);
  tl.to(glow, { opacity: 0.5 }, 0.05, 1.2, outCubic);
  tl.to(glow, { opacity: 1 }, T.wDraw[0], T.morph[1], inOutQuad);
  tl.to(glow, { opacity: 0.66 }, T.glide[0], T.glide[1], inOutQuad);

  tl.set(grid, { opacity: 0 }, 0);
  tl.to(grid, { opacity: 0.5 }, 0.1, 1.1, outCubic);
  tl.to(grid, { opacity: 0.34 }, T.morph[0], T.morph[1], inOutQuad);
  tl.to(grid, { opacity: 0.2 }, T.glide[0], T.glide[1] + 0.3, inOutQuad);
  let gridRevealed = false;
  tl.custom(grid, (t) => {
    if (gridRevealed) return;
    const p = outCubic(clamp01((t - 0.05) / 1.7));
    const maxR = Math.max(window.innerWidth, window.innerHeight) * 0.85;
    const r = Math.round(40 + p * maxR);
    const m = p >= 1 ? 'none' : `radial-gradient(circle at 50% 48%, #000 0px, #000 ${r}px, transparent ${r + 360}px)`;
    if (p >= 1) gridRevealed = true;
    if (grid.style.maskImage !== m) {
      grid.style.maskImage = m;
      grid.style.webkitMaskImage = m;
    }
  });

  // Prompt typing
  tl.set(chev, { opacity: 0 }, 0);
  tl.to(chev, { opacity: 1 }, T.caretIn, T.caretIn + 0.18, outCubic);
  let lastN = -1;
  tl.custom(typed, (t) => {
    const n = typedCount(t);
    if (n !== lastN) {
      lastN = n;
      typed.textContent = TYPED.slice(0, n);
    }
  });
  tl.to(prompt, { opacity: 0, y: -28, blur: 9 }, T.promptOut, T.promptOut + 0.3, inCubic);

  // Caret / Pen
  tl.custom(caret, (t, clockT) => {
    const s = getCaretState(t, clockT, promptLeft, cw);
    const st = caret.style;
    st.width = `${s.w.toFixed(2)}px`;
    st.height = `${s.h.toFixed(2)}px`;
    st.marginLeft = `${(-s.w / 2).toFixed(2)}px`;
    st.marginTop = `${(-s.h / 2).toFixed(2)}px`;
    st.borderRadius = `${(Math.min(s.w, s.h) / 2).toFixed(2)}px`;
    st.transform = `translate3d(${s.x.toFixed(2)}px, ${s.y.toFixed(2)}px, 0)`;
    st.opacity = s.o.toFixed(3);
    penGlow.style.transform = `translate3d(${s.x.toFixed(2)}px, ${s.y.toFixed(2)}px, 0)`;
    penGlow.style.opacity = (s.g * 0.95).toFixed(3);
  });

  // W stroke draw
  for (const p of [wPath, wGlow]) {
    tl.set(p, { opacity: 0 }, 0);
    tl.to(p, { opacity: 1 }, T.wDraw[0], T.wDraw[0] + 0.06, outCubic);
    tl.fromTo(p, { dash: [1, 0] }, T.wDraw[0] + 0.03, T.wDraw[1], penEase);
  }
  tl.to(wGlow, { opacity: 0.34 }, T.wDraw[1] - 0.1, T.wDraw[1] + 0.25, outCubic);
  tl.to(wGlow, { opacity: 0 }, T.morph[0], T.morph[1], inOutQuad);
  tl.to(wPath, { opacity: 0 }, T.glide[0] + 0.3, T.glide[1] + 0.1, inOutQuad);

  // Curly braces -> rounded rim morph
  for (const h of halves) {
    tl.set(h, { opacity: 0 }, 0);
    tl.to(h, { opacity: 1 }, T.braceDraw[0], T.braceDraw[0] + 0.05, outCubic);
    tl.fromTo(h, { dash: [1, 0] }, T.braceDraw[0] + 0.02, T.braceDraw[1], outCubic);
    tl.set(h, { opacity: 0 }, T.morph[0]);
  }
  const pairs = [
    [morphs[0], BRACE_L, OUTLINE_L],
    [morphs[1], BRACE_R, OUTLINE_R],
  ];
  for (const [path, a, b] of pairs) {
    let lastMorphP = -1;
    tl.set(path, { opacity: 0 }, 0);
    tl.set(path, { opacity: 1 }, T.morph[0]);
    tl.to(path, { opacity: 0 }, T.morph[1] - 0.05, T.morph[1] + 0.16, inOutQuad);
    tl.custom(path, (t) => {
      const p = inOutCubic(clamp01((t - T.morph[0]) / (T.morph[1] - T.morph[0])));
      if (p === lastMorphP) return;
      lastMorphP = p;
      path.setAttribute('d', pathD(morphPts(a, b, p)));
      const r = Math.round(lerp(VOLT_RGB[0], 118, p));
      const g = Math.round(lerp(VOLT_RGB[1], 120, p));
      const bl = Math.round(lerp(VOLT_RGB[2], 132, p));
      path.style.stroke = `rgb(${r}, ${g}, ${bl})`;
      path.style.strokeWidth = lerp(BRACE_W, 3.1, p).toFixed(2);
    });
  }

  // Tile reveal, shine, outer pulse ring
  tl.set(tile, { opacity: 0 }, 0);
  tl.to(tile, { opacity: 1 }, T.tileFade[0], T.tileFade[1], inOutQuad);

  tl.custom(shine, (t) => {
    const p = inOutCubic(clamp01((t - T.shine[0]) / (T.shine[1] - T.shine[0])));
    shine.style.transform = `translateX(${lerp(-150, 290, p).toFixed(2)}%) skewX(-24deg)`;
  });

  tl.set(ring, { opacity: 0 }, 0);
  tl.set(ring, { opacity: 0.5 }, T.shine[0]);
  tl.to(ring, { opacity: 0, scale: 1.17 }, T.shine[0], T.shine[0] + 0.55, outCubic);

  // Signature icon wiggle
  tl.custom(wig, (t) => {
    const [a, b] = T.wiggle;
    if (t < a - 0.09 || t > b + 0.02) {
      wig.style.transform = 'none';
      return;
    }
    let s = 1;
    let r = 0;
    if (t < a) {
      const q = (t - (a - 0.09)) / 0.09;
      s = 1 - 0.075 * Math.sin((q * Math.PI) / 2);
    } else {
      const u = t - a;
      const w = 2 * Math.PI * 3.3;
      r = 11.5 * Math.exp(-6.2 * u) * Math.sin(w * u);
      s = 1 + Math.exp(-8.5 * u) * (-0.075 * Math.cos(w * u) + 0.125 * Math.sin(w * u));
    }
    const k = (s - 1) * 0.12;
    wig.style.transform = `rotate(${r.toFixed(3)}deg) scale(${(s * (1 + k)).toFixed(4)}, ${(s * (1 - k)).toFixed(4)})`;
  });

  // Glide icon to lockup left
  tl.fromTo(wrap, { x: [0, WRAP_DX], y: [0, WRAP_DY], scale: [1, LOCK] }, T.glide[0], T.glide[1], inOutQuart);

  // Monoline "wiggle" stroke writing + specular sweep
  tl.set(lettersGlow, { opacity: 0 }, 0);
  tl.to(lettersGlow, { opacity: 0.62 }, SEQ[0].t0, SEQ[0].t0 + 0.12, outCubic);
  tl.to(lettersGlow, { opacity: 0 }, SEQ_END, SEQ_END + 0.55, inOutQuad);

  const [sw0, sw1] = T.sweep;
  tl.set(shineLetters, { opacity: 0 }, 0);
  tl.to(shineLetters, { opacity: 0.95 }, sw0, sw0 + 0.14, outCubic);
  tl.to(shineLetters, { opacity: 0 }, sw1 - 0.16, sw1, inQuad);
  tl.custom(sweepBand, (t) => {
    const p = inOutCubic(clamp01((t - sw0) / (sw1 - sw0)));
    sweepBand.setAttribute('x', lerp(-250, WORDMARK_VB_W + 130, p).toFixed(1));
  });

  tl.set(dot, { scale: 0 }, 0);
  for (const s of SEQ) {
    if (s.id === 'i-dot') {
      tl.fromTo(dot, { scale: [0, 1] }, s.t0, s.t1 + 0.06, outBack(2.6));
      continue;
    }
    const path = strokeEls.find((p) => p.dataset.id === s.id);
    if (!path) continue;
    tl.set(path, { opacity: 0 }, 0);
    tl.to(path, { opacity: 1 }, s.t0, s.t0 + 0.05, outCubic);
    tl.fromTo(path, { dash: [1, 0] }, s.t0 + 0.02, s.t1, s.ease);
  }

  // Tagline words
  words.forEach((w, i) => {
    const t0 = T.tagline + i * 0.07;
    tl.fromTo(w, { y: ['130%', '0%'], opacity: [0, 1], blur: [8, 0] }, t0, t0 + 0.68, outExpo);
  });

  // Byline
  tl.fromTo(byText, { opacity: [0, 1], letterSpacing: [0.66, 0.34] }, T.byline, T.byline + 0.62, outExpo);
  tl.custom(byText, (t) => {
    const p = outExpo(clamp01((t - T.byline) / 0.62));
    byText.style.paddingLeft = `${lerp(0.66, 0.34, p).toFixed(3)}em`;
  });
  for (const rule of rules) {
    tl.fromTo(rule, { scaleX: [0, 1], opacity: [0, 1] }, T.byline + 0.08, T.byline + 0.74, outExpo);
  }

  // Dock target geometry relative to real workspace topbar brand pill
  let dockTarget = { dx: 0, dy: 0, scale: 0.09, isLight: false };
  const measureDockTarget = () => {
    const isLight = document.documentElement.getAttribute('data-theme') === 'light';
    const stageRect = stage.getBoundingClientRect();
    const s = stageRect.width > 10 ? stageRect.width / 1920 : stageScale || 1;
    const stageX0 = stageRect.left;
    const stageY0 = stageRect.top;

    const targetEl = document.querySelector('#tb-leading-slot [data-brand-lockup]');
    let tr = null;
    if (targetEl) {
      const r = targetEl.getBoundingClientRect();
      if (r.width > 8 && r.height > 4) tr = r;
    }
    if (!tr) {
      tr = { left: 21, top: 11.5, width: 51.5, height: 19 };
    }

    const scale = tr.width / (LETTERS_WIDTH_PX * s);
    const dx = (tr.left - stageX0) / s - LETTERS_START_X * scale;
    const dy = (tr.top - stageY0) / s - TILE_TOP * scale;
    dockTarget = { dx, dy, scale, isLight };
  };

  let raf = 0;
  let closed = false;
  let opening = false;
  let handoffDone = false;
  let openStartedAt = 0;
  let displayPct = 0.08;
  let lastLabelRendered = '';
  let lastGlyphRendered = '';

  const swallowKeyDown = (e) => {
    if (closed) return;
    e.preventDefault();
    e.stopPropagation();
  };

  const onResize = () => {
    fitStage();
    refreshPromptMetrics();
    if (opening) measureDockTarget();
  };

  const cleanup = () => {
    if (raf) cancelAnimationFrame(raf);
    window.removeEventListener('resize', onResize);
    window.removeEventListener('keydown', swallowKeyDown, true);
  };

  const dismiss = ({ immediate = false } = {}) => {
    if (closed) return;
    closed = true;
    cleanup();
    tl.clear();
    if (activeStopFn === dismiss) activeStopFn = null;
    document.body.classList.remove('wiggle-splash-revealing', 'wiggle-splash-handoff');
    window.__wiggleSplashActive = false;
    mount.remove();
    if (!immediate) {
      try {
        window.ipc?.postMessage?.(JSON.stringify({ type: 'splash_done' }));
      } catch {}
      window.dispatchEvent(new CustomEvent('wiggle-splash-done'));
    }
  };

  const updateBootReadout = (t) => {
    const labelText = bootState.ready
      ? bootState.label || 'workspace ready'
      : bootState.label || 'starting wiggle engine · loading skills & mcp';
    if (lastLabelRendered !== labelText) {
      lastLabelRendered = labelText;
      bootLabel.textContent = labelText;
    }
    const glyphKind = bootState.ready ? 'ok' : 'run';
    if (lastGlyphRendered !== glyphKind) {
      lastGlyphRendered = glyphKind;
      bootGlyph.textContent = bootState.ready ? '✓' : '›';
      bootGlyph.style.color = bootState.ready ? '#8be9b4' : VOLT;
    }
    const targetPct = bootState.ready
      ? 1
      : clamp01(Math.max((t / T.hold) * 0.78, bootState.progress / 100));
    displayPct = lerp(displayPct, targetPct, bootState.ready ? 0.18 : 0.08);
    bootFill.style.width = `${(clamp01(displayPct) * 100).toFixed(2)}%`;
    if (!opening) {
      const fadeIn = outCubic(clamp01((t - 0.35) / 0.55));
      bootWrap.style.opacity = fadeIn.toFixed(4);
    }
  };

  const beginOpenTransition = (now) => {
    if (opening) return;
    opening = true;
    // Measure final resting brand lockup BEFORE adding reveal animations
    measureDockTarget();
    openStartedAt = now;
    document.body.classList.add('wiggle-splash-revealing');
    window.dispatchEvent(new CustomEvent('wiggle-splash-open-start'));
  };

  const renderOpenFrame = (p) => {
    // 1. Lift & blur out tagline, byline, caret, pen glow, bottom boot whisper
    const textOut = inCubic(clamp01(p / 0.28));
    tagline.style.opacity = (1 - textOut).toFixed(4);
    tagline.style.transform = `translate3d(0, ${(-14 * textOut).toFixed(2)}px, 0)`;
    tagline.style.filter = textOut > 0.01 ? `blur(${(7 * textOut).toFixed(2)}px)` : 'none';

    const byOut = inCubic(clamp01((p - 0.03) / 0.28));
    byline.style.opacity = (1 - byOut).toFixed(4);
    byline.style.transform = `translate3d(0, ${(-14 * byOut).toFixed(2)}px, 0)`;
    byline.style.filter = byOut > 0.01 ? `blur(${(7 * byOut).toFixed(2)}px)` : 'none';

    const bootOut = inCubic(clamp01(p / 0.24));
    bootWrap.style.opacity = (1 - bootOut).toFixed(4);
    bootWrap.style.transform = `translate3d(-50%, ${(8 * bootOut).toFixed(2)}px, 0)`;
    bootWrap.style.filter = bootOut > 0.01 ? `blur(${(5 * bootOut).toFixed(2)}px)` : 'none';

    const caretOut = 1 - clamp01(p / 0.22);
    caret.style.opacity = caretOut.toFixed(3);
    penGlow.style.opacity = (0.3 * caretOut).toFixed(3);

    // 2. Smoothly dissolve the splash obsidian canvas to reveal the blending real workspace beneath
    const bgFade = inOutCubic(clamp01((p - 0.10) / 0.76));
    backdrop.style.opacity = (1 - bgFade).toFixed(4);

    // 3. Shrink and glide [icon] wiggle lockup cleanly onto the live topbar pill lockup
    const flightP = inOutQuart(clamp01((p - 0.02) / 0.84));
    const dx = lerp(0, dockTarget.dx, flightP);
    const dy = lerp(0, dockTarget.dy, flightP);
    const sc = lerp(1, dockTarget.scale, flightP);
    lockup.style.transform = `translate3d(${dx.toFixed(2)}px, ${dy.toFixed(2)}px, 0) scale(${sc.toFixed(5)})`;

    const iconFade = inCubic(clamp01((p - 0.35) / 0.35));
    wrap.style.opacity = (1 - iconFade).toFixed(4);

    if (dockTarget.isLight) {
      const cP = inOutCubic(clamp01((flightP - 0.50) / 0.50));
      const r = Math.round(lerp(239, 16, cP));
      const g = Math.round(lerp(241, 18, cP));
      const b = Math.round(lerp(247, 24, cP));
      const inkNow = `rgb(${r}, ${g}, ${b})`;
      wmStrokes.setAttribute('stroke', inkNow);
      dot.setAttribute('fill', inkNow);
    }

    // 4. Seamless handoff once the shrunk lockup sits pixel-congruently over the topbar button
    if (!handoffDone && p >= 0.88) {
      handoffDone = true;
      document.body.classList.add('wiggle-splash-handoff');
      mount.classList.add('is-handoff');
    }
  };

  activeStopFn = dismiss;
  window.addEventListener('resize', onResize);
  window.addEventListener('keydown', swallowKeyDown, true);

  const reducedMotion = Boolean(
    window.matchMedia && window.matchMedia('(prefers-reduced-motion: reduce)').matches,
  );

  const leadIn = replay ? LEAD_IN_REPLAY : LEAD_IN_BOOT;
  const curtainFadeStart = Math.max(0, leadIn - CURTAIN_FADE_LEAD);
  const curtainFadeEnd = leadIn + CURTAIN_FADE_TAIL;
  const updateCurtain = (elapsed) => {
    if (!curtain) return;
    if (elapsed <= curtainFadeStart) {
      curtain.style.opacity = '1';
      return;
    }
    if (elapsed >= curtainFadeEnd) {
      curtain.style.opacity = '0';
      return;
    }
    const p = inOutSine(clamp01((elapsed - curtainFadeStart) / (curtainFadeEnd - curtainFadeStart)));
    curtain.style.opacity = (1 - p).toFixed(4);
  };

  if (reducedMotion) {
    if (curtain) curtain.style.opacity = '0';
    tl.render(T.hold, T.hold);
    updateBootReadout(T.hold);
    if (!replay) {
      try {
        window.ipc?.postMessage?.(JSON.stringify({ type: 'splash_ready' }));
      } catch {}
    }
    const startRed = performance.now();
    const waitReduced = (now) => {
      if (closed) return;
      const el = (now - startRed) / 1000;
      updateBootReadout(Math.min(T.hold, el));
      if (!opening && bootState.ready && el >= 0.9) {
        beginOpenTransition(now);
      }
      if (opening) {
        const p = clamp01(((now - openStartedAt) / 1000) / 0.42);
        renderOpenFrame(p);
        if (p >= 1) {
          dismiss({ immediate: false });
          return;
        }
      }
      raf = requestAnimationFrame(waitReduced);
    };
    raf = requestAnimationFrame(waitReduced);
    return dismiss;
  }

  tl.render(0, 0);
  updateCurtain(0);
  let startWall = 0;

  const tick = (now) => {
    if (closed) return;
    if (!startWall) startWall = now;
    const elapsed = (now - startWall) / 1000;

    if (!opening) {
      updateCurtain(elapsed);
      const introElapsed = Math.max(0, elapsed - leadIn);
      const introT = Math.min(introElapsed, T.hold);
      tl.render(introT, introElapsed);
      updateBootReadout(introElapsed);
      if (introElapsed >= T.hold && bootState.ready) {
        if (curtain) curtain.style.opacity = '0';
        beginOpenTransition(now);
      }
    } else {
      const openP = clamp01(((now - openStartedAt) / 1000) / OPEN_DUR);
      renderOpenFrame(openP);
      if (openP >= 1) {
        dismiss({ immediate: false });
        return;
      }
    }

    raf = requestAnimationFrame(tick);
  };

  if (replay) {
    raf = requestAnimationFrame(tick);
  } else {
    // Wait until Chromium commits the #121212 curtain, reveal the maximized native window,
    // then start the 0.7s lead-in so every splash frame plays on the visible full screen.
    raf = requestAnimationFrame(() => {
      if (closed) return;
      try {
        window.ipc?.postMessage?.(JSON.stringify({ type: 'splash_ready' }));
      } catch {}
      raf = requestAnimationFrame((now) => {
        if (closed) return;
        startWall = now;
        raf = requestAnimationFrame(tick);
      });
    });
  }
  return dismiss;
}

window.__wigglePlaySplash = playSplash;

// Boot immediately at initial page evaluation so first paint starts cleanly at t = 0
let _skipSplashOnBoot = false;
try {
  _skipSplashOnBoot = window.localStorage?.getItem('wiggle.showSplashScreen') === '0';
} catch {}
if (_skipSplashOnBoot) {
  document.getElementById('wiggle-splash')?.remove();
  window.__wiggleSplashActive = false;
  try {
    window.ipc?.postMessage?.(JSON.stringify({ type: 'splash_ready' }));
    window.ipc?.postMessage?.(JSON.stringify({ type: 'splash_done' }));
  } catch {}
} else {
  playSplash({ replay: false });
}
