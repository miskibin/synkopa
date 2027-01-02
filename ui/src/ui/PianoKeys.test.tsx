// @vitest-environment jsdom
// The clickable keyboard under an instrument: a note costs it next to nothing (#912), and only the keys
// that go down or up change.
import { cleanup, render } from '@solidjs/testing-library';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { createSignal } from '../lib/reactive';

const api = vi.hoisted(() => ({ calls: [] as { key: number; on: boolean; lit: string[] }[], midi: null as null | ((e: { note: { key: number; on: boolean } }) => void) }));
const litKeys = () => [...document.querySelectorAll<HTMLElement>('.pkeys > .on')].map(e => e.style.left);
vi.mock('../api/backend', () => ({ be: () => ({
  on: async (_: string, cb: typeof api.midi) => { api.midi = cb; return () => { api.midi = null; }; },
  pluginTypingKeys: async () => {},
  typingNote: async (n: { key: number; on: boolean }) => { api.calls.push({ key: n.key, on: n.on, lit: litKeys() }); },
}) }));
const { PianoKeys } = await import('./PianoKeys');
const { typingDown, typingUp, setTypingOn, releaseAll } = await import('../state/typingKeys');

const press = (code: string) => ({ code, key: '', preventDefault() {}, stopPropagation() {} }) as unknown as KeyboardEvent;
afterEach(() => { releaseAll(); cleanup(); api.calls = []; });

describe('the keyboard under an instrument', () => {
  it('reads what its owner gives it once per change, however many keys it has and notes are played', () => {
    const [root, setRoot] = createSignal(60);
    let reads = 0;
    const count = <T,>(v: T) => { reads++; return v; };
    render(() => <PianoKeys player={{ ch: 1 }} lo={count(21)} hi={count(108)} root={count(root())} range={count([30, 90] as const)} switches={count([{ key: 24, name: 'Soft', on: true }])} />);
    setTypingOn(true);
    reads = 0;
    // every owner looks its channel up in the project to answer: 88 keys asking on every note held up a chord by 100 ms a key
    for (const c of ['KeyZ', 'KeyC', 'KeyB']) typingDown(press(c), () => 1);
    for (const c of ['KeyZ', 'KeyC', 'KeyB']) typingUp(press(c));
    expect(reads).toBe(0);
    setRoot(62);
    expect(reads).toBeLessThan(20);
  });

  it('draws the keys of a chord, and only those, as they go down and up', () => {
    const { container } = render(() => <PianoKeys player={{ ch: 1 }} lo={48} hi={72} root={60} range={[50, 70]} />);
    const keys = [...container.querySelectorAll<HTMLElement>('.pkeys > div')];
    setTypingOn(true);
    const classes = () => keys.map(k => k.className), rest = classes();
    const chord = ['KeyZ', 'KeyC', 'KeyB'];
    chord.forEach(c => typingDown(press(c), () => 1));
    const now = classes();
    expect(now.filter((c, i) => c !== rest[i])).toHaveLength(3);
    expect(container.querySelectorAll('.on')).toHaveLength(3);
    expect(container.querySelector('.root')!.classList.contains('on')).toBe(true);
    chord.forEach(c => typingUp(press(c)));
    expect(classes()).toEqual(rest);
    // a MIDI keyboard lights it too
    api.midi!({ note: { key: 64, on: true } });
    expect(container.querySelectorAll('.on')).toHaveLength(1);
    api.midi!({ note: { key: 64, on: false } });
    expect(classes()).toEqual(rest);
  });

  it('the keyboard follows a root outside its range', () => {
    const [root, setRoot] = createSignal(60);
    const { container } = render(() => <PianoKeys player={{ ch: 1 }} lo={48} hi={72} root={root()} />);
    expect(container.querySelectorAll('.w')).toHaveLength(15);
    setRoot(84);
    expect(container.querySelectorAll('.w')).toHaveLength(22);
    expect(container.querySelector('.root .lbl')!.textContent).toBe('C6');
  });

  it('a note leaves before the keyboard is drawn, going down and coming up', () => {
    render(() => <PianoKeys player={{ ch: 1 }} lo={48} hi={72} root={60} />);
    setTypingOn(true);
    typingDown(press('KeyZ'), () => 1);
    typingUp(press('KeyZ'));
    expect(api.calls.map(c => [c.key, c.on, c.lit.length])).toEqual([[60, true, 0], [60, false, 1]]);
  });
});
