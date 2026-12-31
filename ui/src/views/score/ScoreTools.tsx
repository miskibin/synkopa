// The toolbar of the Score and Tab views: note values, and how the part is written out.
import { For, Show } from 'solid-js';
import type { StaffLayout } from '../../api/types';
import { t, type TranslationKey } from '../../lib/i18n';
import { barOf, barsText } from '../../lib/pattern';
import { addBar, removeBar } from '../../state/pattern';
import type { Accidental } from '../../lib/spell';
import { prefs, setPref } from '../../state/prefs';
import type { RollCtx } from '../roll/types';
import { lit, SIGN, signGlyph } from './accidental';
import { dotted, isDotted, setValue, VALUES } from './edit';
import { caret, barEdit } from './entry';
import { GLYPHS, type GlyphName } from './glyphs';
import { scoreZoom, setScoreZoom, tuningOf } from './ScoreView';
import { TUNINGS, type TuningId } from './tab';

const NAMES: TranslationKey[] = ['b.pr.val.64', 'b.pr.val.32', 'b.pr.val.16', 'b.pr.val.8', 'b.pr.val.4', 'b.pr.val.2', 'b.pr.val.1'];
const FLAG: (GlyphName | undefined)[] = ['flagUp64', 'flagUp32', 'flagUp16', 'flagUp8'];
/** A note value, from the page's own glyphs. */
function ValueIcon(props: { i: number }) {
  const head = (): GlyphName => (props.i === 6 ? 'headWhole' : props.i === 5 ? 'headHalf' : 'headBlack'), flag = () => FLAG[props.i];
  return (
    <svg width="14" height="19" viewBox="-0.5 -4 3.4 4.7" fill="currentColor" aria-hidden="true">
      <path d={GLYPHS[head()].d} />
      <Show when={props.i < 6}><path d="M1.06 -0.17h0.12v-3.4h-0.12z" stroke="currentColor" stroke-width="0.08" /></Show>
      <Show when={flag()}>{f => <path transform="translate(1.08 -3.5)" d={GLYPHS[f()].d} />}</Show>
    </svg>
  );
}

/** Puts a glyph's middle at the origin. */
const centred = (g: GlyphName) => { const [x0, y0, x1, y1] = GLYPHS[g].box; return `translate(${-(x0 + x1) / 2} ${-(y0 + y1) / 2})`; };
const ACCIDENTALS: { a: Accidental; name: TranslationKey }[] = [{ a: 1, name: 'b.pr.accSharp' }, { a: -1, name: 'b.pr.accFlat' }, { a: 0, name: 'b.pr.accNatural' }];

const STRINGS: { id: TuningId; label: TranslationKey }[] = [
  { id: 'guitar', label: 'b.pr.tun.guitar' }, { id: 'dropD', label: 'b.pr.tun.dropD' }, { id: 'halfDown', label: 'b.pr.tun.halfDown' }, { id: 'wholeDown', label: 'b.pr.tun.wholeDown' },
  { id: 'dadgad', label: 'b.pr.tun.dadgad' }, { id: 'openG', label: 'b.pr.tun.openG' }, { id: 'guitar7', label: 'b.pr.tun.guitar7' },
  { id: 'bass', label: 'b.pr.tun.bass' }, { id: 'bass5', label: 'b.pr.tun.bass5' }, { id: 'ukulele', label: 'b.pr.tun.ukulele' },
];
const NOTE = ['C', 'C♯', 'D', 'E♭', 'E', 'F', 'F♯', 'G', 'A♭', 'A', 'B♭', 'B'];
/** A tuning's open strings, lowest first, as players write them. */
const opened = (id: TuningId) => [...TUNINGS[id]].reverse().map(m => NOTE[m % 12]).join(' ');

export function ScoreTools(props: { ctx: RollCtx; tab: boolean; /** All instruments: each on the staves its notes fit. */ full: boolean; /** The whole song, to read: nothing to edit with. */ song: boolean; /** Turns writing with the keyboard on and off. */ entry: () => void; /** A press on ♯, ♭ or ♮. */ accidental: (a: Accidental) => void; /** Brings a step of the page into view. */ show: (step: number) => void; back: (el: HTMLElement) => void }) {
  const ctx = props.ctx;
  /** The value shown: what the selected notes share, else what the next note gets. */
  const len = () => {
    const ls = [...ctx.sel()].map(i => ctx.notes()[i]).filter(n => n?.ch === ctx.ch().id).map(n => n.len);
    return !ls.length ? ctx.lastLen() : ls.every(l => Math.abs(l - ls[0]) < 1e-6) ? ls[0] : -1;
  };
  const bar = () => barOf(ctx.pt());
  /** One more empty bar to write in, or the last one gone: the same edit as in the Channel Rack. */
  const more = (el: HTMLElement) => { const end = ctx.pt().len * 4; barEdit(ctx, () => { if (addBar(ctx.pt())) props.show(end); }); props.back(el); };
  const fewer = (el: HTMLElement) => { barEdit(ctx, () => removeBar(ctx.pt())); props.back(el); };
  const base = () => (isDotted(len()) ? len() / 1.5 : len());
  return (
    <>
      <Show when={!props.song}>
      <Show when={!props.tab}>
        <button type="button" class={['chip entry', { on: !!caret() }]} aria-pressed={caret() ? 'true' : 'false'} title={t('b.pr.entryTip')} aria-label={t('b.pr.entry')}
          onClick={e => { props.entry(); props.back(e.currentTarget); }}>
          <svg width="18" height="16" viewBox="0 0 18 16" fill="none" stroke="currentColor" stroke-width="1.2" aria-hidden="true">
            <path d="M2 2.5h3M2 13.5h3M3.5 2.5v11" /><ellipse cx="10" cy="11.5" rx="2.6" ry="1.9" fill="currentColor" stroke="none" transform="rotate(-20 10 11.5)" /><path d="M12.4 11V2.5" />
          </svg>
        </button>
      </Show>
      <div class="seg tools values" role="group" aria-label={t('b.pr.valLabel')}>
        <For each={VALUES.map((v, i) => ({ ...v, i })).slice(1)}>{v => (
          <button type="button" class={['chip', { on: Math.abs(base() - v.len) < 1e-6 }]} aria-pressed={Math.abs(base() - v.len) < 1e-6 ? 'true' : 'false'}
            title={t(NAMES[v.i]) + (props.tab ? '' : ' (' + v.key + ')')} aria-label={t(NAMES[v.i])}
            onClick={e => { const dot = isDotted(len()); setValue(ctx, () => (dot ? v.len * 1.5 : v.len)); props.back(e.currentTarget); }}><ValueIcon i={v.i} /></button>
        )}</For>
        <button type="button" class={['chip', { on: isDotted(len()) }]} aria-pressed={isDotted(len()) ? 'true' : 'false'} title={t('b.pr.valDot') + ' (.)'} aria-label={t('b.pr.valDot')}
          onClick={e => { const on = isDotted(len()); setValue(ctx, l => (isDotted(l) === on ? dotted(l) : l)); props.back(e.currentTarget); }}>
          <svg width="10" height="19" viewBox="0 0 10 19" fill="currentColor" aria-hidden="true"><circle cx="5" cy="14" r="2" /></svg>
        </button>
      </div>
      <Show when={!props.tab}>
        <div class="seg tools values" role="group" aria-label={t('b.pr.accLabel')}>
          <For each={ACCIDENTALS}>{x => (
            <button type="button" class={['chip', { on: lit() === x.a }]} aria-pressed={lit() === x.a ? 'true' : 'false'} data-accidental={SIGN[x.a]}
              title={t('b.pr.accTip', { name: t(x.name) })} aria-label={t(x.name)}
              onClick={e => { props.accidental(x.a); props.back(e.currentTarget); }}>
              <svg width="10" height="19" viewBox="-0.8 -1.52 1.6 3.04" fill="currentColor" aria-hidden="true"><path transform={centred(signGlyph(x.a))} d={GLYPHS[signGlyph(x.a)].d} /></svg>
            </button>
          )}</For>
        </div>
      </Show>
      <Show when={props.tab} fallback={<Show when={!props.full}>
        <select class="sel" title={t('b.pr.staffLayoutTip')} value={prefs().scoreLayout}
          onChange={e => { setPref('scoreLayout', e.currentTarget.value as StaffLayout | 'auto'); props.back(e.currentTarget); }}>
          <option value="auto">{t('b.pr.staffAuto')}</option>
          <option value="grand">{t('b.pr.staffGrand')}</option>
          <option value="treble">{t('b.pr.staffTreble')}</option>
          <option value="bass">{t('b.pr.staffBass')}</option>
        </select></Show>}>
        <select class="sel tuning" title={t('b.pr.tunTip') + ' · ' + opened(tuningOf(ctx))} value={prefs().tabTuning}
          onChange={e => { setPref('tabTuning', e.currentTarget.value as TuningId | 'auto'); props.back(e.currentTarget); }}>
          <option value="auto">{t('b.pr.tunAuto', { name: t(tuningOf(ctx) === 'bass' ? 'b.pr.tun.bass' : 'b.pr.tun.guitar') })}</option>
          <For each={STRINGS}>{s => <option value={s.id}>{t(s.label)} — {opened(s.id)}</option>}</For>
        </select>
        <button type="button" class={['chip', { on: prefs().tabStaff }]} aria-pressed={prefs().tabStaff ? 'true' : 'false'} title={t('b.pr.tabStaffTip')}
          onClick={e => { setPref('tabStaff', !prefs().tabStaff); props.back(e.currentTarget); }}>{t('b.pr.tabStaff')}</button>
      </Show>
      <div class="bars" role="group" aria-label={t('b.st.patLen')}>
        <button type="button" disabled={ctx.pt().len <= bar() + 1e-6} title={t('b.pm.removeBarTitle')} aria-label={t('b.pm.removeBar')} onClick={e => fewer(e.currentTarget)}>−</button>
        <span class="mono">{barsText(ctx.pt().len / bar())}</span>
        <button type="button" title={t('b.pm.addBarTitle')} aria-label={t('b.pm.addBar')} onClick={e => more(e.currentTarget)}>+</button>
      </div>
      </Show>
      <Show when={scoreZoom() != null}>
        <button type="button" class="chip" title={t('b.pr.scoreFitTip')} onClick={e => { setScoreZoom(null); props.back(e.currentTarget); }}>{t('b.pr.scoreFit')}</button>
      </Show>
    </>
  );
}
