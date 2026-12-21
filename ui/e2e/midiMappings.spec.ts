import type { MockBackend } from '../src/api/mock';
import { expect, MOD, pollEngine, test } from './fixtures';

type MockWindow = Window & { __waveMock: MockBackend };
/** A note-on (a pad or a key) as raw bytes. */
const note = (number: number) => [0x90, number, 100];

test('learns buttons on a separate control port, keeps them across projects and removes one', async ({ app }) => {
  const send = (bytes: number[]) => app.evaluate(b => (window as unknown as MockWindow).__waveMock.injectMidi(b, 'mock-pads'), bytes);
  await app.evaluate(() => (window as unknown as MockWindow).__waveMock.midiSelectDevice('mock-keys'));
  await app.keyboard.press(`${MOD}+Alt+m`);
  const dialog = app.getByRole('dialog', { name: 'MIDI mappings' });
  await dialog.getByLabel('Buttons on').selectOption('mock-pads');
  await expect(dialog.getByLabel('Buttons on')).toHaveValue('mock-pads');
  const learn = async (action: string, key: number) => {
    const row = dialog.locator(`[data-mm-action="${action}"]`);
    await row.getByRole('button', { name: 'Learn', exact: true }).click();
    await expect(row.getByText('Press a hardware button…')).toBeVisible();
    await send(note(key));
    await expect(row.getByRole('button', { name: 'Relearn', exact: true })).toBeVisible();
    await expect(row.getByText(`Ch 1 · Note`)).toBeVisible();
  };
  await learn('playPause', 48);
  await learn('stop', 49);
  await learn('record', 50);
  // the MIDI-in strip saw the presses
  await expect(dialog.locator('[data-mm-monitor]')).toContainText('Ch 1 · Note');
  if (process.env.MIDI_MAPPINGS_SCREENSHOT) await dialog.screenshot({ path: process.env.MIDI_MAPPINGS_SCREENSHOT });
  await pollEngine(app, s => s.transport.rec).toBe(false); // learning Record did not arm it
  await dialog.getByRole('button', { name: 'Done' }).click();
  const play = app.locator('[data-act="play"]');
  await app.getByRole('button', { name: 'PAT', exact: true }).click();
  await send(note(48));
  await expect(play).toHaveClass(/\bplay\b/); // pattern preview, not song transport
  await send(note(48)); // Note On only a second time
  await expect(play).not.toHaveClass(/\bplay\b/);
  await app.evaluate(() => {
    const m = (window as unknown as MockWindow).__waveMock;
    for (const n of [48, 49, 50]) m.injectMidi([0x90, n, 100], 'mock-pads');
  });
  await pollEngine(app, s => s.transport.rec).toBe(true);
  await expect(play).not.toHaveClass(/\bplay\b/);
  const rec = app.locator('.tbtransport button.rec');
  await rec.click(); // disarm before replacing the project
  await pollEngine(app, s => s.transport.rec).toBe(false);
  await app.evaluate(() => (window as unknown as MockWindow).__waveMock.projectNew());
  const recordBind = dialog.locator('[data-mm-action="record"]');
  await app.keyboard.press(`${MOD}+Alt+m`);
  await expect(recordBind.getByRole('button', { name: 'Relearn' })).toBeVisible();
  await recordBind.getByRole('button', { name: 'Remove' }).click();
  await expect(recordBind.getByRole('button', { name: 'Learn', exact: true })).toBeVisible();
  await dialog.getByRole('button', { name: 'Done' }).click();
  await send(note(50));
  await pollEngine(app, s => s.transport.rec).toBe(false);
});

test('offers the Nektar profile, then toggles the playlist loop and restores it through undo', async ({ app }) => {
  await app.evaluate(async () => {
    const m = (window as unknown as MockWindow).__waveMock;
    m.mockMidiInputPorts([{ id: 'midi-1', name: 'Impact LX25+ MIDI1' }, { id: 'midi-2', name: 'Impact LX25+ MIDI2' }]);
    await m.midiSelectDevice('midi-1');
    await m.applyOps([{ op: 'setLoop', loop: { a: 2, b: 7 } }]);
  });
  await app.keyboard.press(`${MOD}+Alt+m`);
  const dialog = app.getByRole('dialog', { name: 'MIDI mappings' });
  await expect(dialog.getByText('Nektar Impact LX+')).toBeVisible();
  const loopRow = dialog.locator('[data-mm-action="loop"]');
  await dialog.getByRole('button', { name: 'Apply profile' }).click();
  await expect(loopRow.getByText('CC 102', { exact: false })).toBeVisible();
  await dialog.getByRole('button', { name: 'Done' }).click();
  const cycle = () => app.evaluate(() => {
    const m = (window as unknown as MockWindow).__waveMock;
    m.injectMidi([0xbf, 102, 127], 'midi-1');
    m.injectMidi([0xbf, 102, 0], 'midi-1');
  });
  await cycle();
  await pollEngine(app, s => s.project.loop).toBeNull();
  await cycle();
  await pollEngine(app, s => s.project.loop).toEqual({ a: 2, b: 7 });
  await app.keyboard.press(`${MOD}+z`);
  await pollEngine(app, s => s.project.loop).toBeNull();
});

test('the A-49 case: a Program Change button cannot link a knob, explains why, and runs an action instead', async ({ app }) => {
  await app.evaluate(async () => {
    const m = (window as unknown as MockWindow).__waveMock;
    m.mockMidiInputPorts([{ id: 'a49', name: 'A-49' }]);
    await m.midiSelectDevice('a49');
  });
  const send = (bytes: number[]) => app.evaluate(b => (window as unknown as MockWindow).__waveMock.injectMidi(b), bytes);
  // link a rack channel's knob: S1 sends Program Change by default
  await app.getByRole('button', { name: 'Channel rack' }).click();
  await app.locator('.crow .miniknob').first().click({ button: 'right' });
  await app.getByText('Link to controller…', { exact: true }).click();
  const banner = app.locator('.ccharn');
  await expect(banner).toBeVisible();
  await send([0xc0, 1]);
  await expect(banner).toContainText('Ch 1 · Program 2');
  await expect(banner).toContainText('Roland A-49');
  if (process.env.MIDI_MAPPINGS_SCREENSHOT) await app.screenshot({ path: process.env.MIDI_MAPPINGS_SCREENSHOT.replace(/\.png$/, '-learn.png') });
  await pollEngine(app, s => s.project.ccMaps ?? []).toEqual([]);
  // a knob (C1 = CC 74) moving across 64 still links, as a knob
  for (const v of [60, 62, 64, 66, 68]) await send([0xb0, 74, v]);
  await expect(banner).toBeHidden({ timeout: 5000 });
  await pollEngine(app, s => (s.project.ccMaps ?? []).map(m => [m.cc, m.channel ?? null, m.control?.kind ?? 'knob'])).toEqual([[74, 0, 'knob']]);
  // the same button learned for an action binds and runs it
  await app.keyboard.press(`${MOD}+Alt+m`);
  const dialog = app.getByRole('dialog', { name: 'MIDI mappings' });
  const row = dialog.locator('[data-mm-action="playPause"]');
  await row.getByRole('button', { name: 'Learn', exact: true }).click();
  await send([0xc0, 1]);
  await expect(row.getByText('Ch 1 · Program 2')).toBeVisible();
  if (process.env.MIDI_MAPPINGS_SCREENSHOT) await dialog.screenshot({ path: process.env.MIDI_MAPPINGS_SCREENSHOT.replace(/\.png$/, '-a49.png') });
  await dialog.getByRole('button', { name: 'Done' }).click();
  const play = app.locator('[data-act="play"]');
  await send([0xc0, 1]);
  await expect(play).toHaveClass(/\bplay\b/);
});
