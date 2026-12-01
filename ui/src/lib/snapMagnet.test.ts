import { describe, expect, it } from 'vitest';
import { edgeIndex, magnetEdge, magnetMove } from './snap';

const clip = (track: number, start: number, len: number) => ({ track, start, len });

describe('clip-edge magnet', () => {
  const still = [clip(0, 0, 3.9), clip(1, 8, 4)];
  const edges = edgeIndex(still);

  it('butts a dragged clip onto the end of the phrase before it, between grid lines', () => {
    // the second phrase starts at 5 and is dragged 1.05 beats left: its start (3.95) is 0.05 from 3.9
    const d = magnetMove([clip(0, 5, 2)], edges, -1.05, 0, 0.1);
    expect(d).toBeCloseTo(-1.1);
  });

  it('sticks the end of a dragged clip to the start of the next one, on the track it lands on', () => {
    // dragged one track down: its end (2 + 4 + 1.97 = 7.97) meets the clip starting at 8
    expect(magnetMove([clip(0, 2, 4)], edges, 1.97, 1, 0.1)).toBeCloseTo(2);
    // on its own track there is nothing near
    expect(magnetMove([clip(0, 20, 4)], edges, 1.97, 0, 0.1)).toBeNull();
  });

  it('lets go past the radius, and picks the nearest of several edges', () => {
    expect(magnetMove([clip(0, 5, 2)], edges, -0.8, 0, 0.1)).toBeNull();
    // start 3.92 is 0.02 from 3.9; end 5.92 is 0.08 from nothing: the nearest wins
    expect(magnetMove([clip(0, 5, 2), clip(1, 6.1, 1.85)], edges, -1.08, 0, 0.1)).toBeCloseTo(-1.1);
  });

  it('sticks a trimmed edge to a neighbour edge, and only on its own track', () => {
    expect(magnetEdge(3.95, 0, edges, 0.1)).toBe(3.9);
    expect(magnetEdge(3.95, 1, edges, 0.1)).toBeNull();
    expect(magnetEdge(7.95, 1, edges, 0.1)).toBe(8);
  });

  it('stays cheap with a thousand clips moving past a thousand others', () => {
    const still = Array.from({ length: 1000 }, (_, i) => clip(0, i * 2, 1));
    const big = edgeIndex(still);
    const moving = Array.from({ length: 1000 }, (_, i) => clip(1, i * 2 + 0.5, 1));
    const t0 = performance.now();
    for (let k = 0; k < 60; k++) magnetMove(moving, big, 0.45 + k / 1000, -1, 0.05);
    // 60 pointer moves: well under a frame each
    expect((performance.now() - t0) / 60).toBeLessThan(4);
    expect(magnetMove(moving, big, 0.48, -1, 0.05)).toBeCloseTo(0.5);
  });
});
