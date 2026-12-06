// The tempo and key dialog's Chords section (an audio clip). What a musician usually wants is the progression the
// song cycles, so that leads: the loops the engine found (verse, chorus…) as cards with their chords in time, how
// often and where they play, one picked; "Send to piano roll" writes the picked loop as a pattern of its own length
// whose clip repeats it under the song. For anything else (a bridge, a turnaround) the strip below shows every
// chord on the clip's bars: drag to pick bars (Alt: beats), drag a picked edge to move it, Shift+click to extend,
// click a chord to pick it, double-click for the whole clip.
import { createMemo, For, Show, untrack } from 'solid-js';
import { createSignal, effect, onCleanup, onMount } from '../lib/reactive';
import { be } from '../api/backend';
import { ERR_NO_CHORD_MODEL } from '../api/errors';
import type { ChordAnalysis, ChordLoop, ChordSegment, Id } from '../api/types';
import { chordsIn, defaultChordRange, foldRepeats, romanNumeral } from '../lib/chords';
import { fmtBytes, fmtPos } from '../lib/format';
import { t } from '../lib/i18n';
import { barAt, beatAtBar, compiledSig } from '../lib/signatures';
import { CHORDS, installChordModel, refreshChordModel, sendChordsToRoll, setChordDetail } from '../state/chords';
import { channels, selChan } from '../state/pattern';
import { S } from '../state/store';
import { Segmented } from '../ui/Knob';
import { radioKeys } from '../ui/radioKeys';

/** "Bars 5–8" for whole bars, else the positions: "5.3 – 7.1". */
function spanText(a: number, b: number): string {
  const sig = compiledSig(S.project.sigPoints);
  const ba = barAt(sig, a + 1e-6), bb = barAt(sig, b - 1e-6);
  if (Math.abs(beatAtBar(sig, ba) - a) < 1e-6 && Math.abs(beatAtBar(sig, bb + 1) - b) < 1e-6)
    return bb <= ba ? t('d.chords.bar', { a: ba + 1 }) : t('d.chords.bars', { a: ba + 1, b: bb + 1 });
  return t('d.chords.span', { a: fmtPos(a), b: fmtPos(b) });
}

/** Where a loop plays: "Bars 1–16, 25–40". */
function spansText(l: ChordLoop): string {
  const sig = compiledSig(S.project.sigPoints);
  const parts = l.spans.map(([a, b]) => { const x = barAt(sig, a + 1e-6) + 1, y = barAt(sig, b - 1e-6) + 1; return x === y ? `${x}` : `${x}–${y}`; });
  return t(parts.length === 1 && !parts[0].includes('–') ? 'd.chords.bar' : 'd.chords.barsList', { a: parts.join(', ') });
}

/** "(Am F C G) ×6 · Dm E": a chord run with its repeats folded. */
const foldedText = (segs: readonly ChordSegment[]) =>
  foldRepeats(segs.map(s => s.name)).map(g => (g.times > 1 ? `(${g.names.join(' ')}) ×${g.times}` : g.names.join(' '))).join(' · ');

/** A, B, C…: the loops are named like song sections. */
const loopLetter = (i: number) => String.fromCharCode(65 + i);
const minor = (s: ChordSegment) => s.quality === 'min' || s.quality === 'm7' || s.quality === 'dim';

/** Fewest pixels per beat on the strip: a one-bar chord keeps room for its name (the strip scrolls). */
const MIN_PX_PER_BEAT = 8;
/** A press this close to a picked edge moves that edge. */
const EDGE_PX = 6;

type Pick = { loop: number } | { range: [number, number] };

/** `keyRoot`/`minor`: the key picked in the dialog (of the audio as recorded; the chords' Roman numerals follow it
 *  and the clip's own transposition). */
export function ChordsPanel(props: { clipId: Id; keyRoot?: number | null; minor?: boolean }) {
  const clip = () => S.project.clips.find(c => c.id === props.clipId);
  const [res, setRes] = createSignal<ChordAnalysis | null>(null);
  const [loading, setLoading] = createSignal(false);
  const [err, setErr] = createSignal<string | null>(null);
  const [needModel, setNeedModel] = createSignal(false);
  const [pick, setPick] = createSignal<Pick | null>(null);
  // the last range picked on the strip, kept while a loop is picked so "Part of the clip" returns to it
  const [lastRange, setLastRange] = createSignal<[number, number] | null>(null);
  const [busy, setBusy] = createSignal(false);
  // a melodic channel the musician has selected, else a new piano
  const melodic = () => channels().filter(c => c.kind !== 'sample');
  const [channel, setChannel] = createSignal<Id | null>(untrack(() => { const c = selChan(); return c && c.kind !== 'sample' ? c.id : null; }));
  refreshChordModel();

  // what the chords depend on: the clip's place, region, speed and pitch, the tempo and signatures
  const key = createMemo(() => {
    const c = clip();
    return c ? [c.id, c.start, c.len, c.offset, c.stretch ?? 1, c.pitch ?? 0, !!c.resample, !!c.rev, !!c.norm, c.ref, S.project.bpm,
      JSON.stringify(S.project.sigPoints ?? []), CHORDS.detail].join('|') : '';
  });
  // bumped when the model has been installed
  const [installed, setInstalled] = createSignal(0);
  let req = 0;
  effect(() => {
    if (!key()) return;
    installed();
    const id = ++req;
    setLoading(true); setErr(null);
    be().chordsAnalyze(props.clipId, CHORDS.detail)
      .then(r => {
        if (id !== req) return;
        setNeedModel(false); setRes(r);
        const fits = (g: [number, number]) => g[0] >= r.start - 1e-6 && g[1] <= r.end + 1e-6;
        const loop = S.project.loop;
        const last = lastRange();
        if (!last || !fits(last)) setLastRange(defaultChordRange(r, loop));
        // keep the musician's pick while it still applies; else a Playlist time selection over the clip, the
        // longest-playing loop, or the whole clip
        const cur = pick();
        if (cur && 'range' in cur && fits(cur.range)) return;
        if (cur && 'loop' in cur && cur.loop < r.loops.length) return;
        const sel = !!loop && loop.b > r.start + 1e-6 && loop.a < r.end - 1e-6;
        setPick(!sel && r.loops.length ? { loop: 0 } : { range: defaultChordRange(r, loop) });
      })
      .catch(e => {
        if (id !== req) return;
        const msg = String((e as Error)?.message ?? e);
        if (msg.startsWith(ERR_NO_CHORD_MODEL)) { setNeedModel(true); setRes(null); } else setErr(msg);
      })
      .finally(() => { if (id === req) setLoading(false); });
  });

  const pickedLoop = () => { const p = pick(), r = res(); return p && 'loop' in p && r ? r.loops[p.loop] ?? null : null; };
  const range = () => { const p = pick(); return p && 'range' in p ? p.range : null; };
  const setRange = (g: [number, number]) => { setPick({ range: g }); setLastRange(g); };
  const picked = () => { const r = res(), g = range(); return r && g ? chordsIn(r.segments, g[0], g[1]) : []; };
  const canSend = () => !!pickedLoop() || picked().length > 0;
  const send = async () => {
    const r = res(), p = pick();
    if (!r || !p || !canSend() || busy()) return;
    setBusy(true);
    const where = 'loop' in p ? { loop: p.loop } : { from: p.range[0], to: p.range[1] };
    // the detail that produced the loops on screen (a Simple/Detailed switch may still be analysing)
    await sendChordsToRoll({ clipId: r.clipId, ...where, detail: r.detail, channel: channel() });
    setBusy(false);
  };
  const size = () => fmtBytes(CHORDS.model?.bytes ?? 0);
  /** The chord's Roman numeral in the picked key, as the clip sounds. */
  const numeral = (s: ChordSegment) => {
    const r = res();
    return props.keyRoot == null || !r ? '' : romanNumeral(s.root, s.quality, props.keyRoot + r.transpose, !!props.minor);
  };
  const pickedIndex = () => { const p = pick(); return p && 'loop' in p ? p.loop : -1; };

  return (
    <div class="chords" data-chords>
      <div class="row" style={{ 'justify-content': 'space-between', gap: '8px' }}>
        <span class="tag9">{t('d.chords.title')}</span>
        <Show when={res()}>
          <Segmented small options={[t('d.chords.full'), t('d.chords.simple')]} value={() => (CHORDS.detail === 'simple' ? 1 : 0)}
            pick={i => setChordDetail(i === 1 ? 'simple' : 'full')} title={t('d.chords.detailTip')} />
        </Show>
      </div>

      <Show when={needModel()}>
        <div class="chords-box">
          <span>{t('d.chords.modelNeeded', { size: size() })}</span>
          <span class="mono sel-text chords-lic ell" title={CHORDS.model?.licenseNote}>{t('d.stems.license')}: {CHORDS.model?.licenseUrl?.replace(/^https?:\/\//, '')}</span>
          <Show when={CHORDS.download != null} fallback={
            <div class="row" style={{ 'justify-content': 'flex-end', gap: '8px' }}>
              <Show when={CHORDS.error}><span class="chords-err" role="alert">{CHORDS.error}</span></Show>
              <button class="smallbtn primary" data-chords-download onClick={() => void installChordModel().then(ok => { if (ok) setInstalled(n => n + 1); })}>
                {CHORDS.error ? t('d.stems.retry') : t('d.chords.download', { size: size() })}
              </button>
            </div>
          }>
            <div class="stems-bar" role="progressbar" aria-label={t('d.chords.downloading')} aria-valuemin={0} aria-valuemax={100} aria-valuenow={Math.round((CHORDS.download ?? 0) * 100)}>
              <div style={{ width: (CHORDS.download ?? 0) * 100 + '%' }} />
            </div>
          </Show>
        </div>
      </Show>

      <Show when={loading() && !res() && !needModel()}>
        <div class="row" style={{ gap: '8px', color: 'var(--fg3)', padding: '6px 0' }}><div class="spin" /><span>{t('d.chords.analyzing')}</span></div>
      </Show>
      <Show when={err()}>
        <div class="note err">{err()}</div>
      </Show>

      <Show when={res()}>
        {r => (
          <Show when={r().segments.length} fallback={<span class="note">{t('d.chords.none')}</span>}>
            <div class={['chords-loops', { dim: loading() }]} role="radiogroup" aria-label={t('d.chords.loops')} onKeyDown={radioKeys} data-chords-loops>
              <For each={r().loops}>
                {(l, i) => <LoopCard loop={l} letter={loopLetter(i())} on={pickedLoop() === l} pick={() => setPick({ loop: i() })} numeral={numeral} />}
              </For>
              <Show when={!r().loops.length}>
                <span class="note">{t('d.chords.noLoop')}</span>
              </Show>
              <button class={['chords-part', { on: !!range() }]} role="radio" aria-checked={range() ? "true" : "false"} data-chords-part
                onClick={() => { setPick({ range: lastRange() ?? [r().start, r().end] }); }}>
                <span class="chords-part-hd">{t('d.chords.part')}</span>
                <span class="chords-part-seq ell" title={range() ? picked().map(s => s.name).join(' ') : ''}>
                  {range() ? spanText(range()![0], range()![1]) + ' — ' + (foldedText(picked()) || t('d.chords.partEmpty')) : t('d.chords.partTip')}
                </span>
              </button>
            </div>

            <div class="chords-strip-hd">
              <span class="tag9">{t('d.chords.allChords')}</span>
              <span class="chords-hint">{t('d.chords.stripHint')}</span>
              <button class="smallbtn chords-whole" onClick={() => setRange([r().start, r().end])} data-chords-whole>{t('d.chords.wholeClip')}</button>
            </div>
            <ChordStrip res={r()} range={range} setRange={setRange} loop={pickedLoop} picked={pickedIndex} pickLoop={i => setPick({ loop: i })} dim={loading()} />

            <div class="row chords-foot">
              <span class="mono chords-range" data-chords-range>
                {pickedLoop()
                  ? t('d.chords.loopFoot', { x: loopLetter(pickedIndex()), bars: pickedLoop()!.bars, bar: barAt(compiledSig(S.project.sigPoints), pickedLoop()!.start + 1e-6) + 1 })
                  : range() ? (picked().length === 1 ? t('d.chords.count1') : t('d.chords.count', { n: picked().length })) : ''}
              </span>
              <div style={{ flex: 1 }} />
              <select class="sel chords-ch" title={t('d.chords.channelTip')} value={channel() ?? ''} data-chords-channel
                onChange={e => setChannel(e.currentTarget.value === '' ? null : Number(e.currentTarget.value))}>
                <option value="">{t('d.chords.newPiano')}</option>
                <For each={melodic()}>{c => <option value={c.id}>{c.name}</option>}</For>
              </select>
              <button class="smallbtn primary" disabled={!canSend() || busy()} onClick={() => void send()} data-chords-send
                title={pickedLoop() ? t('d.chords.sendLoopTip') : t('d.chords.sendTip')}>
                {pickedLoop() ? t('d.chords.sendLoop') : t('d.chords.send')}
              </button>
            </div>
            <Show when={r().transpose !== 0}>
              <span class="note">{t('d.chords.transposed', { n: (r().transpose > 0 ? '+' : '−') + Math.abs(r().transpose) })}</span>
            </Show>
          </Show>
        )}
      </Show>
    </div>
  );
}

/** One loop: its chords drawn in time over its bars (each with its Roman numeral in the key), its length and how
 *  often it plays. Where it plays is lit on the timeline below. */
function LoopCard(p: { loop: ChordLoop; letter: string; on: boolean; pick: () => void; numeral: (s: ChordSegment) => string }) {
  const l = () => p.loop;
  const pct = (b: number) => (b / Math.max(1e-6, l().len)) * 100 + '%';
  const unsure = (s: ChordSegment) => s.confidence < 0.6;
  return (
    <button class={['chords-loop', { on: p.on }]} role="radio" aria-checked={p.on ? 'true' : 'false'} onClick={() => p.pick()} data-chords-loop={p.letter}
      title={spansText(l())}
      aria-label={t('d.chords.loopAria', { x: p.letter, chords: l().chords.map(s => s.name).join(' '), bars: l().bars, n: l().repeats })}>
      <span class="chords-loop-letter">{p.letter}</span>
      <span class="chords-loop-bars">
        <For each={Array.from({ length: l().bars - 1 }, (_, i) => i + 1)}>
          {k => <i class="chords-loop-barline" style={{ left: pct((k * l().len) / l().bars) }} />}
        </For>
        <For each={l().chords}>
          {s => (
            <span class={['chords-loop-chord', minor(s) ? 'minor' : 'major', { unsure: unsure(s) }]}
              style={{ left: pct(s.start), width: `calc(${pct(s.end)} - ${pct(s.start)})` }}
              title={unsure(s) ? t('d.chords.unsure', { name: s.name, n: Math.round(s.confidence * 100) }) : s.name}>
              <b>{s.name}</b>
              <Show when={p.numeral(s)}><small>{p.numeral(s)}</small></Show>
            </span>
          )}
        </For>
      </span>
      <span class="chords-loop-meta">
        <b>×{l().repeats}</b>
        <span>{t(l().bars === 1 ? 'd.chords.loopBars1' : 'd.chords.loopBars', { n: l().bars })}</span>
      </span>
    </button>
  );
}

/** Every chord of the clip on its bars. Drag to pick bars (Alt: beats), drag a picked edge to move it, Shift+click
 *  to extend the pick, click a chord to pick it, double-click for the whole clip. A picked loop outlines its
 *  repetitions. */
function ChordStrip(p: {
  res: ChordAnalysis; range: () => [number, number] | null; setRange: (r: [number, number]) => void; loop: () => ChordLoop | null;
  picked: () => number; pickLoop: (i: number) => void; dim: boolean;
}) {
  let inner!: HTMLDivElement;
  const [width, setWidth] = createSignal(0);
  onMount(() => {
    const ro = new ResizeObserver(() => setWidth(inner.clientWidth));
    ro.observe(inner);
    setWidth(inner.clientWidth);
    onCleanup(() => ro.disconnect());
  });
  const len = () => Math.max(1e-6, p.res.end - p.res.start);
  const pct = (b: number) => ((b - p.res.start) / len()) * 100 + '%';
  const sig = () => compiledSig(S.project.sigPoints);
  // bar numbers: about every 48 px
  const bars = createMemo(() => {
    const pxBar = (width() / len()) * 4 || 1;
    const every = [1, 2, 4, 8, 16, 32, 64].find(n => n * pxBar >= 48) ?? 128;
    const out: { beat: number; n: number }[] = [];
    const s = sig();
    for (let k = barAt(s, p.res.start - 1e-6), g = 0; g < 100_000; k++, g++) {
      const b = beatAtBar(s, k);
      if (b >= p.res.end) break;
      if (b >= p.res.start - 1e-6 && k % every === 0) out.push({ beat: b, n: k + 1 });
    }
    return out;
  });
  const beatAt = (x: number) => {
    const r = inner.getBoundingClientRect();
    const b = p.res.start + ((x - r.left) / Math.max(1, r.width)) * len();
    return Math.min(p.res.end, Math.max(p.res.start, b));
  };
  const clampB = (b: number) => Math.min(p.res.end, Math.max(p.res.start, b));
  /** The nearest bar line (Alt: beat) to `b`. */
  const snap = (b: number, fine: boolean) => {
    if (fine) return clampB(Math.round(b));
    const s = sig(), k = barAt(s, b);
    const a = beatAtBar(s, k), z = beatAtBar(s, k + 1);
    return clampB(b - a < z - b ? a : z);
  };
  /** The bar `b` is in (Alt: its beat). */
  const cell = (b: number, fine: boolean): [number, number] => {
    if (fine) { const a = Math.floor(b); return [clampB(a), clampB(a + 1)]; }
    const s = sig(), k = barAt(s, b);
    return [clampB(beatAtBar(s, k)), clampB(beatAtBar(s, k + 1))];
  };
  const pxPerBeat = () => inner.getBoundingClientRect().width / len();
  const edgeAt = (b: number, g: [number, number] | null) =>
    !g ? -1 : Math.abs(b - g[0]) * pxPerBeat() <= EDGE_PX ? 0 : Math.abs(b - g[1]) * pxPerBeat() <= EDGE_PX ? 1 : -1;
  const down = (e: PointerEvent) => {
    if (e.button !== 0) return;
    const x0 = e.clientX, at = beatAt(x0), g = p.range();
    (e.currentTarget as HTMLElement).setPointerCapture(e.pointerId);
    // a picked edge under the pointer: move it, the other edge stays
    const edge = edgeAt(at, g);
    const fixed = edge === 0 ? g![1] : edge === 1 ? g![0] : null;
    let moved = false;
    const move = (m: PointerEvent) => {
      if (!moved && Math.abs(m.clientX - x0) < 4) return;
      moved = true;
      const b = beatAt(m.clientX);
      if (fixed != null) {
        const s = snap(b, m.altKey);
        if (Math.abs(s - fixed) > 1e-6) p.setRange([Math.min(s, fixed), Math.max(s, fixed)]);
        return;
      }
      // whole bars from the one pressed to the one under the pointer (Alt: beats)
      const c0 = cell(at, m.altKey), c1 = cell(b, m.altKey);
      p.setRange([Math.min(c0[0], c1[0]), Math.max(c0[1], c1[1])]);
    };
    const up = (u: PointerEvent) => {
      window.removeEventListener('pointermove', move); window.removeEventListener('pointerup', up);
      if (moved || fixed != null) return;
      const s = p.res.segments.find(x => at >= x.start && at < x.end);
      const hit: [number, number] = s ? [s.start, s.end] : cell(at, u.altKey);
      // Shift: grow the pick to take in what was clicked
      if (u.shiftKey && g) p.setRange([Math.min(g[0], hit[0]), Math.max(g[1], hit[1])]);
      else p.setRange(hit);
    };
    window.addEventListener('pointermove', move); window.addEventListener('pointerup', up);
  };
  const hover = (e: PointerEvent) => { inner.style.cursor = edgeAt(beatAt(e.clientX), p.range()) >= 0 ? 'ew-resize' : ''; };
  const tip = (s: ChordSegment) => t('d.chords.segTip', { name: s.name, from: fmtPos(s.start), beats: +(s.end - s.start).toFixed(2), n: Math.round(s.confidence * 100) });
  // the picked loop's full repetitions inside its stretches
  const reps = createMemo(() => {
    const l = p.loop();
    if (!l) return [];
    const out: [number, number][] = [];
    for (const [a, b] of l.spans) {
      for (let k = Math.ceil((a - l.start) / l.len - 1e-6); l.start + (k + 1) * l.len <= b + 1e-6; k++) out.push([l.start + k * l.len, l.start + (k + 1) * l.len]);
    }
    return out;
  });

  return (
    <div class={['chords-strip', { dim: p.dim }]}>
      <div class="chords-inner" ref={inner} style={{ 'min-width': len() * MIN_PX_PER_BEAT + 'px' }}
        onPointerDown={down} onPointerMove={hover} onDblClick={() => p.setRange([p.res.start, p.res.end])} data-chords-strip
        title={t('d.chords.stripTip')}>
        <div class="chords-ruler">
          <For each={bars()}>{b => <span style={{ left: pct(b.beat) }}>{b.n}</span>}</For>
        </div>
        {/* the song's form: where each loop plays, by its letter */}
        <div class="chords-form">
          <For each={p.res.loops}>
            {(l, i) => (
              <For each={l.spans}>
                {sp => (
                  <button class={['chords-form-band', { on: p.picked() === i() }]} tabindex={-1} data-chords-band={loopLetter(i())}
                    style={{ left: pct(sp[0]), width: `calc(${pct(sp[1])} - ${pct(sp[0])})` }}
                    title={t('d.chords.bandTip', { x: loopLetter(i()) })}
                    onPointerDown={e => { e.stopPropagation(); }} onClick={() => p.pickLoop(i())}>
                    {loopLetter(i())}
                  </button>
                )}
              </For>
            )}
          </For>
        </div>
        <div class="chords-lane">
          <For each={p.res.segments}>
            {s => (
              <div class={['chords-seg', minor(s) ? 'minor' : 'major']}
                style={{ left: pct(s.start), width: `calc(${pct(s.end)} - ${pct(s.start)})`, opacity: 0.45 + 0.55 * s.confidence }} title={tip(s)}>
                <span>{s.name}</span>
              </div>
            )}
          </For>
        </div>
        <For each={reps()}>{g => <div class="chords-rep" style={{ left: pct(g[0]), width: `calc(${pct(g[1])} - ${pct(g[0])})` }} />}</For>
        <Show when={p.range()}>
          {g => (
            <>
              <div class="chords-shade" style={{ left: 0, width: pct(g()[0]) }} />
              <div class="chords-shade" style={{ left: pct(g()[1]), right: 0 }} />
              <div class="chords-sel" style={{ left: pct(g()[0]), width: `calc(${pct(g()[1])} - ${pct(g()[0])})` }} />
            </>
          )}
        </Show>
      </div>
    </div>
  );
}
