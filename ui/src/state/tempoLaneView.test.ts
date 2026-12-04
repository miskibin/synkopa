// @vitest-environment jsdom
import { beforeEach, describe, expect, it } from 'vitest';
import { prefs, setPref } from './prefs';
import { setS } from './store';
import { tempoLaneMenuItem, tempoLaneOn } from './tempoLaneView';

const item = () => {
  const m = tempoLaneMenuItem();
  if (m.t !== 'item') throw new Error('not an item');
  return m;
};

it('the tempo lane preference is off on a fresh profile', () => {
  expect(prefs().tempoLane).toBe(false);
});

describe('tempo lane visibility', () => {
  beforeEach(() => { setPref('tempoLane', false); setS('project', 'tempoPoints', []); });

  it('is hidden by default; the menu item turns the preference on and off', () => {
    expect(prefs().tempoLane).toBe(false);
    expect(tempoLaneOn()).toBe(false);
    expect(item().checked).toBe(false);
    expect(item().disabled).toBe(false);
    item().act();
    expect(prefs().tempoLane).toBe(true);
    expect(tempoLaneOn()).toBe(true);
    expect(item().checked).toBe(true);
    item().act();
    expect(prefs().tempoLane).toBe(false);
    expect(tempoLaneOn()).toBe(false);
  });

  it('stays shown while the song has a tempo map; the item is disabled and says why', () => {
    setS('project', 'tempoPoints', [{ beat: 8, bpm: 90, ramp: false }]);
    expect(tempoLaneOn()).toBe(true);
    expect(item().checked).toBe(true);
    expect(item().disabled).toBe(true);
    expect(item().title).toMatch(/tempo changes/);
    setS('project', 'tempoPoints', []);
    expect(tempoLaneOn()).toBe(false);
  });
});
