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

  it('another project replacing this one drops the rendered ring at once, not after the timer', async () => {
    const id = store.S.project.inserts[1].id;
    const { MixDockPane } = await import('../views/Mixer');
    render(() => <MixDockPane />);
    settle();
    pulseLocate({ kind: 'insertVol', id });
    settle();
    expect(strip(id)?.querySelector('.fader')!.classList.contains('loc-pulse')).toBe(true);
    await mock.projectNew(true); // the replacement lands through `install`
    edit.install(await mock.getState());
    settle();
    // the class binding re-evaluates because the request was CLEARED (the signal moved) —
    // not merely because `locateMatches` would now answer false
    expect(strip(id)?.querySelector('.fader')!.classList.contains('loc-pulse')).toBe(false);
  });
});

describe('the locate openers\u2019 panel state', () => {
  it('expands an effect\u2019s Advanced sections (a collapsed section\u2019s knob is not mounted)', async () => {
    const { expandFxSections, isFxAdvanced } = await import('../views/FxWindow');
    // 902/903: untouched by the opener tests above (902 = the sketch EQ, 903 = its comp)
    expandFxSections(902);
    expect(isFxAdvanced(902)).toBe(true);
    expect(isFxAdvanced(903)).toBe(false); // per effect, not global
  });

  it('points the synth panel at the tab that holds the parameter; strip params stay put', async () => {
    const { showSynthParam, synthTab } = await import('../views/SynthPanel');
    showSynthParam('flt_cutoff');
    expect(synthTab()).toBe('osc');
    showSynthParam('m3_amt');
    expect(synthTab()).toBe('mod');
    showSynthParam('fx_reverb');
    expect(synthTab()).toBe('fx');
    showSynthParam('l2_rate');
    expect(synthTab()).toBe('mod');
    showSynthParam('o2_fine');
    expect(synthTab()).toBe('osc');
    showSynthParam('v_glide'); // the always-visible strip: the tab stays as it is
    expect(synthTab()).toBe('osc');
    showSynthParam('smp_level'); // a hybrid's layer lives on the strip, not in a tab
    expect(synthTab()).toBe('osc');
  });

  it('the keys opener lands on the face, never the library', async () => {
    const { showKeysFace, keysView } = await import('../views/KeysPanel');
    showKeysFace();
    expect(keysView()).toBe('face');
  });

  it('a keys locate with the library open returns to the face and rings the knob', async () => {
    // the real path (the re-review's demand): the panel IS showing the library when Locate runs
    const eng = await import('../test/engine');
    await eng.syncEngine(mock, store, edit);
    const P = await import('./pattern');
    if (!P.channels().some(c => c.kind === 'keys')) P.addKeys();
    await settle();
    const ch = P.channels().find(c => c.kind === 'keys')!;
    const { KeysPanel } = await import('../views/KeysPanel');
    const { render, fireEvent, screen } = await import('@solidjs/testing-library');
    render(() => <KeysPanel c={ch as never} />);
    settle();
    fireEvent.click(screen.getByRole('button', { name: /Instruments/ })); // the library is up
    settle();
    expect(document.querySelector('.klib')).not.toBeNull();
    // the channel window is ALREADY open: the opener must leave it open, not toggle it shut
    const { toggleChannelWindow } = await import('../views/ChannelWindow');
    toggleChannelWindow(ch.id);
    const { win } = await import('./winOrder');
    expect(win()?.id).toBe(ch.id);
    const target = { kind: 'keys' as const, chanId: ch.id, param: 'release' as const };
    openLocateSurface({ ...target }); // the window stays; the face comes back
    pulseLocate({ ...target });
    settle();
    expect(win()?.id).toBe(ch.id); // the window remained open through the locate
    expect(document.querySelector('.klib')).toBeNull(); // the library gave way to the face
    expect(document.querySelector('.kface')).not.toBeNull();
    expect(document.querySelector('.knob.loc-pulse')).not.toBeNull(); // the release knob rings
    clearLocate();
  });

  it('a synth locate rings the Choice and amount-bar controls, not only knobs', async () => {
    const eng = await import('../test/engine');
    await eng.syncEngine(mock, store, edit);
    store.setS('catalog', await mock.fxCatalog()); // addSynth needs the synth catalog section
    const P = await import('./pattern');
    if (!P.channels().some(c => c.kind === 'synth')) P.addSynth(null);
    await settle();
    const ch = P.channels().find(c => c.kind === 'synth')!;
    const { SynthPanel } = await import('../views/SynthPanel');
    const { render } = await import('@solidjs/testing-library');
    render(() => <SynthPanel c={ch as never} />);
    settle();
    // the matrix amount bar lives on MOD: the opener picks the tab, the pulse rings the bar
    const amt = { kind: 'synth' as const, chanId: ch.id, param: 'm1_amt' as const };
    openLocateSurface({ ...amt });
    pulseLocate({ ...amt });
    settle();
    const { synthTab } = await import('../views/SynthPanel');
    expect(synthTab()).toBe('mod');
    expect(document.querySelector('.syn-amt.loc-pulse')).not.toBeNull();
    clearLocate();
    // a double click on the bar puts it back to 0 (pointerdown carries no click count: `detail` is 0)
    const bar = () => document.querySelector('.syn-amt')!;
    const press = () => { for (const type of ['pointerdown', 'pointerup']) bar().dispatchEvent(new PointerEvent(type, { bubbles: true, cancelable: true, button: 0, clientX: 40, clientY: 5 })); };
    const amount = () => (store.S.project.channels!.find(c => c.id === ch.id) as unknown as { synth: { params: Record<string, number> } }).synth.params.m1_amt ?? 0;
    press(); await settle();
    expect(amount()).not.toBe(0);
    press(); await settle();
    expect(amount()).toBe(0);
    // a Choice rings too (the sub-octave segmented/select on OSC)
    const oct = { kind: 'synth' as const, chanId: ch.id, param: 'sub_oct' as const };
    openLocateSurface({ ...oct });
    pulseLocate({ ...oct });
    settle();
    expect(document.querySelector('.syn .segp.loc-pulse, .syn select.loc-pulse')).not.toBeNull();
    clearLocate();
  });
});

