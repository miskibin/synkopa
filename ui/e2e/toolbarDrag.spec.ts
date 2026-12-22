import { expect, test, toolbarSettled } from './fixtures';

// The custom title bar moves the window from any empty spot. A cell is as wide as its column, so a short
// control over a longer one (the key badge over the transport switches) leaves room in its cell: a press
// there must reach the drag handler as a drag area, not as a dead cell.
test('every empty spot in the toolbar cells is a window drag area', async ({ app }) => {
  for (const width of [1920, 1366]) {
    await app.setViewportSize({ width, height: 900 });
    await app.evaluate(() => new Promise<void>(r => requestAnimationFrame(() => requestAnimationFrame(() => r()))));
    const dead = await app.evaluate(() => {
      const bar = document.querySelector('.toolbar')!.getBoundingClientRect();
      const out: string[] = [];
      for (let y = bar.top + 2; y < bar.bottom - 2; y += 4) {
        for (let x = bar.left; x < bar.right; x += 4) {
          const el = document.elementFromPoint(x, y) as HTMLElement | null;
          if (el?.classList.contains('tbc') && !el.classList.contains('tbout') && !el.hasAttribute('data-drag')) out.push(`${el.className} @${Math.round(x)},${Math.round(y)}`);
        }
      }
      return [...new Set(out.map(s => s.split(' @')[0]))].map(c => out.find(s => s.startsWith(c + ' @'))!);
    });
    expect(dead, `dead cells at ${width}px`).toEqual([]);
  }
});

// Full HD in the desktop app: the native window buttons and a selected MIDI keyboard take about 200 px of the bar.
test('the panel buttons keep their names at 1920 px beside the window buttons and MIDI', async ({ app }) => {
  await app.setViewportSize({ width: 1920, height: 1080 });
  await app.evaluate(async () => {
    const buttons = document.createElement('div');
    buttons.className = 'winbtns';
    buttons.innerHTML = '<button></button><button></button><button></button>';
    document.querySelector('.toolbar')!.append(buttons);
    await (window as unknown as { __waveMock: { midiSelectDevice(id: string): Promise<unknown> } }).__waveMock.midiSelectDevice('keys');
  });
  await expect(app.locator('.toolbar .midibtn')).toBeVisible();
  await toolbarSettled(app);
  const labels = app.locator('.panelstrip .panelbtn .lbl');
  await expect(labels).toHaveText(['Browser', 'Playlist', 'Piano roll', 'Channel rack', 'Mixer']);
  for (const label of await labels.all()) await expect(label).toBeVisible();
  expect(await app.locator('.tbgrid').evaluate(el => el.scrollWidth - el.clientWidth)).toBeLessThanOrEqual(1);
  // Polish menus are wider: quieter names make room for the panel names there too
  await app.evaluate(async () => {
    const prefs = '/src/state/prefs.ts';
    (await import(/* @vite-ignore */ prefs)).setPref('lang', 'pl');
  });
  await toolbarSettled(app);
  for (const label of await labels.all()) await expect(label).toBeVisible();
});
