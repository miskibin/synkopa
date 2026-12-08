// @vitest-environment jsdom
// The locate pulse: one live request, identity-matched (not look-alike-matched), dead
// after its timer, on clearLocate, or once another project replaced the one it was
// raised under (the replacedAt watermark moved — the ids may mean something else now).
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { settle } from '../test/settle';
import type { MockBackend } from '../api/mock';
import { LOCATE_MS, clearLocate, locateMatches, locateReq, pulseLocate, sameTarget } from './locate';
import { install, replacedAtOf } from './edit';
import type { AutoTarget } from '../api/types';

let mock: MockBackend;

beforeEach(async () => {
  localStorage.clear();
  const backend = await import('../api/backend');
  mock = (await backend.getBackend()) as MockBackend;
  await mock.projectOpen();
  install(await mock.getState()); // the landing path: what updates the replacedAt mirror
  await settle();
});

afterEach(() => {
  clearLocate();
  vi.useRealTimers();
});

describe('locate pulse', () => {
  it('the pulse names its target and matches only it', () => {
    pulseLocate({ kind: 'insertVol', id: 7 });
    expect(locateMatches({ kind: 'insertVol', id: 7 })).toBe(true);
    expect(locateMatches({ kind: 'insertVol', id: 8 })).toBe(false);
    expect(locateMatches({ kind: 'insertPan', id: 7 })).toBe(false);
    expect(locateReq()!.target).toEqual({ kind: 'insertVol', id: 7 });
  });

  it('a new pulse replaces the old one', () => {
    pulseLocate({ kind: 'insertVol', id: 7 });
    pulseLocate({ kind: 'chanVol', id: 9 });
    expect(locateMatches({ kind: 'insertVol', id: 7 })).toBe(false);
    expect(locateMatches({ kind: 'chanVol', id: 9 })).toBe(true);
  });

  it('the pulse dies after its time', () => {
    vi.useFakeTimers();
    pulseLocate({ kind: 'insertVol', id: 7 });
    expect(locateMatches({ kind: 'insertVol', id: 7 })).toBe(true);
    vi.advanceTimersByTime(LOCATE_MS + 100);
    expect(locateMatches({ kind: 'insertVol', id: 7 })).toBe(false);
    vi.useRealTimers();
  });

  it('a pulse raised mid-life is not cut short by the previous timer', () => {
    vi.useFakeTimers();
    pulseLocate({ kind: 'insertVol', id: 7 });
    vi.advanceTimersByTime(LOCATE_MS - 200);
    pulseLocate({ kind: 'chanVol', id: 9 });
    vi.advanceTimersByTime(LOCATE_MS - 400); // the FIRST timer's deadline passes
    expect(locateMatches({ kind: 'chanVol', id: 9 })).toBe(true);
    vi.advanceTimersByTime(400); // the second timer fires
    expect(locateMatches({ kind: 'chanVol', id: 9 })).toBe(false);
    vi.useRealTimers();
  });

  it('clearLocate kills it at once', () => {
    pulseLocate({ kind: 'insertVol', id: 7 });
    clearLocate();
    expect(locateReq()).toBeNull();
    expect(locateMatches({ kind: 'insertVol', id: 7 })).toBe(false);
  });

  it('another project replacing this one kills the pulse', async () => {
    pulseLocate({ kind: 'insertVol', id: 7 });
    expect(locateMatches({ kind: 'insertVol', id: 7 })).toBe(true);
    const at = replacedAtOf();
    await mock.projectNew(true); // a fresh project replaces this one: the watermark moves
    install(await mock.getState());
    await settle();
    expect(replacedAtOf()).not.toBe(at);
    expect(locateMatches({ kind: 'insertVol', id: 7 })).toBe(false);
  });
});

describe('sameTarget', () => {
  const cases: [AutoTarget, AutoTarget, boolean][] = [
    [{ kind: 'insertVol', id: 1 }, { kind: 'insertVol', id: 1 }, true],
    [{ kind: 'insertVol', id: 1 }, { kind: 'insertVol', id: 2 }, false],
    [{ kind: 'insertVol', id: 1 }, { kind: 'insertPan', id: 1 }, false],
    [{ kind: 'insertWidth', id: 1 }, { kind: 'insertWidth', id: 1 }, true],
    [{ kind: 'trackVol', id: 3 }, { kind: 'chanVol', id: 3 }, false],
    [{ kind: 'chanVol', id: 3 }, { kind: 'chanPan', id: 3 }, false],
    [{ kind: 'clipGain', id: 4 }, { kind: 'clipPan', id: 4 }, false],
    [{ kind: 'synth', chanId: 1, param: 'cut' }, { kind: 'synth', chanId: 1, param: 'cut' }, true],
    [{ kind: 'synth', chanId: 1, param: 'cut' }, { kind: 'synth', chanId: 1, param: 'res' }, false],
    [{ kind: 'synth', chanId: 1, param: 'cut' }, { kind: 'keys', chanId: 1, param: 'release' }, false],
    [{ kind: 'musicBox', chanId: 2, param: 'ring' }, { kind: 'musicBox', chanId: 2, param: 'ring' }, true],
    [{ kind: 'musicBox', chanId: 2, param: 'ring' }, { kind: 'musicBox', chanId: 2, param: 'body' }, false],
    [{ kind: 'resonator', chanId: 3, param: 'material' }, { kind: 'resonator', chanId: 3, param: 'material' }, true],
    [{ kind: 'resonator', chanId: 3, param: 'material' }, { kind: 'resonator', chanId: 3, param: 'decay' }, false],
    [{ kind: 'fx', fxId: 5, param: 'band:1:g' }, { kind: 'fx', fxId: 5, param: 'band:1:g' }, true],
    [{ kind: 'fx', fxId: 5, param: 'band:1:g' }, { kind: 'fx', fxId: 5, param: 'band:2:g' }, false],
    [{ kind: 'mix', fxId: 5 }, { kind: 'mix', fxId: 5 }, true],
    [{ kind: 'mix', fxId: 5 }, { kind: 'mix', fxId: 6 }, false],
    [{ kind: 'plugin', fxId: 5, paramId: 3 }, { kind: 'plugin', fxId: 5, paramId: 3 }, true],
    [{ kind: 'plugin', fxId: 5, paramId: 3 }, { kind: 'plugin', fxId: 5, paramId: 4 }, false],
    [{ kind: 'plugin', fxId: 5, paramId: 3 }, { kind: 'pluginInst', chanId: 5, paramId: 3 }, false],
    [{ kind: 'pluginInst', chanId: 5, paramId: 3 }, { kind: 'pluginInst', chanId: 5, paramId: 3 }, true],
  ];
  it.each(cases)('%j vs %j → %j', (a, b, want) => {
    expect(sameTarget(a, b)).toBe(want);
  });
});
