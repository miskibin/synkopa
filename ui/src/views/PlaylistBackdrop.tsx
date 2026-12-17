// Configurable workspace backdrop shown when the Playlist is hidden (#693).
// Defaults to the quiet studio dot-grid; offers curated theme-matched presets, a custom photo,
// and subtle Master-audio-reactive motion (respecting prefers-reduced-motion and doing zero work
// while the Playlist is visible).
import { Show } from 'solid-js';
import { onCleanup, onMount } from '../lib/reactive';
import { t } from '../lib/i18n';
import { BACKDROP_STYLES, prefs, setPref, type BackdropStyle } from '../state/prefs';
import { backdropImage, pickBackdropImage, setBackdropImage } from '../state/backdropImage';
import { togglePlaylist } from '../state/docking';
import { tele } from '../state/telemetry';
import { openMenu, say, type MenuItem } from '../state/ui';
import { addFrameTask } from '../ui/frameLoop';
import { motionOK } from '../ui/editMotion';
import { useSize } from './patternShared';

export function backdropLabel(style: BackdropStyle): string {
  return t(`d.set.backdrop.${style}`);
}

export function PlaylistBackdrop() {
  let root!: HTMLDivElement;
  let cv: HTMLCanvasElement | undefined;
  const size = useSize(() => root);

  const style = (): BackdropStyle => prefs().backdrop;
  const effectiveStyle = (): BackdropStyle => (style() === 'image' && !backdropImage() ? 'dots' : style());

  onMount(() => {
    let energy = 0;
    let phase = 0;
    let lastEnergy = -1;
    let lastW = 0, lastH = 0;
    let lastStyle = '';
    let settled = false;

    const readColors = () => {
      const cs = getComputedStyle(root);
      return {
        blue: cs.getPropertyValue('--blue').trim() || '#4f8ef7',
        green: cs.getPropertyValue('--green').trim() || '#5fbf8a',
        line: cs.getPropertyValue('--line2').trim() || 'rgba(255,255,255,0.12)',
      };
    };

    const drawPulse = (canvas: HTMLCanvasElement, w: number, h: number, lv: number, ph: number) => {
      const dpr = Math.min(window.devicePixelRatio || 1, 2);
      const pw = Math.max(1, Math.round(w * dpr));
      const phPx = Math.max(1, Math.round(h * dpr));
      if (canvas.width !== pw || canvas.height !== phPx) {
        canvas.width = pw;
        canvas.height = phPx;
      }
      const g = canvas.getContext('2d');
      if (!g) return;
      g.setTransform(dpr, 0, 0, dpr, 0, 0);
      g.clearRect(0, 0, w, h);

      const { blue, green, line } = readColors();
      const cx = w * 0.5;
      const cy = h * 0.46;
      const baseR = Math.min(w, h) * 0.16;

      // Soft reactive studio halo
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

      // Three calm concentric studio rings
      for (let i = 0; i < 3; i++) {
        const spread = 1 + i * 0.55 + lv * (0.28 + i * 0.16);
        const r = baseR * spread;
        g.save();
        g.strokeStyle = i === 0 ? blue : i === 1 ? green : line;
        g.globalAlpha = (i === 2 ? 0.18 : 0.14) + lv * (0.26 - i * 0.06);
        g.lineWidth = i === 0 ? 1.5 : 1;
        g.beginPath();
        g.arc(cx, cy, r, 0, Math.PI * 2);
        g.stroke();
        g.restore();
      }

      // Subtle horizontal studio wave across the center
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
        const env = Math.sin(f * Math.PI); // taper smoothly to 0 at edges
        const y = cy + Math.sin(f * Math.PI * 4 + ph) * amp * env * env;
        if (i === 0) g.moveTo(x, y);
        else g.lineTo(x, y);
      }
      g.stroke();
      g.restore();
    };

    onCleanup(addFrameTask(() => {
      if (document.hidden || !root?.isConnected) return;
      const cur = effectiveStyle();
      const react = prefs().backdropReact && motionOK();
      const peak = react ? tele.frame.ins.get(0) : undefined;
      const raw = peak ? Math.min(1, Math.max(peak.l, peak.r)) : 0;
      const target = raw > 0.002 ? Math.pow(raw, 0.72) : 0;
      // Fast attack, smooth studio decay
      energy = target > energy ? energy + (target - energy) * 0.34 : energy * 0.9;
      if (energy < 0.002) energy = 0;

      // Update CSS energy variable for aurora / image subtle reactive glow
      const rounded = Math.round(energy * 1000) / 1000;
      if (rounded !== lastEnergy) {
        lastEnergy = rounded;
        root.style.setProperty('--bd-energy', String(rounded));
      }

      if (cur !== 'pulse' || !cv) {
        lastStyle = cur;
        return;
      }

      const { w, h } = size();
      if (w < 4 || h < 4) return;
      const resized = w !== lastW || h !== lastH || cur !== lastStyle;
      if (!resized && settled && energy === 0) return;

      lastW = w;
      lastH = h;
      lastStyle = cur;
      if (react) phase += 0.014 + energy * 0.08;
      drawPulse(cv, w, h, energy, phase);
      settled = energy === 0 && !react;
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
      { t: 'item', label: t('d.set.backdrop.showPl'), act: togglePlaylist },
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
      <Show when={effectiveStyle() === 'pulse'}>
        <canvas ref={cv} class="pl-backdrop-cv" aria-hidden="true" />
      </Show>
    </div>
  );
}
