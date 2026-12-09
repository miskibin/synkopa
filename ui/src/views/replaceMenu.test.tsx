// Right-click a channel → Replace lists the same instruments as "+ Channel" (no sample library
// tree), and picking a plugin there swaps the instrument while the channel keeps its notes.
import { afterEach, beforeEach, expect, it, vi } from 'vitest';
import type { MockBackend } from '../api/mock';
import type { MenuItem } from '../state/ui';
import { syncEngine } from '../test/engine';
import { settle } from '../test/settle';

vi.mock('../ui/Confirm', () => ({ confirmUnsaved: async () => 'discard', confirmRecover: async () => 'later' }));

let mock: MockBackend;
let store: typeof import('../state/store');
let edit: typeof import('../state/edit');
let ui: typeof import('../state/ui');

beforeEach(async () => {
  const backend = await import('../api/backend');
  mock = (await backend.getBackend()) as MockBackend;
  store = await import('../state/store');
  edit = await import('../state/edit');
  ui = await import('../state/ui');
  await syncEngine(mock, store, edit);
  ui.setU({ menu: null });
}, 30000);
afterEach(() => { vi.restoreAllMocks(); });

const labels = (items: MenuItem[]) => items.map(i => ('label' in i ? `${i.t}:${i.label}` : i.t));

it('Replace offers the "+ Channel" list, and a plugin picked there keeps the notes', async () => {
  const { addChannelMenu, chanMenu } = await import('./patternShared');
  const { runPluginScan } = await import('../state/pluginScan');
  const { curPat } = await import('../state/pattern');
  await runPluginScan(false);
  addChannelMenu(10, 10);
  const add = ui.U.menu!.items;
  const pt = curPat()!;
  const c = store.S.project.channels!.find(ch => pt.notes.some(n => n.ch === ch.id))!;
  const notes = pt.notes.filter(n => n.ch === c.id).length;
  chanMenu(c, 10, 10, []);
  const replace = ui.U.menu!.items.find(i => i.t === 'sub' && i.label === 'Replace') as Extract<MenuItem, { t: 'sub' }>;
  expect(labels(replace.items)).toEqual(labels(add));
  expect(labels(replace.items)).not.toContain('sub:Kicks');
  const plugin = replace.items.find(i => i.t === 'item' && i.device?.t === 'plugin') as Extract<MenuItem, { t: 'item' }>;
  expect(plugin).toBeTruthy();
  plugin.act();
  await settle();
  const now = store.S.project.channels!.find(ch => ch.id === c.id)!;
  expect(now.kind).toBe('plugin');
  expect(now.name).toBe(plugin.label);
  expect(curPat()!.notes.filter(n => n.ch === c.id).length).toBe(notes);
});
