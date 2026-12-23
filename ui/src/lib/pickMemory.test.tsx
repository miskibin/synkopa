import { beforeEach, expect, it } from 'vitest';
import { settle } from '../test/settle';
import { pickMemory } from './pickMemory';

beforeEach(() => localStorage.clear());

it('unpins a plugin pinned under another of its formats, and pins under the first', async () => {
  localStorage.setItem('t.pins', '["clap:x","synth"]');
  const m = pickMemory('t');
  m.togglePin(['vst3:x', 'clap:x'], 'X');
  await settle();
  expect(m.pins()).toEqual(['synth']);
  m.togglePin(['vst3:x', 'clap:x'], 'X');
  await settle();
  expect(m.pins()).toEqual(['synth', 'vst3:x']);
  expect(pickMemory('t').pins()).toEqual(['synth', 'vst3:x']);
});
