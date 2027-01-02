// The stack of floating windows (one order for all of them: `UiState.zTop`), the windows that float
// outside the effect-window layer, and the channel window's place.
import type { Id } from '../api/types';
import { rackFloating, rollFloating } from './pattern';
import { detached, docked, plFloating, tucked, U, setU, type ChannelWin } from './ui';

/** The Mixer floats as a window and is open. */
export const mixFloating = () => !docked('mix') && !detached('mix') && !U.mixMin;

/** Look up a specific channel's window, or the last one used. */
export function win(id?: Id): ChannelWin | null {
  if (id != null) return U.channelWins.find(w => w.id === id) ?? null;
  return U.channelWins.reduce<ChannelWin | null>((top, w) => !top || w.z > top.z ? w : top, null);
}
export function updateWin(id: Id, patch: Partial<Omit<ChannelWin, 'id'>>) {
  setU('channelWins', w => w.id === id, patch);
}
export function removeWin(id: Id) {
  setU('channelWins', list => list.filter(w => w.id !== id));
}

/** Stacking rank of a window (instruments, effects and floating panels) inside the window layer (1 = bottom). */
export function layerRank(z: number) {
  let r = 1;
  for (const w of U.channelWins) if (w.z < z) r++;
  for (const p of U.plugs) if (p.z < z) r++;
  if (rackFloating() && U.rackWin!.z < z) r++;
  if (rollFloating() && U.rollWin!.z < z) r++;
  if (mixFloating() && U.mixWin.z < z) r++;
  if (plFloating() && U.plWin.z < z) r++;
  return r;
}

/**
 * The z-index of a window floating outside the window layer (`.winlayer`, z-index 45): the sample editor and
 * the pitch editor. One used after every instrument / effect / Channel Rack / Piano roll window sits over
 * the layer, otherwise under it, so clicking a plugin brings the plugin to the front; among themselves the one
 * used last is on top. `z` is the window's place in the stacking order (`UiState.zTop`).
 */
export function outerZ(z: number | undefined): number {
  const layer = [...U.plugs.map(p => p.z), ...U.channelWins.map(w => w.z), rackFloating() ? U.rackWin!.z : 0, rollFloating() ? U.rollWin!.z : 0, mixFloating() ? U.mixWin.z : 0, plFloating() ? U.plWin.z : 0].filter(v => !tucked(v));
  const over = (v: number) => layer.every(o => v > o);
  const me = z ?? 0, above = over(me);
  const peers = [U.editor?.z, U.pitchEd?.z].filter((v): v is number => v != null && over(v) === above);
  const lower = peers.filter(v => v < me).length, higher = peers.filter(v => v > me).length;
  return above ? 46 + Math.min(lower, 2) : 44 - Math.min(higher, 2);
}

/** A floating window on screen: what it is, its place in the stacking order, and its id (effect windows). */
export type FloatKind = 'plug' | 'rack' | 'roll' | 'mix' | 'pl' | 'editor' | 'chan' | 'pitch';
export interface Floating { kind: FloatKind; z: number; id?: Id }

/**
 * Every floating window on screen, whatever layer draws it: effect windows, the floating Channel Rack,
 * Piano roll and Mixer, the sample editor, the channel window, the pitch editor. A window tucked behind
 * the workspace (`tucked`) is not on screen; the Mix view hides the pattern windows.
 */
export function shownFloating(): Floating[] { return openFloating().filter(f => !tucked(f.z)); }
/** Some open window is tucked behind the workspace (F5 / the toolbar's windows button then shows them). */
export const anyTucked = () => U.plugsHidden && openFloating().some(f => tucked(f.z));
/** Every open floating window, tucked or not. */
function openFloating(): Floating[] {
  const l: Floating[] = U.plugs.map(p => ({ kind: 'plug' as const, z: p.z, id: p.fxId }));
  if (!U.mixView && rackFloating()) l.push({ kind: 'rack', z: U.rackWin!.z });
  if (!U.mixView && rollFloating()) l.push({ kind: 'roll', z: U.rollWin!.z });
  if (!U.mixView && mixFloating()) l.push({ kind: 'mix', z: U.mixWin.z });
  if (plFloating()) l.push({ kind: 'pl', z: U.plWin.z });
  if (U.editor) l.push({ kind: 'editor', z: U.editor.z ?? 0 });
  for (const w of U.channelWins) l.push({ kind: 'chan', id: w.id, z: w.z });
  if (U.pitchEd) l.push({ kind: 'pitch', z: U.pitchEd.z ?? 0 });
  return l;
}

/** The floating window in front (the one used last): what Esc closes. */
export function topFloating(): Floating | null {
  let top: Floating | null = null;
  for (const f of shownFloating()) if (!top || f.z > top.z) top = f;
  return top;
}
