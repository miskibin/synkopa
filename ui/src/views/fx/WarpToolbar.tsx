import { DropdownArrow } from '../../ui/icons';
import { openChoice } from '../../ui/SelectPopup';
// Warp's editor toolbar: which bank is edited (Time / Volume), the tool (Point = add and drag
// points; Draw = stamp a shape into every grid cell a drag covers; Erase = back to "no change")
// with Draw's shape, and the grid the tools and the points snap to.
import { Show } from 'solid-js';
import { t, type TranslationKey } from '../../lib/i18n';
import { DRAW_SHAPES, GRIDS, type DrawShape } from '../../lib/warpDraw';
import { Segmented } from '../../ui/Knob';
import { bankColor, type Tool, type WarpViz } from './warp';

const TOOLS: Tool[] = ['point', 'draw', 'erase'];
const shapeKey = (s: DrawShape) => ('c.fx.warp.shape.' + s) as TranslationKey;

export function WarpToolbar(props: { viz: WarpViz }) {
  const v = props.viz;
  // every read goes through rev(), so a change made anywhere (a click in the strip) shows here
  const st = () => { v.rev(); return { bank: v.bank, tool: v.tool, shape: v.shape[v.bank], grid: v.grid }; };
  const shapeMenu = (e: MouseEvent) => {
    openChoice(e, DRAW_SHAPES[st().bank].map(s => ({ t: 'item' as const, label: t(shapeKey(s)), checked: s === st().shape, act: () => v.set({ shape: s, tool: 'draw' }) })));
  };
  const gridMenu = (e: MouseEvent) => {
    openChoice(e, GRIDS.map(g => ({ t: 'item' as const, label: g.label, checked: Math.abs(g.beats - st().grid) < 1e-9, act: () => v.set({ grid: g.beats }) })));
  };
  const gridLabel = () => GRIDS.find(g => Math.abs(g.beats - st().grid) < 1e-9)?.label ?? '';
  return (
    <div class="warptools">
      <Segmented small options={[t('c.fx.warp.tabTime'), t('c.fx.warp.tabVol')]} value={() => (st().bank === 'time' ? 0 : 1)} color={bankColor(st().bank)}
        pick={i => v.set({ bank: i ? 'vol' : 'time' })} title={t('c.fx.warp.bankTip')} />
      <Segmented small options={TOOLS.map(x => t(('c.fx.warp.tool.' + x) as TranslationKey))} value={() => TOOLS.indexOf(st().tool)} color={bankColor(st().bank)}
        pick={i => v.set({ tool: TOOLS[i] })} title={t('c.fx.warp.toolTip')} />
      <Show when={st().tool === 'draw'}>
        <button aria-haspopup="listbox" class="smallbtn warpdd" data-warp-shape title={t('c.fx.warp.shapeTip')} onClick={shapeMenu}>
          <span>{t(shapeKey(st().shape))}</span><DropdownArrow />
        </button>
      </Show>
      <div style={{ flex: 1 }} />
      <button aria-haspopup="listbox" class="smallbtn warpdd" data-warp-grid title={t('c.fx.warp.gridTip')} onClick={gridMenu}>
        <span class="lab">{t('c.fx.warp.grid')}</span><span>{gridLabel()}</span><DropdownArrow />
      </button>
    </div>
  );
}
