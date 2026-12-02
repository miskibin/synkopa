// @vitest-environment jsdom
// Locate end to end: the opener brings the surface owning a target onto the screen (the
// mixer up and the strip selected, the effect window mounted, the rack open, the playlist
// lane revealed), and the pulse rings exactly the bound control — the look-alike strip and
// the neighbouring dial stay dark, and the ring drops when the pulse is cleared.
import { render } from '@solidjs/testing-library';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import type { MockBackend } from '../api/mock';
import { settle } from '../test/settle';
import { clearLocate, pulseLocate } from './locate';
import { openLocateSurface } from './locateSurface';

vi.mock('../ui/Confirm', () => ({ confirmUnsaved: async () => 'discard', confirmRecover: async () => 'later' }));

let mock: MockBackend;
let store: typeof import('./store');
let edit: typeof import('./edit');
let ui: typeof import('./ui');

beforeEach(async () => {
  localStorage.clear();
  const backend = await import('../api/backend');
  mock = (await backend.getBackend()) as MockBackend;
  store = await import('./store');
  edit = await import('./edit');
  ui = await import('./ui');
  await mock.projectOpen();
  edit.install(await mock.getState());
  await settle();
});

afterEach(() => clearLocate());

const strip = (id: number) => document.querySelector(`.strip[data-ins="${id}"]`);

describe('the locate opener', () => {
  it('brings the mixer up on the insert and selects its strip', () => {
    const id = store.S.project.inserts[1].id;
    ui.setU('mixMin', true); // the mixer is away
    openLocateSurface({ kind: 'insertVol', id });
    expect(ui.U.mixMin).toBe(false);
    expect(ui.U.mixSel).toBe(id);
  });

  it('mounts the effect window for an fx target; a mix target lights its mixer slot', () => {
    openLocateSurface({ kind: 'fx', fxId: 905, param: 'thresh' }); // the sketch's comp on the Drums insert
    expect(ui.U.plugs.some(p => p.fxId === 905)).toBe(true);
    expect(ui.U.plugsHidden).toBe(false);
    const ins = store.S.project.inserts.find(i => i.fx.some(f => f.id === 904)); // the reverb's owner
    expect(ins).toBeTruthy();
    openLocateSurface({ kind: 'mix', fxId: 904 });
    expect(ui.U.mixSel).toBe(ins!.id);
    expect(ui.U.plugs.some(p => p.fxId === 904)).toBe(false); // the slot knob is the mix knob's home: no window
  });

  it('opens the Channel Rack for a channel fader link', () => {
    const ch = store.S.project.channels![0];
    openLocateSurface({ kind: 'chanVol', id: ch.id });
    expect(ui.U.rackWin).not.toBeNull();
  });

  it('reveals the track lane in the playlist, without switching views', () => {
    const t = store.S.project.tracks[2];
    openLocateSurface({ kind: 'trackVol', id: t.id });
    expect(ui.revealReq()?.track).toBe(2);
    expect(ui.U.mixView).toBe(false);
  });

  it('does nothing truthful for a non-audio clip id (the sample editor is audio-only)', () => {
    const pat = store.S.project.clips.find(c => c.kind === 'pat')!;
    openLocateSurface({ kind: 'clipGain', id: pat.id });
    expect(ui.U.editor).toBeNull();
  });
});

describe('the pulse on a mixer strip', () => {
  it('rings the bound fader only, on the right strip; the ring drops when the pulse dies', async () => {
    const id = store.S.project.inserts[1].id, other = store.S.project.inserts[2].id;
    const { MixDockPane } = await import('../views/Mixer');
    render(() => <MixDockPane />);
    settle();
    pulseLocate({ kind: 'insertVol', id });
    settle();
    expect(strip(id)?.querySelector('.fader')!.classList.contains('loc-pulse')).toBe(true);
    expect(strip(other)?.querySelector('.fader')!.classList.contains('loc-pulse')).toBe(false);
    expect(strip(id)?.querySelector('.pandial')!.classList.contains('loc-pulse')).toBe(false);
    clearLocate();
    settle();
    expect(strip(id)?.querySelector('.fader')!.classList.contains('loc-pulse')).toBe(false);
  });

  it('a pan link rings the pan dial, not the fader or the width dial', async () => {
    const id = store.S.project.inserts[1].id;
    const { MixDockPane } = await import('../views/Mixer');
    render(() => <MixDockPane />);
    settle();
    pulseLocate({ kind: 'insertPan', id });
    settle();
    expect(strip(id)?.querySelector('.pandial:not(.wdial)')!.classList.contains('loc-pulse')).toBe(true);
    expect(strip(id)?.querySelector('.pandial.wdial')!.classList.contains('loc-pulse')).toBe(false);
    expect(strip(id)?.querySelector('.fader')!.classList.contains('loc-pulse')).toBe(false);
  });
});
