// @vitest-environment jsdom
// The pointer-drag helpers every control and canvas view uses, on a real (jsdom) window and root.
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { addSurface, removeSurface } from './surfaces';
import { dblCheck, dragCursor, fineMul, knobDblPress, lockDrag, panDrag, resetDblCheck, resetKnobClick, setPointerLock, setPointerWarp, track, trackFrame } from './drag';

const fire = (type: string, init: PointerEventInit = {}) => window.dispatchEvent(new PointerEvent(type, { bubbles: true, ...init }));
/** The pointer comes onto `el`. */
const over = (el: Element) => el.dispatchEvent(new PointerEvent('pointerover', { bubbles: true }));
/** What shows the forced cursor: every element that carries it, and the cursor. */
const forced = (doc: Document = document) => [...doc.querySelectorAll<HTMLElement>('[data-dragcur]')].map(e => [e.id, e.style.getPropertyValue('--drag-cursor')]);
beforeEach(() => { document.body.innerHTML = '<canvas id="grid"></canvas><button id="mute" style="cursor: pointer"></button>'; over(grid()); });
const grid = () => document.getElementById('grid')!, mute = () => document.getElementById('mute')!;
afterEach(() => { fire('pointerup'); dragCursor(null); });

describe('drag cursor', () => {
  it('is on the element under the pointer alone, and leaves no trace', () => {
    const before = document.documentElement.outerHTML;
    dragCursor('grabbing');
    expect(forced()).toEqual([['grid', 'grabbing']]);
    dragCursor(null);
    expect(forced()).toEqual([]);
    expect(document.documentElement.outerHTML.replace(' style=""', '')).toBe(before);
  });
  it('goes along with the pointer, over elements with a cursor of their own', () => {
    dragCursor('grabbing');
    over(mute());
    expect(forced()).toEqual([['mute', 'grabbing']]);
    expect(mute().style.cursor).toBe('pointer'); // its own, back at the release
    over(grid());
    expect(forced()).toEqual([['grid', 'grabbing']]);
  });
  it('is there before the move the browser picks the cursor for (Chromium sends the raw move first)', () => {
    const raw = () => mute().dispatchEvent(new PointerEvent('pointerrawupdate', { bubbles: true }));
    dragCursor('grabbing');
    raw();
    expect(forced()).toEqual([['mute', 'grabbing']]);
    dragCursor(null);
    over(grid());
    raw(); // no drag: raw moves are not followed
    dragCursor('copy');
    expect(forced()).toEqual([['grid', 'copy']]);
  });
  it('starts where the pointer is by then, not where it pressed', () => {
    over(mute());
    dragCursor('grabbing');
    expect(forced()).toEqual([['mute', 'grabbing']]);
  });
  it('changes with the latest asked for', () => {
    dragCursor('grabbing'); dragCursor('copy');
    expect(forced()).toEqual([['grid', 'copy']]);
  });
  it('leaves the cursor alone for a drag that names none', () => {
    track(() => {});
    expect(forced()).toEqual([]);
  });
  it('shows in a detached window, one opened during the drag included', () => {
    const doc = document.implementation.createHTMLDocument(''), target = new EventTarget();
    doc.body.innerHTML = '<div id="pane"></div>';
    const pane = Object.assign(target, { closed: false, document: doc }) as unknown as Window;
    dragCursor('grabbing');
    addSurface(pane);
    try {
      const e = new PointerEvent('pointerover');
      Object.defineProperty(e, 'target', { value: doc.getElementById('pane') });
      target.dispatchEvent(e);
      expect(forced(doc)).toEqual([['pane', 'grabbing']]);
      expect(forced()).toEqual([]);
      dragCursor(null);
      expect(forced(doc)).toEqual([]);
    } finally { removeSurface(pane); }
  });
});

describe('track', () => {
  it('follows moves until the release, then stops listening and releases the cursor', () => {
    const move = vi.fn(), up = vi.fn();
    track(move, up, 'grabbing');
    expect(forced()).toEqual([['grid', 'grabbing']]);
    fire('pointermove', { clientX: 5 });
    fire('pointerup');
    fire('pointermove', { clientX: 9 });
    expect(move).toHaveBeenCalledOnce();
    expect(up).toHaveBeenCalledOnce();
    expect(forced()).toEqual([]);
  });
  it('a cancelled pointer ends it too, once', () => {
    const up = vi.fn();
    track(() => {}, up, 'grabbing');
    fire('pointercancel');
    fire('pointerup');
    expect(up).toHaveBeenCalledOnce();
    expect(forced()).toEqual([]);
  });
  it('the teardown without a pointer event clears a forced cursor too (a view closing under a drag)', () => {
    const cancel = track(() => {}, null, 'not-allowed');
    expect(forced()).toEqual([['grid', 'not-allowed']]);
    cancel();
    expect(forced()).toEqual([]);
  });
});

describe('trackFrame', () => {
  beforeEach(() => vi.useFakeTimers({ toFake: ['requestAnimationFrame', 'cancelAnimationFrame'] }));
  afterEach(() => vi.useRealTimers());
  it('coalesces the moves of one frame to the last one, and flushes it before the release', () => {
    const seen: number[] = [];
    const up = vi.fn(() => seen.push(-1));
    trackFrame(e => seen.push(e.clientX), up);
    fire('pointermove', { clientX: 1 }); fire('pointermove', { clientX: 2 }); fire('pointermove', { clientX: 3 });
    vi.advanceTimersToNextFrame();
    fire('pointermove', { clientX: 4 }); fire('pointermove', { clientX: 5 });
    fire('pointerup');
    vi.advanceTimersToNextFrame(); // the cancelled frame does not run the move again
    expect(seen).toEqual([3, 5, -1]);
  });
});

describe('panDrag (middle button)', () => {
  it('takes only the middle button, and pans opposite to the pointer', () => {
    const set = vi.fn();
    expect(panDrag(new PointerEvent('pointerdown', { button: 0 }), () => ({ x: 0, y: 0 }), set)).toBe(false);
    expect(panDrag(new PointerEvent('pointerdown', { button: 1, clientX: 100, clientY: 100 }), () => ({ x: 50, y: 20 }), set)).toBe(true);
    fire('pointermove', { clientX: 90, clientY: 130 });
    expect(set).toHaveBeenLastCalledWith(60, -10);
  });
});

describe('double click (dblCheck)', () => {
  const down = (x: number, y: number) => fire('pointerdown', { clientX: x, clientY: y });
  let now = 0;
  beforeEach(() => { now = 1000; vi.spyOn(performance, 'now').mockImplementation(() => now); resetDblCheck(); });
  afterEach(() => vi.restoreAllMocks());

  it('is two presses on the same key in the same place within 320 ms', () => {
    down(10, 10); expect(dblCheck('a')).toBe(false);
    now += 200; down(11, 12); expect(dblCheck('a')).toBe(true);
    // a third press starts over
    now += 100; down(11, 12); expect(dblCheck('a')).toBe(false);
  });
  it('is not a slow second press, nor a press on another key', () => {
    down(10, 10); dblCheck('a');
    now += 400; down(10, 10); expect(dblCheck('a')).toBe(false);
    now += 100; down(10, 10); expect(dblCheck('b')).toBe(false);
  });
  it('is not a grab right after a drag: the first press moved', () => {
    down(10, 10); expect(dblCheck('knob')).toBe(false);
    fire('pointermove', { clientX: 10, clientY: 40, buttons: 1 });
    now += 150; down(10, 40); expect(dblCheck('knob')).toBe(false);
  });
  it('is not two presses apart from each other (two controls sharing a key)', () => {
    down(10, 10); dblCheck('nfGain');
    now += 150; down(90, 10); expect(dblCheck('nfGain')).toBe(false);
  });
  it('ignores hover moves between the presses (no button held)', () => {
    down(10, 10); dblCheck('a');
    fire('pointermove', { clientX: 12, clientY: 11, buttons: 0 });
    now += 150; down(12, 11); expect(dblCheck('a')).toBe(true);
  });
  it('fine adjust is Ctrl (FL) or Shift', () => {
    expect(fineMul({ shiftKey: false, ctrlKey: false, metaKey: false })).toBe(1);
    expect(fineMul({ shiftKey: false, ctrlKey: true, metaKey: false })).toBe(0.2);
    expect(fineMul({ shiftKey: true, ctrlKey: false, metaKey: false })).toBe(0.2);
  });
});

describe('a locked drag (the pointer hidden and held where it pressed)', () => {
  let lockEl: Element | null = null;
  const el = document.createElement('div');
  /** `el` grants the lock at once; `exitPointerLock` gives it back and says so. */
  const grant = () => {
    Object.defineProperty(document, 'pointerLockElement', { configurable: true, get: () => lockEl });
    Object.defineProperty(el, 'requestPointerLock', { configurable: true, value: () => { lockEl = el; } });
    document.exitPointerLock = () => { lockEl = null; document.dispatchEvent(new Event('pointerlockchange')); };
  };
  const down = () => new PointerEvent('pointerdown', { clientX: 100, clientY: 100 });
  beforeEach(() => { lockEl = null; resetKnobClick(); });
  afterEach(() => {
    fire('pointerup');
    delete (document as { pointerLockElement?: unknown }).pointerLockElement;
    delete (el as { requestPointerLock?: unknown }).requestPointerLock;
    setPointerWarp(null); setPointerLock(true);
  });

  it('reports the hand\'s movement on both axes, fine with Ctrl or Shift, and skips the move that enters the lock', () => {
    grant();
    const moves: [number, number][] = [];
    lockDrag(down(), el, (dx, dy) => moves.push([dx, dy]));
    fire('pointermove', { clientX: 100, clientY: 100, movementX: 300, movementY: -200 }); // the lock's own warp
    fire('pointermove', { clientX: 100, clientY: 100, movementX: 10, movementY: -4 });
    fire('pointermove', { clientX: 100, clientY: 100, movementX: 10, movementY: 20, shiftKey: true });
    fire('pointermove', { clientX: 100, clientY: 100, movementX: 0, movementY: 400 }); // a spike no hand makes
    expect(moves).toEqual([[10, -4], [2, 4]]);
  });

  it('goes on from where the pointer shows up when the lock is lost mid-drag, without jumping', () => {
    grant();
    const moves: [number, number][] = [];
    lockDrag(down(), el, (dx, dy) => moves.push([dx, dy]));
    fire('pointermove', { clientX: 100, clientY: 100, movementX: 0, movementY: 3 }); // enters the lock
    fire('pointermove', { clientX: 100, clientY: 100, movementX: 0, movementY: 5 });
    lockEl = null; // the knob was re-rendered: the webview dropped the lock
    fire('pointermove', { clientX: 400, clientY: 30, movementX: 0, movementY: 5 }); // the pointer reappears elsewhere
    fire('pointermove', { clientX: 400, clientY: 36, movementX: 0, movementY: 6 });
    expect(moves).toEqual([[0, 5], [0, 6]]);
  });

  it('puts the pointer on the grip after the release, once the lock is gone', () => {
    grant();
    const warps: [number, number][] = [];
    setPointerWarp((x, y) => warps.push([x, y]));
    lockDrag(down(), el, () => {}, undefined, { land: () => ({ x: 140, y: 60 }) });
    fire('pointermove', { movementX: 1, movementY: 1 });
    fire('pointermove', { movementX: 40, movementY: -40 });
    expect(warps).toEqual([]);
    fire('pointerup');
    expect(lockEl).toBeNull();
    expect(warps).toEqual([[140, 60]]);
  });

  it('leaves the pointer alone when the grip is where it pressed, and when there never was a lock', () => {
    grant();
    const warps: unknown[] = [];
    setPointerWarp((x, y) => warps.push([x, y]));
    lockDrag(down(), el, () => {}, undefined, { land: () => ({ x: 101, y: 100 }) });
    fire('pointermove', { movementX: 1, movementY: 1 });
    fire('pointerup');
    // no lock here: the pointer moved with the drag, it is already on the grip
    setPointerLock(false);
    const moves: [number, number][] = [];
    lockDrag(down(), el, (dx, dy) => moves.push([dx, dy]), undefined, { land: () => ({ x: 300, y: 300 }) });
    fire('pointermove', { clientX: 110, clientY: 95 });
    fire('pointerup');
    expect(lockEl).toBeNull();
    expect(moves).toEqual([[10, -5]]);
    expect(warps).toEqual([]);
  });

  it('counts two still clicks as a double click, and two nudges as two drags', () => {
    grant();
    lockDrag(down(), el, () => {}, undefined, { key: 'vol1' });
    fire('pointerup');
    expect(knobDblPress('vol1')).toBe(true);
    lockDrag(down(), el, () => {}, undefined, { key: 'vol1' });
    fire('pointermove', { movementX: 0, movementY: 1 });
    fire('pointermove', { movementX: 0, movementY: 9 });
    fire('pointerup');
    expect(knobDblPress('vol1')).toBe(false);
  });
});
