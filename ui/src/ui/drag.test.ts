// @vitest-environment jsdom
// The pointer-drag helpers every control and canvas view uses, on a real (jsdom) window and root.
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { addSurface, removeSurface } from './surfaces';
import { dblCheck, dragCursor, fineMul, flushDragCursor, knobDblPress, lockDrag, panDrag, resetDblCheck, resetKnobClick, setPointerLock, setPointerWarp, track, trackFrame } from './drag';

const root = document.documentElement;
const fire = (type: string, init: PointerEventInit = {}) => window.dispatchEvent(new PointerEvent(type, { bubbles: true, ...init }));
afterEach(() => { fire('pointerup'); dragCursor(null); flushDragCursor(); });

describe('drag cursor', () => {
  it('forces the drag cursor on the whole page, and releases it', () => {
    dragCursor('grabbing'); flushDragCursor();
    expect(root.classList.contains('dragcur')).toBe(true);
    expect(root.style.getPropertyValue('--drag-cursor')).toBe('grabbing');
    dragCursor(null); flushDragCursor();
    expect(root.classList.contains('dragcur')).toBe(false);
    expect(root.style.getPropertyValue('--drag-cursor')).toBe('');
  });
  it('leaves the cursor alone for a drag that names none', () => {
    track(() => {}); flushDragCursor();
    expect(root.classList.contains('dragcur')).toBe(false);
  });
  describe('lands a frame after the one that shows the press', () => {
    beforeEach(() => vi.useFakeTimers({ toFake: ['requestAnimationFrame', 'cancelAnimationFrame'] }));
    afterEach(() => vi.useRealTimers());
    it('in the second frame, not the first (that one shows what the press did)', () => {
      dragCursor('grabbing');
      vi.advanceTimersToNextFrame();
      expect(root.classList.contains('dragcur')).toBe(false);
      vi.advanceTimersToNextFrame();
      expect(root.classList.contains('dragcur')).toBe(true);
      expect(root.style.getPropertyValue('--drag-cursor')).toBe('grabbing');
      dragCursor(null);
      expect(root.classList.contains('dragcur')).toBe(true);
      vi.advanceTimersToNextFrame(); vi.advanceTimersToNextFrame();
      expect(root.classList.contains('dragcur')).toBe(false);
    });
    it('a click released before then never touches the page', () => {
      const cls = vi.spyOn(root.classList, 'add');
      track(() => {}, null, 'grabbing');
      vi.advanceTimersToNextFrame();
      fire('pointerup');
      vi.advanceTimersToNextFrame(); vi.advanceTimersToNextFrame();
      expect(cls).not.toHaveBeenCalled();
      expect(root.classList.contains('dragcur')).toBe(false);
      cls.mockRestore();
    });
    it("takes a detached window's frames while the main window is minimized (its frames stop)", () => {
      const queued: FrameRequestCallback[] = [];
      const pane = { closed: false, document: { hidden: false }, addEventListener() {}, removeEventListener() {},
        requestAnimationFrame: (f: FrameRequestCallback) => queued.push(f), cancelAnimationFrame: (id: number) => { queued[id - 1] = () => {}; } } as unknown as Window;
      const hidden = vi.spyOn(document, 'hidden', 'get').mockReturnValue(true);
      addSurface(pane);
      try {
        dragCursor('grabbing');
        expect(queued).toHaveLength(1); // asked from the pane, not the stopped main window
        queued[0](0); queued[1](0);
        expect(root.classList.contains('dragcur')).toBe(true);
        // a release before the next change lands cancels on the window that scheduled it
        dragCursor(null); dragCursor('grabbing');
        expect(queued).toHaveLength(3);
        queued[2](0); // cancelled: the cursor stays
        expect(root.classList.contains('dragcur')).toBe(true);
      } finally { removeSurface(pane); hidden.mockRestore(); }
    });
    it('the latest cursor asked for wins', () => {
      dragCursor('grabbing'); dragCursor('copy');
      vi.advanceTimersToNextFrame(); vi.advanceTimersToNextFrame();
      expect(root.style.getPropertyValue('--drag-cursor')).toBe('copy');
    });
  });
});

describe('track', () => {
  it('follows moves until the release, then stops listening and releases the cursor', () => {
    const move = vi.fn(), up = vi.fn();
    track(move, up, 'grabbing'); flushDragCursor();
    expect(root.classList.contains('dragcur')).toBe(true);
    fire('pointermove', { clientX: 5 });
    fire('pointerup');
    fire('pointermove', { clientX: 9 });
    expect(move).toHaveBeenCalledOnce();
    expect(up).toHaveBeenCalledOnce();
    flushDragCursor();
    expect(root.classList.contains('dragcur')).toBe(false);
  });
  it('a cancelled pointer ends it too, once', () => {
    const up = vi.fn();
    track(() => {}, up, 'grabbing');
    fire('pointercancel');
    fire('pointerup');
    expect(up).toHaveBeenCalledOnce();
    flushDragCursor();
    expect(root.classList.contains('dragcur')).toBe(false);
  });
  it('the teardown without a pointer event clears a forced cursor too (a view closing under a drag)', () => {
    const cancel = track(() => {}, null, 'not-allowed'); flushDragCursor();
    expect(root.classList.contains('dragcur')).toBe(true);
    cancel(); flushDragCursor();
    expect(root.classList.contains('dragcur')).toBe(false);
    expect(root.style.getPropertyValue('--drag-cursor')).toBe('');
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
