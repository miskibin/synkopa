import { en as a } from './part-a';
import { en as b } from './part-b';
import { en as c } from './part-c';
import { en as d } from './part-d';

const base = {
  'b.var.from': 'Follow',
  'b.var.to': 'Play on',
  'b.var.context': 'Using the surrounding harmony.',
  'b.var.info': 'Apply adds an editable pattern on a new track.',
  'b.tr.info': 'Preview includes the return. Apply prints the selection to a new track and mutes the originals.',
  'b.tr.invalid': 'Select unmuted clips spanning at least one beat and at most two minutes.',
  'settings.language': 'Language',
  'settings.english': 'English',
  'settings.polish': 'Polski',
  'startup.failed': 'Synkopa: failed to start UI\n{error}',
} as const;

export const en = { ...base, ...a, ...b, ...c, ...d } as const;
