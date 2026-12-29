// The Plugin picker: Synkopa's instruments and the plugins in one list, a plugin once however many
// formats it is installed in, with presets and formats beside it. It adds, replaces, and remembers.
import { expect, MOD, playing, pollEngine, test } from './fixtures';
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
  await expect(names).toHaveText(['Abacus', 'Hybrid', 'Instrument Patcher', 'Music Box', 'Resonator', 'Synkopa Choir', 'Synkopa Instruments', 'Synthesizer', 'Vital']);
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

test('Choir XY edits one patch, undoes both axes together and keeps the editor on a custom sound', async ({ app }) => {
  await open(app);
  await field(app).fill('Synkopa Choir');
  await field(app).press('Enter');
  const panel = app.locator('.choir');
  const patch = () => pollEngine(app, s => {
    const c = s.project.channels?.at(-1);
    if (c?.kind === 'synth') return [c.synth.preset, c.synth.params.vowel_x, c.synth.params.vowel_y];
  });
  await patch().toEqual(['Choir • Solo', 50, 100]);
  const tract = panel.locator('.choir-tract svg');
  await expect(tract).toBeVisible();
  const airway = () => tract.locator('.choir-air').getAttribute('d');
  const before = await airway();
  const pad = panel.locator('.choir-pad');
  const box = (await pad.boundingBox())!;
  await app.mouse.move(box.x + box.width / 2, box.y + box.height);
  await app.mouse.down();
  await app.mouse.move(box.x + box.width, box.y, { steps: 10 });
  await app.mouse.up();
  await patch().toEqual([null, 100, 0]);
  await expect.poll(airway).not.toEqual(before);
  await app.keyboard.press(`${MOD}+z`);
  await patch().toEqual(['Choir • Solo', 50, 100]);
  await panel.getByRole('button', { name: 'Chamber' }).click();
  await patch().toEqual(['Choir • Chamber', 0, 55]);
  await expect(tract).toHaveCount(0);
  await panel.getByRole('button', { name: 'EE', exact: true }).press('Enter');
  await patch().toEqual([null, 0, 0]);
});

test('Choir Soprano opens directly and keeps its solo controls after a vowel edit', async ({ app }) => {
  await open(app);
  await field(app).fill('choir soprano');
  await field(app).press('Enter');
  const panel = app.locator('.choir');
  const voice = () => pollEngine(app, s => {
    const c = s.project.channels?.at(-1);
    if (c?.kind === 'synth') return [c.synth.preset, c.synth.params.choir];
  });
  const soprano = panel.getByRole('button', { name: 'Soprano', exact: true });
  await voice().toEqual(['Choir • Soprano', 3]);
  await expect(soprano).toHaveAttribute('aria-pressed', 'true');
  await panel.getByRole('button', { name: 'EE', exact: true }).press('Enter');
  await voice().toEqual([null, 3]);
  await expect(panel.locator('.syn-top strong')).toContainText('Soprano');
  await expect(panel.getByRole('img', { name: 'Vocal tract' })).toBeVisible();
  await expect(panel.getByText('Glide', { exact: true })).toBeVisible();
  await panel.getByRole('button', { name: 'Solo', exact: true }).click();
  await voice().toEqual(['Choir • Solo', 2]);
  await soprano.click();
  await voice().toEqual(['Choir • Soprano', 3]);
});

for (const input of ['pointer', 'keyboard']) test(`a Choir ${input} take records two lanes as one undo step`, async ({ app }) => {
  await app.getByRole('button', { name: 'Channel rack', exact: true }).click();
  await app.locator('.addch').click();
  await app.getByRole('menuitem', { name: 'Synkopa Choir', exact: true }).click();
  const box = (await app.locator('.choir-pad').boundingBox())!;
  await app.evaluate(async () => {
    const m = (window as unknown as { __waveMock: import('../src/api/mock').MockBackend }).__waveMock;
    await m.transportSet({ recAudio: false, recNotes: false, recAutomation: true, rec: true, countIn: false });
    await m.transportPlay(0);
  });
  await playing(app, true);
  if (input === 'keyboard') {
    await app.locator('.choir').getByRole('button', { name: 'EE', exact: true }).press('Enter');
  } else {
    await app.mouse.move(box.x + 10, box.y + 10);
    await app.mouse.down();
    await app.mouse.move(box.x + box.width - 30, box.y + box.height - 30, { steps: 8 });
    await app.mouse.up();
  }
  const lanes = () => pollEngine(app, s => (s.project.automations ?? []).flatMap(a =>
    a.target.kind === 'synth' && a.target.param.startsWith('vowel_') && s.project.clips.some(c => c.kind === 'auto' && c.ref === a.id)
      ? [a.target.param] : []).sort());
  await lanes().toEqual(['vowel_x', 'vowel_y']);
  await app.evaluate(() => (window as unknown as { __waveMock: import('../src/api/mock').MockBackend }).__waveMock.transportStop());
  await app.keyboard.press(`${MOD}+z`);
  await lanes().toEqual([]);
});

test('Choir Solo follows held piano keys and stops at release', async ({ app }) => {
  await open(app);
  await field(app).fill('Synkopa Choir');
  await field(app).press('Enter');
  const panel = app.locator('.win').filter({ has: app.locator('.choir') }).last();
  const active = panel.locator('.choir-tract svg[data-voiced]');
  const keys = panel.locator('.pkeys');
  if (!(await keys.isVisible())) await panel.locator('[data-chan-keys]').click();
  const r = (await keys.boundingBox())!;
  await app.mouse.move(r.x + 0.39 * r.width, r.y + r.height * 0.85);
  await app.mouse.down();
  await expect(active).toHaveCount(1);
  await app.mouse.up();
  await expect(active).toHaveCount(0);
});
