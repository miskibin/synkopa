// Pump's curve buttons: two rows, one column per group (four for the sidechain curves), each
// button drawing its curve with the current Slope. A click loads the curve (one undo step).
import { For } from 'solid-js';
import type { Fx } from '../../api/types';
import { t, tName } from '../../lib/i18n';
import { buttonOrder, curveGain } from '../../lib/pump';
import * as A from '../../state/actions';
import { commit } from '../../state/edit';
import { findFx, plain, S } from '../../state/store';
import { say } from '../../state/ui';
import { pumpSlope } from './pump';

const BW = 36, BH = 18;

export function PumpCurves(props: { fx: Fx }) {
  const curves = () => S.catalog?.pump ?? [];
  const rows = () => buttonOrder(curves());
  const cur = () => Math.round(props.fx.params.curve ?? 0);
  const path = (i: number) => {
    const c = curves()[i], s = pumpSlope(props.fx); let d = '';
    for (let k = 0; k <= 40; k++) { const p = k / 40; d += (k ? 'L' : 'M') + (2 + p * (BW - 4)).toFixed(1) + ' ' + (2 + (1 - curveGain(c, p, s)) * (BH - 4)).toFixed(1); }
    return d;
  };
  const label = (i: number) => {
    const c = curves()[i];
    return t(('c.fx.pump.grp.' + c.group) as Parameters<typeof t>[0]) + ' · ' + tName(c.name);
  };
  const pick = (i: number) => {
    if (i === cur()) return;
    const f = findFx(props.fx.id)?.f; if (!f) return;
    commit([A.fxOp({ ...plain(f), params: { ...plain(f.params), curve: i } })], t('c.fx.pump.curve'));
    say(A.fxName(f) + ' · ' + label(i));
  };
  // a gap after the sidechain columns, like Kickstart's group boxes
  const gapAfter = () => curves().filter(c => c.group === curves()[0]?.group).length / 2 - 1;
  return (
    <div class="pumpcurves" role="radiogroup" aria-label={t('c.fx.pump.curve')}>
      <For each={rows()}>
        {row => (
          <div class="pumprow">
            <For each={row}>
              {(i, col) => (
                <button class={['pumpbtn', { on: i === cur(), gap: col() === gapAfter() }]} role="radio" aria-checked={i === cur() ? 'true' : 'false'} title={label(i)} aria-label={label(i)}
                  data-pump-curve={i} onClick={() => pick(i)}>
                  <svg width={BW} height={BH} viewBox={`0 0 ${BW} ${BH}`}><path d={path(i)} /></svg>
                </button>
              )}
            </For>
          </div>
        )}
      </For>
    </div>
  );
}
