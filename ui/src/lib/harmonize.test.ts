// The browser mock must harmonize like the engine: `harmonize.ts` is a hand port of
// `crates/engine/src/harmonize.rs`, and `__fixtures__/harmonize.json` is their contract.
// The engine test regenerates the file (WAVE_WRITE_FIXTURES=1 cargo test -p wave-engine
// --test harmonize_fixture); this suite replays the same melodies through the port and
// demands chord-for-chord agreement, inference included.
import { readFileSync } from 'fs';
import { join, dirname } from 'path';
import { fileURLToPath } from 'url';

import { describe, expect, test } from 'vitest';

import { ALTERNATIVES, MAJOR_OFFSETS, MINOR_OFFSETS, inferKey, plan } from './harmonize';

const here = dirname(fileURLToPath(import.meta.url));
const fixture = JSON.parse(readFileSync(join(here, '__fixtures__', 'harmonize.json'), 'utf8')) as {
  cases: {
    name: string;
    melody: { start: number; len: number; key: number; vel: number }[];
    key: { root: number; minor: boolean };
    inferred: { root: number; minor: boolean } | null;
    offsets: number[];
    style: 'basic' | 'emotional' | 'jazz';
    density: number;
    barBeats: number;
    plan: unknown;
  }[];
};

describe('the harmonize port agrees with the engine', () => {
  for (const c of fixture.cases) {
    test(c.name, () => {
      if (c.inferred) {
        expect(inferKey(c.melody)).toEqual(c.inferred);
      }
      const got = plan(c.melody, c.key, c.offsets, c.style, c.density, c.barBeats);
      expect(got).toEqual(c.plan);
    });
  }

  test('every case offers the promised alternatives', () => {
    for (const c of fixture.cases) {
      const plan = c.plan as { alternatives: { roman: string; chords: unknown[]; notes: unknown[] }[] };
      expect(plan.alternatives.length).toBeGreaterThan(0);
      expect(plan.alternatives.length).toBeLessThanOrEqual(ALTERNATIVES);
      for (const alt of plan.alternatives) {
        expect(alt.chords.length).toBeGreaterThan(0);
        expect(alt.notes.length).toBeGreaterThan(0);
      }
    }
  });

  test('offset tables match the engine scales', () => {
    expect(MAJOR_OFFSETS).toEqual([0, 2, 4, 5, 7, 9, 11]);
    expect(MINOR_OFFSETS).toEqual([0, 2, 3, 5, 7, 8, 10]);
  });
});
