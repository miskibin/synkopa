import type { en } from './en';
import { pl as a } from './part-a';
import { pl as b } from './part-b';
import { pl as c } from './part-c';
import { pl as d } from './part-d';

export const pl: Record<keyof typeof en, string> = {
  'b.var.from': 'Motyw',
  'b.var.to': 'Zagraj na',
  'b.var.context': 'Uwzględniam harmonię pozostałych ścieżek.',
  'b.var.info': 'Po zatwierdzeniu nowy pattern trafi na osobną ścieżkę.',
  'b.tr.info': 'Odsłuch obejmuje też powrót do utworu. Zatwierdzenie tworzy ścieżkę audio i wycisza oryginały.',
  'b.tr.invalid': 'Zaznacz niewyciszone klipy o łącznym zakresie od jednego uderzenia do dwóch minut.',
  'settings.language': 'Język',
  'settings.english': 'English',
  'settings.polish': 'Polski',
  'startup.failed': 'Synkopa: nie udało się uruchomić UI\n{error}',
  ...a, ...b, ...c, ...d,
};
