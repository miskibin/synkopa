// Build's bands over the Playlist ruler (design.md, "On the Playlist"): a shaded band over the
// bars each Build in Bars mode covers, cool to hot toward the drop line, with the gap darkened
// and a thin line for the rise. Several Builds stack, one row each. Click a band to open that
// Build; drag its left edge to change Length. The band changes no clips and moves nothing.
import { For } from 'solid-js';
import * as A from '../state/actions';
import { commit, Gesture } from '../state/edit';
import { findFx, plain, S } from '../state/store';
import { say, U } from '../state/ui';
import { buildBands, BUILD_LENGTHS, lengthFor, type BuildBand } from '../lib/buildBands';
import { t } from '../lib/i18n';
import { dblCheck, track } from '../ui/drag';
import { buildShape } from './fx/build';

/** One band's height and the step between stacked rows, px. */
export const BAND_H = 6;
const STEP = BAND_H + 1;

function risePath(b: BuildBand) {
  const pts: string[] = [];
  for (let i = 0; i <= 24; i++) { const x = i / 24, v = buildShape(b.curve, x); pts.push(`${(x * 100).toFixed(2)},${((b.down ? v : 1 - v) * 100).toFixed(2)}`); }
  return pts.join(' ');
}

/** `bottom`: where the lowest row sits, px from the top of the ruler row. */
export function BuildBands(props: { bottom: number }) {
  const bands = () => buildBands(S.project);
  const setLength = (fxId: number, i: number) => {
    const f = findFx(fxId)?.f; if (!f) return null;
    return A.fxOp({ ...plain(f), params: { ...plain(f.params), length: i } });
  };
  const edgeDown = (e: PointerEvent, b: BuildBand) => {
    if (e.button !== 0) return;
    e.preventDefault(); e.stopPropagation();
    const name = t('a.build.length');
    if (dblCheck('buildedge' + b.fxId)) { const op = setLength(b.fxId, 3); if (op) commit([op], name); return; }
    const host = (e.currentTarget as HTMLElement).parentElement!.parentElement!, r0 = host.getBoundingClientRect();
    const g = new Gesture(name);
    track(ev => {
      const i = lengthFor((ev.clientX - r0.left) / U.bw, b.drop);
      const op = setLength(b.fxId, i); if (op) g.update([op]);
      say(t('a.build.lengthSay', { n: BUILD_LENGTHS[i] }));
    }, () => g.end(), 'ew-resize');
  };
  const open = (e: PointerEvent, b: BuildBand) => {
    if (e.button !== 0) return;
    e.preventDefault(); e.stopPropagation();
    A.openPlug(b.fxId);
  };
  return (
    <div class="buildbands" style={{ top: '0', height: props.bottom + 'px' }}>
      <For each={bands()}>
        {b => (
          <div class="buildband" title={t('a.build.bandTip', { n: b.bars })}
            style={{ left: b.a * U.bw + 'px', width: Math.max(2, (b.drop - b.a) * U.bw) + 'px', top: props.bottom - BAND_H - b.row * STEP + 'px', height: BAND_H + 'px' }}
            onPointerDown={e => open(e, b)}>
            <svg class="buildrise" viewBox="0 0 100 100" preserveAspectRatio="none" aria-hidden="true"><polyline points={risePath(b)} /></svg>
            {b.gap > 0 && <div class="buildgap" style={{ width: Math.min(100, b.gap / Math.max(1e-6, b.drop - b.a) * 100) + '%' }} />}
            <div class="buildedge" title={t('a.build.edgeTip')} onPointerDown={e => edgeDown(e, b)} />
          </div>
        )}
      </For>
    </div>
  );
}
