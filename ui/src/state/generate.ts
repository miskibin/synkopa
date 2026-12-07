import { createStore } from '../lib/reactive';

/** The one Generate dialog: a new loop from a prompt, or a variation take of an audio clip. */
export type GenerateMode = 'loop' | 'variation';
const [view, set] = createStore<{ open: boolean; mode: GenerateMode }>({ open: false, mode: 'loop' });
export const generateView = view;
export function openGenerate(mode: GenerateMode) { set({ open: true, mode }); }
export function setGenerateMode(mode: GenerateMode) { set('mode', mode); }
export function closeGenerate() { set('open', false); }
