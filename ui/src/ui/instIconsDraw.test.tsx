// The icon on a Playlist clip (canvas) is the drawing the track header shows (SVG).
import { render } from '@solidjs/testing-library';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { drawGlyph, INST_ICONS, InstIcon } from './instIcons';

const drawn: string[] = [];
beforeEach(() => { drawn.length = 0; vi.stubGlobal('Path2D', class { constructor(public d: string) {} }); });
afterEach(() => { vi.unstubAllGlobals(); });

const ctx = () => ({
  fillStyle: '#fff', strokeStyle: '', lineWidth: 0, lineCap: '', lineJoin: '',
  save() {}, restore() {}, translate() {}, scale() {}, fill() { throw new Error('the icons are outlines'); },
  stroke(p: { d: string }) { drawn.push(p.d); },
}) as unknown as CanvasRenderingContext2D;

describe('instrument icons on a canvas', () => {
  it('draws the same outline as the track header, for every icon and the named drums', () => {
    const cases: [string, string?][] = [...Object.keys(INST_ICONS).map(id => [id] as [string]), ['drums', 'Kick'], ['drums', 'Snare'], ['drums', 'Hats'], ['bass', 'Kick']];
    for (const [id, name] of cases) {
      const { container, unmount } = render(() => <InstIcon id={id} name={name} />);
      drawGlyph(ctx(), id, 0, 0, 11, name);
      expect(drawn.at(-1), `${id} ${name ?? ''}`).toBe(container.querySelector('path')!.getAttribute('d'));
      unmount();
    }
    expect(drawn.length).toBe(cases.length);
  });
  it('draws nothing for an unknown icon', () => { drawGlyph(ctx(), 'nope', 0, 0, 11); expect(drawn).toEqual([]); });
});
