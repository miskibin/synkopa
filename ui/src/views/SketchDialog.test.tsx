// @vitest-environment jsdom
import { cleanup, fireEvent, render } from '@solidjs/testing-library';
import { afterEach, expect, it, vi } from 'vitest';
import { getBackend } from '../api/backend';
import type { ProjectTemplate } from '../api/types';
import { t } from '../lib/i18n';
import { S } from '../state/store';
import { setU, U } from '../state/ui';
import { settle } from '../test/settle';
import { SketchDialog } from './SketchDialog';

// The dialog itself is thin (the op batch has its own tests in state/starter.test.ts):
// here it lists every genre, and Create runs the picked style through the starter
// action's backend calls and closes on success.
vi.mock('../ui/Confirm', () => ({ confirmUnsaved: vi.fn(async () => 'discard'), confirmRecover: async () => 'later' }));

afterEach(() => { cleanup(); vi.restoreAllMocks(); setU('starterWin', false); });
const wait = (fn: () => void) => vi.waitFor(() => { settle(); fn(); });
const buttons = () => [...document.querySelectorAll('button')];

it('lists every genre and creates the picked one through the starter action', async () => {
  const b = await getBackend();
  const apply = vi.spyOn(b, 'applyOps').mockResolvedValue({ revision: 2 });
  vi.spyOn(b, 'projectNew').mockResolvedValue({ ...(await b.getState()), revision: 1 });
  setU('starterWin', true);
  render(() => <SketchDialog />);
  await wait(() => expect(document.querySelectorAll('[aria-pressed]')).toHaveLength(5));
  expect(document.body.textContent).toContain(t('d.starter.lofi'));

  fireEvent.click(buttons().find(el => el.textContent!.includes(t('d.starter.trap')))!);
  settle();
  expect(buttons().find(el => el.textContent!.includes(t('d.starter.trap')))!.getAttribute('aria-pressed')).toBe('true');
  fireEvent.click(buttons().find(el => el.textContent === t('d.starter.dice'))!); // re-roll the seed
  fireEvent.click(buttons().find(el => el.textContent === t('d.starter.create'))!);

  await wait(() => expect(apply).toHaveBeenCalledOnce());
  const ops = apply.mock.calls[0][0];
  const setKey = ops.findIndex(o => o.op === 'setKey');
  const drums = ops.findIndex(o => o.op === 'transformNotes' && o.verb.kind === 'euclidDrums');
  expect(setKey).toBeGreaterThan(-1);
  expect(drums).toBeGreaterThan(-1); // the drum lane's euclid verb is in the batch
  expect(ops.find(o => o.op === 'setBpm')).toMatchObject({ bpm: 140 }); // trap's tempo
  const chords = ops.find(o => o.op === 'putChannel' && o.channel.kind === 'synth' && o.channel.synth.preset === 'Pad Dark');
  expect(chords).toBeTruthy(); // trap's pad preset
  expect(U.starterWin).toBe(false); // the dialog closed on success
});

it('a second Create while one is in flight is refused, not stacked', async () => {
  const b = await getBackend();
  const apply = vi.spyOn(b, 'applyOps').mockResolvedValue({ revision: 2 });
  let release!: (v: { sourceIds: number[]; clipIds: number[]; errors: never[] }) => void;
  const gated = new Promise<{ sourceIds: number[]; clipIds: number[]; errors: never[] }>(res => { release = res; });
  vi.spyOn(b, 'importAudio').mockReturnValue(gated);
  vi.spyOn(b, 'projectNew').mockResolvedValue({ ...(await b.getState()), revision: 1 });
  setU('starterWin', true);
  render(() => <SketchDialog />);
  await wait(() => expect(document.querySelectorAll('[aria-pressed]')).toHaveLength(5));

  fireEvent.click(buttons().find(el => el.textContent!.includes(t('d.starter.trap')))!); // trap imports one sample
  settle();
  fireEvent.click(buttons().find(el => el.textContent === t('d.starter.create'))!);
  settle(); // the first create is parked on the import
  fireEvent.click(buttons().find(el => el.textContent === t('d.starter.create'))!); // in flight: refused
  settle();
  expect(U.readout).toContain('Finish the current action'); // the refusal, before any success toast
  release({ sourceIds: [3010], clipIds: [], errors: [] });
  await wait(() => expect(apply).toHaveBeenCalledOnce()); // exactly one sketch landed
  expect(U.starterWin).toBe(false); // the first create still completed
});

const raceSetup = async () => {
  const b = await getBackend();
  const apply = vi.spyOn(b, 'applyOps').mockResolvedValue({ revision: 2 });
  vi.spyOn(b, 'projectNew').mockResolvedValue({ ...(await b.getState()), revision: 1 });
  const A = await import('../state/actions');
  return { b, apply, A };
};

it('a project opened during refreshRecent never receives the sketch', async () => {
  const { b, apply, A } = await raceSetup();
  const importAudio = vi.spyOn(b, 'importAudio');
  let releaseRecent!: () => void;
  const recentGate = new Promise<ProjectTemplate[]>(res => { releaseRecent = () => res([]); });
  const templateList = vi.spyOn(b, 'templateList').mockReturnValue(recentGate);
  vi.spyOn(b, 'projectOpen').mockResolvedValue({
    state: { ...(await b.getState()), revision: 9 }, cancelled: false, warnings: [],
  });
  const creating = A.starterCreate('trap', 0);
  await wait(() => expect(templateList).toHaveBeenCalled()); // parked inside refreshRecent
  void A.projectOpen('other.synk'); // races the parked sketch
  await wait(() => { expect(U.openingProject).toBe(false); expect(S.revision).toBe(9); }); // the open won
  releaseRecent();
  await expect(creating).resolves.toBe(false); // the sketch is dropped, not laid over the opened project
  expect(apply).not.toHaveBeenCalled();
  expect(importAudio).not.toHaveBeenCalled(); // the opened project does not even get the samples
});

it('the open queues behind the import: the opened project receives neither samples nor sketch', async () => {
  const { b, A } = await raceSetup();
  let releaseImport!: (v: { sourceIds: number[]; clipIds: number[]; errors: never[] }) => void;
  const gatedImport = new Promise<{ sourceIds: number[]; clipIds: number[]; errors: never[] }>(res => { releaseImport = res; });
  const importAudio = vi.spyOn(b, 'importAudio').mockReturnValue(gatedImport);
  const openDto = await b.getState();
  const openBackend = vi.spyOn(b, 'projectOpen').mockResolvedValue({
    state: {
      ...openDto, revision: 9, canUndo: false, canRedo: false,
      project: { ...openDto.project, sources: [{ id: 4242, name: 'Replacement', color: '#112233', path: 'other/take.flac', dur: 1, sr: 44100, ch: 1, peakDb: -1 }] },
    },
    cancelled: false, warnings: [],
  });
  const creating = A.starterCreate('trap', 0);
  await wait(() => expect(importAudio).toHaveBeenCalled()); // parked on the gated import
  void A.projectOpen('other.synk');
  await new Promise(r => setTimeout(r, 25)); // the open's whole confirm path can run while the import parks
  expect(openBackend).not.toHaveBeenCalled(); // the open waits behind the import (mutating queue):
  // the engine's import commits onto whatever project is live when the decode finishes,
  // so it must have resolved before the open can reach it
  releaseImport({ sourceIds: [3010], clipIds: [], errors: [] });
  await wait(() => expect(S.revision).toBe(9)); // the open landed
  await creating; // dropped by the identity check/guard, or landed on its own (now replaced) project
  expect(S.project.sources.map(s => s.name)).toEqual(['Replacement']); // no starter samples on the opened project
  expect(S.canUndo).toBe(false); // and no sketch undo step there either
  expect(S.canRedo).toBe(false);
  expect(S.project.patterns).toEqual(openDto.project.patterns); // and no sketch patterns
});
