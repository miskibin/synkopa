import { describe, expect, it } from 'vitest';
import {
  CommunityVizSupervisor,
  MAX_CONCURRENT_WORKERS,
  RECOVERY_TICKS,
  type CommunityVizSession,
} from './communityViz';

function fakeSession(recentMaxMs: number): CommunityVizSession {
  return {
    state: 'ready',
    inFlight: false,
    recentMaxMs,
  } as unknown as CommunityVizSession;
}

describe('CommunityVizSupervisor cooperative budget & recovery', () => {
  it('caps admitted visible workers at MAX_CONCURRENT_WORKERS (6)', () => {
    const sup = new CommunityVizSupervisor();
    const calls = new Array<number>(8).fill(0);
    for (let i = 0; i < 8; i++) {
      const idx = i;
      sup.register({
        id: `w-${i}`,
        session: fakeSession(0.5),
        isVisible: () => true,
        dispatch: () => {
          calls[idx]++;
          return true;
        },
      });
    }
    sup.tick(100);
    // Only the first 6 visible workers are admitted; 7th & 8th stay on plain display.
    expect(calls.slice(0, MAX_CONCURRENT_WORKERS)).toEqual([1, 1, 1, 1, 1, 1]);
    expect(calls.slice(MAX_CONCURRENT_WORKERS)).toEqual([0, 0]);
    sup.dispose();
  });

  it('defers under shared 8 ms pressure and recovers after RECOVERY_TICKS clean ticks', () => {
    const sup = new CommunityVizSupervisor();
    const s1 = fakeSession(5.0);
    const s2 = fakeSession(5.0);
    let c1 = 0, c2 = 0;
    sup.register({ id: 'a', session: s1, isVisible: () => true, dispatch: () => { c1++; return true; } });
    sup.register({ id: 'b', session: s2, isVisible: () => true, dispatch: () => { c2++; return true; } });

    // Under pressure (5 + 5 > 8 ms): only 1 worker dispatches per tick, other is deferred.
    sup.tick(100);
    expect(c1 + c2).toBe(1);
    expect(sup.totalDeferrals).toBeGreaterThanOrEqual(1);

    // Drop cost to 1 ms each (1 + 1 <= 8 ms) and run RECOVERY_TICKS + 5 ticks.
    s1.recentMaxMs = 1.0;
    s2.recentMaxMs = 1.0;
    for (let t = 0; t < RECOVERY_TICKS + 5; t++) {
      sup.tick(200 + t * 16.7);
    }
    const before1 = c1, before2 = c2;
    sup.tick(2000);
    // Both recovered to stride=1 and dispatch together on the same tick.
    expect(c1 - before1).toBe(1);
    expect(c2 - before2).toBe(1);
    sup.dispose();
  });
});
