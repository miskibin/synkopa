import { fluteBodies } from './flute';

const left = 116, top = 252;
const keyboards = fluteBodies.map(({ lo, hi }) => {
  const keys = Array.from({ length: hi - lo + 1 }, (_, i) => lo + i)
    .filter(k => ![1, 3, 6, 8, 10].includes(k % 12));
  return { keys, width: 748 / keys.length, black: (i: number) => keys[i + 1] === keys[i] + 2 };
});
const holes = [348, 419, 482, 582, 641, 702, 798];
const pads = [324, 361, 395, 438, 477, 519, 554, 595, 637, 679, 726, 757, 809, 844];
const slope = .127;

export function fluteKey(x: number, y: number, body = 0) {
  const { keys, width, black } = keyboards[body];
  const i = Math.floor((x - left) / width);
  if (y >= top && y <= 328 && i >= 0 && i < keys.length) {
    const j = Math.round((x - left) / width) - 1;
    if (y < top + 45 && j >= 0 && black(j) && Math.abs(x - left - (j + 1) * width) <= 10)
      return { key: keys[j] + 1, vel: .38 + (y - top) / 75 };
    return { key: keys[i], vel: .34 + (y - top) / 116 };
  }
  const { lo, hi, scale } = fluteBodies[body];
  x = (x - 490) / scale + 490;
  y = (y - 136) / scale + 136;
  if (x >= 58 && x <= 922 && Math.abs(y - 136 - slope * (x - 490)) <= 32)
    return { key: lo + Math.round((922 - x) * (hi - lo) / 864), vel: .72 };
  return null;
}

type Pen = CanvasRenderingContext2D;
type Ink = string | CanvasGradient;
function box(g: Pen, x: number, y: number, w: number, h: number, r: number, ink: Ink) {
  g.fillStyle = ink; g.beginPath(); g.roundRect(x, y, w, h, r); g.fill();
}
function oval(g: Pen, x: number, y: number, w: number, h: number, ink: Ink) {
  g.fillStyle = ink; g.beginPath(); g.ellipse(x, y, w, h, 0, 0, Math.PI * 2); g.fill();
}
function silver(g: Pen, y: number, h: number) {
  const grad = g.createLinearGradient(0, y, 0, y + h);
  ['#586268', '#d2dedc', '#fcfff9', '#a8b8ba', '#626e77', '#283139', '#647278', '#c4ceca', '#353b41']
    .forEach((v, i) => grad.addColorStop(i / 8, v));
  return grad;
}
function axis(g: Pen, body: number) {
  const { scale } = fluteBodies[body];
  g.translate(490, 136); g.rotate(slope); g.scale(scale, scale); g.translate(-490, 0);
}

export function drawFlute(g: Pen, body = 0) {
  const bg = g.createRadialGradient(515, 135, 0, 515, 135, 555);
  bg.addColorStop(0, '#253036'); bg.addColorStop(1, '#0b0c0f');
  g.fillStyle = bg; g.fillRect(0, 0, 980, 350);
  g.save(); axis(g, body);
  g.shadowColor = '#000c'; g.shadowBlur = 18; g.shadowOffsetY = 13;
  const wood = body === 2, dark = body === 3;
  const tube = g.createLinearGradient(0, -16, 0, 16);
  (wood ? ['#6c361d', '#dda568', '#975128', '#3e1f15', '#6c381e'] : ['#12161a', '#484848', '#211d1e', '#050505', '#272122'])
    .forEach((v, i) => tube.addColorStop(i / 4, v));
  const radius = body === 1 ? 17 : 14;
  box(g, 58, -radius, 864, radius * 2, 4, wood || dark ? tube : silver(g, -radius, radius * 2));
  g.shadowColor = 'transparent';
  if (wood) {
    for (const x of [54, 267, 522, 756, 906]) {
      box(g, x - 3, -17, 26, 34, 6, tube);
      box(g, x, -18, 19, 36, 5, '#d7bd93');
      box(g, x, -12, 19, 6, 2, '#fff0d6');
      box(g, x, 6, 19, 9, 3, '#91704f');
    }
    oval(g, 127, -4, 12, 8, '#22130c');
    for (const x of holes) {
      oval(g, x, 1, 8, 8, '#b67844');
      oval(g, x, 0, 7, 7, '#21130d');
    }
    box(g, 782, -12, 87, 6, 3, silver(g, -12, 6));
    oval(g, 798, 0, 10, 10, silver(g, -10, 20));
    oval(g, 868, -8, 15, 6, silver(g, -14, 12));
    g.restore();
    return;
  }
  for (const [x, w, h] of [[54, 15, 32], [72, 4, 30], [263, 41, 32], [770, 16, 31], [914, 10, 31]]) {
    box(g, x, -h / 2, w, h, 2, silver(g, -h / 2, h));
    for (const d of [1, w - 3]) box(g, x + d, -h / 2, 1, h, 0, '#101720ab');
  }
  box(g, 96, -20, 62, 40, 17, silver(g, -21, 47));
  oval(g, 127, -3, 14, 9, '#d7e1df'); oval(g, 127, -4, 12, 8, '#172025');
  g.fillStyle = '#303d42'; g.font = 'italic bold 11px Georgia'; g.fillText('Synkopa', 192, -2);
  for (const y of [-20, -14, 13]) box(g, y > 0 ? 446 : 309, y, y > 0 ? 335 : 578, 5, 2, silver(g, y, 5));
  for (const x of [311, 377, 459, 497, 570, 657, 704, 778, 884]) {
    box(g, x - 4, -23, 8, 15, 3, silver(g, -23, 15));
    oval(g, x, -19, 3, 3, '#eef4ef');
    box(g, x - 2, -20, 4, 1, 0, '#505761');
  }
  const face = silver(g, -15, 32);
  for (const [i, x] of pads.entries()) {
    const r = [0, 2, 6, 11].includes(i) ? 11 : 15;
    box(g, x - 4, -19, 8, 20, 2, face);
    oval(g, x, 4, r + 1, r, '#11171d');
    oval(g, x, 1, r, r, face);
    oval(g, x, 1, r - 2, r - 2, '#4e6067');
    oval(g, x, 0, r - 3, r - 3, silver(g, -6, 26));
    oval(g, x, 0, 6, 6, '#d8e6e3');
    oval(g, x, 0, 4.3, 4.3, '#162329');
  }
  for (const x of [405, 508, 742, 855, 875]) {
    box(g, x - 2, 8, 5, 15, 2, face);
    box(g, x - 11, 18, 22, 8, 4, silver(g, 18, 8));
  }
  g.restore();
}

export function drawPlaying(g: Pen, players: Uint8Array, down: number | null, time: number, body = 0) {
  const { keys, width, black } = keyboards[body];
  let jet = 0, key = 0;
  const lit = (k: number) => k === down || players[0] === k || players[2] === k || players[4] === k || players[6] === k;
  for (let i = 0; i < players.length; i += 2) {
    if (players[i + 1] > jet) { jet = players[i + 1]; key = players[i]; }
  }
  if (jet) {
    g.save(); axis(g, body);
    // Effective closed length, with octave vents. Show the strongest player on the tube.
    const fingering = key - fluteBodies[body].lo;
    const points = body === 2 ? holes : pads;
    const closed = Math.round(points.length * (12 - (fingering % 12)) / 12);
    g.shadowColor = '#80f6de'; g.shadowBlur = 7;
    points.forEach((x, i) => {
      if (i < closed && (fingering < 12 || i !== Math.floor(fingering / 12) - 1)) oval(g, x, 0, 5, 5, '#aaffec');
    });
    g.shadowBlur = 0;
    const wind = g.createLinearGradient(127, 0, 885, 0);
    wind.addColorStop(0, '#b8fff6'); wind.addColorStop(1, '#60d9c000');
    g.strokeStyle = wind;
    for (let j = 0; j < 5; j++) {
      g.globalAlpha = jet / 295;
      g.beginPath(); g.moveTo(97, -48 + j * 5);
      g.quadraticCurveTo(121, -38, 127, -4);
      for (let x = 128; x < 885; x += 3)
        g.lineTo(x, 8 * Math.sin((x - 127) * .028 - time * 5 + j * .6) * Math.min(1, (x - 127) / 80));
      g.stroke();
    }
    g.restore();
  }
  g.font = '11px sans-serif'; g.textAlign = 'center';
  const ivory = g.createLinearGradient(0, top, 0, top + 76);
  ivory.addColorStop(0, '#aeb4b6'); ivory.addColorStop(.21, '#d6d8d6');
  ivory.addColorStop(.94, '#eeeee8'); ivory.addColorStop(1, '#a5aba9');
  for (let i = 0; i < keys.length; i++) {
    const x = left + i * width, k = keys[i];
    box(g, x, top, width - 1, 76, 3, lit(k) ? '#86e6cf' : ivory);
    if (k % 12 === 0) { g.fillStyle = '#424b4c'; g.fillText('C' + (k / 12 - 1), x + width / 2, 319); }
  }
  for (let i = 0; i < keys.length - 1; i++) if (black(i))
    box(g, left + (i + 1) * width - 10, top, 20, 45, 2, lit(keys[i] + 1) ? '#38b8a2' : '#12171b');
}
