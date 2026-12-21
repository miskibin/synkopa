// @vitest-environment jsdom
// A plugin instrument's parameter list (Serum in the Channel Rack): its right-click menu
// automates the parameter on the playlist and learns a MIDI controller, as an effect's does.
// Runs against the in-browser MockBackend, the engine's stand-in.
import { cleanup, fireEvent, render, screen } from '@solidjs/testing-library';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { settle } from '../test/settle';
import { t } from '../lib/i18n';
import type { MockBackend } from '../api/mock';
import type { Channel, Pattern } from '../api/types';
import type { MenuItem } from '../state/ui';

type MenuItemLike = { label?: string; disabled?: boolean; act?: () => void };

let mock: MockBackend;
let store: typeof import('../state/store');
let ui: typeof import('../state/ui');
let A: typeof import('../state/edit');
const CH = 9100, PAT = 9101, CLIP = 9102;

const flush = async () => {
  await vi.waitFor(async () => { await A.settled(); settle(); }, { timeout: 5000, interval: 25 });
};

beforeEach(async () => {
  localStorage.clear();
  const backend = await import('../api/backend');
  mock = (await backend.getBackend()) as MockBackend;
  store = await import('../state/store');
  ui = await import('../state/ui');
  A = await import('../state/edit');
  await mock.projectNew();
  const serum = ((await mock.pluginScan(false)).instruments ?? []).find(p => p.name === 'Serum')!;
  const chan: Channel = {
    id: CH, name: 'Serum', color: '#9b7cf8', kind: 'plugin', vol: 0.7937, pan: 0, mute: false, solo: false, insert: null, root: 60,
    plugin: { format: serum.format, path: serum.path, cid: serum.cid, name: serum.name, vendor: serum.vendor },
  } as Channel;
  const pat: Pattern = { id: PAT, name: 'Lead', color: '#9b7cf8', len: 4, minLen: 4, swing: 0.5, notes: [{ ch: CH, step: 0, len: 4, p: 60 }] } as Pattern;
  await mock.applyOps([
    { op: 'putChannel', channel: chan },
    { op: 'putPattern', pattern: pat },
    { op: 'putClips', clips: [{ id: CLIP, track: 0, start: 0, len: 4, offset: 0, kind: 'pat', ref: PAT, muted: false, gain: 0, fadeIn: 0, fadeOut: 0, pan: 0, norm: false, rev: false }] },
  ]);
  store.replaceState(await mock.getState());
  await settle();
  const { PluginBody } = await import('./FxWindow');
  render(() => <PluginBody id={CH} plugin={chan.kind === 'plugin' ? chan.plugin : undefined} instrument />);
  await vi.waitFor(() => expect(screen.getAllByRole('slider').length).toBeGreaterThan(0));
}, 30_000); // the first case imports the whole effect window

afterEach(() => {
  cleanup();
  ui.setU('menu', null);
  vi.restoreAllMocks();
});

/** Right-clicks the first parameter's control; the menu it opened. */
const menuOfFirst = () => {
  const el = screen.getAllByRole('slider')[0] as HTMLElement;
  fireEvent.contextMenu(el);
  const items = (ui.U.menu?.items ?? []) as MenuItem[] as MenuItemLike[];
  return { name: el.getAttribute('aria-label')!, items, item: (label: string) => items.find(i => i.label === label) };
};

describe('plugin instrument parameters', () => {
  it('automate on the playlist: a clip that drives the parameter, next to the track playing the channel', async () => {
    const params = await mock.pluginParams(CH);
    const { name, item } = menuOfFirst();
    const automate = item(t('a.au.automate'));
    expect(automate, 'offered').toBeTruthy();
    expect(automate!.disabled).toBeFalsy();
    automate!.act!();
    await flush();
    const p = (await mock.getState()).project;
    const auto = (p.automations ?? []).find(a => a.target.kind === 'pluginInst');
    expect(auto?.target).toEqual({ kind: 'pluginInst', chanId: CH, paramId: params[0].id });
    expect(auto?.name).toBe('Serum · ' + name);
    // it starts at the parameter's current value
    expect(auto?.points[0].v).toBeCloseTo(params[0].value, 6);
    const clip = p.clips.find(c => c.kind === 'auto' && c.ref === auto!.id);
    expect(clip?.track, 'on the lane right below the track playing the channel').toBe(1);
    // the row shows the parameter is automated
    await vi.waitFor(() => expect(screen.getAllByTitle(t('d.ui.knob.auto')).length).toBeGreaterThan(0));
  });

  it('learn MIDI CC binds the parameter with the plugin value as the pickup anchor', async () => {
    const learn = await import('../state/midiLearn');
    await mock.midiSelectDevice('mock-keys'); // the keyboard the knob move arrives on
    await learn.startMidiLearn();
    const params = await mock.pluginParams(CH);
    const arm = vi.spyOn(mock, 'armMidiCc');
    const { item } = menuOfFirst();
    const l = item(t('a.au.learnCc'));
    expect(l, 'offered').toBeTruthy();
    l!.act!();
    expect(learn.paramLearning()?.target).toEqual({ kind: 'pluginInst', chanId: CH, paramId: params[0].id });
    await new Promise(r => setTimeout(r, 0)); // the arm reaches the backend first
    mock.sendMidiCc(21, 90);
    mock.finishMidiLearn(); // the gesture's quiet gap, without waiting it out
    await vi.waitFor(async () => { await flush(); expect(arm).toHaveBeenCalled(); }, { timeout: 5000 });
    expect((await mock.getState()).project.ccMaps).toEqual([
      { id: expect.any(Number), cc: 21, channel: 0, target: { kind: 'pluginInst', chanId: CH, paramId: params[0].id }, min: 0, max: 1, enabled: true, curve: 'linear', timeMs: 0 },
    ]);
    expect(arm.mock.calls[0][2]).toBeCloseTo(params[0].value, 6);
  });

  it('replacing the plugin drops what drove the old plugin\'s parameters', async () => {
    menuOfFirst().item(t('a.au.automate'))!.act!();
    await flush();
    const before = (await mock.getState()).project;
    expect((before.automations ?? []).some(a => a.target.kind === 'pluginInst')).toBe(true);
    const vital = ((await mock.pluginScan(false)).instruments ?? []).find(p => p.name === 'Vital');
    if (!vital) throw new Error('the mock lists Vital');
    const c = (before.channels ?? []).find(x => x.id === CH)!;
    await mock.applyOps([{ op: 'putChannel', channel: { ...c, plugin: { format: vital.format, path: vital.path, cid: vital.cid, name: vital.name, vendor: vital.vendor } } as Channel }]);
    const after = (await mock.getState()).project;
    expect((after.automations ?? []).some(a => a.target.kind === 'pluginInst')).toBe(false);
    expect(after.clips.some(x => x.kind === 'auto')).toBe(false);
  });
});
