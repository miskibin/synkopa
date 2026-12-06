// Warp's editor toolbar: which bank is edited (Time / Volume), the tool (Point = add and drag
// points; Draw = stamp a shape into every grid cell a drag covers; Erase = back to "no change")
// with Draw's shape, and the grid the tools and the points snap to.
import { Show } from 'solid-js';
import { t, type TranslationKey } from '../../lib/i18n';
import { DRAW_SHAPES, GRIDS, type DrawShape } from '../../lib/warpDraw';
import { openMenu } from '../../state/ui';
import { Segmented } from '../../ui/Knob';
import { bankColor, type Tool, type WarpViz } from './warp';

const TOOLS: Tool[] = ['point', 'draw', 'erase'];
const shapeKey = (s: DrawShape) => ('c.fx.warp.shape.' + s) as TranslationKey;
const caret = <svg width="9" height="9" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.5" stroke-linecap="round" stroke-linejoin="round" style={{ flex: 'none' }}><path d="M6 9l6 6 6-6" /></svg>;

export function WarpToolbar(props: { viz: WarpViz }) {
  const v = props.viz;
  // every read goes through rev(), so a change made anywhere (a click in the strip) shows here
  const st = () => { v.rev(); return { bank: v.bank, tool: v.tool, shape: v.shape[v.bank], grid: v.grid }; };
  const menuAt = (e: MouseEvent) => (e.currentTarget as HTMLElement).getBoundingClientRect();
  const shapeMenu = (e: MouseEvent) => {
    const r = menuAt(e);
    openMenu(r.left, r.bottom + 4, DRAW_SHAPES[st().bank].map(s => ({ t: 'item' as const, label: t(shapeKey(s)), checked: s === st().shape, act: () => v.set({ shape: s, tool: 'draw' }) })), 40 + 4 * 26);
  };
  const gridMenu = (e: MouseEvent) => {
    const r = menuAt(e);
    openMenu(r.left, r.bottom + 4, GRIDS.map(g => ({ t: 'item' as const, label: g.label, checked: Math.abs(g.beats - st().grid) < 1e-9, act: () => v.set({ grid: g.beats }) })), 40 + GRIDS.length * 26);
  };
  const gridLabel = () => GRIDS.find(g => Math.abs(g.beats - st().grid) < 1e-9)?.label ?? '';
  return (
    <div class="warptools">
      <Segmented small options={[t('c.fx.warp.tabTime'), t('c.fx.warp.tabVol')]} value={() => (st().bank === 'time' ? 0 : 1)} color={bankColor(st().bank)}
        pick={i => v.set({ bank: i ? 'vol' : 'time' })} title={t('c.fx.warp.bankTip')} />
      <Segmented small options={TOOLS.map(x => t(('c.fx.warp.tool.' + x) as TranslationKey))} value={() => TOOLS.indexOf(st().tool)} color={bankColor(st().bank)}
        pick={i => v.set({ tool: TOOLS[i] })} title={t('c.fx.warp.toolTip')} />
      <Show when={st().tool === 'draw'}>
        <button class="smallbtn warpdd" data-warp-shape title={t('c.fx.warp.shapeTip')} onClick={shapeMenu}>
          <span>{t(shapeKey(st().shape))}</span>{caret}
        </button>
      </Show>
      <div style={{ flex: 1 }} />
      <button class="smallbtn warpdd" data-warp-grid title={t('c.fx.warp.gridTip')} onClick={gridMenu}>
        <span class="lab">{t('c.fx.warp.grid')}</span><span>{gridLabel()}</span>{caret}
      </button>
    </div>
  );
}
