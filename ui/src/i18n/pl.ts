import type { en } from './en';
import { pl as a } from './part-a';
import { pl as b } from './part-b';
import { pl as c } from './part-c';
import { pl as d } from './part-d';

export const pl: Record<keyof typeof en, string> = {
  'b.tr.info': 'Odsłuchaj końcówkę zaznaczenia. Po zatwierdzeniu klipy trafią na nową ścieżkę audio, a oryginały zostaną wyciszone.',
  'b.tr.invalid': 'Zaznacz niewyciszone klipy o łącznym zakresie od jednego uderzenia do dwóch minut.',
  'settings.language': 'Język',
  'settings.english': 'English',
  'settings.polish': 'Polski',
  'startup.failed': 'Synkopa: nie udało się uruchomić UI\n{error}',
  ...a, ...b, ...c, ...d,
};
