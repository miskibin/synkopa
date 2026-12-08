// @vitest-environment jsdom
import { cleanup, fireEvent, render } from '@solidjs/testing-library';
import { afterEach, expect, it, vi } from 'vitest';
import { getBackend } from '../api/backend';
import { t } from '../lib/i18n';
import { replaceState } from '../state/store';
import { discardGenerate, generateView, openGenerate } from '../state/generate';
import { openVariation, variation } from '../state/variation';
import { setPref } from '../state/prefs';
import { setU } from '../state/ui';
import { settle } from '../test/settle';
import { install, resync } from '../state/edit';
import { GenerateChip, GenerateHost } from './GenerateDialog';

afterEach(async () => { await discardGenerate(); setU('sel', []); cleanup(); vi.restoreAllMocks(); });
const wait = (fn: () => void, timeout = 1000) => vi.waitFor(() => { settle(); fn(); }, { timeout });
/** A plain audio clip in the store: the dialog only reads the project; the backend call is stubbed where it matters. */
async function audioClip() {
  const state = await (await getBackend()).getState();
  const clip = { ...state.project.clips[0], id: 9001, kind: 'audio', start: 0, len: 8, offset: 0 } as typeof state.project.clips[number];
  state.project.clips = [...state.project.clips, clip];
  replaceState(state);
  return clip;
}
const button = (label: string) => [...document.querySelectorAll<HTMLButtonElement>('.gendlg button')].find(b => b.textContent?.trim() === label)!;
const chip = () => document.querySelector<HTMLButtonElement>('button[aria-haspopup="dialog"]')!;
const host = () => <><GenerateChip /><GenerateHost /></>;

it('explains why the browser cannot generate a loop', async () => {
  await getBackend();
  openGenerate('loop');
  render(() => <GenerateHost />);
  await wait(() => expect(document.body.textContent).toContain(t('sk.desktop')));
  expect(document.querySelector('.gen-prompt')).toBeNull();
});

it('renders three takes with the project tempo, auditions and places only the chosen take', async () => {
  const b = await getBackend();
  const state = await b.getState();
  state.project.loop = { a: 12, b: 24 };
  replaceState(state);
  vi.spyOn(b, 'sketchOpen').mockResolvedValue({ ready: true, root: '/models', installable: true });
  let n = 0;
  const gen = vi.spyOn(b, 'sketchGenerate').mockImplementation(async () => ({ index: n++, peaks: [.2, .7, .5], start: 480, maxStart: 4800 }));
  const preview = vi.spyOn(b, 'sketchAudition').mockResolvedValue();
  const place = vi.spyOn(b, 'sketchPlace').mockResolvedValue({ sourceIds: [4], clipIds: [5], errors: [] });
  openGenerate('loop');
  render(host);
  await wait(() => expect(document.querySelector('.gen-prompt')).toBeTruthy());
  expect(document.querySelector('.gen-ctx')?.textContent).toContain(t('gen.bars', { a: 4, b: 7 }));
  fireEvent.input(document.querySelector('.gen-prompt')!, { target: { value: 'dry Rhodes' } });
  settle();
  fireEvent.click(button(t('gen.generate3')));
  await wait(() => expect(document.querySelectorAll('button.gen-take')).toHaveLength(3));
  expect(gen.mock.calls[0][1]).toMatchObject({ prompt: expect.stringContaining('dry Rhodes'), bars: 3, bpm: (await b.getState()).project.bpm });
  fireEvent.click(document.querySelector('.gen-check input')!);
  settle();
  fireEvent.click(document.querySelectorAll('button.gen-take')[2]);
  await wait(() => expect(preview).toHaveBeenLastCalledWith(expect.any(String), 2, null));
  const calls = preview.mock.calls.length;
  fireEvent.click(button(t('sk.another')));
  await wait(() => expect(document.querySelectorAll('button.gen-take')).toHaveLength(4));
  expect(preview).toHaveBeenCalledTimes(calls);
  const slip = vi.spyOn(b, 'sketchSlip').mockResolvedValue({ start: 960, peaks: [.4, .8] });
  fireEvent.input(document.querySelector('.gen-trim input')!, { target: { value: '960' } });
  await wait(() => expect(slip).toHaveBeenCalledWith(expect.any(String), 2, 960));
  await wait(() => expect(document.querySelector('.gen-trim output')?.textContent).toBe('10 ms'));
  fireEvent.pointerDown(document.querySelector('.gendlg')!.parentElement!);
  await wait(() => expect(chip().textContent).toContain(t('gen.takesReady', { n: 4 })));
  replaceState({ ...state, project: { ...state.project, loop: { a: 16, b: 24 } } });
  fireEvent.click(chip());
  await wait(() => expect(document.querySelector('.gen-trim output')?.textContent).toBe('10 ms'));
  expect(document.querySelector('.gen-ctx')?.textContent).toContain(t('gen.bars', { a: 4, b: 7 }));
  expect(document.querySelector('.gen-take.on .gen-take-name')?.textContent).toBe(t('sk.take', { n: 3 }));
  expect(document.querySelectorAll('.gendlg .primary')).toHaveLength(1);
  fireEvent.click(button(t('sk.add')));
  await wait(() => expect(generateView.open).toBe(false));
  expect(place).toHaveBeenCalledWith(expect.any(String), 2, expect.any(Number), 12);
});

it('uses a corrected Playlist range when reopening before any loop is rendered', async () => {
  const b = await getBackend();
  const state = await b.getState();
  replaceState({ ...state, project: { ...state.project, loop: { a: 0, b: 36 } } });
  vi.spyOn(b, 'sketchOpen').mockResolvedValue({ ready: true, root: '/models', installable: true });
  let index = 0;
  const gen = vi.spyOn(b, 'sketchGenerate').mockImplementation(async () => ({ index: index++, peaks: [.2, .7], start: 480, maxStart: 4800 }));
  openGenerate('loop');
  render(host);
  await wait(() => expect(document.querySelector('.gen-prompt')).toBeTruthy());
  fireEvent.input(document.querySelector('.gen-prompt')!, { target: { value: 'dry Rhodes' } });
  await wait(() => expect(document.body.textContent).toContain(t('sk.lengthError')));
  expect(button(t('gen.generate3')).disabled).toBe(true);
  fireEvent.keyDown(document.querySelector('.gendlg')!, { key: 'Escape' });
  await wait(() => expect(document.querySelector('.gendlg')).toBeNull());

  replaceState({ ...state, project: { ...state.project, loop: { a: 12, b: 20 } } });
  openGenerate('loop');
  await wait(() => expect(button(t('gen.generate3'))?.disabled).toBe(false));
  expect(document.querySelector<HTMLInputElement>('.gen-prompt')!.value).toBe('dry Rhodes');
  expect(document.querySelector('.gen-ctx')?.textContent).toContain(t('gen.bars', { a: 4, b: 6 }));
  fireEvent.click(button(t('gen.generate3')));
  await wait(() => expect(gen).toHaveBeenCalledTimes(3));
  expect(gen.mock.calls[0][1]).toMatchObject({ bars: 2 });
});

it('keeps rendering when hidden, reopens the same session and discards it explicitly', async () => {
  const b = await getBackend();
  await resync();
  const open = vi.spyOn(b, 'sketchOpen').mockResolvedValue({ ready: true, root: '/models', installable: true });
  const close = vi.spyOn(b, 'sketchClose');
  const cancel = vi.spyOn(b, 'sketchCancel');
  const take = (index: number) => ({ index, peaks: [.2, .7], start: 480, maxStart: 4800 });
  let finish!: (value: ReturnType<typeof take>) => void;
  const first = new Promise<ReturnType<typeof take>>(resolve => { finish = resolve; });
  const gen = vi.spyOn(b, 'sketchGenerate').mockReturnValueOnce(first)
    .mockResolvedValueOnce(take(1)).mockResolvedValueOnce(take(2));
  openGenerate('loop');
  render(host);
  await wait(() => expect(document.querySelector('.gen-prompt')).toBeTruthy());
  fireEvent.input(document.querySelector('.gen-prompt')!, { target: { value: 'dry Rhodes' } });
  fireEvent.click(button(t('gen.generate3')));
  await wait(() => expect(gen).toHaveBeenCalledTimes(1));
  fireEvent.click(document.querySelector('.gendlg .stems-x')!);
  await wait(() => expect(document.querySelector('.gendlg')).toBeNull());
  expect(chip().textContent).toContain(t('sk.rendering', { n: 1 }));
  expect(chip().querySelector('.spin')).toBeTruthy();
  chip().focus(); fireEvent.click(chip());
  await wait(() => expect(button(t('d.pitch.cancel'))).toBeTruthy());
  fireEvent.keyDown(document.querySelector('.gendlg')!, { key: 'Escape' });
  await wait(() => expect(document.activeElement).toBe(chip()));
  expect(close).not.toHaveBeenCalled();
  expect(cancel).not.toHaveBeenCalled();
  finish(take(0));
  await wait(() => expect(chip().textContent).toContain(t('gen.takesReady', { n: 3 })));
  fireEvent.click(chip());
  await wait(() => expect(document.querySelectorAll('button.gen-take')).toHaveLength(3));
  expect(document.querySelector<HTMLInputElement>('.gen-prompt')!.value).toBe('dry Rhodes');
  expect(open).toHaveBeenCalledTimes(1);
  expect(gen.mock.calls.map(args => args[0])).toEqual(Array(3).fill(open.mock.calls[0][0]));
  fireEvent.click(button(t('gen.discard')));
  await wait(() => expect(close).toHaveBeenCalledWith(open.mock.calls[0][0]));
  expect(chip()).toBeNull();
  expect(document.querySelector('.gendlg')).toBeNull();
  openGenerate('loop');
  await wait(() => expect(document.querySelector<HTMLInputElement>('.gen-prompt')?.value).toBe(''));
  expect(open.mock.calls[1][0]).not.toBe(open.mock.calls[0][0]);
});

it('undo and ordinary state updates keep the session, while a project switch closes it', async () => {
  const b = await getBackend();
  await resync();
  const state = await b.getState();
  const open = vi.spyOn(b, 'sketchOpen');
  const close = vi.spyOn(b, 'sketchClose');
  openGenerate('loop');
  install({ ...state, revision: state.revision + 1 });
  expect(close).not.toHaveBeenCalled();
  install({ ...state, revision: state.revision + 2, replacedAt: (state.replacedAt ?? 0) + 1 });
  await wait(() => expect(close).toHaveBeenCalledWith(open.mock.calls[0][0]));
  expect(generateView.open).toBe(false);
  await resync();
});

it('a project switch during the renderer install keeps the install running', async () => {
  const b = await getBackend();
  await resync();
  const state = await b.getState();
  vi.spyOn(b, 'sketchOpen').mockResolvedValue({ ready: false, root: '/models', installable: true });
  let finish!: () => void;
  vi.spyOn(b, 'sketchInstall').mockImplementation(() => new Promise<void>(res => { finish = res; }));
  const close = vi.spyOn(b, 'sketchClose');
  const cancelDl = vi.spyOn(b, 'cancelVariationDownload');
  openGenerate('loop');
  render(host);
  await wait(() => expect(button(t('sk.install'))).toBeTruthy());
  fireEvent.click(button(t('sk.install')));
  await wait(() => expect(finish).toBeTruthy());
  install({ ...state, revision: state.revision + 1, replacedAt: (state.replacedAt ?? 0) + 1 });
  settle();
  expect(close).not.toHaveBeenCalled();
  expect(cancelDl).not.toHaveBeenCalled();
  expect(document.querySelector('.gen-bar')).toBeTruthy();
  finish();
  await resync();
});

it('a failed check offers to check again instead of spinning forever', async () => {
  const b = await getBackend();
  const open = vi.spyOn(b, 'sketchOpen').mockRejectedValueOnce(new Error('runtime folder unreadable'))
    .mockResolvedValue({ ready: true, root: '/models', installable: true });
  openGenerate('loop');
  render(host);
  await wait(() => expect(document.querySelector('.gendlg [role=alert]')?.textContent).toContain('runtime folder unreadable'));
  expect(document.querySelector('.gendlg .spin')).toBeNull();
  fireEvent.click(button(t('sk.recheck')));
  await wait(() => expect(document.querySelector('.gen-prompt')).toBeTruthy());
  expect(open).toHaveBeenCalledTimes(2);
  expect(document.querySelector('.gendlg [role=alert]')).toBeNull();
});

it('reopening after a failed check checks again', async () => {
  const b = await getBackend();
  const open = vi.spyOn(b, 'sketchOpen').mockRejectedValueOnce(new Error('nope'))
    .mockResolvedValue({ ready: true, root: '/models', installable: true });
  openGenerate('loop');
  render(host);
  await wait(() => expect(document.querySelector('.gendlg [role=alert]')).toBeTruthy());
  fireEvent.click(document.querySelector('.gendlg .stems-x')!);
  settle();
  openGenerate('loop');
  await wait(() => expect(document.querySelector('.gen-prompt')).toBeTruthy());
  expect(open).toHaveBeenCalledTimes(2);
});

it('shows the install as bytes and percent, and Cancel stops it', async () => {
  const b = await getBackend();
  vi.spyOn(b, 'sketchOpen').mockResolvedValue({ ready: false, root: '/models', installable: true });
  let report!: (done: number, total: number) => void, fail!: (e: Error) => void;
  vi.spyOn(b, 'sketchInstall').mockImplementation((_id, progress) => { report = progress; return new Promise((_, reject) => { fail = reject; }); });
  const cancel = vi.spyOn(b, 'sketchCancel').mockImplementation(async () => fail(new Error('download cancelled')));
  openGenerate('loop');
  render(host);
  await wait(() => expect(button(t('sk.install'))).toBeTruthy());
  fireEvent.click(button(t('sk.install')));
  await wait(() => expect(report).toBeTruthy());
  report(1.1e9, 2.567e9);
  await wait(() => expect(document.querySelector('.gen-dl')?.textContent).toContain('1.1 GB / 2.6 GB · 43%'));
  expect(document.querySelector('.gen-bar')?.getAttribute('aria-valuenow')).toBe('43');
  fireEvent.click(document.querySelector('.gendlg .stems-x')!);
  await wait(() => expect(chip().textContent).toContain('43%'));
  expect(cancel).not.toHaveBeenCalled();
  fireEvent.click(chip());
  await wait(() => expect(document.querySelector('.gen-bar')?.getAttribute('aria-valuenow')).toBe('43'));
  fireEvent.click(button(t('d.pitch.cancel')));
  await wait(() => expect(cancel).toHaveBeenCalled());
  await wait(() => expect(button(t('sk.install'))).toBeTruthy());
  expect(document.querySelector('[role=alert]')).toBeNull();
});

it('opens a variation of the selected clip, recommends a model and streams its download', async () => {
  const b = await getBackend();
  vi.spyOn(b, 'sketchOpen').mockResolvedValue({ ready: true, root: '/models', installable: true });
  const clip = await audioClip();
  setU('sel', [clip.id]);
  setPref('variationModel', 'acestep-v15-xl-base-Q4_K_M.gguf');
  openGenerate('loop');
  render(() => <GenerateHost />);
  fireEvent.click([...document.querySelectorAll('.gen-tabs button')][1]);
  await wait(() => expect(variation()?.clip).toBe(clip.id));
  await wait(() => expect(document.querySelector('.gen-model')?.textContent).toContain(t('gen.m.XL Base')));
  expect([...document.querySelectorAll('option')].map(o => o.textContent)).toContain('Turbo · ' + t('gen.rec'));
  expect(button(t('gen.generate3')).disabled).toBe(true);
  fireEvent.click(document.querySelector<HTMLButtonElement>('.gen-line .primary')!);
  await wait(() => expect(document.querySelector('.gen-bar')).toBeTruthy());
  await wait(() => expect(button(t('gen.generate3')).disabled).toBe(false));
  setPref('variationModel', 'acestep-v15-turbo-Q4_K_M.gguf');
});

it('the Variation tab explains how to pick a source when no clip is selected', async () => {
  const b = await getBackend();
  vi.spyOn(b, 'sketchOpen').mockResolvedValue({ ready: true, root: '/models', installable: true });
  openGenerate('loop');
  render(() => <GenerateHost />);
  fireEvent.click([...document.querySelectorAll('.gen-tabs button')][1]);
  await wait(() => expect(document.body.textContent).toContain(t('gen.varEmpty')));
  expect(variation()).toBeNull();
});

it('variations of a pattern list under the original in the window, audition alone and Replace the range', async () => {
  const b = await getBackend();
  vi.spyOn(b, 'sketchOpen').mockResolvedValue({ ready: true, root: '/models', installable: true });
  await resync();
  const pat = (await b.getState()).project.clips.find(c => c.kind === 'pat' && c.len >= 4)!;
  const source = vi.spyOn(b, 'sketchVarySource');
  const vary = vi.spyOn(b, 'sketchVary');
  const audition = vi.spyOn(b, 'sketchVaryAudition');
  const replaceSpy = vi.spyOn(b, 'sketchVaryReplace');
  render(host);
  openVariation(pat, pat.start);
  await wait(() => expect(button(t('gen.generate3'))?.disabled).toBe(false));
  fireEvent.input(document.querySelector('.gen-prompt')!, { target: { value: 'busier hats' } });
  fireEvent.click(button(t('gen.generate3')));
  await wait(() => expect(document.querySelectorAll('.gen-take:not(.pending)').length).toBe(4), 4000);
  expect(source).toHaveBeenCalledTimes(1);
  expect(source.mock.calls[0].slice(1)).toEqual([pat.id, variation()!.from, variation()!.to]);
  expect(vary).toHaveBeenCalledTimes(3);
  expect(vary.mock.calls[0][1]).toBe('busier hats');
  const names = [...document.querySelectorAll('.gen-take-name')].map(x => x.textContent);
  expect(names).toEqual([t('gen.original'), t('gen.var', { n: 1 }), t('gen.var', { n: 2 }), t('gen.var', { n: 3 })]);
  // the first variation is selected; the original plays alone for A/B
  expect(document.querySelector('.gen-take.on .gen-take-name')?.textContent).toBe(t('gen.var', { n: 1 }));
  fireEvent.click(document.querySelector('.gendlg .stems-x')!);
  await wait(() => expect(chip().textContent).toContain(t('gen.takesReady', { n: 3 })));
  fireEvent.click(chip());
  await wait(() => expect(document.querySelector('.gen-take.on .gen-take-name')?.textContent).toBe(t('gen.var', { n: 1 })));
  expect(document.querySelector<HTMLInputElement>('.gen-prompt')!.value).toBe('busier hats');
  fireEvent.click(document.querySelectorAll('.gen-take')[0]);
  await wait(() => expect(audition).toHaveBeenLastCalledWith(expect.any(String), 0));
  expect(button(t('gen.replace')).disabled).toBe(true);
  fireEvent.click(document.querySelectorAll('.gen-take')[2]);
  await wait(() => expect(button(t('gen.replace')).disabled).toBe(false));
  // one more adds a single take
  fireEvent.click(button(t('sk.another')));
  await wait(() => expect(vary).toHaveBeenCalledTimes(4));
  await wait(() => expect(document.querySelectorAll('.gen-take:not(.pending)').length).toBe(5), 2000);
  await wait(() => expect(button(t('gen.replace')).disabled).toBe(false));
  fireEvent.click(button(t('gen.replace')));
  await wait(() => expect(generateView.open).toBe(false));
  expect(replaceSpy).toHaveBeenCalledWith(expect.any(String), 2);
  await resync();
  const { clipId } = await (replaceSpy.mock.results[0].value as Promise<{ clipId: number }>);
  const placed = (await b.getState()).project.clips.find(c => c.id === clipId)!;
  expect([placed.kind, placed.track]).toEqual(['audio', pat.track]);
  expect(variation()).toBeNull();
});
