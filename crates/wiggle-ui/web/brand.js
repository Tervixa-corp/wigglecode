// Vector trace of the Wiggle app icon & monoline "wiggle" wordmark (single source
// of truth shared by the startup splash choreography and the topbar brand lockup).

export const TILE = { x: 15.33, y: 15.33, size: 225.34, r: 55.3 };
export const W_STROKE = 24.6;
export const INK = '#EFF1F7';
export const VOLT = '#C9F56B';
export const VOLT_RGB = [201, 245, 107];

export const W_PTS = [
  [61.73, 87.36],
  [93.69, 171.72],
  [128.22, 107.84],
  [162.81, 171.72],
  [194.79, 87.36],
];

function makePoly(pts) {
  const cum = [0];
  for (let i = 1; i < pts.length; i += 1) {
    cum.push(cum[i - 1] + Math.hypot(pts[i][0] - pts[i - 1][0], pts[i][1] - pts[i - 1][1]));
  }
  return { pts, cum, length: cum[cum.length - 1] };
}

export function pointAt(poly, frac) {
  const d = Math.max(0, Math.min(1, frac)) * poly.length;
  const { pts, cum } = poly;
  let i = 1;
  while (i < cum.length - 1 && cum[i] < d) i += 1;
  const seg = cum[i] - cum[i - 1] || 1;
  const u = (d - cum[i - 1]) / seg;
  return [pts[i - 1][0] + (pts[i][0] - pts[i - 1][0]) * u, pts[i - 1][1] + (pts[i][1] - pts[i - 1][1]) * u];
}

function resample(pts, n) {
  const poly = makePoly(pts);
  const out = [];
  for (let i = 0; i <= n; i += 1) out.push(pointAt(poly, i / n));
  return out;
}

function arcPts(cx, cy, r, a0, a1, n) {
  const out = [];
  for (let i = 0; i <= n; i += 1) {
    const a = ((a0 + ((a1 - a0) * i) / n) * Math.PI) / 180;
    out.push([cx + r * Math.cos(a), cy + r * Math.sin(a)]);
  }
  return out;
}

function cubic(p0, c1, c2, p1, n) {
  const out = [];
  for (let i = 0; i <= n; i += 1) {
    const t = i / n;
    const m = 1 - t;
    const a = m * m * m;
    const b = 3 * m * m * t;
    const c = 3 * m * t * t;
    const d = t * t * t;
    out.push([a * p0[0] + b * c1[0] + c * c2[0] + d * p1[0], a * p0[1] + b * c1[1] + c * c2[1] + d * p1[1]]);
  }
  return out;
}

function line(a, b) {
  return [a, b];
}

function join(...parts) {
  const out = [];
  for (const part of parts) {
    for (const p of part) {
      const last = out[out.length - 1];
      if (last && Math.hypot(last[0] - p[0], last[1] - p[1]) < 1e-6) continue;
      out.push(p);
    }
  }
  return out;
}

export function pathD(pts) {
  let d = '';
  for (let i = 0; i < pts.length; i += 1) {
    d += (i === 0 ? 'M' : 'L') + pts[i][0].toFixed(2) + ' ' + pts[i][1].toFixed(2);
  }
  return d;
}

export const W_D = pathD(W_PTS);
export const W_POLY = makePoly(W_PTS);

const S = W_STROKE;
// Letter x-height band is relative to the icon tile, matching the W inside it
const YT = W_PTS[0][1] - TILE.y;
const YB = W_PTS[1][1] - TILE.y;
const R = (YB - YT) / 2;
const CY = (YT + YB) / 2;

const GAP_TILE = 34;
const GAP_WI = 24;
const GAP_STEM = 20;
const GAP_ROUND = 18;

// Monoline "w" letter placed right after the icon tile
export const W_LETTER_X0 = TILE.size + GAP_TILE + S / 2;
const W_DX = W_LETTER_X0 - W_PTS[0][0];
const W_LETTER_PTS = W_PTS.map(([x, y]) => [x + W_DX, y - TILE.y]);
const W_LETTER_W = W_PTS[W_PTS.length - 1][0] - W_PTS[0][0];

const XI = W_LETTER_X0 + W_LETTER_W + GAP_WI + S / 2;
const G1 = XI + S / 2 + GAP_STEM + S / 2 + R;
const G2 = G1 + R + S / 2 + GAP_ROUND + S / 2 + R;
const LX = G2 + R + S / 2 + GAP_STEM + S / 2;
const EC = LX + S / 2 + GAP_STEM + S / 2 + R;
const YH = YB + 2;
const ASC = 46;

export const XH = { top: YT, base: YB, cy: CY, r: R };
export const DOT = { x: XI, y: YT - S / 2 - 13 - 13.8, r: 13.8 };
export const WORDMARK_W = EC + R + S / 2;
export const WORDMARK_LETTERS_W = WORDMARK_W - W_LETTER_X0;
// Width of the SVG canvas that holds every wordmark letter (used as viewBox width)
export const WORDMARK_VB_W = Math.ceil(WORDMARK_W + 24);

const bowl = (c) => arcPts(c, CY, R, -50, -360, 64);
const stemHook = (c) => join(line([c + R, YT], [c + R, YH]), arcPts(c, YH, R, 0, 146, 40));

export const LETTER_STROKES = [
  { id: 'w', pts: W_LETTER_PTS },
  { id: 'i-stem', pts: line([XI, YT], [XI, YB]) },
  { id: 'g1-bowl', pts: bowl(G1) },
  { id: 'g1-stem', pts: stemHook(G1) },
  { id: 'g2-bowl', pts: bowl(G2) },
  { id: 'g2-stem', pts: stemHook(G2) },
  { id: 'l-stem', pts: line([LX, YT - ASC], [LX, YB]) },
  { id: 'e-bar', pts: line([EC - R, CY], [EC + R, CY]) },
  { id: 'e-arc', pts: arcPts(EC, CY, R, 0, -318, 64) },
].map((s) => ({ ...s, d: pathD(s.pts), poly: makePoly(s.pts) }));

const tb = (u, v) => [TILE.x + u * TILE.size, TILE.y + v * TILE.size];

const BRACE_SEGS = [
  cubic(tb(0.29, 0.12), tb(0.17, 0.12), tb(0.095, 0.155), tb(0.095, 0.25), 24),
  line(tb(0.095, 0.25), tb(0.095, 0.4)),
  cubic(tb(0.095, 0.4), tb(0.095, 0.46), tb(0.065, 0.5), tb(0.012, 0.5), 16),
  cubic(tb(0.012, 0.5), tb(0.065, 0.5), tb(0.095, 0.54), tb(0.095, 0.6), 16),
  line(tb(0.095, 0.6), tb(0.095, 0.75)),
  cubic(tb(0.095, 0.75), tb(0.095, 0.845), tb(0.17, 0.88), tb(0.29, 0.88), 24),
];

const RIM_INSET = 3.2;
const os = TILE.size - 2 * RIM_INSET;
const ot = (u, v) => [TILE.x + RIM_INSET + u * os, TILE.y + RIM_INSET + v * os];
const orr = (TILE.r - RIM_INSET) / os;

const OUTLINE_SEGS = [
  join(line(ot(0.5, 0), ot(orr, 0)), arcPts(TILE.x + TILE.r, TILE.y + TILE.r, TILE.r - RIM_INSET, -90, -180, 24)),
  line(ot(0, orr), ot(0, 0.4)),
  line(ot(0, 0.4), ot(0, 0.5)),
  line(ot(0, 0.5), ot(0, 0.6)),
  line(ot(0, 0.6), ot(0, 1 - orr)),
  join(arcPts(TILE.x + TILE.r, TILE.y + TILE.size - TILE.r, TILE.r - RIM_INSET, 180, 90, 24), line(ot(orr, 1), ot(0.5, 1))),
];

const SEG_N = [22, 6, 8, 8, 6, 22];
const MORPH_N = SEG_N.reduce((a, b) => a + b, 0);
export const BRACE_L = join(...BRACE_SEGS.map((seg, i) => resample(seg, SEG_N[i])));
export const OUTLINE_L = join(...OUTLINE_SEGS.map((seg, i) => resample(seg, SEG_N[i])));

const mirror = (pts) => pts.map(([x, y]) => [2 * TILE.x + TILE.size - x, y]);
export const BRACE_R = mirror(BRACE_L);
export const OUTLINE_R = mirror(OUTLINE_L);

export const BRACE_W = 4.96;

const half = MORPH_N / 2;
export const BRACE_HALVES = [BRACE_L, BRACE_R].flatMap((pts) => [
  pathD(pts.slice(0, half + 1).reverse()),
  pathD(pts.slice(half)),
]);

export function morphPts(a, b, p) {
  const out = new Array(a.length);
  for (let i = 0; i < a.length; i += 1) {
    out[i] = [a[i][0] + (b[i][0] - a[i][0]) * p, a[i][1] + (b[i][1] - a[i][1]) * p];
  }
  return out;
}
