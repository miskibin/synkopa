// Pictures drawn on canvases. A canvas cannot wait for one: `picture` starts loading it at the first
// call and answers null until it is there; then `art.epoch` moves on and the frame loop wakes, so a
// layer that has the epoch in its key is drawn again with it.
import { wakeFrames } from '../lib/wake';

const loaded = new Map<string, HTMLImageElement>();

export const art = { epoch: 0 };

export function picture(url: string): HTMLImageElement | null {
  let im = loaded.get(url);
  if (!im) {
    if (typeof Image === 'undefined') return null;
    im = new Image();
    im.onload = () => { art.epoch++; wakeFrames(); };
    im.src = url;
    loaded.set(url, im);
  }
  return im.complete && im.naturalWidth ? im : null;
}
