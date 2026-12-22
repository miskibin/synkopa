// Configurable workspace backdrop shown when the Playlist is hidden (#693).
// Defaults to the quiet studio dot-grid; offers scenes drawn from the project itself (Song map,
// Key & notes, Mix stage, Signal grid, Schematic, Horizon, Harmonic mesh, Note halo — backdropScenes.ts),
// theme-matched presets and a custom photo. Scenes react to the live Mixer, notes and playhead
// with cached static layers, zero per-frame allocations, an idle stop and full reduced-motion support.
import { Show } from 'solid-js';
import { createSignal, onCleanup, onMount } from '../lib/reactive';
import { t } from '../lib/i18n';
import { sampleMixBands, type BandLevels } from '../lib/backdropAudio';
import { BACKDROP_STYLES, prefs, setPref, type BackdropStyle } from '../state/prefs';
import { backdropImage, pickBackdropImage, setBackdropImage } from '../state/backdropImage';
import { maximizePlaylist, openPlaylist, paneName } from '../state/docking';
import { midiHeld } from '../state/midi';
import { curPat } from '../state/pattern';
import { songKey } from '../state/songKey';
import { arrVersion, projVersion, rawOf, S } from '../state/store';
import { curBeat, tele } from '../state/telemetry';
import { typingHeld } from '../state/typingKeys';
import { openMenu, say, U, type MenuItem } from '../state/ui';
import { addFrameTask, Layer, releaseCanvases } from '../ui/frameLoop';
import { wakeFrames } from '../lib/wake';
import { motionOK } from '../ui/editMotion';
import { theme } from '../ui/theme';
import { useSize } from './patternShared';
import * as Sc from './backdropScenes';
import { BackdropPanel } from './BackdropPicker';
import { backdropLabel, fmtTime, isCalm, isScene, sceneOpts, sceneText } from './backdropLook';

export { backdropLabel } from './backdropLook';

export function PlaylistBackdrop() {
  let root!: HTMLDivElement;
  let cv: HTMLCanvasElement | undefined;
  const size = useSize(() => root);
  const [panel, setPanel] = createSignal(false);

  const style = (): BackdropStyle => prefs().backdrop;
  const effectiveStyle = (): BackdropStyle => (style() === 'image' && !backdropImage() ? 'dots' : style());

  onMount(() => {
    // Pre-allocated mutable state (zero GC pressure inside rAF)
    const rawBands: BandLevels = { low: 0, mid: 0, high: 0, master: 0, pan: 0 };
    const L = Sc.newLive();
    const st = new Sc.SceneState();
    const layer = new Layer();
    onCleanup(() => releaseCanvases(cv, layer));
    const ctx = {} as Sc.SceneCtx;
    let drawing: Sc.SceneId = 'songmap';
    const drawStaticFn = (lg: CanvasRenderingContext2D, W: number, H: number) => Sc.drawStatic(drawing, lg, W, H, ctx);
    // the song index: rebuilt when the arrangement changes, or when what it is built from beyond
    // the clips does (insert order, mutes and solos, pitches, tempo and signature maps)
    let idx: Sc.SongIndex | null = null, idxVer = -1, idxArr = -1, idxPv = -1, idxSig = '';
    let bands: ('low' | 'mid' | 'high')[] = [], bandsVer = -1;
    let markerSig = '', markerVer = -1;
    let tx: Sc.SceneText | null = null, tk = '';
    let keyRef: unknown = null, langRef = '';
    const keyObj = { root: 0, scale: 0, none: true };
    let staticKey = '', skStyle = '', skIdx = -1, skMarks = '', skTk = '';
    let skOpts: Sc.SceneOpts | null = null;
    let opts = sceneOpts(), optsRef = prefs();
    const hz: Sc.HorizonText = { bpm: 120, key: '', sec: 0, total: 0 };
    // what the last drawn frame showed: any change redraws a settled scene (a seek while stopped,
    // a pan or an option), not only playback
    let drawnPv = -1, drawnOpts: Sc.SceneOpts | null = null, drawnTx: Sc.SceneText | null = null;
    const sch: Sc.SchematicText = { bpm: '', pattern: '', time: '', tracks: '', bar: '' };
    let schSec = -1, schBar = -1, schBpm = 0;
    let schPat: unknown = null;

    let phase = 0;
    let lastEnergy = -1;
    let lastW = 0, lastH = 0, lastStyle = '', lastStatic = '';
    let settled = false;
    let lastPx = -1, lastEpoch = -1, notesLit = false;
    let lastT = performance.now();

    // meter ballistics; calm motion rises a third as fast, falls about half as fast and swings less
    let calm = false;
    const pcCalm = new Float32Array(12);
    const smooth = (curVal: number, raw: number, decay: number) => {
      const shaped = raw > 0.002 ? Math.pow(raw, 0.72) * (calm ? 0.75 : 1) : 0;
      const next = shaped > curVal ? curVal + (shaped - curVal) * (calm ? 0.12 : 0.34) : curVal * (calm ? Math.pow(decay, 0.45) : decay);
      return next < 0.002 ? 0 : next;
    };

    onCleanup(addFrameTask(now => {
      if (document.hidden || !root?.isConnected) return;
      const cur = effectiveStyle();
      const react = prefs().backdropReact && motionOK();
      const dt = Math.min(0.1, Math.max(0, (now - lastT) / 1000));
      lastT = now;
      const proj = rawOf(S.project);
      if (optsRef !== prefs()) { optsRef = prefs(); opts = sceneOpts(); }
      calm = opts.calm === true;
      st.calm = calm;

      // Mixer bands (Low / Mid / High / Master / Pan)
      if (react) sampleMixBands(tele.frame.ins, proj.inserts, proj.channels, rawBands);
      else rawBands.low = rawBands.mid = rawBands.high = rawBands.master = rawBands.pan = 0;
      L.low = smooth(L.low, rawBands.low, 0.88);
      L.mid = smooth(L.mid, rawBands.mid, 0.9);
      L.high = smooth(L.high, rawBands.high, 0.84);
      L.master = smooth(L.master, rawBands.master, 0.9);
      L.pan += (rawBands.pan - L.pan) * 0.12;
      if (Math.abs(L.pan) < 1e-4) L.pan = 0;

      // the CSS presets (aurora, photo) glow with the master
      const rounded = Math.round(L.master * 1000) / 1000;
      if (rounded !== lastEnergy) { lastEnergy = rounded; wakeFrames(); root.style.setProperty('--bd-energy', String(rounded)); }
      if (!isScene(cur) || !cv) { lastStyle = cur; return; }

      // per-insert levels: the scenes that draw the mixer
      const nIns = Math.min(proj.inserts.length, Sc.MAX_INS);
      let anyLv = false;
      if (cur === 'songmap' || cur === 'stage' || cur === 'schematic' || cur === 'glyphs' || cur === 'horizon') {
        for (let i = 0; i < nIns; i++) {
          const e = react ? tele.frame.ins.get(proj.inserts[i].id) : undefined;
          L.lv[i] = smooth(L.lv[i], e ? Math.min(1, Math.max(e.l, e.r)) : 0, 0.86);
          if (L.lv[i] > 0) anyLv = true;
          // the stage's depth follows how loud each insert has been lately (kept while stopped)
          if (e && tele.frame.playing) {
            const rms = Math.min(1, Math.max(e.rl, e.rr));
            L.loud[i] += (rms - L.loud[i]) * Math.min(1, dt * 0.8);
          }
        }
      }
      // with React to music off (or reduced motion) playback does not move the scene: the
      // position follows only seeks made while stopped
      const playing = tele.frame.playing;
      if (react || !playing) L.beat = curBeat();
      L.playing = react && playing;
      L.patStep = react && tele.frame.patBeat >= 0 ? tele.frame.patBeat * 4 : -1;
      L.time += dt;

      const av = arrVersion();
      const pv = projVersion();
      let rebuild = av !== idxArr || !idx;
      if (!rebuild && pv !== idxPv) { const sig = Sc.songIndexSig(proj); rebuild = sig !== idxSig; idxSig = sig; }
      if (rebuild) { idxArr = av; idxPv = pv; idxSig = Sc.songIndexSig(proj); idx = Sc.buildSongIndex(proj); idxVer++; }
      idxPv = pv;
      Sc.songClock(idx!, L.beat, L);
      const lp = L.patStep >= 0 ? curPat() : undefined;
      L.patLen = lp ? lp.len * 4 : 0;
      if (pv !== markerVer) {
        markerVer = pv;
        let sig = '';
        for (const m of proj.markers ?? []) sig += m.at + ':' + m.name + '|';
        markerSig = sig;
      }
      if (cur === 'stage' && pv !== bandsVer) { bandsVer = pv; bands = Sc.insertBands(proj); }

      // notes: held keys, the looping pattern, else the pattern clips under the playhead
      let anyNote = false;
      if (react && (cur === 'keys' || cur === 'glyphs' || cur === 'constellation' || cur === 'harmony')) {
        Sc.sampleNotes(L, idx, midiHeld(), typingHeld(), lp, st.active, cur === 'keys' || cur === 'harmony');
        for (let k = 0; k < 128; k++) if (L.notes[k] > 0) { anyNote = true; break; }
        notesLit = anyNote;
      } else if (notesLit) {
        notesLit = false;
        L.notes.fill(0); L.pc.fill(0); L.hits.fill(0);
      }
      // calm motion: the pitch classes (Harmonic mesh, Note halo) fade in and out instead of switching
      if (calm) {
        for (let k = 0; k < 12; k++) {
          pcCalm[k] += (L.pc[k] - pcCalm[k]) * Math.min(1, dt * 3);
          if (pcCalm[k] < 0.01) pcCalm[k] = 0; else anyNote = true;
          L.pc[k] = pcCalm[k];
        }
      } else pcCalm.set(L.pc);

      const key = songKey();
      const lang = prefs().lang;
      if (key !== keyRef || lang !== langRef || !tx) {
        keyRef = key; langRef = lang;
        keyObj.root = key.root; keyObj.scale = key.scale; keyObj.none = key.from === 'none';
        tk = `${lang}|${keyObj.root}|${keyObj.scale}|${keyObj.none}`;
        tx = sceneText(keyObj);
      }
      // the static layer's key, rebuilt only when one of its inputs changed (no string per frame)
      if (cur !== skStyle || idxVer !== skIdx || markerSig !== skMarks || tk !== skTk || opts !== skOpts) {
        skStyle = cur; skIdx = idxVer; skMarks = markerSig; skTk = tk; skOpts = opts;
        staticKey = Sc.HAS_STATIC.has(cur) ? `${cur}|${idxVer}|${markerSig}|${tk}|${opts.intensity}|${opts.trackColors}|${opts.info}` : '';
      }

      const { w, h } = size();
      if (w < 4 || h < 4) return;
      const resized = w !== lastW || h !== lastH || cur !== lastStyle || staticKey !== lastStatic || theme.epoch !== lastEpoch;

      // what moves: the playhead (by a pixel on the song map), levels, notes, trails, idle drift
      const px = cur === 'songmap' && idx ? Math.round((L.beat / idx.len) * w * 2) : Math.round(L.beat * 64);
      const moving = px !== lastPx;
      const changed = pv !== drawnPv || opts !== drawnOpts || tx !== drawnTx;
      const active = anyLv || anyNote || L.master > 0 || L.low > 0 || L.mid > 0 || L.high > 0 || st.busy() || moving;
      const drift = react && cur === 'constellation';
      if (!resized && !active && !drift && !changed && settled) return;
      wakeFrames();
      lastPx = px; drawnPv = pv; drawnOpts = opts; drawnTx = tx;

      lastW = w; lastH = h; lastStyle = cur; lastStatic = staticKey; lastEpoch = theme.epoch;
      if (react) phase += dt * (calm ? 0.36 + L.master * 1.2 : 0.72 + L.master * 3.9);
      st.tick(react ? dt : 1);
      if (cur === 'horizon') {
        Sc.horizonFeed(st, L, react ? dt : 1);
        hz.bpm = proj.bpm; hz.key = tx!.keyName; hz.sec = L.sec; hz.total = idx!.n ? Sc.secOf(idx!, idx!.len) : 0;
      }

      // schematic labels: rebuilt when their values change
      if (cur === 'schematic') {
        const sec = Math.floor(L.sec);
        const pat = curPat();
        const bar = L.bar + 1;
        if (sec !== schSec || pat !== schPat || bar !== schBar || proj.bpm !== schBpm) {
          schSec = sec; schPat = pat; schBar = bar; schBpm = proj.bpm;
          sch.bpm = `${Math.round(proj.bpm)} BPM`;
          sch.pattern = pat ? `P.${String(proj.patterns.findIndex(x => x.id === pat.id) + 1).padStart(2, '0')}` : '';
          sch.time = `T ${fmtTime(L.sec)} / ${fmtTime(idx ? Sc.secOf(idx, idx.len) : 0)}`;
          sch.tracks = `TRK ${String(proj.tracks.length).padStart(2, '0')}`;
          sch.bar = String(bar).padStart(2, '0');
        }
      }

      ctx.hz = hz;
      ctx.pat = lp;
      ctx.p = proj; ctx.idx = idx!; ctx.bands = bands; ctx.key = keyObj; ctx.s = st; ctx.L = L; ctx.o = opts; ctx.tx = tx; ctx.sch = sch; ctx.phase = phase;

      // Cap DPR at 1.5 for backdrop visuals: visually identical on soft layers, much lower fill cost on HiDPI
      const dpr = Math.min(window.devicePixelRatio || 1, 1.5);
      ctx.dpr = dpr;
      const pw = Math.max(1, Math.round(w * dpr)), phh = Math.max(1, Math.round(h * dpr));
      if (cv.width !== pw || cv.height !== phh) { cv.width = pw; cv.height = phh; }
      const g = cv.getContext('2d');
      if (!g) return;
      g.setTransform(1, 0, 0, 1, 0, 0);
      g.clearRect(0, 0, pw, phh);
      if (Sc.HAS_STATIC.has(cur)) {
        drawing = cur;
        const img = layer.get(w, h, staticKey, drawStaticFn, dpr);
        g.drawImage(img as CanvasImageSource, 0, 0);
      }
      g.setTransform(dpr, 0, 0, dpr, 0, 0);
      Sc.drawOverlay(cur, g, w, h, ctx);
      settled = !active && !drift;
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
      { t: 'item', label: t('d.set.backdrop.customize'), act: () => setPanel(true) },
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
      class={['pl-backdrop', 'bd-' + effectiveStyle(), { 'bd-react': prefs().backdropReact, 'bd-calm': isCalm(effectiveStyle()) }]}
      style={{ '--bd-int': String(prefs().backdropIntensity) }}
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
      <Show when={isScene(effectiveStyle())}>
        <canvas ref={cv} class="pl-backdrop-cv" aria-hidden="true" />
      </Show>
      <button type="button" class={['bd-gear', { on: panel() }]} aria-expanded={panel() ? 'true' : 'false'}
        title={t('d.set.backdrop.customize')} aria-label={t('d.set.backdrop.customize')}
        onClick={() => setPanel(!panel())}>
        <svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" aria-hidden="true">
          <path d="M4 7h10M18 7h2M4 17h4M12 17h8" /><circle cx="16" cy="7" r="2" /><circle cx="10" cy="17" r="2" />
        </svg>
      </button>
      <Show when={panel()}>
        <BackdropPanel close={() => setPanel(false)} />
      </Show>
    </div>
  );
}
