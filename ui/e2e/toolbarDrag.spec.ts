import { engine, expect, test, toolbarSettled } from './fixtures';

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
          if (el?.matches('.tbc, .panelstrip') && !el.classList.contains('tbout') && !el.hasAttribute('data-drag')) out.push(`${el.className} @${Math.round(x)},${Math.round(y)}`);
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

test('the panel buttons are taller than the other controls with their names, square without', async ({ app }) => {
  const buttons = app.locator('.panelstrip .panelbtn');
  for (const [width, named] of [[1920, true], [1536, true], [1366, false], [1280, false]] as const) {
    await app.setViewportSize({ width, height: 900 });
    await toolbarSettled(app);
    for (const b of await buttons.all()) {
      await expect(b).toBeVisible();
      const box = (await b.boundingBox())!;
      if (named) expect(box.height).toBeGreaterThanOrEqual(40);
      else { expect(box.width).toBeGreaterThanOrEqual(32); expect(Math.abs(box.width - box.height)).toBeLessThan(1); }
      await expect(b.locator('.lbl')).toBeVisible({ visible: named });
    }
    // the quiet row beside them never runs under the transport's switches
    const gap = await app.evaluate(() => {
      const left = Math.min(...[...document.querySelectorAll('.tbview > *')].map(e => e.getBoundingClientRect()).filter(r => r.width).map(r => r.left));
      return left - Math.max(...[...document.querySelectorAll('.tbtoggles > *')].map(e => e.getBoundingClientRect().right));
    });
    expect(gap, `${width} px`).toBeGreaterThan(0);
    // nor do the big buttons touch the window's edge
    const last = (await buttons.last().boundingBox())!;
    expect(width - last.x - last.width, `${width} px`).toBeGreaterThanOrEqual(4);
  }
});

test('a click on the pattern lists the patterns, and Report bug is in words down to a laptop', async ({ app }) => {
  await app.setViewportSize({ width: 1366, height: 900 });
  await toolbarSettled(app);
  await expect(app.locator('.bugbtn .lbl')).toBeVisible();
  const sel = app.locator('.patselbtn'), second = (await engine(app)).project.patterns[1].name;
  const width = (await sel.boundingBox())!.width;
  await sel.click();
  await app.getByText(`2 · ${second}`, { exact: true }).click();
  await expect(sel).toContainText(second);
  expect((await sel.boundingBox())!.width).toBe(width); // a longer or shorter name never moves the bar
});

test('in the desktop app MIDI sits under the window buttons, and the bar fits down to 960 px', async ({ app }) => {
  await app.goto('/?chrome');
  await app.waitForSelector('.toolbar .winbtns');
  await app.evaluate(() => (window as unknown as { __waveMock: { midiSelectDevice(id: string): Promise<unknown> } }).__waveMock.midiSelectDevice('keys'));
  const midi = app.locator('.tbend .midibtn');
  await expect(midi).toBeVisible();
  await expect(app.locator('.tbfill .midibtn')).toHaveCount(0);
  for (const width of [1920, 1366, 1100, 960]) {
    await app.setViewportSize({ width, height: 900 });
    await toolbarSettled(app);
    const win = (await app.locator('.winbtns').boundingBox())!, m = (await midi.boundingBox())!, bar = (await app.locator('.toolbar').boundingBox())!;
    expect(m.y, `${width} px`).toBeGreaterThanOrEqual(win.y + win.height);
    expect(m.y + m.height, `${width} px`).toBeLessThanOrEqual(bar.y + bar.height);
    expect(m.x, `${width} px`).toBeGreaterThanOrEqual(win.x);
    expect(win.x + win.width, `${width} px`).toBeLessThanOrEqual(width);
    expect(await app.locator('.tbgrid').evaluate(g => g.scrollWidth - g.clientWidth), `${width} px`).toBeLessThanOrEqual(1);
  }
});
