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
  'b.tr.tapeStop': 'Muzyka zwalnia do zera jak magnetofon, któremu odcięto prąd.',
  'b.tr.spinback': 'Płyta cofnięta ręką: krótkie hamowanie i szybkie przewinięcie.',
  'b.tr.stutter': 'Atak z początku powtarza się coraz szybciej, a bas stopniowo znika.',
  'b.tr.gate': 'Tnie dźwięk na impulsy, które dwukrotnie przyspieszają.',
  'b.tr.echoOut': 'Ostatnie nuty wpadają w punktowane echo, które wybrzmiewa w następnej części.',
  'b.tr.washOut': 'Fraza rozpływa się w dużej sali, która cichnie, gdy zaczyna się następna część.',
  'b.tr.reverseReverb': 'Narastanie z pierwszego akordu następnej części, puszczone od tyłu.',
  'b.tr.filterSweep': 'Filtr górnoprzepustowy wznosi się przez frazę, a bas wraca na raz.',
  'b.tr.riser': 'Szum otwiera się wokół najmocniejszej nuty następnej części, trzymanej jako nuta stała.',
  'b.tr.cymbalSwell': 'Tremolo na talerzu osiąga szczyt na raz i wybrzmiewa dalej.',
  'b.tr.dropOut': 'Wszystko milknie na oddech, a następna część wchodzi ze stopą i crashem.',
  'b.tr.drumFill': 'Perkusista przejmuje ostatnie uderzenia i ląduje na raz. Twoja stopa gra dalej.',
  'b.tr.info': 'Odsłuch obejmuje też powrót do utworu. Zatwierdzenie tworzy ścieżkę audio i wycisza oryginały.',
  'b.tr.invalid': 'Zaznacz niewyciszone klipy o łącznym zakresie od jednego uderzenia do dwóch minut.',
  'settings.language': 'Język',
  'settings.english': 'English',
  'settings.polish': 'Polski',
  'startup.failed': 'Synkopa: nie udało się uruchomić UI\n{error}',
  ...a, ...b, ...c, ...d,
};
