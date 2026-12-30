import { en as a } from './part-a';
import { en as b } from './part-b';
import { en as c } from './part-c';
import { en as d } from './part-d';

const base = {
  'b.var.from': 'Follow',
  'b.var.to': 'Play on',
  'b.var.context': 'Using the surrounding harmony.',
  'b.var.info': 'Apply adds an editable pattern on a new track.',
  'b.tr.tapeStop': 'The music slows to a halt like a tape machine losing power.',
  'b.tr.spinback': 'A hand spins the record back: a short brake and a fast rewind.',
  'b.tr.stutter': 'The attack at the start repeats faster and faster while the low end drains away.',
  'b.tr.gate': 'Chops the sound into pulses that speed up twice.',
  'b.tr.echoOut': 'The last notes go into a dotted echo that answers over the next section.',
  'b.tr.washOut': 'The phrase dissolves into a large hall that clears as the next section starts.',
  'b.tr.reverseReverb': 'A swell made from the first chord of the next section, played backwards.',
  'b.tr.filterSweep': 'A high-pass climbs through the phrase, so the downbeat brings the bass back.',
  'b.tr.riser': 'Air opens up around the strongest note of the next section, held as a pedal.',
  'b.tr.cymbalSwell': 'A rolled cymbal peaks on the downbeat and rings on.',
  'b.tr.dropOut': 'Everything stops for a breath, then the next section hits with a kick and crash.',
  'b.tr.drumFill': 'A drummer takes over the last beats and lands on the downbeat. Your kick plays on.',
  'b.tr.info': 'Preview includes the return. Apply prints the selection to a new track and mutes the originals.',
  'b.tr.invalid': 'Select unmuted clips spanning at least one beat and at most two minutes.',
  'settings.language': 'Language',
  'settings.english': 'English',
  'settings.polish': 'Polski',
  'startup.failed': 'Synkopa: failed to start UI\n{error}',
} as const;

export const en = { ...base, ...a, ...b, ...c, ...d } as const;
