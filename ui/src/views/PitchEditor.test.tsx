// @vitest-environment jsdom
// The Pitch Editor's key/scale picker knows every scale the engine does (pitch::scale_mask ids 0–11),
// so a song or Pitch Correct key in a mode (dorian, phrygian dominant…) shows as itself.
import { cleanup, render } from '@solidjs/testing-library';
import { afterEach, beforeAll, expect, it, vi } from 'vitest';
import type { MockBackend } from '../api/mock';
import { getBackend } from '../api/backend';
import { t } from '../lib/i18n';
import { SCALES } from '../lib/pattern';
import * as store from '../state/store';
import * as edit from '../state/edit';
import * as A from '../state/actions';
import { syncEngine } from '../test/engine';
import { settle } from '../test/settle';
import { PitchEditor } from './PitchEditor';

const ctx: unknown = new Proxy({}, {
  get(_t, k) {
    if (k === 'measureText') return function measure() { return { width: 0 }; };
    return function any() { return { addColorStop() {}, data: new Uint8ClampedArray(4) }; };
  },
  set: () => true,
});
vi.stubGlobal('ResizeObserver', class { observe() {} unobserve() {} disconnect() {} });
beforeAll(() => {
  HTMLCanvasElement.prototype.getContext = (() => ctx) as never;
  (globalThis as Record<string, unknown>).Path2D = class { moveTo() {} lineTo() {} rect() {} arc() {} closePath() {} bezierCurveTo() {} quadraticCurveTo() {} addPath() {} };
});
afterEach(() => { A.closePitchEditor(); cleanup(); });

it('lists every engine scale and shows a modal song key as itself', async () => {
  const mock = (await getBackend()) as MockBackend;
  store.setS('catalog', await mock.fxCatalog());
  await mock.importAudio({ paths: ['C:/Music/Vocal take.wav'], track: 0, beat: 0 });
  await mock.applyOps([{ op: 'setKey', key: 2, scale: 9 }]);
  await syncEngine(mock, store, edit);
  const clip = store.S.project.clips.find(c => c.kind === 'audio')!;
  A.openPitchEditor(clip.id);
  render(() => <PitchEditor />);
  settle();
  const selects = [...document.querySelectorAll<HTMLSelectElement>('.pitchwin select')];
  const scale = selects.find(s => [...s.options].some(o => o.textContent === t('b.sc.major')))!;
  expect(scale.options).toHaveLength(SCALES.length);
  expect([...scale.options].map(o => +o.value).sort((a, b) => a - b)).toEqual([0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11]);
  expect(scale.options[0].value).toBe('0');
  expect(scale.value).toBe('9');
  expect(scale.selectedOptions[0].textContent).toBe(t('b.sc.phrygianDom'));
});
