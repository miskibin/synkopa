import type { MockBackend } from '../src/api/mock';
import { expect, MOD, pollEngine, test } from './fixtures';

type MockWindow = Window & { __waveMock: MockBackend };

const UNITY = 0.7937; // VOL_UNITY: the fader position 0 dB sits at
const posOf = (raw: number) =>
  raw <= 8192 ? (raw / 8192) * UNITY : UNITY + ((raw - 8192) / (16383 - 8192)) * (1 - UNITY);

test('a Mackie Control surface drives the mixer and takes its state back', async ({ app }) => {
  // one MCU device beside the mock keyboard
  await app.evaluate(
    ports => (window as unknown as MockWindow).__waveMock.mockMidiInputPorts(ports),
    [
      { id: 'mock-keys', name: 'Mock Keystation 61' },
      { id: 'mcu-in', name: 'Mock X-Touch' },
    ],
  );
  await app.keyboard.press(`${MOD}+Alt+m`);
  const dialog = app.getByRole('dialog', { name: 'MIDI mappings' });
  const section = dialog.locator('details').filter({ hasText: 'Mackie Control (MCU)' });
  await section.locator('summary').click();
  await section.getByRole('checkbox').click();
  await section.getByLabel('Surface input').selectOption('mcu-in');
  await section.getByLabel('Surface output').selectOption('Mock Out A');
  // enabling announced the whole bank to the device
  await expect
    .poll(() => app.evaluate(() => (window as unknown as MockWindow).__waveMock.mockMcuOut().length))
    .toBeGreaterThan(0);
  // the claimed input vanished from the pickers (keyboard, transport, MIDI learn)
  await expect
    .poll(() => app.evaluate(() => (window as unknown as MockWindow).__waveMock.midiListDevices().then(d => d.map(x => x.id))))
    .toEqual(['mock-keys']);
  await dialog.getByRole('button', { name: 'Done' }).click(); // the overlay would eat the drag later

  // a hardware fader sweep is ONE undo step
  await app.evaluate(() => {
    const m = (window as unknown as MockWindow).__waveMock;
    m.mockMcuOutClear();
    m.mockMcuFader(0, 6000);
    m.mockMcuFader(0, 7000);
    m.mockMcuFader(0, 6600);
  });
  await pollEngine(app, s => s.project.inserts[1].vol).toBeCloseTo(UNITY + (posOf(6600) - posOf(6000)), 3);
  await app.waitForTimeout(500); // the sweep ends as one gesture
  await app.keyboard.press(`${MOD}+z`);
  await pollEngine(app, s => Math.abs(s.project.inserts[1].vol - UNITY)).toBeLessThan(1e-6);

  // a UI fader move rides back out to the device (the first bank strip drives inserts[1])
  await app.evaluate(() => (window as unknown as MockWindow).__waveMock.mockMcuOutClear());
  const stripId = await app.evaluate(() =>
    (window as unknown as { __waveMock: { getState(): Promise<{ project: { inserts: { id: number }[] } }> } })
      .__waveMock.getState()
      .then(s => s.project.inserts[1].id),
  );
  const fader = app.locator(`.strip[data-ins="${stripId}"] .fader`);
  await fader.waitFor();
  const box = (await fader.boundingBox())!;
  await app.mouse.move(box.x + box.width / 2, box.y + box.height / 2);
  await app.mouse.down();
  await app.mouse.move(box.x + box.width / 2, box.y + box.height / 2 - 80, { steps: 8 });
  await app.mouse.up();
  await expect
    .poll(() =>
      app.evaluate(() =>
        (window as unknown as MockWindow).__waveMock
          .mockMcuOut()
          .some(b => b[0] === 0xe0 && ((b[2] << 7) | b[1]) !== 8192),
      ),
    )
    .toBe(true);

  // the hardware Select button selects the insert in the UI — the LED alone would light
  // even if the event never reached the selection, so the strip's own state is asserted
  const stripIds = await app.evaluate(() =>
    (window as unknown as MockWindow).__waveMock.getState().then(s => [s.project.inserts[1].id, s.project.inserts[2].id]),
  );
  const stripOf = (id: number) => app.locator(`.strip[data-ins="${id}"]`);
  // a different strip first: the fader drag above already selected the first strip
  await app.evaluate(() => {
    const m = (window as unknown as MockWindow).__waveMock;
    m.mockMcuOutClear();
    m.mockMcuButton(0x19); // Select 2
  });
  await expect(stripOf(stripIds[1])).toHaveClass(/\bon\b/, { timeout: 5000 });
  await app.evaluate(() => {
    const m = (window as unknown as MockWindow).__waveMock;
    m.mockMcuOutClear();
    m.mockMcuButton(0x18); // Select 1
  });
  await expect(stripOf(stripIds[0])).toHaveClass(/\bon\b/, { timeout: 5000 });
  await expect(stripOf(stripIds[1])).not.toHaveClass(/\bon\b/);
  // and the strip's LED comes back lit (the velocity carries the state: 0x7F = solid)
  await expect
    .poll(() => app.evaluate(() => (window as unknown as MockWindow).__waveMock.mockMcuOut().some(b => b[0] === 0x90 && b[1] === 0x18 && b[2] === 0x7f)))
    .toBe(true);

  // bank paging: fresh inserts appear on the next page and their fader speaks for them
  const onSecondPage = await app.evaluate(async () => {
    const m = (window as unknown as MockWindow).__waveMock;
    await m.applyOps(
      [100, 101, 102, 103, 104, 105, 106, 107].map(id => ({
        op: 'putInsert',
        insert: { id, name: 'Extra ' + id, color: '#8b93a1', vol: 0.7937, pan: 0, muted: false, solo: false, fx: [] },
      })),
      { label: 'test' },
    );
    const s = await m.getState();
    m.mockMcuOutClear();
    m.mockMcuButton(0x2f); // Bank right
    return s.project.inserts[9]?.id ?? null;
  });
  expect(onSecondPage).not.toBeNull();
  await app.evaluate(() => {
    const m = (window as unknown as MockWindow).__waveMock;
    m.mockMcuFader(0, 4096); // the grab
    m.mockMcuFader(0, 6144); // the move
  });
  await pollEngine(app, s => s.project.inserts.find(m => m.id === onSecondPage)?.vol ?? 0).toBeCloseTo(
    UNITY + (posOf(6144) - posOf(4096)),
    3,
  );
});
