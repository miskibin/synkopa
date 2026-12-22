// The Harmonize dialog (issue #570): the roll's Tools → Harmonize opens it on the melody
// channel, the alternatives are navigable and previewable, and "Write chords" lands the chords
// on a new piano channel of the melody's pattern in one undo step. The mock serves a canned
// plan (same shape and refusals as the engine's); the algorithm's numbers are Rust-tested.
import { cleanup, render } from '@solidjs/testing-library';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import type { MockBackend } from '../api/mock';
import type { HarmonySlotAlternative } from '../api/types';
import { t } from '../lib/i18n';
import { syncEngine } from '../test/engine';
import { nextTask, settle } from '../test/settle';

let mock: MockBackend;
let store: typeof import('../state/store');
let edit: typeof import('../state/edit');
let A: typeof import('../state/actions');
let patternState: typeof import('../state/pattern');
let HarmonizeDialog: typeof import('./HarmonizeDialog').HarmonizeDialog;

beforeEach(async () => {
  const backend = await import('../api/backend');
  mock = (await backend.getBackend()) as MockBackend;
  store = await import('../state/store');
  edit = await import('../state/edit');
  A = await import('../state/actions');
  patternState = await import('../state/pattern');
  ({ HarmonizeDialog } = await import('./HarmonizeDialog'));
  await syncEngine(mock, store, edit);
});
afterEach(() => { cleanup(); vi.restoreAllMocks(); });

/** A fresh pattern of quarter-note melody on a fresh keys channel: C D E C | G G A G. */
function melodyPattern(pitches = [60, 62, 64, 60, 67, 67, 69, 67]) {
  const melodic = patternState.keysChannel(store.allocId());
  const notes = pitches.map(p => ({ ch: melodic.id, step: 0, len: 4, p }));
  notes.forEach((n, i) => { n.step = i * 4; });
  const pt = { id: store.allocId(), name: `Melody ${melodic.id}`, color: '#4f8ef7', len: pitches.length * 4, notes, bar: 4 };
  edit.commit([...patternState.addChannelOps([melodic]), patternState.putNotes(pt as never, notes as never)], 'test melody');
  return { ptId: pt.id, chId: melodic.id };
}

async function waitRows() {
  await vi.waitFor(() => expect(document.querySelector('.harm-nav')).toBeTruthy());
}

describe('the Harmonize dialog', () => {
  it('lists the alternatives and writes the chosen chords to a new piano channel in one undo step', async () => {
    const { ptId, chId } = melodyPattern();
    await syncEngine(mock, store, edit);
    render(() => <HarmonizeDialog req={{ pattern: ptId, channel: chId, sel: null }} onClose={() => {}} />);
    settle();
    await syncEngine(mock, store, edit);
    await waitRows();

    expect(document.querySelector('.harm-nav span')!.textContent).toBe('1 / 3');
    expect(document.querySelector('.harm-card b')!.textContent).toBeTruthy();
    expect(document.querySelector('.harm-settings')).toBeNull();

    const chansBefore = (store.S.project.channels ?? []).length;
    const notesBefore = store.S.project.patterns.find(x => x.id === ptId)!.notes.length;
    const apply = [...document.querySelectorAll('button')].find(b => b.textContent === t('b.pr.harm.apply'))!;
    apply.click();
    await syncEngine(mock, store, edit);

    const harmony = (store.S.project.channels ?? []).find(c => c.name === t('b.pr.harm.chordCh'));
    expect(harmony).toBeDefined();
    expect(harmony!.kind).toBe('keys');
    expect((store.S.project.channels ?? []).length).toBe(chansBefore + 1);
    const grown = store.S.project.patterns.find(x => x.id === ptId)!;
    expect(grown.notes.length).toBeGreaterThan(notesBefore);
    // the melody's own notes are untouched: the first eight are still the melody's
    expect(grown.notes.filter(n => n.ch === chId).length).toBe(notesBefore);
    // the chord notes sit in the same pattern, on the new channel
    expect(grown.notes.filter(n => n.ch === harmony!.id).length).toBeGreaterThan(0);

    // one undo step takes channel and chords back
    await A.undo();
    await syncEngine(mock, store, edit);
    const undone = store.S.project.patterns.find(x => x.id === ptId)!;
    expect(undone.notes.length).toBe(notesBefore);
    expect((store.S.project.channels ?? []).some(c => c.id === harmony!.id)).toBe(false);
  });

  it('previews the chosen alternative through harmonizePreview and stops it on close', async () => {
    const { ptId, chId } = melodyPattern();
    await syncEngine(mock, store, edit);
    render(() => <HarmonizeDialog req={{ pattern: ptId, channel: chId, sel: null }} onClose={() => {}} />);
    await syncEngine(mock, store, edit);
    await waitRows();
    const previewSpy = vi.spyOn(mock, 'harmonizePreview');
    const stopSpy = vi.spyOn(mock, 'previewStop');
    const first = document.querySelector('.harm-listen') as HTMLButtonElement;
    first.click();
    await syncEngine(mock, store, edit);
    expect(previewSpy).toHaveBeenCalledTimes(1);
    expect(previewSpy.mock.calls[0][0].pattern).toBe(ptId);
    expect(previewSpy.mock.calls[0][0].notes.length).toBeGreaterThan(0);
    const close = document.querySelector('.harm-close') as HTMLButtonElement;
    close.click();
    expect(stopSpy).toHaveBeenCalled();
  });

  it('replaces an earlier harmonization instead of stacking another channel', async () => {
    const { ptId, chId } = melodyPattern();
    await syncEngine(mock, store, edit);
    render(() => <HarmonizeDialog req={{ pattern: ptId, channel: chId, sel: null }} onClose={() => {}} />);
    await syncEngine(mock, store, edit);
    await waitRows();
    const apply = [...document.querySelectorAll('button')].find(b => b.textContent === t('b.pr.harm.apply'))!;
    apply.click();
    await syncEngine(mock, store, edit);
    cleanup();

    // the harmony channel is marked harmonyOf in the project: a second apply replaces its notes
    const harmony = (store.S.project.channels ?? []).find(c => c.name === t('b.pr.harm.chordCh'))!;
    const onHarmonyBefore = store.S.project.patterns.find(x => x.id === ptId)!.notes.filter(n => n.ch === harmony.id).length;
    expect(onHarmonyBefore).toBeGreaterThan(0);

    render(() => <HarmonizeDialog req={{ pattern: ptId, channel: chId, sel: null }} onClose={() => {}} />);
    await syncEngine(mock, store, edit);
    await waitRows();
    const chansBefore = (store.S.project.channels ?? []).length;
    const apply2 = [...document.querySelectorAll('button')].find(b => b.textContent === t('b.pr.harm.apply'))!;
    apply2.click();
    await syncEngine(mock, store, edit);
    expect((store.S.project.channels ?? []).length).toBe(chansBefore);
    const grown = store.S.project.patterns.find(x => x.id === ptId)!;
    const onHarmony = grown.notes.filter(n => n.ch === harmony.id);
    // replaced, not stacked: the same chord set lives on the same channel
    expect(onHarmony.length).toBe(onHarmonyBefore);
    // and the melody is still untouched
    expect(grown.notes.filter(n => n.ch === chId).length).toBeGreaterThan(0);
  });

  it('a reloaded project reapplies onto its harmony channel through the dialog, stacking nothing', async () => {
    const { ptId, chId } = melodyPattern();
    await syncEngine(mock, store, edit);
    render(() => <HarmonizeDialog req={{ pattern: ptId, channel: chId, sel: null }} onClose={() => {}} />);
    await syncEngine(mock, store, edit);
    await waitRows();
    const apply = [...document.querySelectorAll('button')].find(b => b.textContent === t('b.pr.harm.apply'))!;
    apply.click();
    await syncEngine(mock, store, edit);
    cleanup();

    // SAVE: the project as the file stores it. RELOAD: the mock holds the loaded project and
    // the store receives it the way an open arrives (the state event through replaceState) —
    // the dialog's channel selection must read the association from that loaded project.
    const saved = JSON.parse(JSON.stringify(store.S.project));
    const raw = mock as unknown as { p: unknown; undoStack: unknown[]; redoStack: unknown[] };
    raw.p = saved;
    raw.undoStack = [];
    raw.redoStack = [];
    store.replaceState(await mock.getState());
    const harmony = (store.S.project.channels ?? []).find(c => c.harmonyOf === ptId)!;
    expect(harmony).toBeTruthy();
    const chansBefore = (store.S.project.channels ?? []).length;

    render(() => <HarmonizeDialog req={{ pattern: ptId, channel: chId, sel: null }} onClose={() => {}} />);
    await syncEngine(mock, store, edit);
    await waitRows();
    const apply2 = [...document.querySelectorAll('button')].find(b => b.textContent === t('b.pr.harm.apply'))!;
    apply2.click();
    await syncEngine(mock, store, edit);
    // the dialog selected the reloaded channel itself: no second Harmony channel exists
    expect((store.S.project.channels ?? []).length).toBe(chansBefore);
    const again = (store.S.project.channels ?? []).filter(c => c.harmonyOf === ptId);
    expect(again).toHaveLength(1);
    expect(again[0].id).toBe(harmony.id);
    const grown = store.S.project.patterns.find(x => x.id === ptId)!;
    const onHarmony = grown.notes.filter(n => n.ch === harmony.id);
    expect(onHarmony.length).toBeGreaterThan(0);
    expect(grown.notes.filter(n => n.ch === chId).length).toBe(8);
  });

  it('resolves Auto to half bars and keeps that grid when a locked plan is regenerated', async () => {
    const { ptId, chId } = melodyPattern([60, 60, 62, 62]);
    await syncEngine(mock, store, edit);
    const plan = vi.spyOn(mock, 'harmonizePlan');
    render(() => <HarmonizeDialog req={{ pattern: ptId, channel: chId, sel: null }} onClose={() => {}} />);
    await waitRows();
    expect(plan.mock.calls[0][0].density).toBe(0);
    expect(document.querySelectorAll('.harm-card')).toHaveLength(2);
    document.querySelectorAll<HTMLButtonElement>('.harm-lock')[1].click();
    document.querySelectorAll<HTMLButtonElement>('.harm-row [role=radio]')[1].click();
    await vi.waitFor(() => expect(plan.mock.calls.at(-1)![0]).toMatchObject({ density: 2, locked: [{ slot: 1 }] }));
    expect(document.querySelectorAll('.harm-card')[1].classList.contains('locked')).toBe(true);
    document.querySelector<HTMLButtonElement>('.harm-advanced')!.click();
    document.querySelectorAll<HTMLButtonElement>('.harm-settings [role=radio]')[1].click();
    await vi.waitFor(() => expect(document.querySelectorAll('.harm-card')).toHaveLength(1));
    expect(document.querySelector('.harm-card.locked')).toBeNull();
  });

  it('a locked chord survives a re-plan', async () => {
    const { ptId, chId } = melodyPattern();
    await syncEngine(mock, store, edit);
    render(() => <HarmonizeDialog req={{ pattern: ptId, channel: chId, sel: null }} onClose={() => {}} />);
    await syncEngine(mock, store, edit);
    await waitRows();
    const firstName = document.querySelector('.harm-card b')!.textContent;
    const secondBefore = document.querySelectorAll('.harm-card')[1].querySelector('b')!.textContent;
    // lock the first card, then re-plan through a style change. Jazz voices sevenths the
    // basic plan does not, so the replan provably changes the unlocked chords — a test
    // that re-plans into the same chords cannot tell a dropped lock from a kept one.
    (document.querySelector('.harm-lock') as HTMLButtonElement).click();
    const styleBtn = [...document.querySelectorAll('.seg [role=radio]')].find(b => b.textContent === t('b.pr.harm.styleJazz')) as HTMLElement;
    styleBtn.click();
    await syncEngine(mock, store, edit);
    await waitRows();
    // the locked chord is still there, still locked; the unlocked ones changed
    const cards = [...document.querySelectorAll('.harm-card')];
    expect(cards[0].classList.contains('locked')).toBe(true);
    expect(cards[0].querySelector('b')!.textContent).toBe(firstName);
    expect(cards[1].querySelector('b')!.textContent).not.toBe(secondBefore);
  });

  it('picking a whole progression keeps the slots a lock pins', async () => {
    // three slots: the rotations then differ in their opening chord, so picking another
    // whole progression would move the locked slot if the pick did not preserve it
    const { ptId, chId } = melodyPattern([60, 62, 63, 60, 67, 67, 69, 67, 65, 64, 62, 60]);
    await syncEngine(mock, store, edit);
    render(() => <HarmonizeDialog req={{ pattern: ptId, channel: chId, sel: null }} onClose={() => {}} />);
    await waitRows();
    const firstName = document.querySelector('.harm-card b')!.textContent;
    // lock the first card, then choose another whole progression — planned before the lock,
    // so its first slot holds a different chord than the one the padlock pins
    (document.querySelector('.harm-lock') as HTMLButtonElement).click();
    (document.querySelector('.harm-next') as HTMLElement).click();
    settle();
    const cards = [...document.querySelectorAll('.harm-card')];
    expect(cards[0].classList.contains('locked')).toBe(true);
    expect(cards[0].querySelector('b')!.textContent).toBe(firstName);
  });

  it('a slot-options reply for a superseded progression never repopulates', async () => {
    const { ptId, chId } = melodyPattern();
    await syncEngine(mock, store, edit);
    render(() => <HarmonizeDialog req={{ pattern: ptId, channel: chId, sel: null }} onClose={() => {}} />);
    await waitRows();
    // a controllable read: the reply arrives after the working progression changed
    let resolveFetch!: (v: { slot: number; alternatives: HarmonySlotAlternative[] }) => void;
    const stale: HarmonySlotAlternative[] = [
      { name: 'Stale', roman: 'STALE', chord: { start: 0, len: 4, name: 'Stale', roman: 'STALE', root: 0, suffix: '' }, notes: [] },
    ];
    vi.spyOn(mock, 'harmonizeSlotAlternatives').mockImplementation(
      () => new Promise<{ slot: number; alternatives: HarmonySlotAlternative[] }>(res => { resolveFetch = res; }).then(() => ({ slot: 0, alternatives: stale })),
    );
    const menuBtn = () => document.querySelectorAll('.harm-card')[0].querySelector('.harm-name') as HTMLButtonElement;
    menuBtn().click();
    await nextTask();
    expect(document.querySelector('.harm-slotmenu')).toBeTruthy();
    // pick another whole progression while the read is in flight: the cache clears
    (document.querySelector('.harm-next') as HTMLElement).click();
    settle();
    // the stale reply lands afterwards: it must be dropped, not cached
    resolveFetch({ slot: 0, alternatives: stale });
    await nextTask();
    // reopening the slot refetches instead of showing the stale options
    menuBtn().click();
    await nextTask();
    expect(document.querySelector('.harm-slotmenu')).toBeTruthy();
    expect(document.querySelectorAll('.harm-slotmenu [role=option]')).toHaveLength(0);
  });

  it('swapping a chord stops the running preview', async () => {
    const { ptId, chId } = melodyPattern();
    await syncEngine(mock, store, edit);
    render(() => <HarmonizeDialog req={{ pattern: ptId, channel: chId, sel: null }} onClose={() => {}} />);
    await waitRows();
    const previewSpy = vi.spyOn(mock, 'harmonizePreview');
    const stopSpy = vi.spyOn(mock, 'previewStop');
    // start the preview on the chosen row, then swap its first chord
    (document.querySelector('.harm-listen') as HTMLButtonElement).click();
    await nextTask();
    const token = previewSpy.mock.calls[0][0].token;
    const before = document.querySelectorAll('.harm-card')[0].querySelector('b')!.textContent;
    const menuBtn = document.querySelectorAll('.harm-card')[0].querySelector('.harm-name') as HTMLButtonElement;
    menuBtn.click();
    await nextTask();
    const opt = document.querySelector('.harm-slotmenu [role=option]') as HTMLButtonElement;
    const optName = opt.querySelector('b')!.textContent;
    expect(optName).not.toBe(before);
    opt.click();
    await nextTask();
    // the swap stopped the loop with the token the preview was started under
    expect(stopSpy.mock.calls.some(call => call[0] === token)).toBe(true);
    // and the swap landed: the first card and chosen alternative header now show the option's chord
    expect(document.querySelectorAll('.harm-card')[0].querySelector('b')!.textContent).toBe(optName);
    expect(document.querySelector('.harm-roll path')?.getAttribute('d')).toBeTruthy();
  });

  it('picking another whole progression stops a running preview', async () => {
    const { ptId, chId } = melodyPattern();
    await syncEngine(mock, store, edit);
    render(() => <HarmonizeDialog req={{ pattern: ptId, channel: chId, sel: null }} onClose={() => {}} />);
    await waitRows();
    const previewSpy = vi.spyOn(mock, 'harmonizePreview');
    const stopSpy = vi.spyOn(mock, 'previewStop');
    (document.querySelector('.harm-listen') as HTMLButtonElement).click();
    await nextTask();
    const token = previewSpy.mock.calls[0][0].token;
    (document.querySelector('.harm-next') as HTMLElement).click();
    settle();
    expect(stopSpy.mock.calls.some(call => call[0] === token)).toBe(true);
  });

  it('offers Clear locks recovery when a style change rejects a locked chord', async () => {
    const { ptId, chId } = melodyPattern();
    await syncEngine(mock, store, edit);
    render(() => <HarmonizeDialog req={{ pattern: ptId, channel: chId, sel: null }} onClose={() => {}} />);
    await waitRows();
    // Switch to Jazz, wait for the seventh chords to land, lock one, then switch back to Basic (which rejects it)
    const jazzBtn = [...document.querySelectorAll('.seg [role=radio]')].find(b => b.textContent === t('b.pr.harm.styleJazz')) as HTMLElement;
    jazzBtn.click();
    await vi.waitFor(() => expect(document.querySelector('.harm-card b')?.textContent).toMatch(/7$/));
    (document.querySelector('.harm-lock') as HTMLButtonElement).click();
    const basicBtn = [...document.querySelectorAll('.seg [role=radio]')].find(b => b.textContent === t('b.pr.harm.styleBasic')) as HTMLElement;
    basicBtn.click();
    await vi.waitFor(() => expect(document.querySelector('[role=alert]')?.textContent).toContain('not in this style'));
    const clearBtn = document.querySelector('.harm-err-locks button') as HTMLButtonElement;
    expect(clearBtn).toBeTruthy();
    clearBtn.click();
    await vi.waitFor(() => expect(document.querySelectorAll('.harm-card').length).toBeGreaterThan(0));
    expect(document.querySelector('[role=alert]')).toBeNull();
  });

  it('keeps locks when clicking the already-active density button and closes slot menu on Esc / outside click', async () => {
    const { ptId, chId } = melodyPattern();
    await syncEngine(mock, store, edit);
    let closed = false;
    render(() => <HarmonizeDialog req={{ pattern: ptId, channel: chId, sel: null }} onClose={() => { closed = true; }} />);
    await waitRows();
    // ARIA: cards container is a group, not a listbox; buttons carry aria-labels
    expect(document.querySelector('.harm-cards')!.getAttribute('role')).toBe('group');
    const [lockBtn, menuBtn] = [...document.querySelectorAll('.harm-card')[0].querySelectorAll('button')] as HTMLButtonElement[];
    expect(lockBtn.getAttribute('aria-label')).toBeTruthy();
    expect(menuBtn.getAttribute('aria-label')).toBeTruthy();
    // Locking survives clicking the already-active Auto density button
    lockBtn.click();
    expect(document.querySelector('.harm-card')!.classList.contains('locked')).toBe(true);
    (document.querySelector('.harm-advanced') as HTMLElement).click();
    settle();
    (document.querySelector('.harm-settings [role=radio]') as HTMLElement).click();
    settle();
    expect(document.querySelector('.harm-card')!.classList.contains('locked')).toBe(true);
    // Open slot menu: first Escape closes only the menu (dialog stays open), outside click also closes it
    menuBtn.click();
    await nextTask();
    expect(document.querySelector('.harm-slotmenu')).toBeTruthy();
    document.querySelector('.harm-dlg')!.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true }));
    settle();
    expect(document.querySelector('.harm-slotmenu')).toBeNull();
    expect(closed).toBe(false);
    menuBtn.click();
    await nextTask();
    expect(document.querySelector('.harm-slotmenu')).toBeTruthy();
    document.querySelector('.harm-head')!.dispatchEvent(new Event('pointerdown', { bubbles: true }));
    settle();
    expect(document.querySelector('.harm-slotmenu')).toBeNull();
    expect(closed).toBe(false);
  });

  it('issues unique preview tokens across dialog mounts and stops with them', async () => {
    const { ptId, chId } = melodyPattern();
    await syncEngine(mock, store, edit);
    render(() => <HarmonizeDialog req={{ pattern: ptId, channel: chId, sel: null }} onClose={() => {}} />);
    await waitRows();
    const previewSpy = vi.spyOn(mock, 'harmonizePreview');
    (document.querySelector('.harm-listen') as HTMLButtonElement).click();
    await syncEngine(mock, store, edit);
    const firstToken = previewSpy.mock.calls[0][0].token;
    expect(firstToken).toBeGreaterThan(0);
    cleanup();
    vi.restoreAllMocks();

    // a second mount must not reuse the first token: the engine keeps stopped tokens and
    // would reject the new preview as cancelled
    render(() => <HarmonizeDialog req={{ pattern: ptId, channel: chId, sel: null }} onClose={() => {}} />);
    await waitRows();
    const spy2 = vi.spyOn(mock, 'harmonizePreview');
    (document.querySelector('.harm-listen') as HTMLButtonElement).click();
    await syncEngine(mock, store, edit);
    const secondToken = spy2.mock.calls[0][0].token;
    expect(secondToken).toBeGreaterThan(firstToken!);
  });

  it('a stopped preview owns nothing: a delayed stale response is silent', async () => {
    const { ptId, chId } = melodyPattern();
    await syncEngine(mock, store, edit);
    render(() => <HarmonizeDialog req={{ pattern: ptId, channel: chId, sel: null }} onClose={() => {}} />);
    await waitRows();
    // hold the first response so it resolves only after the stop
    let release: () => void = () => {};
    const gate = new Promise<void>(r => { release = r; });
    vi.spyOn(mock, 'harmonizePreview').mockImplementationOnce(() => gate.then(() => ({ beats: 8 })));
    const stopSpy = vi.spyOn(mock, 'previewStop');
    const saySpy = vi.spyOn(await import('../state/ui'), 'say').mockImplementation(() => {});
    (document.querySelector('.harm-listen') as HTMLButtonElement).click();
    await syncEngine(mock, store, edit);
    const stopsBefore = stopSpy.mock.calls.length;
    // stopping (an option change here) cancels the pending request
    (document.querySelectorAll('.harm-dlg .seg')[0]?.querySelectorAll('button')[1] as HTMLButtonElement).click();
    await syncEngine(mock, store, edit);
    expect(stopSpy.mock.calls.length).toBeGreaterThan(stopsBefore);
    const stopsAfterChange = stopSpy.mock.calls.length;
    // the stale response resolves afterwards: it must not publish, stop anything or speak
    release();
    await syncEngine(mock, store, edit);
    expect(stopSpy.mock.calls.length).toBe(stopsAfterChange);
    expect(saySpy).not.toHaveBeenCalled();
  });

  it('says what is missing when the channel has no melody', async () => {
    const melodic = patternState.keysChannel(store.allocId());
    const empty = { id: store.allocId(), name: 'Empty', color: '#4f8ef7', len: 16, notes: [], bar: 4 };
    edit.commit([...patternState.addChannelOps([melodic]), patternState.putNotes(empty as never, [])], 'test empty');
    await syncEngine(mock, store, edit);
    render(() => <HarmonizeDialog req={{ pattern: empty.id, channel: melodic.id, sel: null }} onClose={() => {}} />);
    await syncEngine(mock, store, edit);
    await vi.waitFor(() => expect(document.querySelector('[role="alert"]')).toBeTruthy());
    expect(document.querySelector('[role="alert"]')?.textContent).toContain(t('b.pr.harm.noNotes'));
    expect([...document.querySelectorAll('button')].some(b => b.textContent === t('b.pr.harm.apply'))).toBe(false);
  });
});
