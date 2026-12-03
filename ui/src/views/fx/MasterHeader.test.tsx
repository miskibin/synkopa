// @vitest-environment jsdom
// The Master's listen row: before the first listen it says the controls are neutral and offers to
// listen, a finished listen is summarised in one line (duration, loudness in → out, true peak,
// range), stale / short / guarded listens wear their warnings, the button drives the shared
// master-listen action, and while it runs the row shows progress with a Cancel that cancels.
import { cleanup, fireEvent, render } from '@solidjs/testing-library';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import type { MockBackend } from '../../api/mock';
import type { Fx, MasterListen } from '../../api/types';
import { MASTER_TARGETS, mmss } from '../../lib/master';
import { t } from '../../lib/i18n';
import { newFx } from '../../lib/presets';
import { settle } from '../../test/settle';
import { resetDblCheck } from '../../ui/drag';

let mock: MockBackend;
let store: typeof import('../../state/store');

const FXID = 504;
const listen = (over: Partial<MasterListen> = {}): MasterListen => ({
  seconds: 125.4, target: 1,
  inLufs: -14.2, inTp: -0.9, inLra: 7.1,
  outLufs: -11.5, outTp: -1.0, outLra: 6.8,
  balance: [], balanceOut: [], ...over,
});
const fx = (over: { listen?: MasterListen; params?: Record<string, number> } = {}): Fx => {
  const f = newFx(store.S.catalog!, FXID, 'master', store.S.project.bpm);
  return { ...f, params: over.params ?? f.params, listen: over.listen } as unknown as Fx;
};

let MasterHeader: typeof import('./MasterHeader').MasterHeader;
const open = async (f: Fx) => {
  cleanup();
  await mock.applyOps([{ op: 'putFx', insertId: 1, fx: f }]);
  store.replaceState(await mock.getState());
  settle();
  render(() => <MasterHeader fx={store.S.project.inserts[1]!.fx.find(x => x.id === FXID)!} />);
  settle();
};

beforeEach(async () => {
  localStorage.clear();
  resetDblCheck();
  const backend = await import('../../api/backend');
  mock = (await backend.getBackend()) as MockBackend;
  store = await import('../../state/store');
  await mock.projectNew();
  store.replaceState(await mock.getState());
  store.setS('catalog', await mock.fxCatalog());
  await settle();
  ({ MasterHeader } = await import('./MasterHeader'));
});

afterEach(() => cleanup());

describe('MasterHeader', () => {
  it('before the first listen it offers to listen and says the controls are neutral', async () => {
    await open(fx());
    expect(document.querySelector('.msgo')!.textContent).toContain(t('c.ms.listen'));
    expect(document.querySelector('.mssum')!.textContent).toBe(t('c.ms.never'));
  });

  it('a finished listen is summarised: duration, loudness in \u2192 out, true peak and range', async () => {
    await open(fx({ listen: listen() }));
    expect(document.querySelector('.msgo')!.textContent).toContain(t('c.ms.relisten'));
    expect(document.querySelector('.mssum')!.textContent).toBe(t('c.ms.summary', {
      dur: mmss(125.4), inL: (-14.2).toFixed(1), outL: (-11.5).toFixed(1),
      outTp: (-1.0).toFixed(1), inLra: (7.1).toFixed(1), outLra: (6.8).toFixed(1),
    }));
  });

  it('a listen made for another target wears the stale warning', async () => {
    await open(fx({ listen: listen({ target: 0 }), params: { target: 1 } }));
    expect(document.querySelector('.mssum')!.textContent).toContain(t('c.ms.stale', { target: MASTER_TARGETS[1] }));
  });

  it('a clipped-short or guard-limited listen says so', async () => {
    await open(fx({ listen: listen({ short: true, guarded: true, peakCut: 9.5 }) }));
    const sum = document.querySelector('.mssum')!.textContent!;
    expect(sum).toContain(t('c.ms.shortTag'));
    expect(sum).toContain(t('c.ms.guard', { target: MASTER_TARGETS[1], db: '9.5' }));
  });

  it('the Listen button drives the shared master-listen action for this Master', async () => {
    await open(fx());
    const spy = vi.spyOn(mock, 'masterListen').mockResolvedValue({
      revision: 1, fxId: FXID, fx: null, listen: listen(),
    });
    fireEvent.click(document.querySelector('.msgo')!);
    await vi.waitFor(() => expect(spy).toHaveBeenCalled(), { timeout: 5000, interval: 25 });
    expect(spy.mock.calls[0][0]).toMatchObject({ fxId: FXID });
  });

  it('while the listen runs the row shows progress and a Cancel that cancels', async () => {
    await open(fx());
    vi.spyOn(mock, 'masterListen').mockImplementation(() => new Promise(() => { /* never lands */ }));
    const cancel = vi.spyOn(mock, 'masterListenCancel').mockResolvedValue(undefined);
    fireEvent.click(document.querySelector('.msgo')!);
    settle();
    const bar = document.querySelector('[role="progressbar"]')!;
    expect(bar).toBeTruthy();
    expect(bar.textContent).toContain(t('c.ms.listening', { p: 0 }));
    fireEvent.click(document.querySelector('.smallbtn')!);
    expect(cancel).toHaveBeenCalled();
  });
});
