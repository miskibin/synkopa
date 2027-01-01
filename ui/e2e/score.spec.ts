// The Score and Tab views of the Piano roll: the same notes written, moved, stretched and erased on
// a page. The page is a canvas; `.scorepage` says where its heads are (`heads()`), and every edit is
// checked in the engine.
import type { Locator, Page } from '@playwright/test';
import type { Note } from '../src/api/types';
import { drag, engine, expect, MOD, pollEngine, test } from './fixtures';

const PAT = 7002, CH = 7001;
type Head = { i: number; x: number; y: number; string?: number };
const n = (p: number, step: number, len: number): Note => ({ ch: CH, step, len, p, v: 0.8, trig: false });
const TUNE = [n(64, 0, 4), n(67, 4, 4), n(72, 8, 8), n(71, 16, 2), n(69, 18, 2), n(67, 20, 4), n(64, 24, 8)];

/** Opens the roll on a piano part of its own and shows it as `view`. */
async function open(app: Page, view: 'score' | 'full' | 'tab', notes: Note[] = TUNE, len = 8): Promise<{ roll: Locator; page: Locator }> {
  await app.evaluate(async ([notes, pid, ch, len]) => {
    const mock = (window as unknown as { __waveMock: { applyOps(ops: unknown[]): Promise<unknown> } }).__waveMock;
    await mock.applyOps([
      { op: 'putChannel', channel: { id: ch, name: 'Piano', kind: 'keys', color: '#e0a44a', vol: 0.79, pan: 0, mute: false, solo: false, insert: null, keys: { instrument: 'grand-piano', dynamics: 100 }, root: 60 } },
      { op: 'putPattern', pattern: { id: pid, name: 'Tune', color: '#7c8cf8', bar: 4, len, minLen: len, notes } },
    ]);
    const url = '/src/state/pattern.ts', st = await import(/* @vite-ignore */ url) as { setCurPattern(id: number): void; openRoll(ch: number): void; patById(id: number): unknown };
    while (!st.patById(pid)) await new Promise(r => setTimeout(r, 20));
    st.setCurPattern(pid); st.openRoll(ch);
  }, [notes, PAT, CH, len] as const);
  const roll = app.locator('.rollwin'), page = roll.locator('.scorepage');
  await pick(roll, view);
  await expect(page).toHaveAttribute('data-score-state', 'ready');
  return { roll, page };
}
async function pick(roll: Locator, view: 'roll' | 'score' | 'full' | 'song' | 'tab') {
  await roll.getByTestId('roll-view').click();
  await roll.locator(`.viewchip [data-view="${view}"]`).click();
}
const heads = (page: Locator) => page.evaluate(el => (el as HTMLElement & { heads(): Head[] }).heads());
/** The heads once the page shows `count` of them. */
async function settled(page: Locator, count: number): Promise<Head[]> {
  await expect.poll(async () => (await heads(page)).filter(h => h.i >= 0).length).toBe(count);
  return heads(page);
}
const notesOf = async (app: Page) => (await engine(app)).project.patterns.find(p => p.id === PAT)!.notes;
const pollNotes = (app: Page) => pollEngine(app, s => s.project.patterns.find(p => p.id === PAT)!.notes.map(x => [x.p, x.step, x.len]));
const short = (ns: Note[]) => ns.map(x => [x.p, x.step, x.len]);

test('Score: notes are written, moved, stretched and erased on the page', async ({ app }) => {
  const { page } = await open(app, 'score');
  let hs = await settled(page, TUNE.length);
  // up one line and a space, a quarter later: E goes to B
  const gap = (hs[0].y - hs[1].y) / 1, beat = hs[1].x - hs[0].x;
  await app.mouse.move(hs[0].x, hs[0].y);
  await drag(app, hs[0], { x: hs[0].x, y: hs[0].y - gap });
  await pollNotes(app).toEqual(short([n(67, 0, 4), ...TUNE.slice(1)]));
  await app.keyboard.press(`${MOD}+z`);
  await pollNotes(app).toEqual(short(TUNE));
  // a click on an empty line under the high note joins its chord
  hs = await settled(page, TUNE.length);
  await app.mouse.click(hs[2].x, hs[1].y);
  await pollEngine(app, s => s.project.patterns.find(p => p.id === PAT)!.notes.length).toBe(TUNE.length + 1);
  const made = (await notesOf(app)).at(-1)!;
  expect([made.p, made.step]).toEqual([67, 8]);
  // the arrows move what is selected, by a degree and by a semitone
  await app.keyboard.press('ArrowUp');
  await pollEngine(app, s => s.project.patterns.find(p => p.id === PAT)!.notes.at(-1)!.p).toBe(69);
  await app.keyboard.press('Shift+ArrowUp');
  await pollEngine(app, s => s.project.patterns.find(p => p.id === PAT)!.notes.at(-1)!.p).toBe(70);
  // a value key sets its length
  await app.keyboard.press('5');
  await pollEngine(app, s => s.project.patterns.find(p => p.id === PAT)!.notes.at(-1)!.len).toBe(4);
  // the right button sweeps the second bar away, in one undo step
  hs = await settled(page, TUNE.length + 1);
  const second = hs.filter(h => h.i >= 3 && h.i <= 5);
  expect(second.length).toBe(3);
  await app.mouse.move(second[0].x, second[0].y);
  await app.mouse.down({ button: 'right' });
  for (const h of second) await app.mouse.move(h.x, h.y, { steps: 6 });
  await app.mouse.up({ button: 'right' });
  await pollEngine(app, s => s.project.patterns.find(p => p.id === PAT)!.notes.length).toBe(TUNE.length - 2);
  await app.keyboard.press(`${MOD}+z`);
  await pollEngine(app, s => s.project.patterns.find(p => p.id === PAT)!.notes.length).toBe(TUNE.length + 1);
  expect(beat).toBeGreaterThan(0);
});

test('Tab: a click writes on a string, digits set the fret, a drag changes the string', async ({ app }) => {
  const { page } = await open(app, 'tab');
  const onTab = async () => (await heads(page)).filter(h => h.string != null);
  await expect.poll(async () => (await onTab()).length).toBe(TUNE.length);
  const [first] = await onTab();
  // every note stands on a string that can play it
  const open6 = [64, 59, 55, 50, 45, 40];
  for (const h of await onTab()) expect(TUNE[h.i].p! - open6[h.string!]).toBeGreaterThanOrEqual(0);
  await app.mouse.click(first.x, first.y);
  await app.keyboard.press('1');
  await app.keyboard.press('2');
  await pollEngine(app, s => { const x = s.project.patterns.find(p => p.id === PAT)!.notes[0]; return [x.p, x.string]; }).toEqual([open6[first.string!] + 12, first.string! + 1]);
  // the next string down plays the same pitch higher up the neck
  await expect.poll(async () => (await onTab()).filter(h => h.i === 0).length).toBe(1);
  const h0 = (await onTab()).find(h => h.i === 0)!;
  await app.keyboard.press('Alt+ArrowDown');
  await pollEngine(app, s => { const x = s.project.patterns.find(p => p.id === PAT)!.notes[0]; return [x.p, x.string]; }).toEqual([open6[first.string!] + 12, first.string! + 2]);
  await expect.poll(async () => (await onTab()).find(h => h.i === 0)?.y ?? 0).toBeGreaterThan(h0.y);
});

test('The view menu keeps the notes: roll, score and tab show the same part', async ({ app }) => {
  const { roll, page } = await open(app, 'score');
  await settled(page, TUNE.length);
  await expect(roll.locator('.rollgrid')).toBeHidden();
  await pick(roll, 'tab');
  await expect.poll(async () => (await heads(page)).some(h => h.string != null)).toBe(true);
  await pick(roll, 'roll');
  await expect(page).toHaveCount(0);
  await expect(roll.locator('.rollgrid')).toBeVisible();
  await pollNotes(app).toEqual(short(TUNE));
  // the menu works from the keyboard, and Escape leaves the view as it was
  await roll.getByTestId('roll-view').press('Enter');
  await app.keyboard.press('ArrowDown');
  await app.keyboard.press('Enter');
  await expect(page).toHaveAttribute('data-score-state', 'ready');
  await roll.getByTestId('roll-view').click();
  await app.keyboard.press('Escape');
  await expect(roll.locator('.scalepop')).toHaveCount(0);
  await expect(page).toBeVisible();
});

test('Score shows no other channel while the notation loads', async ({ app }) => {
  const { roll, page } = await open(app, 'score');
  await settled(page, TUNE.length);
  await app.evaluate(() => {
    const mock = (window as unknown as { __waveMock: import('../src/api/mock').MockBackend }).__waveMock;
    const original = mock.staffView.bind(mock);
    const gate = new Promise<void>(resolve => { (window as unknown as { __releaseScore: () => void }).__releaseScore = resolve; });
    mock.staffView = async args => { await gate; return original(args); };
  });
  const channels = roll.locator('select.chsel'), current = await channels.inputValue();
  const next = await channels.locator('option').evaluateAll((options, current) => (options as HTMLOptionElement[]).find(o => o.value !== current)!.value, current);
  await channels.selectOption(next);
  await expect(page).toHaveAttribute('data-score-state', 'loading');
  expect(await heads(page)).toEqual([]);
  await app.evaluate(() => (window as unknown as { __releaseScore: () => void }).__releaseScore());
  await expect(page).toHaveAttribute('data-score-state', 'ready');
});

test('Score: a blur in the middle of an erase finishes the drag', async ({ app }) => {
  const { page } = await open(app, 'score');
  const [head] = await settled(page, TUNE.length);
  const dragcur = () => app.evaluate(() => document.documentElement.classList.contains('dragcur'));
  await app.mouse.move(head.x, head.y);
  await app.mouse.down({ button: 'right' });
  await pollNotes(app).toEqual(short(TUNE.slice(1)));
  await app.mouse.move(head.x + 8, head.y - 30, { steps: 4 });
  await expect.poll(dragcur).toBe(true);
  // a release over another app never arrives: the cursor comes back and the undo step closes
  await app.evaluate(() => window.dispatchEvent(new Event('blur')));
  await expect.poll(dragcur).toBe(false);
  await app.keyboard.press(`${MOD}+z`);
  await pollNotes(app).toEqual(short(TUNE));
  // the late release does nothing
  await app.mouse.move(head.x + 200, head.y, { steps: 4 });
  await app.mouse.up({ button: 'right' });
  await pollNotes(app).toEqual(short(TUNE));
});

test('Score follows playback, and the bar numbers set where it starts', async ({ app }) => {
  const long = Array.from({ length: 80 }, (_, i) => TUNE.map(x => ({ ...x, step: x.step + i * 32 }))).flat();
  const { roll, page } = await open(app, 'score', long, 640);
  await expect.poll(async () => (await heads(page)).length).toBe(long.length);
  const bar = roll.locator('.scoreview [role="scrollbar"]');
  await expect(bar).toHaveAttribute('aria-valuenow', '0');
  // the margin: over a head the wheel would change its pitch
  const box = (await page.boundingBox())!, now = async () => Number(await bar.getAttribute('aria-valuenow'));
  await app.mouse.move(box.x + 5, box.y + box.height / 2);
  await app.mouse.wheel(0, 1500);
  await expect.poll(now).toBeGreaterThan(0);
  // a click by a bar number puts the start there
  const strip = await page.evaluate(el => {
    const box = el.getBoundingClientRect();
    for (let y = box.top + 40; y < box.bottom; y += 3) {
      el.dispatchEvent(new PointerEvent('pointermove', { clientX: box.left + box.width / 2, clientY: y, bubbles: true }));
      if (el.style.cursor === 'pointer') return { x: box.left + box.width / 2, y: y + 3 };
    }
    return null;
  });
  expect(strip).toBeTruthy();
  await app.mouse.click(strip!.x, strip!.y);
  const start = () => app.evaluate(async id => { const url = '/src/state/pattern.ts'; return (await import(/* @vite-ignore */ url) as { patStartOf(id: number): number }).patStartOf(id); }, PAT);
  await expect.poll(start).toBeGreaterThan(16);
  await app.keyboard.press('PageUp');
  await app.keyboard.press('PageUp');
  await app.keyboard.press('PageUp');
  await expect.poll(now).toBe(0);
  // playback starts there, and the page goes with it
  await app.keyboard.press('Space');
  await expect.poll(now).toBeGreaterThan(0);
  await app.keyboard.press('Space');
});

test('A selection made on the page is still there in the roll after the window was reopened', async ({ app }) => {
  const { roll, page } = await open(app, 'score');
  await app.keyboard.press('F7');
  await expect(roll).toHaveCount(0);
  await app.evaluate(async ch => { const url = '/src/state/pattern.ts'; ((await import(/* @vite-ignore */ url)) as { openRoll(ch: number): void }).openRoll(ch); }, CH);
  await expect(page).toHaveAttribute('data-score-state', 'ready');
  const h = (await settled(page, TUNE.length)).find(x => x.i === 2)!;
  await app.mouse.click(h.x, h.y);
  await pick(roll, 'roll');
  await app.keyboard.press('Delete');
  await pollNotes(app).toEqual(short(TUNE.filter((_, i) => i !== 2)));
});

test('Score: no note leaves the page however far it is zoomed in', async ({ app }) => {
  const { page } = await open(app, 'score', Array.from({ length: 16 }, (_, i) => n(60 + (i * 5) % 13, i, 1)), 4);
  await settled(page, 16);
  const box = (await page.boundingBox())!;
  await app.mouse.move(box.x + 3, box.y + box.height - 12);
  await app.keyboard.down(MOD);
  for (let i = 0; i < 20; i++) await app.mouse.wheel(0, -240);
  await app.keyboard.up(MOD);
  await expect.poll(async () => Math.max(...(await heads(page)).map(h => h.x)) > box.x + box.width * 0.6).toBe(true);
  const hs = await settled(page, 16);
  for (const h of hs) expect(h.x).toBeLessThan(box.x + box.width);
});

test('Score: N writes notes from the keyboard, the typing keyboard on too; the roll keeps its keys', async ({ app }) => {
  const { roll, page } = await open(app, 'score', []);
  const caret = roll.locator('.chip.entry');
  await expect(page).toBeVisible();
  // off: letters are what they were
  await app.keyboard.press('g');
  expect(await notesOf(app)).toHaveLength(0);
  await app.keyboard.press('n');
  await expect(caret).toHaveAttribute('aria-pressed', 'true');
  for (const k of ['5', 'c', 'Shift+E', 'd', '0', '6', 'g']) await app.keyboard.press(k);
  const typed = [n(72, 0, 4), n(76, 0, 4), n(74, 4, 4), n(79, 12, 8)];
  await pollNotes(app).toEqual(short(typed));
  // undo takes the note and brings the caret back to its place
  await app.keyboard.press(`${MOD}+z`);
  await pollNotes(app).toEqual(short(typed.slice(0, 3)));
  await app.keyboard.press('a');
  await pollNotes(app).toEqual(short([...typed.slice(0, 3), n(69, 12, 8)]));
  // an arrow is an edit of its own: its undo leaves the caret behind the note
  await app.keyboard.press('ArrowUp');
  await pollEngine(app, s => s.project.patterns.find(p => p.id === PAT)!.notes.some(x => x.p === 71 && x.step === 12)).toBe(true);
  await app.keyboard.press(`${MOD}+z`);
  await pollNotes(app).toEqual(short([...typed.slice(0, 3), n(69, 12, 8)]));
  // the letters are the caret's while the keyboard plays as a piano
  await app.keyboard.press(`${MOD}+t`);
  await app.keyboard.press('b');
  await pollEngine(app, s => s.project.patterns.find(p => p.id === PAT)!.notes.at(-1)!.p).toBe(71);
  await app.keyboard.press(`${MOD}+t`);
  await app.keyboard.press('Escape');
  await expect(caret).toHaveAttribute('aria-pressed', 'false');
  await expect(roll).toBeVisible();
  // the roll has neither the button nor the key
  await pick(roll, 'roll');
  await expect(caret).toHaveCount(0);
  const before = (await notesOf(app)).length;
  for (const k of ['n', 'a', 'g']) await app.keyboard.press(k);
  expect(await notesOf(app)).toHaveLength(before);
});

test('Full score: every instrument on one page; a click selects the one it is on, the next one writes', async ({ app }) => {
  const CELLO = 7003, { roll, page } = await open(app, 'full');
  await app.evaluate(async ([pid, ch]) => {
    const mock = (window as unknown as { __waveMock: { applyOps(ops: unknown[]): Promise<unknown>; getState(): Promise<{ project: { patterns: { id: number; notes: unknown[] }[] } }> } }).__waveMock;
    const pat = (await mock.getState()).project.patterns.find(p => p.id === pid)!;
    await mock.applyOps([
      { op: 'putChannel', channel: { id: ch, name: 'Cello', kind: 'keys', color: '#5ac78a', vol: 0.79, pan: 0, mute: false, solo: false, insert: null, keys: { instrument: 'grand-piano', dynamics: 100 }, root: 60 } },
      { op: 'putPattern', pattern: { ...pat, notes: [...pat.notes, { ch, step: 0, len: 16, p: 45, v: 0.8, trig: false }, { ch, step: 16, len: 16, p: 43, v: 0.8, trig: false }] } },
    ]);
  }, [PAT, CELLO] as const);
  type Staff = { ch: number; staff: number; x: number; y: number };
  const staves = () => page.evaluate(el => (el as HTMLElement & { staves(): Staff[] }).staves());
  await expect.poll(async () => (await staves()).map(s => s.ch)).toEqual([CH, CELLO]);
  await expect(page).toHaveAttribute('aria-label', /Piano, Cello/);
  const of = async (ch: number) => (await notesOf(app)).filter(x => x.ch === ch).map(x => [x.p, x.step, x.len]);
  // an empty place of the other staff only selects its instrument
  const low = (await staves())[1];
  await app.mouse.click(low.x + 330, low.y);
  await settled(page, 2);
  expect(await of(CELLO)).toEqual([[45, 0, 16], [43, 16, 16]]);
  // now it is the one edited: a note is dragged a degree up, the other staff keeps its notes
  const [first] = await heads(page);
  await drag(app, first, { x: first.x, y: first.y - 6 });
  await expect.poll(async () => (await of(CELLO))[0][0]).toBeGreaterThan(45);
  expect(await of(CH)).toEqual(short(TUNE));
  // the keyboard writes on the staff that was clicked, and follows a click to another one
  await app.keyboard.press('n');
  await expect(roll.locator('.chip.entry')).toHaveAttribute('aria-pressed', 'true');
  const top = (await staves())[0];
  await app.mouse.click(top.x + 200, top.y + 40);
  await expect(roll.locator('.chip.entry')).toHaveAttribute('aria-pressed', 'true');
  const before = (await of(CELLO)).length;
  await app.keyboard.press('f');
  await expect.poll(async () => (await of(CH)).filter(x => x[0]! % 12 === 5).length).toBe(1);
  expect(await of(CELLO)).toHaveLength(before);
  // its name twice shows the instrument alone
  await app.mouse.dblclick(low.x - 25, low.y);
  await expect(roll.getByTestId('roll-view')).toHaveText(/^Score/);
  await settled(page, before);
});

/** Ten instruments, the ninth selected. */
async function openTall(app: Page) {
  await app.evaluate(async () => {
    type Mock = { applyOps(ops: unknown[]): Promise<unknown> };
    const mock = (window as unknown as { __waveMock: Mock }).__waveMock, notes: unknown[] = [];
    for (let c = 0; c < 10; c++) for (let i = 0; i < 48; i++) notes.push({ ch: 7300 + c, step: i * 2, len: 2, p: 60 + (i * 5 + c) % 14, v: 0.8, trig: false });
    await mock.applyOps([
      ...Array.from({ length: 10 }, (_, c) => ({ op: 'putChannel', channel: { id: 7300 + c, name: 'Part ' + (c + 1), kind: 'keys', color: '#e0a44a', vol: 0.79, pan: 0, mute: false, solo: false, insert: null, keys: { instrument: 'grand-piano', dynamics: 100 }, root: 60 } })),
      { op: 'putPattern', pattern: { id: 7299, name: 'Tall', color: '#7c8cf8', bar: 4, len: 24, minLen: 24, notes } },
    ]);
    const url = '/src/state/pattern.ts', st = await import(/* @vite-ignore */ url) as { patById(id: number): unknown; setCurPattern(id: number): void; openRoll(ch: number): void };
    while (!st.patById(7299)) await new Promise(r => setTimeout(r, 30));
    st.setCurPattern(7299); st.openRoll(7308);
  });
  const roll = app.locator('.rollwin');
  await roll.getByTestId('roll-view').click();
  await roll.locator('.viewchip [data-view="full"]').click();
  const page = roll.locator('.scorepage');
  await expect(page).toHaveAttribute('data-score-state', 'ready');
  /** The lines on which the ninth instrument's staff is in the window. */
  const seen = () => page.evaluate(el => {
    const b = el.getBoundingClientRect();
    return (el as HTMLElement & { staves(): { ch: number; y: number }[] }).staves().filter(s => s.ch === 7308).flatMap((s, i) => (s.y > b.top && s.y < b.bottom ? [i] : []));
  });
  const staves = () => page.evaluate(el => (el as HTMLElement & { staves(): { ch: number; x: number; y: number }[] }).staves());
  return { roll, page, seen, staves };
}

test('Full score taller than the window: it opens at the selected instrument, and playback keeps it in view', async ({ app }) => {
  await app.setViewportSize({ width: 1200, height: 760 });
  const { seen } = await openTall(app);
  await expect.poll(seen).toEqual([0]);
  await app.keyboard.press('Space');
  await expect.poll(seen, { timeout: 12000 }).toEqual([1]);
  await app.keyboard.press('Space');
});

test('Full score: a press on a note at the edge of the window takes hold of it, and a name never writes', async ({ app }) => {
  await app.setViewportSize({ width: 1200, height: 760 });
  const { page, seen, staves, roll } = await openTall(app);
  await expect.poll(seen).toEqual([0]);
  const bar = roll.locator('.scoreview [role="scrollbar"]'), at = async () => Number(await bar.getAttribute('aria-valuenow'));
  const box = (await page.boundingBox())!, was = await at();
  // the last instrument's staff just comes into the window, clear of the edge where a drag scrolls
  await app.mouse.move(box.x + 5, box.y + box.height / 2);
  await app.mouse.wheel(0, 78);
  await expect.poll(at).toBeGreaterThan(was);
  const now = await at(), nine = (await staves()).find(s => s.ch === 7308)!, ten = (await staves()).find(s => s.ch === 7309)!, [head] = await heads(page);
  const space = head.y - nine.y, y = ten.y + space / 2;
  expect(y).toBeLessThan(box.y + box.height);
  const pitch = (ch: number) => app.evaluate(async c => {
    const mock = (window as unknown as { __waveMock: { getState(): Promise<{ project: { patterns: { id: number; notes: { ch: number; step: number; p: number }[] }[] } }> } }).__waveMock;
    return (await mock.getState()).project.patterns.find(p => p.id === 7299)!.notes.filter(n => n.ch === c).map(n => n.p);
  }, ch);
  const notes = await pitch(7309);
  await app.mouse.move(head.x, y);
  await app.mouse.down();
  expect(await at()).toBe(now);
  await app.mouse.move(head.x, y - space * 1.5, { steps: 4 });
  await app.mouse.up();
  await expect.poll(async () => (await pitch(7309))[0]).toBeGreaterThan(notes[0]);
  expect((await pitch(7309)).length).toBe(notes.length);
  // right by the staff, where its name ends
  const own = (await staves()).find(s => s.ch === 7309)!, count = notes.length;
  await app.mouse.dblclick(own.x - space, own.y);
  await expect(roll.getByTestId('roll-view')).toHaveText(/^Score/);
  expect((await pitch(7309)).length).toBe(count);
});

/** Puts the opened part's pattern and a bass pattern over it on the Playlist, in 4/4 then 3/4. */
async function arrange(app: Page) {
  await app.evaluate(async ([pid, ch]) => {
    const mock = (window as unknown as { __waveMock: { applyOps(ops: unknown[]): Promise<unknown>; getState(): Promise<{ project: { clips: { id: number }[] } }> } }).__waveMock;
    const old = (await mock.getState()).project.clips.map(c => c.id);
    const clip = (id: number, ref: number, track: number, start: number, len: number) => ({ id, track, start, len, offset: 0, kind: 'pat', ref, muted: false, gain: 0, fadeIn: 0, fadeOut: 0 });
    await mock.applyOps([
      { op: 'removeClips', ids: old },
      { op: 'putChannel', channel: { id: ch + 1, name: 'Bass', kind: 'keys', color: '#5ac8a0', vol: 0.79, pan: 0, mute: false, solo: false, insert: null, keys: { instrument: 'grand-piano', dynamics: 100 }, root: 36 } },
      { op: 'putPattern', pattern: { id: pid + 1, name: 'Low', color: '#5ac8a0', bar: 4, len: 4, minLen: 4, notes: [{ ch: ch + 1, step: 0, len: 8, p: 43, v: 0.8, trig: false }, { ch: ch + 1, step: 8, len: 8, p: 40, v: 0.8, trig: false }] } },
      { op: 'putClips', clips: [clip(9101, pid, 0, 0, 8), clip(9102, pid, 0, 8, 8), clip(9103, pid + 1, 1, 8, 6)] },
      { op: 'setSigPoints', points: [{ beat: 0, num: 4, den: 4 }, { beat: 8, num: 3, den: 4 }] },
    ]);
  }, [PAT, CH] as const);
}
type SongHead = Head & { ch: number; step: number };
const songHeads = async (page: Locator) => (await heads(page)) as SongHead[];

test('Song score: the Playlist on one page, to read; a click opens the pattern a note is in', async ({ app }) => {
  const { roll, page } = await open(app, 'full');
  await arrange(app);
  await pick(roll, 'song');
  // both patterns at their places in the song, the bass one played one and a half times
  await expect.poll(async () => (await songHeads(page)).filter(h => h.ch === CH + 1).map(h => h.step)).toEqual([32, 40, 44, 48, 52]);
  await expect(page).toHaveAttribute('aria-label', /Piano, Bass/);
  await expect(roll.locator('.values')).toHaveCount(0);
  const before = JSON.stringify((await engine(app)).project);
  // no edit key reaches the notes, nor the Playlist's clips behind
  for (const k of ['Delete', `${MOD}+a`, `${MOD}+x`, 'Shift+ArrowUp', 'n', '3']) await app.keyboard.press(k);
  const at = (await songHeads(page)).find(h => h.ch === CH + 1 && h.step === 48)!;
  await app.mouse.move(at.x, at.y);
  await app.mouse.wheel(0, 40);
  expect(JSON.stringify((await engine(app)).project)).toBe(before);
  // the note of the second round is the pattern's first one
  const note = (await songHeads(page)).find(h => h.ch === CH + 1 && h.step === 48)!;
  await app.mouse.click(note.x, note.y);
  await expect(roll.getByTestId('roll-view')).toHaveText(/Full score/);
  await expect(roll.locator('.chsel')).toHaveValue(String(CH + 1));
  await expect.poll(() => app.evaluate(async () => { const url = '/src/state/ui.ts'; return (await import(/* @vite-ignore */ url) as { U: { pat: number } }).U.pat; })).toBe(PAT + 1);
  await expect(page).toHaveAttribute('data-score-state', 'ready');
  // it is selected: Delete takes that one, and the song shows it gone
  await app.keyboard.press('Delete');
  await pollEngine(app, s => s.project.patterns.find(p => p.id === PAT + 1)!.notes.map(x => x.p)).toEqual([40]);
  await pick(roll, 'song');
  await expect.poll(async () => (await songHeads(page)).filter(h => h.ch === CH + 1).map(h => h.step)).toEqual([40, 44]);
});

test('Song score follows the Playlist, and plays the song from a bar number', async ({ app }) => {
  const { roll, page } = await open(app, 'full');
  await arrange(app);
  await pick(roll, 'song');
  await expect.poll(async () => (await songHeads(page)).length).toBeGreaterThan(10);
  const ui = () => app.evaluate(async () => { const url = '/src/state/ui.ts'; const { U } = await import(/* @vite-ignore */ url) as { U: { start: number; playing: boolean } }; return { start: U.start, playing: U.playing }; });
  // the bar that starts in 3/4, by its number over the staves
  const strip = await page.evaluate(el => {
    const hs = (el as HTMLElement & { heads(): { x: number; y: number; step: number }[] }).heads(), h = hs.find(x => x.step === 32)!, box = el.getBoundingClientRect();
    return { x: h.x, top: box.top, y: Math.min(...hs.filter(x => Math.abs(x.y - h.y) < 200).map(x => x.y)) };
  });
  for (let y = strip.y; y > strip.top && (await ui()).start !== 8; y -= 6) {
    await app.mouse.click(strip.x, y);
    if (!/Song score/.test(await roll.getByTestId('roll-view').innerText())) await pick(roll, 'song');
  }
  expect((await ui()).start).toBe(8);
  await app.keyboard.press('Space');
  await expect.poll(async () => (await ui()).playing).toBe(true);
  await app.keyboard.press('Space');
  // a mixer edit reads nothing again; an edit of a pattern does
  const reads = () => app.evaluate(() => (window as unknown as { songReads: number }).songReads);
  await app.evaluate(async () => {
    const w = window as unknown as { songReads: number; __waveMock: { songScore(): Promise<unknown>; applyOps(ops: unknown[]): Promise<unknown>; getState(): Promise<{ project: { inserts: object[] } }> } }, mock = w.__waveMock, read = mock.songScore.bind(mock);
    w.songReads = 0; mock.songScore = () => { w.songReads++; return read(); };
    await mock.applyOps([{ op: 'putInsert', insert: { ...(await mock.getState()).project.inserts[1], vol: 0.31 } }]);
  });
  await expect.poll(() => app.evaluate(async () => { const url = '/src/state/store.ts'; return (await import(/* @vite-ignore */ url) as { S: { project: { inserts: { vol: number }[] } } }).S.project.inserts[1].vol; })).toBe(0.31);
  expect(await reads()).toBe(0);
  // a muted clip leaves the page
  await app.evaluate(async () => {
    const mock = (window as unknown as { __waveMock: { applyOps(ops: unknown[]): Promise<unknown>; getState(): Promise<{ project: { clips: { id: number }[] } }> } }).__waveMock;
    const c = (await mock.getState()).project.clips.find(x => x.id === 9103)!;
    await mock.applyOps([{ op: 'putClips', clips: [{ ...c, muted: true }] }]);
  });
  await expect(page).toHaveAttribute('aria-label', /: Piano$/);
  expect(await reads()).toBeGreaterThan(0);
  await app.evaluate(async () => { await (window as unknown as { __waveMock: { applyOps(ops: unknown[]): Promise<unknown> } }).__waveMock.applyOps([{ op: 'removeClips', ids: [9101, 9102, 9103] }]); });
  await expect(roll.locator('.scoremsg')).toContainText('Playlist');
});

test('Song score takes over from a pattern that is playing', async ({ app }) => {
  const { roll } = await open(app, 'full');
  await arrange(app);
  const ui = () => app.evaluate(async () => { const url = '/src/state/ui.ts'; const { U } = await import(/* @vite-ignore */ url) as { U: { patPlaying: boolean; playing: boolean } }; return [U.patPlaying, U.playing]; });
  await app.keyboard.press('Space');
  await expect.poll(ui).toEqual([true, false]);
  await pick(roll, 'song');
  await expect.poll(ui).toEqual([false, true]);
  await app.keyboard.press('Space');
  await expect.poll(ui).toEqual([false, false]);
  await app.keyboard.press('Space');
  await expect.poll(ui).toEqual([false, true]);
  await app.keyboard.press('Space');
});

test('Score: bars are added and removed from the toolbar while writing', async ({ app }) => {
  // enough lines that the end of the page is out of sight
  const long = Array.from({ length: 24 * 8 }, (_, i) => n(60 + (i % 12), i * 2, 2));
  const { roll, page } = await open(app, 'score', long, 96);
  await settled(page, long.length);
  const bars = roll.locator('.ptools .bars'), len = () => pollEngine(app, s => s.project.patterns.find(p => p.id === PAT)!.len);
  await expect(bars).toContainText('24');
  // with the caret at the start of the page: it stays there, and the page goes to the new bar
  await app.mouse.click((await heads(page))[0].x, (await heads(page))[0].y);
  await roll.locator('.chip.entry').click();
  const last = async () => { const hs = await heads(page), box = (await page.boundingBox())!, h = hs.at(-1)!; return h.y > box.y && h.y < box.y + box.height; };
  await app.keyboard.press('Control+ArrowLeft');
  await bars.getByRole('button', { name: 'Add a bar' }).click();
  await len().toBe(100);
  await expect(bars).toContainText('25');
  await expect.poll(last).toBe(true);
  // one step of undo each, and − takes the bar's notes with it
  await app.keyboard.press(`${MOD}+z`);
  await len().toBe(96);
  await bars.getByRole('button', { name: 'Remove the last bar' }).click();
  await len().toBe(92);
  await expect.poll(async () => (await notesOf(app)).length).toBe(long.length - 8);
  // the song is only read
  await pick(roll, 'song');
  await expect(bars).toHaveCount(0);
});

test('Score: a pattern keeps at least one bar', async ({ app }) => {
  const { roll } = await open(app, 'score', TUNE.slice(0, 3), 4);
  const less = roll.getByRole('button', { name: 'Remove the last bar' });
  await expect(less).toBeDisabled();
  await roll.getByRole('button', { name: 'Add a bar' }).click();
  await expect(less).toBeEnabled();
});

test('Score: undoing a bar leaves the caret behind the note typed before it', async ({ app }) => {
  const { roll, page } = await open(app, 'score', TUNE.slice(0, 1), 4);
  await settled(page, 1);
  await roll.locator('.chip.entry').click();
  await app.keyboard.press('End');
  await app.keyboard.press('Control+ArrowLeft');
  await app.keyboard.press('g');
  await expect.poll(async () => (await notesOf(app)).length).toBeGreaterThan(0);
  const typed = await notesOf(app);
  await roll.getByRole('button', { name: 'Add a bar' }).click();
  await pollEngine(app, s => s.project.patterns.find(p => p.id === PAT)!.len).toBe(8);
  await app.keyboard.press(`${MOD}+z`);
  await pollEngine(app, s => s.project.patterns.find(p => p.id === PAT)!.len).toBe(4);
  // the next letter goes after the typed one, not over it
  await app.keyboard.press('a');
  await expect.poll(async () => (await notesOf(app)).length).toBe(typed.length + 1);
});

test('Score: removing a bar keeps the selection on its note', async ({ app }) => {
  // stored in the order they were made: the note of the last bar first
  const { roll, page } = await open(app, 'score', [n(72, 16, 4), n(60, 0, 4), n(64, 4, 4)], 8);
  await settled(page, 3);
  const first = (await heads(page))[0];
  await app.mouse.click(first.x, first.y);
  await roll.getByRole('button', { name: 'Remove the last bar' }).click();
  await expect.poll(async () => (await notesOf(app)).length).toBe(2);
  await app.keyboard.press('Delete');
  await expect.poll(async () => (await notesOf(app)).map(x => x.p)).toEqual([64]);
});

test('Score: the accidental buttons write D flat as D flat, and wait for the next note', async ({ app }) => {
  const { roll, page } = await open(app, 'score', [n(62, 0, 4), n(67, 4, 4)]);
  const sign = (s: string) => roll.locator(`[data-accidental="${s}"]`);
  const now = () => pollEngine(app, s => s.project.patterns.find(p => p.id === PAT)!.notes.map(x => [x.p, x.spell ?? null]));
  const [d] = await settled(page, 2);
  await app.mouse.click(d.x, d.y);
  await sign('♭').click();
  await now().toEqual([[61, -5], [67, null]]);
  await expect(sign('♭')).toHaveAttribute('aria-pressed', 'true');
  // the head has not left its line
  await expect.poll(async () => Math.abs((await settled(page, 2)).find(h => h.i === 0)!.y - d.y)).toBeLessThan(0.5);
  await app.keyboard.press(`${MOD}+z`);
  await now().toEqual([[62, null], [67, null]]);
  await expect(sign('♭')).toHaveAttribute('aria-pressed', 'false');
  await pick(roll, 'tab');
  await expect(sign('♭')).toHaveCount(0);
});
