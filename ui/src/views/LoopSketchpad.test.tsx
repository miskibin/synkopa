// @vitest-environment jsdom
import { cleanup, fireEvent, render } from '@solidjs/testing-library';
import { afterEach, expect, it, vi } from 'vitest';
import { getBackend } from '../api/backend';
import { t } from '../lib/i18n';
import { replaceState } from '../state/store';
import { settle } from '../test/settle';
import { LoopSketchpad } from './LoopSketchpad';

afterEach(() => { cleanup(); vi.restoreAllMocks(); });
const wait = (fn: () => void) => vi.waitFor(() => { settle(); fn(); });

it('explains why the browser cannot generate audio', async () => {
  await getBackend();
  render(() => <LoopSketchpad close={() => {}} />);
  await wait(() => expect(document.body.textContent).toContain(t('sk.desktop')));
  expect(document.querySelector('.sk-form')).toBeNull();
});

it('renders three takes with the project tempo, auditions and places only the chosen take', async () => {
  const b = await getBackend();
  const state = await b.getState();
  state.project.loop = { a: 12, b: 24 };
  replaceState(state);
  vi.spyOn(b, 'sketchOpen').mockResolvedValue({ ready: true, root: '/models', installable:true });
  let n = 0;
  const gen = vi.spyOn(b, 'sketchGenerate').mockImplementation(async () => ({index:n++,peaks:[.2,.7,.5],start:480,maxStart:4800}));
  const preview = vi.spyOn(b, 'sketchAudition').mockResolvedValue();
  const place = vi.spyOn(b, 'sketchPlace').mockResolvedValue({ sourceIds:[4],clipIds:[5],errors:[] });
  const close = vi.fn();
  render(() => <LoopSketchpad close={close} />);
  await wait(() => expect(document.querySelector('.sk-form input')).toBeTruthy());
  fireEvent.input(document.querySelector('.sk-form input')!, { target:{value:'dry Rhodes'} });
  settle();
  fireEvent.click(document.querySelector('.sk-form button')!);
  await wait(() => expect(document.querySelectorAll('.sk-take')).toHaveLength(3));
  expect(gen.mock.calls[0][1]).toMatchObject({prompt:expect.stringContaining('dry Rhodes'), bars:3,bpm:(await b.getState()).project.bpm});
  fireEvent.click(document.querySelector('.sk-preview input')!);
  settle();
  fireEvent.click(document.querySelectorAll('.sk-take')[2]);
  await wait(() => expect(preview).toHaveBeenLastCalledWith(expect.any(String),2,null));
  const calls = preview.mock.calls.length;
  fireEvent.click(document.querySelector('.sk-form button')!);
  await wait(() => expect(document.querySelectorAll('.sk-take')).toHaveLength(4));
  expect(preview).toHaveBeenCalledTimes(calls);
  const slip = vi.spyOn(b, 'sketchSlip').mockResolvedValue({start:960,peaks:[.4,.8]});
  fireEvent.input(document.querySelector('.sk-trim input')!, {target:{value:'960'}});
  await wait(() => expect(slip).toHaveBeenCalledWith(expect.any(String),2,960));
  await wait(() => expect(document.querySelector('.sk-trim output')?.textContent).toBe('10 ms'));
  fireEvent.click(document.querySelector('.sketchdlg .primary')!);
  await wait(() => expect(close).toHaveBeenCalledOnce());
  expect(place).toHaveBeenCalledWith(expect.any(String),2,expect.any(Number),12);
});
