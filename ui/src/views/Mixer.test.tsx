// The Mixer behind its error boundary (ui/PanelBoundary.tsx): a strip that fails to render shows
// the failure in the mixer, the rest of the app keeps updating, and "Try again" rebuilds it.
import { fireEvent, render, screen } from '@solidjs/testing-library';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import type { MockBackend } from '../api/mock';
import { syncEngine } from '../test/engine';
import { settle } from '../test/settle';

// a strip's name row fails to render for one name while `bug.on` (a stand-in for any render-time bug)
const bug = vi.hoisted(() => ({ on: true }));
vi.mock('../lib/mixer', async orig => {
  const real = await orig<typeof import('../lib/mixer')>();
  return { ...real, stripLabel: (name: string, idx: number) => { if (bug.on && name === 'Boom') throw new Error('strip exploded'); return real.stripLabel(name, idx); } };
});
vi.mock('../ui/Confirm', () => ({ confirmUnsaved: async () => 'discard', confirmRecover: async () => 'later' }));

let mock: MockBackend;
let store: typeof import('../state/store');
let edit: typeof import('../state/edit');
let A: typeof import('../state/actions');
let ui: typeof import('../state/ui');
let MixDockPane: typeof import('./Mixer').MixDockPane;

/** Errors reported on a microtask (the boundary's report, as an uncaught error). */
let reported: unknown[] = [];
beforeEach(async () => {
  reported = []; bug.on = true;
  vi.spyOn(globalThis, 'queueMicrotask').mockImplementation(cb => { Promise.resolve().then(() => { try { cb(); } catch (e) { reported.push(e); } }); });
  const backend = await import('../api/backend');
  mock = (await backend.getBackend()) as MockBackend;
  store = await import('../state/store');
  edit = await import('../state/edit');
  A = await import('../state/actions');
  ui = await import('../state/ui');
  ({ MixDockPane } = await import('./Mixer'));
  await syncEngine(mock, store, edit);
  ui.setU({ mixView: false });
});
afterEach(() => { vi.restoreAllMocks(); });

const strip = (id: number) => document.querySelector(`.strip[data-ins="${id}"]`);

describe('Mixer error boundary', () => {
  it('a strip that fails to render shows the failure in the mixer; the app keeps working; it comes back with its cause', async () => {
    const id = store.S.project.inserts[1].id, name = store.S.project.inserts[1].name;
    render(() => <><MixDockPane /><output data-testid="readout">{ui.U.readout}</output></>);
    settle();
    expect(strip(id)).not.toBeNull();

    A.setInsert(id, { name: 'Boom' }, 'Rename');
    settle();
    await Promise.resolve(); await Promise.resolve();
    const alert = screen.getByRole('alert');
    expect(alert.textContent).toContain('Mixer');
    expect(alert.textContent).toContain('strip exploded');
    expect(strip(id)).toBeNull();
    expect(reported.length).toBeGreaterThan(0); // reported as uncaught, once per failed computation
    expect(new Set(reported.map(e => (e as Error).message))).toEqual(new Set(['strip exploded']));
    // the mixer's title bar is outside the boundary: it still hides, docks and maximizes the mixer
    expect(document.querySelector('.mixhd')).not.toBeNull();
    // the rest of the app was not halted: later writes still reach the screen
    ui.say('still alive');
    expect(screen.getByTestId('readout').textContent).toBe('still alive');

    // a change to what the failed part read (here: the rename undone) rebuilds it by itself
    A.setInsert(id, { name }, 'Rename');
    settle();
    expect(screen.queryByRole('alert')).toBeNull();
    expect(strip(id)).not.toBeNull();
  });

  it('Try again rebuilds the mixer when the cause was outside the project', async () => {
    const id = store.S.project.inserts[1].id;
    render(() => <MixDockPane />);
    settle();
    A.setInsert(id, { name: 'Boom' }, 'Rename');
    settle();
    await Promise.resolve(); await Promise.resolve();
    expect(screen.getByRole('alert')).toBeTruthy();
    bug.on = false; // nothing reactive changed: the failure stays on screen until asked
    ui.say('unrelated');
    expect(screen.getByRole('alert')).toBeTruthy();
    fireEvent.click(screen.getByRole('button', { name: 'Try again' }));
    settle();
    expect(screen.queryByRole('alert')).toBeNull();
    expect(strip(id)?.textContent).toContain('Boom');
  });
});

describe('a strip shows less in a shorter mixer', () => {
  it('adds one thing at a time as the strip row grows, and never takes one back', async () => {
    const { stripLayout } = await import('./Mixer');
    // not measured yet: everything the strip size has
    expect(stripLayout('wide', 0)).toEqual({ knobs: 'full', foot: true, scale: true, eq: 'knobs', fx: true });
    // the shortest docked mixer (170 px, a 142 px strip row): names, faders and meters only
    expect(stripLayout('normal', 142)).toEqual({ knobs: 'none', foot: false, scale: false, eq: 'none', fx: false });
    expect(stripLayout('normal', 172)).toMatchObject({ knobs: 'mini', foot: false });
    // then the dB readout, full knobs, the EQ line, the effect rows
    expect(stripLayout('normal', 192)).toMatchObject({ knobs: 'mini', foot: true, eq: 'none', fx: false });
    expect(stripLayout('normal', 252)).toMatchObject({ knobs: 'full', foot: true, eq: 'none', fx: false });
    expect(stripLayout('normal', 272)).toMatchObject({ knobs: 'full', eq: 'line', fx: false });
    expect(stripLayout('normal', 432)).toMatchObject({ knobs: 'full', eq: 'line', fx: true });
    // a wide strip has its light beside the knobs, so both come sooner; its EQ knobs come last
    expect(stripLayout('wide', 228)).toMatchObject({ knobs: 'full', eq: 'none' });
    expect(stripLayout('wide', 272)).toMatchObject({ knobs: 'full', eq: 'line', fx: false });
    expect(stripLayout('wide', 432)).toMatchObject({ eq: 'knobs', fx: true });
    expect(stripLayout('compact', 900)).toMatchObject({ knobs: 'full', eq: 'none', fx: true });
    const rank = (l: ReturnType<typeof stripLayout>) => +l.foot + ['none', 'mini', 'full'].indexOf(l.knobs) + +l.scale + +l.fx + ['none', 'line', 'knobs'].indexOf(l.eq);
    for (const size of ['compact', 'normal', 'wide'] as const) for (const full of [false, true]) {
      let last = -1;
      for (let h = 100; h <= 1200; h++) { const r = rank(stripLayout(size, h, full)); expect(r, `${size} ${h}`).toBeGreaterThanOrEqual(last); last = r; }
    }
  });

  it('leaves out what the Mixer menu switched off, and gives the room to what comes next', async () => {
    const { stripLayout } = await import('./Mixer');
    const all = { fx: true, eq: true, vals: true, foot: true, routing: true };
    // effects only in the rack: no rows however tall the mixer (the fader takes the room)
    expect(stripLayout('normal', 900, false, { ...all, fx: false })).toMatchObject({ knobs: 'full', eq: 'line', fx: false });
    // the EQ off the strips: none on any width, and the effect rows come sooner
    expect(stripLayout('wide', 900, false, { ...all, eq: false })).toMatchObject({ eq: 'none', fx: true });
    expect(stripLayout('normal', 370, false, all).fx).toBe(false);
    expect(stripLayout('normal', 370, false, { ...all, eq: false }).fx).toBe(true);
    // no dB readout: the full knobs do not wait for it, and come 20 px sooner
    expect(stripLayout('normal', 236, false, all)).toMatchObject({ knobs: 'mini', foot: true });
    expect(stripLayout('normal', 236, false, { ...all, foot: false })).toMatchObject({ knobs: 'full', foot: false });
    // knobs without their values are 12 px lower
    expect(stripLayout('normal', 240, false, all).knobs).toBe('mini');
    expect(stripLayout('normal', 240, false, { ...all, vals: false }).knobs).toBe('full');
    // the maximized mixer without its send dots: that row's room goes to the strip
    expect(stripLayout('normal', 450, true, all).fx).toBe(false);
    expect(stripLayout('normal', 450, true, { ...all, routing: false }).fx).toBe(true);
    // not measured yet: everything that is switched on
    expect(stripLayout('wide', 0, false, { ...all, fx: false, foot: false, eq: false })).toEqual({ knobs: 'full', foot: false, scale: true, eq: 'none', fx: false });
  });

  it('keeps the track EQ under a short effect chain, and drops it only when the effects need the room', async () => {
    const { eqRoom } = await import('./StripEq');
    expect(eqRoom(0, 3)).toBe('graph'); // not measured yet
    // tall panels: as before, whatever the chain (its list scrolls)
    expect(eqRoom(410, 12)).toBe('graph');
    expect(eqRoom(200, 12)).toBe('head');
    // a short panel: the header stays while the effects and "+ Add effect" fit above it
    expect(eqRoom(170, 2)).toBe('head');
    expect(eqRoom(170, 3)).toBe('none');
    expect(eqRoom(100, 0)).toBe('head');
    expect(eqRoom(90, 0)).toBe('none');
    // a short chain leaves the graph its room well under 410 px
    expect(eqRoom(260, 1)).toBe('graph');
    expect(eqRoom(260, 4)).toBe('head');
  });
});
