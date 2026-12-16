// Help ▸ Get free plugins…: the catalog for this OS, the check result per plugin, one-click
// install with progress and cancel, removal, links that go through the backend, offline and
// failure states, and the installed plugin reaching the plugin lists.
import { fireEvent, render } from '@solidjs/testing-library';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import type { MockBackend } from '../api/mock';
import { t } from '../lib/i18n';
import { nextTask, settle } from '../test/settle';
import { closePluginStore, openPluginStore, STORE, setStoreQuery, setStoreKind } from '../state/pluginStore';
import { pluginScan } from '../state/pluginScan';
import { PluginStore } from './PluginStore';

let mock: MockBackend;

beforeEach(async () => {
  const backend = await import('../api/backend');
  mock = (await backend.getBackend()) as MockBackend;
  mock.storeInstalled.clear();
  mock.stemsOffline = false;
  render(() => <PluginStore />);
});
afterEach(() => { closePluginStore(); setStoreQuery(''); setStoreKind('all'); settle(); vi.restoreAllMocks(); });

const breathe = async (n = 3) => { for (let i = 0; i < n; i++) { await nextTask(); settle(); } };
const until = async (f: () => boolean) => { for (let i = 0; i < 400 && !f(); i++) { await new Promise(r => setTimeout(r, 10)); settle(); } expect(f()).toBe(true); };
const q = <T extends HTMLElement = HTMLElement>(s: string) => document.querySelector<T>(s);
const rows = () => [...document.querySelectorAll<HTMLElement>('[data-store-row]')].map(e => e.dataset.storeRow);
const open = async () => { openPluginStore(); await until(() => !STORE.loading && !!STORE.cat); await breathe(); };
const pick = async (id: string) => { fireEvent.click(q(`[data-store-row="${id}"]`)!); await breathe(); };

describe('Plugin Store', () => {
  it('lists one-click installs that work first, and filters by kind and text', async () => {
    await open();
    expect(rows()[0]).toBe('dexed');
    expect(rows().slice(-2)).toEqual(['cardinal', 'chow-tape-model']); // developer installers last
    setStoreKind('instrument'); await breathe();
    expect(rows()).toEqual(['dexed', 'surge-xt', 'stochas']);
    setStoreKind('all'); setStoreQuery('reverb'); await breathe();
    expect(rows()).toEqual(['dragonfly-reverb']);
    setStoreQuery('zzz'); await breathe();
    expect(q('.pstore-list')!.textContent).toContain(t('d.store.noMatch'));
  });

  it('the details follow the filter: a plugin the list hides is never the one shown', async () => {
    await open();
    await pick('dexed');
    setStoreKind('effect'); await breathe();
    expect(STORE.sel).toBe(rows()[0]);
    expect(rows()).not.toContain('dexed');
    setStoreQuery('zzz'); await breathe();
    expect(STORE.sel).toBeNull();
    expect(q('[data-store-go]')).toBeNull();
  });

  it('shows what the check found on this OS, with the problems', async () => {
    await open();
    await pick('gate12');
    expect(q('[data-store-check]')!.dataset.storeCheck).toBe('fails');
    expect(q('.pstore-check')!.textContent).toContain('crashed during `editor`');
    expect(q('[data-store-go]')!.textContent).toBe(t('d.store.installAnyway'));
    await pick('chow-tape-model');
    expect(q('[data-store-go]')!.textContent).toContain(t('d.store.openDownload'));
  });

  it('shows GitHub stars where the catalog counted them', async () => {
    await open();
    const row = (id: string) => q(`[data-store-row="${id}"] [data-store-stars]`);
    expect(row('surge-xt')!.textContent).toMatch(/★ 3[.,]7/);
    expect(row('surge-xt')!.title).toBe(t('d.store.stars', { n: (3712).toLocaleString() }));
    expect(row('gate12')).toBeNull(); // no count: nothing drawn, not a zero
    await pick('dexed');
    expect(q('.pstore-dev [data-store-stars]')!.dataset.storeStars).toBe('1561');
    await pick('gate12');
    expect(q('.pstore-dev')!.textContent).not.toContain('★');
  });

  it('installs with progress, then the plugin is in the installed list and the plugin scan', async () => {
    await open();
    await pick('surge-xt');
    fireEvent.click(q('[data-store-go]')!);
    await until(() => !!q('.pstore-progress'));
    expect(q<HTMLButtonElement>('[data-store-row="dexed"]')).not.toBeNull();
    await until(() => !STORE.job);
    expect(STORE.cat!.plugins.find(p => p.id === 'surge-xt')!.installed).toBe('1.3.4');
    expect(q('[data-store-remove]')).not.toBeNull();
    await until(() => !!pluginScan()?.instruments?.some(p => p.name === 'Surge XT'));
    setStoreKind('installed'); await breathe();
    expect(rows()).toEqual(['surge-xt']);
    fireEvent.click(q('[data-store-remove]')!);
    await until(() => !STORE.cat!.plugins.find(p => p.id === 'surge-xt')!.installed);
    await breathe();
    expect(q('.pstore-list')!.textContent).toContain(t('d.store.noneInstalled'));
  });

  it('an instrument the store installed loads on a channel (no "module not found")', async () => {
    const { addPlugin } = await import('../state/pattern');
    await mock.storeInstall('dexed');
    const dexed = (await mock.pluginScan(true)).instruments!.find(p => p.name === 'Dexed')!;
    addPlugin(dexed);
    const dexedCh = async () => (await mock.getState()).project.channels?.find(c => c.kind === 'plugin' && c.plugin.name === 'Dexed');
    for (let i = 0; i < 100 && !(await dexedCh()); i++) await new Promise(r => setTimeout(r, 10));
    const id = (await dexedCh())!.id;
    expect((await mock.getState()).fxErrors?.[id]).toBeUndefined();
    mock.storeInstalled.clear();
    expect((await mock.getState()).fxErrors?.[id]).toContain('module not found');
  });

  it('cancelling leaves nothing installed and no error', async () => {
    await open();
    await pick('dexed');
    fireEvent.click(q('[data-store-go]')!);
    await until(() => !!q('[data-store-cancel]'));
    fireEvent.click(q('[data-store-cancel]')!);
    await until(() => !STORE.job);
    expect(STORE.cat!.plugins.find(p => p.id === 'dexed')!.installed).toBeNull();
    expect(q('[data-store-error]')).toBeNull();
  });

  it('a failed install says why next to the plugin', async () => {
    await open();
    mock.stemsOffline = true;
    await pick('dexed');
    fireEvent.click(q('[data-store-go]')!);
    await until(() => !STORE.job);
    await breathe();
    expect(q('[data-store-error]')!.textContent).toContain('offline');
  });

  it('opens links through the backend, never by URL from the page', async () => {
    await open();
    const spy = vi.spyOn(mock, 'storeOpen').mockResolvedValue();
    await pick('chow-tape-model');
    fireEvent.click(q('[data-store-link="source"]')!);
    fireEvent.click(q('[data-store-link="donate"]')!);
    expect(spy.mock.calls).toEqual([['chow-tape-model', 'source'], ['chow-tape-model', 'donate']]);
    await pick('dexed');
    expect(q('[data-store-link="donate"]')).toBeNull(); // no donation page listed
  });

  it('says when the list is the saved copy, and offers a retry when there is none', async () => {
    mock.stemsOffline = true;
    await open();
    expect(q('.pstore-offline')!.textContent).toBe(t('d.store.offline'));
    closePluginStore(); await breathe();
    vi.spyOn(mock, 'storeCatalog').mockRejectedValue(new Error('the plugin catalog could not be downloaded: dns'));
    openPluginStore();
    await until(() => !STORE.loading);
    await breathe();
    // the list loaded before stays, with the reason this load failed
    expect(q('.pstore-offline')!.textContent).toContain('dns');
  });

  it('lists installed Community effects, says the online store is not open yet, and offers no download', async () => {
    await open();
    expect(q('[data-community-section]')!.textContent).toBe(t('d.store.community.heading'));
    // the store is off until its signing key ships: a truthful note, no releases, no install button
    expect(STORE.communityCat?.disabledReason).toBeTruthy();
    expect(q('[data-community-store-off-list]')!.textContent).toContain(t('d.store.community.storeOff'));
    const warmRow = q<HTMLElement>('[data-community-row="synkopa.ref.warm_drive"]');
    expect(warmRow).not.toBeNull();
    expect(warmRow!.textContent).toContain('Warm Drive');
    fireEvent.click(warmRow!);
    await breathe();
    expect(q('[data-community-detail="synkopa.ref.warm_drive"]')).not.toBeNull();
    expect(q('[data-community-trust]')!.textContent).toBe(t('d.store.community.trust'));
    expect(q('[data-community-install]')).toBeNull();
    expect(q('[data-community-go]')).toBeNull();
    expect(q('[data-community-versions]')!.textContent).toContain(t('d.store.community.versions'));

    // the locally installed digest can still be removed, after the usage check
    fireEvent.click(q('[data-community-remove="1.0.0"]')!);
    await until(() => !!q('[data-community-remove-confirm]'));
    expect(q('[data-community-remove-confirm]')!.textContent).toContain(t('d.store.community.removeAsk', { name: 'Warm Drive', version: '1.0.0', sha: '0000000000…' }));
    fireEvent.click(q('[data-community-remove-yes]')!);
    await until(() => !STORE.communityBusy && !q('[data-community-row="synkopa.ref.warm_drive"]'));
    // the section stays, explaining why there is nothing to install
    expect(q('[data-community-store-off-list]')!.textContent).toContain(t('d.store.community.none'));

    setStoreKind('instrument'); await breathe();
    expect(q('[data-community-section]')).toBeNull();
    setStoreKind('effect'); await breathe();
    expect(q('[data-community-section]')).not.toBeNull();
    // put the package back for the other tests
    (mock as unknown as { communityInstalled: Set<string> }).communityInstalled.add('0000000000000000000000000000000000000000000000000000000000000001');
  });
});
