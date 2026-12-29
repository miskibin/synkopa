import { en as a } from './part-a';
import { en as b } from './part-b';
import { en as c } from './part-c';
import { en as d } from './part-d';

const base = {
  'b.tr.info': 'Preview the end of the selection. Apply renders the selected clips to a new track and mutes the originals.',
  'b.tr.invalid': 'Select unmuted clips spanning at least one beat and at most two minutes.',
  'settings.language': 'Language',
  'settings.english': 'English',
  'settings.polish': 'Polski',
  'startup.failed': 'Synkopa: failed to start UI\n{error}',
} as const;

export const en = { ...base, ...a, ...b, ...c, ...d } as const;
