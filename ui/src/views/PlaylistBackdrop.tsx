// Configurable workspace backdrop shown when the Playlist is hidden (#693).
// Defaults to the quiet studio dot-grid; offers theme-matched presets, DAW-aware visuals
// (Low/Mid/High Mixer bands, live MIDI/typing/pattern notes, song key), a custom photo,
// and subtle audio-reactive motion with zero per-frame allocations and full reduced-motion support.
import { Show } from 'solid-js';
import { onCleanup, onMount } from '../lib/reactive';
import { t } from '../lib/i18n';
import { scaleMask } from '../lib/pitch';
import { sampleMixBands, samplePitchClasses, type BandLevels } from '../lib/backdropAudio';
import { BACKDROP_STYLES, prefs, setPref, type BackdropStyle } from '../state/prefs';
import { backdropImage, pickBackdropImage, setBackdropImage } from '../state/backdropImage';
import { maximizePlaylist, openPlaylist, paneName } from '../state/docking';
import { midiHeld } from '../state/midi';
import { curPat } from '../state/pattern';
import { songKey } from '../state/songKey';
import { rawOf, S } from '../state/store';
import { tele } from '../state/telemetry';
import { typingHeld } from '../state/typingKeys';
import { openMenu, say, U, type MenuItem } from '../state/ui';
import { addFrameTask } from '../ui/frameLoop';
import { motionOK } from '../ui/editMotion';
import { useSize } from './patternShared';

export function backdropLabel(style: BackdropStyle): string {
  return t(`d.set.backdrop.${style}`);
}

const CANVAS_STYLES = new Set<BackdropStyle>(['constellation', 'spectrum', 'harmony', 'pulse']);

// Circle of fifths order so diatonic chords form balanced geometric shapes in Note halo
const FIFTHS = [0, 7, 2, 9, 4, 11, 6, 1, 8, 3, 10, 5] as const;
const FIFTH_IDX = new Int8Array(12);
FIFTHS.forEach((pc, i) => { FIFTH_IDX[pc] = i; });
const PC_NAMES = ['C', 'C#', 'D', 'D#', 'E', 'F', 'F#', 'G', 'G#', 'A', 'A#', 'B'];

// Deterministic seeded constellation nodes (pre-allocated once, zero per-frame allocations)
const NODE_COUNT = 48;
const nodeBx = new Float32Array(NODE_COUNT);
const nodeBy = new Float32Array(NODE_COUNT);
const nodePh = new Float32Array(NODE_COUNT);
const nodeSpd = new Float32Array(NODE_COUNT);
const nodeBand = new Uint8Array(NODE_COUNT); // 0=low, 1=mid, 2=high
const nodePc = new Uint8Array(NODE_COUNT);
const nodeX = new Float32Array(NODE_COUNT);
const nodeY = new Float32Array(NODE_COUNT);
const nodeLit = new Float32Array(NODE_COUNT);

(() => {
  let seed = 0x51a7c0de;
  const rnd = () => {
    seed = (Math.imul(seed, 1664525) + 1013904223) >>> 0;
    return seed / 0x100000000;
  };
  for (let i = 0; i < NODE_COUNT; i++) {
    // Gaussian-like spread: dense atmospheric core, wispy horizontal stars toward edges
    const g1 = (rnd() + rnd() + rnd()) / 3 - 0.5;
    const g2 = (rnd() + rnd() + rnd()) / 3 - 0.5;
    const x = 0.5 + g1 * 0.92;
    const y = 0.48 + g2 * 0.72;
    nodeBx[i] = x;
    nodeBy[i] = y;
    nodePh[i] = rnd() * Math.PI * 2;
    nodeSpd[i] = 0.25 + rnd() * 0.55;
    const dist = Math.hypot((x - 0.5) * 1.3, (y - 0.48) * 1.5);
    nodeBand[i] = dist < 0.22 ? 0 : dist < 0.42 ? 1 : 2;
    nodePc[i] = i % 12;
  }
})();

export function PlaylistBackdrop() {
  let root!: HTMLDivElement;
  let cv: HTMLCanvasElement | undefined;
  const size = useSize(() => root);

  const style = (): BackdropStyle => prefs().backdrop;
  const effectiveStyle = (): BackdropStyle => (style() === 'image' && !backdropImage() ? 'dots' : style());

  onMount(() => {
    // Pre-allocated mutable state (zero GC pressure inside rAF)
    const rawBands: BandLevels = { low: 0, mid: 0, high: 0, master: 0, pan: 0 };
    const env: BandLevels = { low: 0, mid: 0, high: 0, master: 0, pan: 0 };
    const rawPc = new Float32Array(12);
    const pcEnv = new Float32Array(12);
    const activeIdx = new Int8Array(12);

    let phase = 0;
    let lastEnergy = -1;
    let lastW = 0, lastH = 0;
    let lastStyle = '';
    let settled = false;
    let frameSkip = 0;
    let cachedColors = { blue: '#4f8ef7', green: '#5fbf8a', amber: '#e0a44a', line: 'rgba(255,255,255,0.12)', fg: '#9aa4b2' };
    let colorFrame = 0;

    const refreshColors = () => {
      const cs = getComputedStyle(root);
      cachedColors = {
        blue: cs.getPropertyValue('--blue').trim() || '#4f8ef7',
        green: cs.getPropertyValue('--green').trim() || '#5fbf8a',
        amber: cs.getPropertyValue('--amber').trim() || '#e0a44a',
        line: cs.getPropertyValue('--line2').trim() || 'rgba(255,255,255,0.12)',
        fg: cs.getPropertyValue('--fg4').trim() || '#9aa4b2',
      };
    };

    const prepareCanvas = (canvas: HTMLCanvasElement, w: number, h: number) => {
      // Cap DPR at 1.5 for backdrop visuals: visually identical on thin/soft layers, much lower fill cost on HiDPI
      const dpr = Math.min(window.devicePixelRatio || 1, 1.5);
      const pw = Math.max(1, Math.round(w * dpr));
      const phPx = Math.max(1, Math.round(h * dpr));
      if (canvas.width !== pw || canvas.height !== phPx) {
        canvas.width = pw;
        canvas.height = phPx;
      }
      const g = canvas.getContext('2d');
      if (!g) return null;
      g.setTransform(dpr, 0, 0, dpr, 0, 0);
      g.clearRect(0, 0, w, h);
      return g;
    };

    const drawPulse = (g: CanvasRenderingContext2D, w: number, h: number, ph: number) => {
      const { blue, green, line } = cachedColors;
      const lv = env.master;
      const cx = w * 0.5;
      const cy = h * 0.46;
      const baseR = Math.min(w, h) * 0.16;

      const haloR = baseR * (1.8 + lv * 1.15);
      const grad = g.createRadialGradient(cx, cy, baseR * 0.15, cx, cy, haloR);
      grad.addColorStop(0, blue);
      grad.addColorStop(0.55, green);
      grad.addColorStop(1, 'transparent');
      g.save();
      g.globalAlpha = 0.06 + lv * 0.14;
      g.fillStyle = grad;
      g.beginPath();
      g.arc(cx, cy, haloR, 0, Math.PI * 2);
      g.fill();
      g.restore();

      for (let i = 0; i < 3; i++) {
        const bandLv = i === 0 ? env.low : i === 1 ? env.mid : env.high;
        const r = baseR * (1 + i * 0.55 + bandLv * (0.28 + i * 0.16));
        g.save();
        g.strokeStyle = i === 0 ? blue : i === 1 ? green : line;
        g.globalAlpha = (i === 2 ? 0.18 : 0.14) + bandLv * (0.26 - i * 0.06);
        g.lineWidth = i === 0 ? 1.5 : 1;
        g.beginPath();
        g.arc(cx, cy, r, 0, Math.PI * 2);
        g.stroke();
        g.restore();
      }

      const amp = 4 + lv * 26;
      g.save();
      g.strokeStyle = blue;
      g.globalAlpha = 0.14 + lv * 0.28;
      g.lineWidth = 1.4;
      g.beginPath();
      const steps = 64;
      for (let i = 0; i <= steps; i++) {
        const f = i / steps;
        const x = f * w;
        const win = Math.sin(f * Math.PI);
        const y = cy + Math.sin(f * Math.PI * 4 + ph) * amp * win * win;
        if (i === 0) g.moveTo(x, y);
        else g.lineTo(x, y);
      }
      g.stroke();
      g.restore();
    };

    const drawConstellation = (g: CanvasRenderingContext2D, w: number, h: number, ph: number) => {
      const { blue, green, amber } = cachedColors;
      const cx = w * 0.5;
      const cy = h * 0.48;
      const minD = Math.min(w, h);

      // Atmospheric deep center glow driven softly by Low + Mid bands
      const glowR = minD * (0.36 + env.low * 0.18);
      const grad = g.createRadialGradient(cx, cy, 4, cx, cy, glowR);
      grad.addColorStop(0, blue);
      grad.addColorStop(0.45, green);
      grad.addColorStop(1, 'transparent');
      g.save();
      g.globalAlpha = 0.06 + env.low * 0.11 + env.mid * 0.05;
      g.fillStyle = grad;
      g.beginPath();
      g.arc(cx, cy, glowR, 0, Math.PI * 2);
      g.fill();
      g.restore();

      // Update projected node coordinates
      const panShift = env.pan * 14;
      const linkDist = Math.min(165, Math.max(92, minD * 0.24));
      const linkDistSq = linkDist * linkDist;

      for (let i = 0; i < NODE_COUNT; i++) {
        const band = nodeBand[i];
        const bLv = band === 0 ? env.low : band === 1 ? env.mid : env.high;
        const pLv = pcEnv[nodePc[i]];
        const drift = ph * nodeSpd[i] + nodePh[i];
        const amp = (band === 2 ? 12 : 8) + bLv * 14;
        const ox = Math.cos(drift) * amp + panShift * (band === 2 ? 1.2 : 0.5);
        const oy = Math.sin(drift * 0.85) * (amp * 0.7);
        const dx = nodeBx[i] - 0.5;
        const dy = nodeBy[i] - 0.48;
        const breathe = 1 + (band === 0 ? env.low * 0.12 : band === 1 ? env.mid * 0.06 : env.high * 0.04);
        nodeX[i] = cx + dx * w * breathe + ox;
        nodeY[i] = cy + dy * h * breathe + oy;
        nodeLit[i] = Math.min(1, bLv * 0.75 + pLv * 0.9);
      }

      // Gossamer mesh edges between nearby nodes
      g.lineWidth = 0.85;
      for (let i = 0; i < NODE_COUNT; i++) {
        const xi = nodeX[i], yi = nodeY[i], li = nodeLit[i];
        for (let j = i + 1; j < NODE_COUNT; j++) {
          const dx = nodeX[j] - xi;
          const dy = nodeY[j] - yi;
          const d2 = dx * dx + dy * dy;
          if (d2 > linkDistSq) continue;
          const fade = 1 - Math.sqrt(d2) / linkDist;
          const boost = (li + nodeLit[j]) * 0.5;
          const alpha = fade * (0.065 + boost * 0.2);
          if (alpha < 0.015) continue;
          g.strokeStyle = nodeBand[i] === 0 && nodeBand[j] === 0 ? blue : (nodeBand[i] === 2 || nodeBand[j] === 2) ? green : blue;
          g.globalAlpha = alpha;
          g.beginPath();
          g.moveTo(xi, yi);
          g.lineTo(nodeX[j], nodeY[j]);
          g.stroke();
        }
      }

      // Nodes + subtle note/band sparkle halos
      for (let i = 0; i < NODE_COUNT; i++) {
        const x = nodeX[i], y = nodeY[i], lit = nodeLit[i], band = nodeBand[i];
        const col = band === 0 ? blue : band === 1 ? green : amber;
        const r = (band === 0 ? 1.8 : band === 1 ? 1.45 : 1.15) + lit * 1.4;
        if (lit > 0.22) {
          g.globalAlpha = lit * 0.16;
          g.fillStyle = col;
          g.beginPath();
          g.arc(x, y, r * 3.4, 0, Math.PI * 2);
          g.fill();
        }
        g.globalAlpha = 0.22 + lit * 0.62;
        g.fillStyle = col;
        g.beginPath();
        g.arc(x, y, r, 0, Math.PI * 2);
        g.fill();
      }
      g.globalAlpha = 1;
    };

    const drawSpectrum = (g: CanvasRenderingContext2D, w: number, h: number, ph: number) => {
      const { blue, green, amber } = cachedColors;
      const baseY = h * 0.62;
      const steps = 64;
      const layers: [number, string, number, number, number, number][] = [
        // [bandLevel, color, yOffset, freq, speed, maxAmp]
        [env.low, blue, 16, 2.2, 0.55, 44],
        [env.mid, green, 0, 3.6, 0.85, 30],
        [env.high, amber, -14, 6.0, 1.35, 18],
      ];

      for (let li = 0; li < layers.length; li++) {
        const [lv, col, yOff, freq, spd, maxAmp] = layers[li];
        const amp = 5 + lv * maxAmp;
        const cy = baseY + yOff;

        g.save();
        g.beginPath();
        for (let i = 0; i <= steps; i++) {
          const f = i / steps;
          const x = f * w;
          const win = Math.sin(f * Math.PI);
          const w1 = Math.sin(f * Math.PI * freq + ph * spd + li * 1.4);
          const w2 = Math.cos(f * Math.PI * (freq * 1.7) - ph * spd * 0.6 + li) * 0.42;
          const y = cy - (w1 + w2) * amp * win * win;
          if (i === 0) g.moveTo(x, y);
          else g.lineTo(x, y);
        }
        // Stroke crisp horizon ridge
        g.strokeStyle = col;
        g.globalAlpha = 0.16 + lv * 0.36;
        g.lineWidth = li === 0 ? 1.6 : 1.15;
        g.stroke();

        // Soft translucent topographic fill fading down
        g.lineTo(w, h);
        g.lineTo(0, h);
        g.closePath();
        const fill = g.createLinearGradient(0, cy - amp, 0, h);
        fill.addColorStop(0, col);
        fill.addColorStop(1, 'transparent');
        g.fillStyle = fill;
        g.globalAlpha = 0.045 + lv * 0.11;
        g.fill();
        g.restore();
      }
    };

    const drawHarmony = (g: CanvasRenderingContext2D, w: number, h: number) => {
      const { blue, green, amber, line, fg } = cachedColors;
      const cx = w * 0.5;
      const cy = h * 0.48;
      const r = Math.min(w, h) * (0.26 + env.low * 0.025);
      const key = songKey();
      const mask = key.from !== 'none' ? scaleMask(key.scale) : 0;

      // Quiet outer studio ring
      g.save();
      g.strokeStyle = line;
      g.globalAlpha = 0.24 + env.master * 0.16;
      g.lineWidth = 1;
      g.beginPath();
      g.arc(cx, cy, r, 0, Math.PI * 2);
      g.stroke();

      // Collect active pitch classes in Circle-of-Fifths order for chord polygon
      let nActive = 0;
      for (let idx = 0; idx < 12; idx++) {
        const pc = FIFTHS[idx];
        if (pcEnv[pc] > 0.08) activeIdx[nActive++] = idx;
      }

      // Draw gossamer chord polygon connecting sounding pitch classes
      if (nActive >= 2) {
        let sumLv = 0;
        g.beginPath();
        for (let k = 0; k < nActive; k++) {
          const idx = activeIdx[k];
          const ang = (idx / 12) * Math.PI * 2 - Math.PI / 2;
          const x = cx + Math.cos(ang) * r;
          const y = cy + Math.sin(ang) * r;
          sumLv += pcEnv[FIFTHS[idx]];
          if (k === 0) g.moveTo(x, y);
          else g.lineTo(x, y);
        }
        if (nActive >= 3) g.closePath();
        const avg = sumLv / nActive;
        if (nActive >= 3) {
          g.fillStyle = green;
          g.globalAlpha = 0.04 + avg * 0.1;
          g.fill();
        }
        g.strokeStyle = nActive >= 3 ? green : blue;
        g.globalAlpha = 0.2 + avg * 0.42;
        g.lineWidth = 1.3;
        g.stroke();
      }

      // 12 pitch-class nodes around the wheel
      g.font = '500 10px var(--mono, monospace)';
      g.textAlign = 'center';
      g.textBaseline = 'middle';
      for (let idx = 0; idx < 12; idx++) {
        const pc = FIFTHS[idx];
        const ang = (idx / 12) * Math.PI * 2 - Math.PI / 2;
        const x = cx + Math.cos(ang) * r;
        const y = cy + Math.sin(ang) * r;
        const lv = pcEnv[pc];
        const inKey = mask !== 0 && ((mask >> ((pc - key.root + 12) % 12)) & 1) !== 0;
        const isRoot = key.from !== 'none' && pc === key.root;

        if (lv > 0.08) {
          g.fillStyle = green;
          g.globalAlpha = lv * 0.22;
          g.beginPath();
          g.arc(x, y, 10 + lv * 8, 0, Math.PI * 2);
          g.fill();
        }

        if (isRoot) {
          g.strokeStyle = amber;
          g.globalAlpha = 0.32 + lv * 0.35;
          g.lineWidth = 1;
          g.beginPath();
          g.arc(x, y, 7.5, 0, Math.PI * 2);
          g.stroke();
        }

        g.fillStyle = lv > 0.08 ? green : isRoot ? amber : inKey ? blue : line;
        g.globalAlpha = lv > 0.08 ? 0.45 + lv * 0.55 : inKey ? 0.36 : 0.16;
        g.beginPath();
        g.arc(x, y, lv > 0.08 ? 3.2 + lv * 2.2 : inKey ? 2.4 : 1.7, 0, Math.PI * 2);
        g.fill();

        // Subtle pitch label on the outside of the halo
        if (lv > 0.12 || isRoot) {
          const lx = cx + Math.cos(ang) * (r + 18);
          const ly = cy + Math.sin(ang) * (r + 18);
          g.fillStyle = lv > 0.12 ? green : fg;
          g.globalAlpha = lv > 0.12 ? 0.4 + lv * 0.5 : 0.28;
          g.fillText(PC_NAMES[pc], lx, ly);
        }
      }
      g.restore();
    };

    refreshColors();

    onCleanup(addFrameTask(() => {
      if (document.hidden || !root?.isConnected) return;
      const cur = effectiveStyle();
      const react = prefs().backdropReact && motionOK();

      // Refresh CSS theme colors occasionally (~every 30 frames) to pick up live theme switches without per-frame style recalc
      if ((colorFrame++ % 30) === 0) refreshColors();

      // Sample live Mixer bands (Low / Mid / High / Master / Pan)
      if (react) {
        const proj = rawOf(S.project);
        sampleMixBands(tele.frame.ins, proj.inserts, proj.channels, rawBands);
      } else {
        rawBands.low = rawBands.mid = rawBands.high = rawBands.master = rawBands.pan = 0;
      }

      const smooth = (curVal: number, raw: number, decay: number) => {
        const shaped = raw > 0.002 ? Math.pow(raw, 0.72) : 0;
        const next = shaped > curVal ? curVal + (shaped - curVal) * 0.34 : curVal * decay;
        return next < 0.002 ? 0 : next;
      };
      env.low = smooth(env.low, rawBands.low, 0.88);
      env.mid = smooth(env.mid, rawBands.mid, 0.9);
      env.high = smooth(env.high, rawBands.high, 0.84);
      env.master = smooth(env.master, rawBands.master, 0.9);
      env.pan += (rawBands.pan - env.pan) * 0.12;

      // Sample active pitch classes (MIDI + typing + currently looping pattern notes)
      let anyPc = false;
      if (react && (cur === 'constellation' || cur === 'harmony')) {
        const patStep = tele.frame.patBeat >= 0 ? tele.frame.patBeat * 4 : -1;
        samplePitchClasses(midiHeld(), typingHeld(), curPat(), patStep, rawPc);
      } else {
        rawPc.fill(0);
      }
      for (let i = 0; i < 12; i++) {
        const next = rawPc[i] > pcEnv[i] ? pcEnv[i] + (rawPc[i] - pcEnv[i]) * 0.42 : pcEnv[i] * 0.88;
        pcEnv[i] = next < 0.004 ? 0 : next;
        if (pcEnv[i] > 0) anyPc = true;
      }

      // Update CSS variable for aurora / image subtle reactive glow
      const rounded = Math.round(env.master * 1000) / 1000;
      if (rounded !== lastEnergy) {
        lastEnergy = rounded;
        root.style.setProperty('--bd-energy', String(rounded));
      }

      if (!CANVAS_STYLES.has(cur) || !cv) {
        lastStyle = cur;
        return;
      }

      const { w, h } = size();
      if (w < 4 || h < 4) return;
      const resized = w !== lastW || h !== lastH || cur !== lastStyle;
      const active = env.master > 0 || env.low > 0 || env.mid > 0 || env.high > 0 || anyPc;

      // Throttle ambient idle drift to ~30fps; full 60fps while music/notes are active; 0fps when settled with reduced motion
      if (!resized && !active) {
        if (settled) return;
        if (!react) {
          // Draw once then settle completely
        } else if (cur === 'harmony') {
          // Harmony wheel has no ambient drift when silent — settle immediately
          settled = true;
          return;
        } else if ((frameSkip++ & 1) === 1) {
          return;
        }
      }

      lastW = w;
      lastH = h;
      lastStyle = cur;
      if (react) phase += 0.012 + env.master * 0.065;

      const g = prepareCanvas(cv, w, h);
      if (!g) return;
      if (cur === 'constellation') drawConstellation(g, w, h, phase);
      else if (cur === 'spectrum') drawSpectrum(g, w, h, phase);
      else if (cur === 'harmony') drawHarmony(g, w, h);
      else drawPulse(g, w, h, phase);

      settled = !active && (!react || cur === 'harmony');
    }));
  });

  const onMenu = (e: MouseEvent) => {
    e.preventDefault();
    e.stopPropagation();
    const cur = style();
    const hasImg = !!backdropImage();
    const items: MenuItem[] = [
      { t: 'title', label: t('d.set.backdrop') },
      ...BACKDROP_STYLES.map((id): MenuItem => ({
        t: 'item',
        label: id === 'image' && !hasImg ? t('d.set.backdrop.pick') : backdropLabel(id),
        checked: cur === id,
        act: () => {
          if (id === 'image' && !hasImg) { pickBackdropImage(); return; }
          setPref('backdrop', id);
          say(t('d.set.backdrop.say', { name: backdropLabel(id) }));
        },
      })),
      { t: 'sep' },
      {
        t: 'item',
        label: t('d.set.backdropReact'),
        checked: prefs().backdropReact,
        act: () => setPref('backdropReact', !prefs().backdropReact),
      },
      ...(hasImg ? [
        { t: 'item', label: t('d.set.backdrop.change'), act: pickBackdropImage } as MenuItem,
        {
          t: 'item',
          label: t('d.set.backdrop.clear'),
          act: () => {
            setBackdropImage(null);
            if (prefs().backdrop === 'image') setPref('backdrop', 'dots');
            say(t('d.set.backdrop.cleared'));
          },
        } as MenuItem,
      ] : []),
      { t: 'sep' },
      // the backdrop also fills the work area behind a floating or docked Playlist: bring it back here
      U.playlistOpen
        ? { t: 'item', label: t('b.dk.panelMax', { name: paneName('pl') }), act: maximizePlaylist }
        : { t: 'item', label: t('d.set.backdrop.showPl'), act: openPlaylist },
    ];
    openMenu(e.clientX, e.clientY, items);
  };

  return (
    <div
      ref={root}
      class={['pl-backdrop', 'bd-' + effectiveStyle(), { 'bd-react': prefs().backdropReact }]}
      data-playlist-backdrop
      data-backdrop-style={effectiveStyle()}
      aria-label={t('d.ui.pn.playlist')}
      onContextMenu={onMenu}
    >
      <Show when={effectiveStyle() === 'image' && backdropImage()}>{url => (
        <div class="pl-backdrop-img" style={{ 'background-image': `url("${url()}")` }} />
      )}</Show>
      <Show when={effectiveStyle() === 'aurora'}>
        <div class="pl-backdrop-aurora" aria-hidden="true" />
      </Show>
      <Show when={CANVAS_STYLES.has(effectiveStyle())}>
        <canvas ref={cv} class="pl-backdrop-cv" aria-hidden="true" />
      </Show>
    </div>
  );
}
