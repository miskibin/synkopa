import { expect, test } from './fixtures';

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
