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
function axis(g: Pen, body: number) {
  const { scale } = fluteBodies[body];
  g.translate(490, 136); g.rotate(slope); g.scale(scale, scale); g.translate(-490, 0);
}

/** The lake and the flute over it, in a 980 x 350 space. A flute's picture covers x 40..940 and 50 to
 *  either side of its axis; null while a picture loads. */
export function drawFlute(g: Pen, body: number, lake: CanvasImageSource | null, flute: CanvasImageSource | null) {
  g.fillStyle = '#a9cbd8'; g.fillRect(0, 0, 980, 350);
  g.imageSmoothingQuality = 'high';
  if (lake) g.drawImage(lake, 0, 0, 980, 350);
  // far away in the mist, so that the flute is the picture
  g.fillStyle = '#dfecf0a8'; g.fillRect(0, 0, 980, 350);
  if (!flute) return;
  // its image in the water: upside down, flatter, and smeared by the ripples
  g.save();
  g.beginPath(); g.rect(0, 158, 980, 192); g.clip();
  g.globalAlpha = 0.075;
  for (const d of [-5, -3, -1, 1, 3, 5]) {
    g.save(); g.translate(0, 214 + d); g.scale(1, -0.42); g.translate(0, -136);
    axis(g, body); g.drawImage(flute, 40, -50, 900, 100);
    g.restore();
  }
  g.restore();
  g.save(); axis(g, body);
  g.shadowColor = '#04112f66'; g.shadowBlur = 16; g.shadowOffsetY = 10;
  g.drawImage(flute, 40, -50, 900, 100);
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
    g.shadowColor = '#5ff5da'; g.shadowBlur = 11;
    points.forEach((x, i) => {
      if (i < closed && (fingering < 12 || i !== Math.floor(fingering / 12) - 1)) oval(g, x, 0, 5, 5, '#8dfbe4');
    });
    g.shadowBlur = 0;
    const wind = g.createLinearGradient(127, 0, 885, 0);
    wind.addColorStop(0, '#f2ffff'); wind.addColorStop(1, '#c4fff400');
    g.strokeStyle = wind;
    for (let j = 0; j < 5; j++) {
      g.globalAlpha = Math.min(1, jet / 210);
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
  ivory.addColorStop(0, '#c6ced1'); ivory.addColorStop(.21, '#eceeec');
  ivory.addColorStop(.94, '#f8f8f4'); ivory.addColorStop(1, '#bcc4c5');
  for (let i = 0; i < keys.length; i++) {
    const x = left + i * width, k = keys[i];
    box(g, x, top, width - 1, 76, 3, lit(k) ? '#86e6cf' : ivory);
    if (k % 12 === 0) { g.fillStyle = '#04112f'; g.fillText('C' + (k / 12 - 1), x + width / 2, 319); }
  }
  for (let i = 0; i < keys.length - 1; i++) if (black(i))
    box(g, left + (i + 1) * width - 10, top, 20, 45, 2, lit(keys[i] + 1) ? '#38b8a2' : '#12171b');
}
