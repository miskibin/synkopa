// An open concert grand seen from above the player, drawn on a 2D canvas: the parts that stand
// still once into a layer (`drawGrand`), then every frame the strings, dampers and keys that move
// (`drawMotion`). Lengths are centimetres: x from the bass side, y from the keyboard to the tail,
// z up. No DOM and no state here: the panel (views/GrandPianoView.tsx) feeds it.

export const LOW_KEY = 21, HIGH_KEY = 108, STRINGS = 88;
type G = CanvasRenderingContext2D;
type P2 = [number, number];
type Project = (x: number, y: number, z: number) => P2;

const isBlack = (key: number) => [1, 3, 6, 8, 10].includes(key % 12);
const clamp01 = (x: number) => (x < 0 ? 0 : x > 1 ? 1 : x);
const mix = (a: number, b: number, t: number) => a + (b - a) * t;

/** Height of the case's top edge, the strings, the plate and the soundboard. */
const RIM = 19, STRING_Z = 9, PLATE_Z = 7, BOARD_Z = 1;
/** Where the keys, the fallboard, the tuning pins and the strings begin. */
const KEY_Y0 = 2, KEY_Y1 = 17, WEB_Y = 22, PIN_Y = 27, STRING_Y = 47;
const KEY_X0 = 13.9, WHITE_W = 122.2 / 52;

/** The case from above; `d` centimetres inside its outer edge. */
function outline(d: number, from: number): P2[] {
  const seg = (a: P2, b: P2, c: P2, e: P2, n: number): P2[] => Array.from({ length: n }, (_, i) => {
    const t = (i + 1) / n, u = 1 - t;
    return [0, 1].map(k => u * u * u * a[k] + 3 * u * u * t * b[k] + 3 * u * t * t * c[k] + t * t * t * e[k]) as P2;
  });
  const side: P2[] = [
    [150, 0], [150, 78],
    ...seg([150, 78], [150, 128], [112, 142], [98, 186], 26),
    ...seg([98, 186], [86, 226], [82, 272], [44, 273], 26),
    ...seg([44, 273], [14, 274], [0, 262], [0, 236], 16),
    [0, 0],
  ];
  const n = side.length;
  const inner = side.map((p, i): P2 => {
    const a = side[Math.max(0, i - 1)], b = side[Math.min(n - 1, i + 1)];
    const l = Math.hypot(b[0] - a[0], b[1] - a[1]) || 1;
    return [p[0] - ((b[1] - a[1]) / l) * d, p[1] + ((b[0] - a[0]) / l) * d];
  });
  inner[0] = [150 - d, from]; inner[1] = [150 - d, 78]; inner[n - 1] = [d, from];
  return inner;
}

export interface StringLine { key: number; x0: number; y0: number; x1: number; y1: number; bass: boolean; wires: number }
/** The 88 notes' strings: the lowest 20 cross over the others, as in a real overstrung grand. */
export const STRING_LINES: StringLine[] = Array.from({ length: STRINGS }, (_, i) => {
  const key = LOW_KEY + i, bass = i < 20;
  const x0 = 15.5 + (i / 87) * 119 + (bass ? -1 : i < 40 ? 0.6 : i < 64 ? 1.4 : 2.2);
  const free = 62 * Math.pow(2, ((60 - key) / 12) * 0.93);
  const len = bass ? mix(198, 162, i / 19) : free / Math.pow(1 + Math.pow(free / 172, 5), 0.2);
  const lean = bass ? 0.175 : -0.2 * clamp01((92 - key) / 50);
  return { key, x0, y0: STRING_Y, x1: x0 + len * Math.sin(lean), y1: STRING_Y + len * Math.cos(lean), bass, wires: i < 8 ? 1 : i < 20 ? 2 : 3 };
});
const zOf = (s: StringLine) => (s.bass ? STRING_Z + 2.5 : STRING_Z);

export interface KeyBox { key: number; black: boolean; x0: number; x1: number; y0: number }
export const KEY_BOXES: KeyBox[] = (() => {
  let white = 0;
  return Array.from({ length: STRINGS }, (_, i) => {
    const key = LOW_KEY + i, black = isBlack(key);
    if (black) {
      const c = KEY_X0 + white * WHITE_W + ({ 1: -0.25, 3: 0.25, 6: -0.3, 8: 0, 10: 0.3 } as Record<number, number>)[key % 12];
      return { key, black, x0: c - 0.62, x1: c + 0.62, y0: KEY_Y0 + 5.2 };
    }
    const x0 = KEY_X0 + white++ * WHITE_W;
    return { key, black, x0, x1: x0 + WHITE_W, y0: KEY_Y0 };
  });
})();

export interface Scene { W: number; H: number; p: Project; mirror: Project; lidAngle: number; lid: P2[]; px: number }

/** How the piano stands in a `W` × `H` picture. `lid` 0..1, `high` 0..1: how far above the player the eye is. */
export function scene(W: number, H: number, lid: number, high = 0.5, pad = 10): Scene {
  const eye = [75, mix(-175, 20, high), mix(190, 420, high)], at = [75, mix(95, 128, high), 0];
  const f = [0, at[1] - eye[1], at[2] - eye[2]], fl = Math.hypot(f[1], f[2]);
  const fy = f[1] / fl, fz = f[2] / fl;
  const raw = (x: number, y: number, z: number): P2 => {
    const dy = y - eye[1], dz = z - eye[2], depth = dy * fy + dz * fz;
    return [(x - eye[0]) / depth, (dy * fz - dz * fy) / depth];
  };
  const a = mix(0.62, 1.86, clamp01(lid)), c = Math.cos(a), s = Math.sin(a), full = [Math.cos(1.86), Math.sin(1.86)];
  const top = outline(0, 0);
  const lidEdge = top.filter(q => q[1] >= 52).concat([[0, 52]]);
  lidEdge.unshift([150, 52]);
  // the frame is that of the open lid, so turning the knob does not move the piano; a wide picture
  // lets the lid run out of it at the top
  const body = top.flatMap(q => [raw(q[0], q[1], RIM), raw(q[0], q[1], q[1] ? -12 : -6)]), ceiling = Math.min(...body.map(q => q[1])) - (W > H ? 0.06 : 9);
  const all = [...body, ...lidEdge.map(q => raw(q[0] * full[0], q[1], RIM + q[0] * full[1])).map((q): P2 => [q[0], Math.max(q[1], ceiling)])];
  const lo = [0, 1].map(k => Math.min(...all.map(q => q[k]))), hi = [0, 1].map(k => Math.max(...all.map(q => q[k])));
  const px = Math.min((W - 2 * pad) / (hi[0] - lo[0]), (H - 2 * pad) / (hi[1] - lo[1]));
  const ox = W / 2 - (px * (lo[0] + hi[0])) / 2, oy = H / 2 - (px * (lo[1] + hi[1])) / 2;
  const p: Project = (x, y, z) => { const q = raw(x, y, z); return [q[0] * px + ox, q[1] * px + oy]; };
  return {
    W, H, p, lidAngle: a, px: px / fl,
    // what the lid's polished underside shows
    mirror: (x, y, z) => { const h = z - RIM, d = 2 * (x * c + h * s); return p(d * c - x, y, RIM + d * s - h); },
    lid: lidEdge.map(q => p(q[0] * c, q[1], RIM + q[0] * s)),
  };
}

function path(g: G, pts: P2[], close = true) {
  g.beginPath();
  pts.forEach((q, i) => (i ? g.lineTo(q[0], q[1]) : g.moveTo(q[0], q[1])));
  if (close) g.closePath();
}
const at = (p: Project, pts: P2[], z: number) => pts.map(q => p(q[0], q[1], z));
function fade(g: G, a: P2, b: P2, stops: [number, string][]) {
  const l = g.createLinearGradient(a[0], a[1], b[0], b[1]);
  for (const [o, c] of stops) l.addColorStop(o, c);
  return l;
}

const STRUTS: [number, number, number, number][] = [[43.5, 40, 75, 222], [77, 40, 86, 206], [98, 40, 99, 166], [119, 40, 121, 128]];

/** Its materials as pictures (`views/GrandPianoView.tsx`), null while they load: then the plain colours show. */
export type GrandArt = Record<'spruce' | 'casting' | 'lacquer' | 'sheens', CanvasImageSource | null>;

/** A material over the box its outline fills; the caller clips. */
function lay(g: G, im: CanvasImageSource, pts: P2[]) {
  const x = pts.map(q => q[0]), y = pts.map(q => q[1]), x0 = Math.min(...x), y0 = Math.min(...y);
  g.drawImage(im, x0, y0, Math.max(...x) - x0, Math.max(...y) - y0);
}

function drawInside(g: G, s: Scene, p: Project, art: GrandArt) {
  const u = s.px;
  const board = outline(5, WEB_Y), wall = outline(3.2, WEB_Y);
  g.save();
  path(g, at(p, wall, RIM));
  g.fillStyle = fade(g, p(0, 40, RIM), p(150, 200, RIM), [[0, '#2a1409'], [0.5, '#6b3516'], [1, '#3a1c0c']]);
  g.fill();
  g.clip();

  // the soundboard: spruce, its grain running along the long bridge
  path(g, at(p, board, BOARD_Z));
  g.save();
  g.fillStyle = fade(g, p(20, 60, 0), p(110, 250, 0), [[0, '#b9813f'], [0.45, '#dca65c'], [1, '#a86f33']]);
  g.fill();
  g.clip();
  if (art.spruce) lay(g, art.spruce, at(p, board, BOARD_Z));
  else for (let i = -40; i < 130; i++) {
    const wob = Math.sin(i * 12.9898) * 43758.5453, r = wob - Math.floor(wob);
    const a = p(i * 2.2 + 70, 30, BOARD_Z), b = p(i * 2.2 - 40, 280, BOARD_Z);
    g.strokeStyle = r > 0.5 ? `rgba(255,226,170,${0.05 + r * 0.09})` : `rgba(80,40,10,${0.05 + r * 0.16})`;
    g.lineWidth = Math.max(0.5, u * (0.3 + r * 0.7));
    g.beginPath(); g.moveTo(a[0], a[1]); g.lineTo(b[0], b[1]); g.stroke();
  }
  g.restore();
  // the case's shadow on it
  g.save();
  path(g, at(p, board, BOARD_Z));
  g.clip();
  g.shadowColor = 'rgba(20,8,0,.85)'; g.shadowBlur = u * 9; g.lineWidth = u * 4; g.strokeStyle = 'rgba(30,14,4,.8)';
  path(g, at(p, board, BOARD_Z)); g.stroke();
  g.restore();

  // bridges
  const bridge = (pts: P2[]) => {
    g.lineJoin = g.lineCap = 'round';
    for (const [z, w, c, blur] of [[BOARD_Z, 4.4, '#4a260c', 6], [BOARD_Z + 4, 3.2, '#8a5423', 0], [BOARD_Z + 5, 1.5, '#c98f4e', 0]] as const) {
      g.save();
      g.shadowColor = 'rgba(20,8,0,.7)'; g.shadowBlur = blur * u * 0.7;
      g.strokeStyle = c; g.lineWidth = w * u;
      path(g, at(p, pts, z), false); g.stroke();
      g.restore();
    }
  };
  bridge(STRING_LINES.filter(q => !q.bass).map((q): P2 => [q.x1, q.y1]));
  bridge(STRING_LINES.filter(q => q.bass).map((q): P2 => [q.x1, q.y1]));

  // the cast-iron plate: its rim, the web over the pin block and the struts
  const gold = () => fade(g, p(0, 30, PLATE_Z), p(140, 230, PLATE_Z), [[0, '#8c6420'], [0.22, '#e3bd68'], [0.42, '#b98a35'], [0.62, '#f0d28a'], [0.82, '#a87a2b'], [1, '#6f4c16']]);
  g.save();
  g.shadowColor = 'rgba(15,6,0,.75)'; g.shadowBlur = u * 5; g.shadowOffsetX = u * 1.2; g.shadowOffsetY = u * 1.6;
  g.fillStyle = gold();
  const strut = (x0: number, y0: number, x1: number, y1: number) => [p(x0 - 1.5, y0, PLATE_Z + 3), p(x0 + 1.5, y0, PLATE_Z + 3), p(x1 + 1.3, y1, PLATE_Z + 3), p(x1 - 1.3, y1, PLATE_Z + 3)];
  const o = at(p, outline(5, WEB_Y), PLATE_Z), h = at(p, outline(9.5, STRING_Y + 5), PLATE_Z);
  path(g, o);
  h.reverse().forEach((q, i) => (i ? g.lineTo(q[0], q[1]) : g.moveTo(q[0], q[1])));
  g.closePath();
  g.fill('evenodd');
  for (const [x0, y0, x1, y1] of STRUTS) {
    path(g, strut(x0, y0, x1, y1));
    g.fill();
  }
  g.restore();
  if (art.casting) {
    const metal = art.casting;
    g.save(); g.globalAlpha = 0.6;
    path(g, o); h.forEach((q, i) => (i ? g.lineTo(q[0], q[1]) : g.moveTo(q[0], q[1]))); g.closePath();
    g.clip('evenodd'); lay(g, metal, o); g.restore();
    for (const [x0, y0, x1, y1] of STRUTS) { g.save(); g.globalAlpha = 0.6; path(g, strut(x0, y0, x1, y1)); g.clip(); lay(g, metal, o); g.restore(); }
  }
  g.lineWidth = Math.max(0.6, u * 0.35);
  g.strokeStyle = 'rgba(255,240,196,.75)';
  path(g, h); g.stroke();
  for (const [x0, y0, x1, y1] of STRUTS) { path(g, [p(x0 - 1.1, y0, PLATE_Z + 3), p(x1 - 0.9, y1, PLATE_Z + 3)], false); g.stroke(); }
  // round openings along the bent side
  for (const i of [6, 11, 16, 21, 34, 39, 44, 49]) {
    const q = outline(7.3, WEB_Y)[i]; if (!q) continue;
    const c = p(q[0], q[1], PLATE_Z), e = p(q[0] + 1.25, q[1], PLATE_Z), r = Math.abs(e[0] - c[0]);
    g.beginPath(); g.ellipse(c[0], c[1], r, r * 0.8, 0, 0, 7); g.fillStyle = '#3b1f0a'; g.fill(); g.stroke();
  }

  // tuning pins, the felt under the strings and the bar they start from
  const strip = (y0: number, y1: number, z: number, c: string | CanvasGradient) => { path(g, [p(9, y0, z), p(141, y0, z), p(141, y1, z), p(9, y1, z)]); g.fillStyle = c; g.fill(); };
  strip(STRING_Y - 6, STRING_Y - 3.2, PLATE_Z + 0.5, '#8e1f26');
  strip(STRING_Y - 1.4, STRING_Y, PLATE_Z + 2, fade(g, p(0, STRING_Y - 1.4, 9), p(0, STRING_Y, 9), [[0, '#fbe6ad'], [1, '#7c5a1e']]));
  for (const q of STRING_LINES) for (let w = 0; w < q.wires; w++) {
    const x = q.x0 + (w - (q.wires - 1) / 2) * 0.36, y = PIN_Y + w * 3.4 + (q.key % 2) * 1.6;
    const a = p(x, y, PLATE_Z + 1), b = p(q.x0 + (w - (q.wires - 1) / 2) * 0.3, STRING_Y, zOf(q));
    g.strokeStyle = 'rgba(226,230,236,.4)'; g.lineWidth = Math.max(0.4, u * 0.1);
    g.beginPath(); g.moveTo(a[0], a[1]); g.lineTo(b[0], b[1]); g.stroke();
    g.fillStyle = '#2d2a2a'; g.beginPath(); g.arc(a[0], a[1] + u * 0.2, u * 0.5, 0, 7); g.fill();
    g.fillStyle = '#e8ecf1'; g.beginPath(); g.arc(a[0] - u * 0.1, a[1] - u * 0.1, u * 0.3, 0, 7); g.fill();
  }

  // the strings at rest
  for (const bass of [false, true]) for (const q of STRING_LINES) if (q.bass === bass) for (let w = 0; w < q.wires; w++) {
    const dx = (w - (q.wires - 1) / 2) * (bass ? 0.5 : 0.36), a = p(q.x0 + dx, q.y0, zOf(q)), b = p(q.x1 + dx, q.y1, zOf(q));
    if (bass) {
      g.strokeStyle = 'rgba(20,8,0,.45)'; g.lineWidth = Math.max(0.8, u * 0.5);
      g.beginPath(); g.moveTo(a[0] + u * 0.7, a[1] + u * 0.5); g.lineTo(b[0] + u * 0.7, b[1] + u * 0.5); g.stroke();
    }
    g.strokeStyle = bass ? '#c4753d' : 'rgba(222,228,236,.62)';
    g.lineWidth = bass ? Math.max(0.8, u * mix(0.46, 0.3, (q.key - 21) / 20)) : Math.max(0.45, u * 0.13);
    g.beginPath(); g.moveTo(a[0], a[1]); g.lineTo(b[0], b[1]); g.stroke();
  }
  // stage light: it falls off towards the tail, so that a ringing string is what shines
  g.globalCompositeOperation = 'multiply';
  g.fillStyle = fade(g, p(75, 20, RIM), p(60, 265, RIM), [[0, '#e2d8cc'], [0.3, '#bdb0a4'], [1, '#85797a']]);
  path(g, at(p, wall, RIM)); g.fill();
  g.restore();
}

function keyPath(g: G, p: Project, k: KeyBox, down: number) {
  const z = (k.black ? 3.3 : 2) - down * 1.1, y1 = KEY_Y1 + 1;
  path(g, [p(k.x0, k.y0, z), p(k.x1, k.y0, z), p(k.x1, y1, z), p(k.x0, y1, z)]);
}
function drawKey(g: G, s: Scene, k: KeyBox, down: number, glow: number) {
  const p = s.p, u = s.px, a = p(k.x0, k.y0, 2), b = p(k.x0, KEY_Y1, 2);
  if (k.black) {
    path(g, [p(k.x0 - 0.1, k.y0 - 0.9, 0.6), p(k.x1 + 0.1, k.y0 - 0.9, 0.6), p(k.x1 + 0.1, KEY_Y1 + 1, 1), p(k.x0 - 0.1, KEY_Y1 + 1, 1)]);
    g.fillStyle = '#050506'; g.fill();
    keyPath(g, p, k, down);
    g.fillStyle = fade(g, a, b, [[0, '#4b4d54'], [0.12, '#1d1e22'], [1, '#0d0d10']]);
  } else {
    keyPath(g, p, k, down);
    g.fillStyle = fade(g, a, b, down > 0.3 ? [[0, '#d8d2c4'], [1, '#8f897c']] : [[0, '#fffdf6'], [0.75, '#efe9da'], [1, '#a9a293']]);
  }
  g.fill();
  if (glow > 0) { g.globalAlpha = glow; g.fillStyle = k.black ? '#ff9d3c' : '#ffb14e'; g.fill(); g.globalAlpha = 1; }
  if (!k.black) { g.strokeStyle = 'rgba(40,32,24,.6)'; g.lineWidth = Math.max(0.5, u * 0.14); g.stroke(); }
}

/** Everything that stands still. */
export function drawGrand(g: G, s: Scene, art: GrandArt) {
  const { p, px: u, W, H } = s;
  const stage = g.createRadialGradient(W * 0.52, H * 0.5, 0, W * 0.52, H * 0.5, Math.max(W, H) * 0.7);
  stage.addColorStop(0, '#2b2624'); stage.addColorStop(0.55, '#141214'); stage.addColorStop(1, '#070709');
  g.fillStyle = stage; g.fillRect(0, 0, W, H);

  const rim = outline(0, 0), under = rim.map(q => p(q[0], q[1], q[1] ? -12 : -6));
  g.save();
  g.shadowColor = 'rgba(0,0,0,.9)'; g.shadowBlur = u * 26; g.shadowOffsetY = u * 8;
  path(g, under); g.fillStyle = '#060607'; g.fill();
  g.restore();

  const open = s.lidAngle > 1.5;
  if (open) drawLid(g, s, 1, art);

  // the case
  path(g, under); g.fillStyle = '#0a0a0c'; g.fill();
  path(g, [p(0, 0, -6), p(150, 0, -6), p(150, 0, 8), p(0, 0, 8)]);
  g.fillStyle = fade(g, p(0, 0, 8), p(0, 0, -6), [[0, '#3a3b42'], [0.12, '#15161a'], [1, '#050506']]); g.fill();
  const body = rim.filter(q => q[1] >= WEB_Y - 1).concat([[0, WEB_Y - 2]]);
  body.unshift([150, WEB_Y - 2]);
  path(g, at(p, body, RIM));
  g.fillStyle = fade(g, p(0, 20, RIM), p(150, 260, RIM), [[0, '#34353c'], [0.25, '#0d0d10'], [0.55, '#25262c'], [1, '#08080a']]); g.fill();
  g.lineWidth = Math.max(0.7, u * 0.3); g.strokeStyle = 'rgba(210,218,235,.4)'; g.stroke();

  drawInside(g, s, p, art);
  path(g, at(p, outline(3.2, WEB_Y), RIM)); g.lineWidth = Math.max(0.6, u * 0.25); g.strokeStyle = 'rgba(255,214,160,.28)'; g.stroke();

  // keyboard: bed, arms, fallboard with the name, keys
  path(g, [p(0, 0, 3), p(150, 0, 3), p(150, WEB_Y, 3), p(0, WEB_Y, 3)]); g.fillStyle = '#0c0c0e'; g.fill();
  for (const [x0, x1] of [[0, KEY_X0 - 0.6], [KEY_X0 + 122.8, 150]]) {
    path(g, [p(x0, 0, 8), p(x1, 0, 8), p(x1, WEB_Y - 2, RIM), p(x0, WEB_Y - 2, RIM)]);
    g.fillStyle = fade(g, p(x0, 0, 8), p(x1, WEB_Y, 12), [[0, '#3b3c44'], [0.3, '#141519'], [1, '#0a0a0c']]); g.fill();
    g.strokeStyle = 'rgba(210,218,235,.22)'; g.stroke();
  }
  for (const black of [false, true]) for (const k of KEY_BOXES) if (k.black === black) drawKey(g, s, k, 0, 0);
  path(g, [p(KEY_X0 - 0.6, KEY_Y1 + 0.4, 2), p(KEY_X0 + 122.8, KEY_Y1 + 0.4, 2), p(KEY_X0 + 122.8, KEY_Y1 + 1.2, 2.4), p(KEY_X0 - 0.6, KEY_Y1 + 1.2, 2.4)]);
  g.fillStyle = '#9c2430'; g.fill();
  const fall: P2[] = [p(KEY_X0 - 0.6, KEY_Y1 + 1, 3), p(KEY_X0 + 122.8, KEY_Y1 + 1, 3), p(KEY_X0 + 122.8, WEB_Y, RIM - 1), p(KEY_X0 - 0.6, WEB_Y, RIM - 1)];
  path(g, fall);
  g.fillStyle = fade(g, fall[0], fall[3], [[0, '#050506'], [0.55, '#1b1c21'], [0.9, '#43454e'], [1, '#17181c']]); g.fill();
  if (art.sheens) { g.save(); g.clip(); g.globalAlpha = 0.45; lay(g, art.sheens, fall); g.restore(); }
  const c = p(75, KEY_Y1 + 3.1, 10.5), size = Math.abs(fall[3][1] - fall[0][1]) * 0.56;
  if (size > 4) {
    g.font = `600 ${size}px Georgia, "Times New Roman", serif`; g.textAlign = 'center'; g.textBaseline = 'middle';
    g.fillStyle = '#e6c983'; g.fillText('Synkopa', c[0], c[1]);
  }
  if (!open) drawLid(g, s, mix(0.3, 0.75, clamp01((s.lidAngle - 0.62) / 0.88)), art);
}

function drawLid(g: G, s: Scene, alpha: number, art: GrandArt) {
  const { p, lid, px: u } = s, c = Math.cos(s.lidAngle), n = Math.sin(s.lidAngle);
  g.save();
  path(g, lid);
  g.globalAlpha = alpha; g.fillStyle = '#0b0b0e'; g.fill();
  g.save();
  g.clip();
  g.globalAlpha = alpha * 0.5;
  if (alpha === 1) drawInside(g, s, s.mirror, art);
  g.globalAlpha = alpha;
  g.fillStyle = fade(g, p(0, 160, RIM), p(150 * c, 160, RIM + 150 * n), [[0, 'rgba(6,6,9,.1)'], [0.45, 'rgba(12,12,17,.5)'], [0.75, 'rgba(120,130,155,.2)'], [1, 'rgba(8,8,12,.75)']]);
  g.fillRect(0, 0, s.W, s.H);
  if (art.lacquer) { g.globalAlpha = alpha * 0.55; lay(g, art.lacquer, lid.map((q): P2 => [q[0], Math.max(0, q[1])])); }
  g.restore();
  path(g, lid);
  g.globalAlpha = Math.max(alpha, 0.6); g.lineWidth = Math.max(0.8, u * 0.5); g.strokeStyle = 'rgba(190,200,222,.6)'; g.stroke();
  g.restore();
}

export interface Motion {
  /** Per note 0..1: ringing after its own hammer, ringing along with the others. */
  struck: Float32Array; along: Float32Array;
  /** 0..1 how far each key is down and each damper is up. */
  down: Float32Array; lift: Float32Array;
}
export const newMotion = (): Motion => ({ struck: new Float32Array(STRINGS), along: new Float32Array(STRINGS), down: new Float32Array(STRINGS), lift: new Float32Array(STRINGS) });

const level = (b: number, floor: number, top: number) => clamp01((b - floor) / (top - floor));

/** One picture on: `m` glides towards the engine's string levels (88 struck, then 88 ringing along, 0..255,
 *  0.35 dB a step; null = silence). `held`: the keys known to be down; a string that just got loud was
 *  struck too, so its key shows as pressed. Returns how much still moves, 0 = at rest. */
export function follow(m: Motion, strings: Uint8Array | null, pedal: number, held: (key: number) => boolean): number {
  let change = 0;
  const to = (a: Float32Array, i: number, x: number, rise: number, fall: number) => {
    const v = a[i] + (x - a[i]) * (x > a[i] ? rise : fall);
    a[i] = v < 0.004 ? 0 : v;
    change = Math.max(change, Math.abs(x - a[i]));
  };
  for (let i = 0; i < STRINGS; i++) {
    const own = strings ? level(strings[i], 95, 225) : 0, was = m.struck[i];
    const press = held(LOW_KEY + i) || (own > 0.3 && (own > was + 0.05 || m.down[i] > 0.5)) ? 1 : 0;
    to(m.struck, i, own, 0.8, 0.3);
    to(m.along, i, strings ? level(strings[STRINGS + i], 70, 190) : 0, 0.4, 0.25);
    to(m.down, i, press, 0.6, 0.3);
    to(m.lift, i, Math.max(press, pedal), 0.5, 0.35);
    if (m.struck[i] > 0.02 || m.along[i] > 0.02) change = Math.max(change, 0.02); // the strings' own swing
  }
  return change;
}

/** A vibrating string: the blur between its two extremes, with the wire inside it. */
function ringing(g: G, s: Scene, p: Project, q: StringLine, amount: number, color: string, core: string, t: number, dim: number) {
  const z = zOf(q), a = p(q.x0, q.y0, z), b = p(q.x1, q.y1, z), l = Math.hypot(b[0] - a[0], b[1] - a[1]) || 1;
  const nx = -(b[1] - a[1]) / l, ny = (b[0] - a[0]) / l;
  const swing = amount * s.px * Math.min(2.3, 0.5 + l / s.px / 55), mx = (a[0] + b[0]) / 2, my = (a[1] + b[1]) / 2;
  g.globalAlpha = dim * (0.14 + 0.36 * amount); g.fillStyle = color;
  g.beginPath(); g.moveTo(a[0], a[1]);
  g.quadraticCurveTo(mx + nx * swing * 2, my + ny * swing * 2, b[0], b[1]);
  g.quadraticCurveTo(mx - nx * swing * 2, my - ny * swing * 2, a[0], a[1]);
  g.fill();
  const w = Math.sin(t * (9 + q.key * 0.21) + q.key) * swing * 2;
  g.beginPath(); g.moveTo(a[0], a[1]); g.quadraticCurveTo(mx + nx * w, my + ny * w, b[0], b[1]);
  g.globalAlpha = dim * (0.1 + 0.3 * amount); g.lineWidth = s.px * (0.8 + 1.7 * amount); g.strokeStyle = color; g.stroke();
  g.globalAlpha = dim * Math.min(1, 0.3 + amount); g.lineWidth = Math.max(0.7, s.px * (0.16 + 0.3 * amount)); g.strokeStyle = core; g.stroke();
}

let spot: HTMLCanvasElement | OffscreenCanvas | null = null;
function lightSpot() {
  if (spot) return spot;
  const c = typeof OffscreenCanvas !== 'undefined' ? new OffscreenCanvas(128, 128) : Object.assign(document.createElement('canvas'), { width: 128, height: 128 });
  const g = c.getContext('2d') as G | null;
  if (g) {
    const r = g.createRadialGradient(64, 64, 0, 64, 64, 64);
    r.addColorStop(0, 'rgba(255,190,96,.55)'); r.addColorStop(0.35, 'rgba(255,150,60,.2)'); r.addColorStop(1, 'rgba(255,130,40,0)');
    g.fillStyle = r; g.fillRect(0, 0, 128, 128);
  }
  return (spot = c);
}

/** What moves, over the still picture. `t`: seconds. */
export function drawMotion(g: G, s: Scene, m: Motion, t: number) {
  const { p, px: u } = s;
  const strings = (q: Project, dim: number) => {
    g.globalCompositeOperation = 'source-over';
    for (const l of STRING_LINES) {
      const i = l.key - LOW_KEY, along = m.along[i];
      if (along > 0.02 && m.struck[i] < 0.05) ringing(g, s, q, l, along, '#1596ff', '#8fdcff', t, dim);
    }
    g.globalCompositeOperation = 'lighter';
    for (const l of STRING_LINES) {
      const own = m.struck[l.key - LOW_KEY];
      if (own > 0.02) ringing(g, s, q, l, own, '#ff7a18', '#ffe9bd', t, dim);
    }
  };
  g.save();
  g.globalCompositeOperation = 'lighter';
  for (const l of STRING_LINES) {
    const v = m.struck[l.key - LOW_KEY]; if (v < 0.08) continue;
    const c = p(l.x1, l.y1, BOARD_Z), r = u * (9 + 26 * v);
    g.globalAlpha = 0.5 * v; g.drawImage(lightSpot(), c[0] - r, c[1] - r * 0.8, r * 2, r * 1.6);
  }
  strings(p, 1);
  if (s.lidAngle > 1.5) { g.save(); path(g, s.lid); g.clip(); strings(s.mirror, 0.55); g.restore(); }
  g.restore();

  // dampers: on the strings, or lifted by the key or the pedal (the top 20 notes have none)
  for (const l of STRING_LINES) {
    const i = l.key - LOW_KEY; if (l.key > 88) break;
    const up = m.lift[i] * 3.2, z = zOf(l) + 1 + up, w = 0.55, y0 = STRING_Y + 6.5, y1 = y0 + mix(6, 3, i / 68), k = (y0 - l.y0) / (l.y1 - l.y0), x = mix(l.x0, l.x1, k);
    if (up > 0.2) { path(g, [p(x - w, y0, z - up), p(x + w, y0, z - up), p(x + w, y1, z - up), p(x - w, y1, z - up)]); g.fillStyle = 'rgba(0,0,0,.35)'; g.fill(); }
    path(g, [p(x - w, y0, z - 0.8), p(x + w, y0, z - 0.8), p(x + w, y0, z + 1.4), p(x - w, y0, z + 1.4)]); g.fillStyle = '#e9e3d4'; g.fill();
    path(g, [p(x - w, y0, z + 1.4), p(x + w, y0, z + 1.4), p(x + w, y1, z + 1.4), p(x - w, y1, z + 1.4)]);
    g.fillStyle = up > 0.2 ? '#4a4d57' : '#17181b'; g.fill();
  }

  // keys: the pressed ones over the still picture, and the black keys beside them again
  for (const black of [false, true]) for (const k of KEY_BOXES) {
    if (k.black !== black) continue;
    const i = k.key - LOW_KEY, d = m.down[i];
    const beside = black && ((m.down[i - 1] ?? 0) > 0.02 || (m.down[i + 1] ?? 0) > 0.02);
    if (d > 0.02 || beside) drawKey(g, s, k, d, 0.6 * d);
  }
}

/** The key under a point of the picture and how far down it (0 back .. 1 front), or null. */
export function keyAt(s: Scene, x: number, y: number): { key: number; v: number } | null {
  for (const black of [true, false]) for (const k of KEY_BOXES) {
    if (k.black !== black) continue;
    const z = black ? 3.3 : 2, a = s.p(k.x0, k.y0, z), b = s.p(k.x1, k.y0, z), c = s.p(k.x1, KEY_Y1 + 1, z), d = s.p(k.x0, KEY_Y1 + 1, z);
    if (y > a[1] || y < d[1]) continue;
    const t = (a[1] - y) / (a[1] - d[1]);
    if (x >= mix(a[0], d[0], t) && x < mix(b[0], c[0], t)) return { key: k.key, v: 1 - t };
  }
  return null;
}
