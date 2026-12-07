// The "New song sketch" dialog (the Song Starter): pick a genre and the starter recipes
// (state/starter.ts) compose a playable arrangement — drums on the starter kit, an 808
// bass, chords and a melody, all editable patterns. The "Another" button re-rolls the
// seed shown in the caption; the same seed always produces the same sketch.
import { Show } from 'solid-js';
import { createSignal } from '../lib/reactive';
import { t } from '../lib/i18n';
import * as A from '../state/actions';
import { STYLES, type StarterId } from '../state/starter';
import { setU, U } from '../state/ui';
import { modal } from '../ui/modal';
import { DialogBoundary } from '../ui/PanelBoundary';

export function closeSketch() { setU('starterWin', false); }
export function openSketch() { setU('starterWin', true); }

const newSeed = () => Math.floor(Math.random() * 100000);

export function SketchDialog() {
  const [pick, setPick] = createSignal<StarterId>('lofi');
  const [seed, setSeed] = createSignal(newSeed());
  const create = () => void A.starterCreate(pick(), seed()).then(ok => { if (ok) closeSketch(); });
  return (
    <Show when={U.starterWin}>
      <DialogBoundary name={t('d.starter.title')} close={closeSketch}>
        <div class="overlay" onPointerDown={closeSketch}>
          <div class="dialog upddlg" aria-label={t('d.starter.title')} ref={el => modal(el, { close: closeSketch })} onPointerDown={e => e.stopPropagation()}>
            <div class="hd"><span>{t('d.starter.title')}</span><button aria-label={t('d.upd.btn.close')} onClick={() => closeSketch()}>×</button></div>
            <p class="dlgtext">{t('d.starter.body')}</p>
            <div>
              {STYLES.map(s => (
                <button class={'smallbtn sk-gen' + (pick() === s.id ? ' primary' : '')} aria-pressed={pick() === s.id ? 'true' : 'false'} onClick={() => setPick(s.id)}>
                  <b>{t(`d.starter.${s.id}`)}</b>
                  <span class="sk-desc">{t(`d.starter.${s.id}Desc`)}</span>
                </button>
              ))}
            </div>
            <div class="dlgfoot">
              <button class="smallbtn" title={t('d.starter.diceTip')} onClick={() => setSeed(newSeed())}>{t('d.starter.dice')}</button>
              <span class="dlgtext muted">{t('d.starter.seed', { n: seed() })}</span>
              <button class="smallbtn primary" data-autofocus onClick={create}>{t('d.starter.create')}</button>
            </div>
          </div>
        </div>
      </DialogBoundary>
    </Show>
  );
}
