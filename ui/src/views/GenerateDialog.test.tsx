// @vitest-environment jsdom
import { cleanup, fireEvent, render } from '@solidjs/testing-library';
import { afterEach, expect, it, vi } from 'vitest';
import { getBackend } from '../api/backend';
import { t } from '../lib/i18n';
import { replaceState } from '../state/store';
import { closeGenerate, generateView, openGenerate } from '../state/generate';
import { dismissVariation, hideVariation, openVariation, variation } from '../state/variation';
import { setPref } from '../state/prefs';
import { setU } from '../state/ui';
import { settle } from '../test/settle';
import { resync } from '../state/edit';
import { GenerateHost } from './GenerateDialog';

afterEach(() => { hideVariation(); dismissVariation(); closeGenerate(); setU('sel', []); cleanup(); vi.restoreAllMocks(); });
const wait = (fn: () => void) => vi.waitFor(() => { settle(); fn(); });
/** A plain audio clip in the store: the dialog only reads the project; the backend call is stubbed where it matters. */
async function audioClip() {
  const state = await (await getBackend()).getState();
  const clip = { ...state.project.clips[0], id: 9001, kind: 'audio', start: 0, len: 8, offset: 0 } as typeof state.project.clips[number];
  state.project.clips = [...state.project.clips, clip];
  replaceState(state);
  return clip;
}
const button = (label: string) => [...document.querySelectorAll<HTMLButtonElement>('.gendlg button')].find(b => b.textContent?.trim() === label)!;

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
  render(() => <GenerateHost />);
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
  expect(document.querySelectorAll('.gendlg .primary')).toHaveLength(1);
  fireEvent.click(button(t('sk.add')));
  await wait(() => expect(generateView.open).toBe(false));
  expect(place).toHaveBeenCalledWith(expect.any(String), 2, expect.any(Number), 12);
});

it('shows the install as bytes and percent, and Cancel stops it', async () => {
  const b = await getBackend();
  vi.spyOn(b, 'sketchOpen').mockResolvedValue({ ready: false, root: '/models', installable: true });
  let report!: (done: number, total: number) => void, fail!: (e: Error) => void;
  vi.spyOn(b, 'sketchInstall').mockImplementation((_id, progress) => { report = progress; return new Promise((_, reject) => { fail = reject; }); });
  const cancel = vi.spyOn(b, 'sketchCancel').mockImplementation(async () => fail(new Error('download cancelled')));
  openGenerate('loop');
  render(() => <GenerateHost />);
  await wait(() => expect(button(t('sk.install'))).toBeTruthy());
  fireEvent.click(button(t('sk.install')));
  await wait(() => expect(report).toBeTruthy());
  report(1.1e9, 2.567e9);
  await wait(() => expect(document.querySelector('.gen-dl')?.textContent).toContain('1.1 GB / 2.6 GB · 43%'));
  expect(document.querySelector('.gen-bar')?.getAttribute('aria-valuenow')).toBe('43');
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
  expect(button(t('a.var.generate')).disabled).toBe(true);
  fireEvent.click(document.querySelector<HTMLButtonElement>('.gen-line .primary')!);
  await wait(() => expect(document.querySelector('.gen-bar')).toBeTruthy());
  await wait(() => expect(button(t('a.var.generate')).disabled).toBe(false));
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

it('a variation opened from the clip menu survives as a toast after Generate', async () => {
  const b = await getBackend();
  vi.spyOn(b, 'sketchOpen').mockResolvedValue({ ready: true, root: '/models', installable: true });
  await resync(); // the job remembers which project it belongs to
  const clip = await audioClip();
  vi.spyOn(b, 'generateVariation').mockResolvedValue(77);
  render(() => <GenerateHost />);
  openVariation(clip, clip.start);
  await wait(() => expect(button(t('a.var.generate'))?.disabled).toBe(false));
  fireEvent.click(button(t('a.var.generate')));
  await wait(() => expect(document.querySelector('.variation-toast')).toBeTruthy());
  expect(document.querySelector('.gendlg')).toBeNull();
  // reopened while ready, Show take in the window reveals the take and closes the window
  await wait(() => expect(variation()?.phase).toBe('ready'));
  openGenerate('variation');
  await wait(() => expect(button(t('a.var.show'))).toBeTruthy());
  fireEvent.click(button(t('a.var.show')));
  settle();
  expect(generateView.open).toBe(false);
  openGenerate('variation');
  settle();
  expect(variation()).toBeNull();
});
