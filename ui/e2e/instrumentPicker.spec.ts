// The Plugin picker: Synkopa's instruments and the plugins in one list, a plugin once however many
// formats it is installed in, with presets and formats beside it. It adds, replaces, and remembers.
import { expect, pollEngine, test } from './fixtures';
import type { Page } from '@playwright/test';

type Scan = { instruments: { name: string; format: string; cid: string; vendor: string }[] };
type MockWindow = { __waveMock: { pluginScan: (r: boolean) => Promise<Scan> } };

const field = (app: Page) => app.getByPlaceholder('Search instruments, presets and plugins');
const open = async (app: Page) => { await app.keyboard.press('Shift+F6'); await expect(field(app)).toBeFocused(); };

test.beforeEach(async ({ app }) => {
  await app.evaluate(async () => {
    const mock = (window as unknown as MockWindow).__waveMock;
    const scan = await mock.pluginScan(false);
    const one = scan.instruments[0];
    scan.instruments = [
      { ...one, name: 'Vital', vendor: 'Vital Audio', format: 'clap', cid: 'vc' },
      { ...one, name: 'Vital', vendor: 'Vital', format: 'vst3', cid: 'vv' },
      { ...one, name: 'Abacus', vendor: 'Tangent', format: 'vst3', cid: 'ab' },
    ];
    mock.pluginScan = async () => scan;
    const modulePath = '/src/state/pluginScan.ts';
    await (await import(/* @vite-ignore */ modulePath)).runPluginScan(true);
  });
});

test('one list by name holds Synkopa\'s instruments and each plugin once', async ({ app }) => {
  await open(app);
  const names = app.locator('.fxp-li > .ell:not(.fxp-ctx)');
  await expect(names).toHaveText(['Abacus', 'Hybrid', 'Instrument Patcher', 'Music Box', 'Resonator', 'Synkopa Choir', 'Synkopa Flute', 'Synkopa Guitar', 'Synkopa Instruments', 'Synkopa Piano', 'Synthesizer', 'Vital']);
  await app.keyboard.press('Escape');
  await expect(field(app)).toBeHidden();
});

test('a click adds the VST3 build, the format column the CLAP one, and it is suggested next time', async ({ app }) => {
  const added = (format: string) => pollEngine(app, s => s.project.channels?.some(c => c.kind === 'plugin' && c.name === 'Vital' && c.plugin.format === format));
  await open(app);
  await app.locator('.fxp-li', { hasText: 'Vital' }).click();
  await added('vst3').toBe(true);
  await open(app);
  await expect(app.locator('.fxp-s').first()).toContainText('Vital');
  await expect(app.locator('.fxp-s').first()).toContainText('used 1×');
  await field(app).fill('vital');
  await field(app).press('Shift+Enter');
  await app.keyboard.press('ArrowDown');
  await app.keyboard.press('Enter');
  await added('clap').toBe(true);
});

test('Suggested counts what is added from the menu, most used first, both formats together', async ({ app }) => {
  await app.getByRole('button', { name: 'Channel rack', exact: true }).click();
  const fromMenu = async (name: string) => {
    await app.locator('.addch').click();
    await app.locator('.ctxmenu').getByRole('menuitem', { name, exact: true }).click();
    await app.keyboard.press('Escape');
  };
  await fromMenu('Music Box');
  await fromMenu('Vital');
  await open(app);
  await field(app).fill('vital');
  await field(app).press('Shift+Enter');
  await app.keyboard.press('ArrowDown');
  await app.keyboard.press('Enter');
  await open(app);
  const tiles = app.locator('.fxp-s');
  await expect(tiles.nth(0)).toContainText('Vital');
  await expect(tiles.nth(0)).toContainText('used 2×');
  await expect(tiles.nth(1)).toContainText('Music Box');
  await expect(tiles.nth(1)).toContainText('used 1×');
});

test('pressing a row and letting go elsewhere adds nothing', async ({ app }) => {
  await open(app);
  const row = (await app.locator('.fxp-li', { hasText: 'Abacus' }).boundingBox())!;
  await app.mouse.move(row.x + 20, row.y + 10);
  await app.mouse.down();
  await app.mouse.move(row.x + 20, row.y + 90, { steps: 5 });
  await app.mouse.up();
  await expect(field(app)).toBeVisible();
  // a hand that slips along the row still clicks it
  await app.mouse.move(row.x + 20, row.y + 10);
  await app.mouse.down();
  await app.mouse.move(row.x + 50, row.y + 10, { steps: 5 });
  await app.mouse.up();
  await expect(field(app)).toBeHidden();
  await pollEngine(app, s => s.project.channels?.filter(c => c.kind === 'plugin').map(c => c.name)).toEqual(['Abacus']);
});

test('the mouse reaches the formats of a plugin in the first column, across the others', async ({ app }) => {
  await open(app);
  await app.locator('.fxp-li', { hasText: 'Abacus' }).hover();
  const from = (await app.locator('.fxp-li', { hasText: 'Hybrid' }).boundingBox())!;
  await app.locator('.fxp-li', { hasText: 'Hybrid' }).hover();
  await expect(app.locator('.fxp-ph')).toContainText('Hybrid');
  const to = (await app.locator('.fxp-presets').boundingBox())!;
  await app.mouse.move(to.x + 40, from.y + from.height / 2, { steps: 25 });
  await expect(app.locator('.fxp-ph')).toContainText('Hybrid');
});

test('a preset is found by name and added with it; a Patcher sound too', async ({ app }) => {
  await open(app);
  await field(app).fill('808 deep');
  await expect(app.locator('.fxp-row').first()).toContainText('808 Deep');
  await field(app).press('Enter');
  await pollEngine(app, s => s.project.channels?.some(c => c.kind === 'synth' && c.synth.preset === '808 Deep')).toBe(true);
  await open(app);
  await field(app).fill('slow burn');
  await field(app).press('Enter');
  await pollEngine(app, s => s.project.channels?.some(c => c.name === 'Slow Burn')).toBe(true);
});

test('Replace opens it for that channel and keeps the channel', async ({ app }) => {
  await app.getByRole('button', { name: 'Channel rack', exact: true }).click();
  await app.locator('.crow .cname').filter({ hasText: 'Bass' }).click({ button: 'right' });
  await app.getByRole('menuitem', { name: 'Replace', exact: true }).hover();
  await app.locator('.ctxmenu.submenu').getByRole('menuitem', { name: 'Plugin picker…' }).click();
  await expect(app.locator('.fxp-dest')).toHaveText('replace Bass');

  await field(app).fill('abacus');
  await field(app).press('Enter');
  await pollEngine(app, s => s.project.channels?.filter(c => c.kind === 'plugin').map(c => c.name)).toEqual(['Abacus']);
});
