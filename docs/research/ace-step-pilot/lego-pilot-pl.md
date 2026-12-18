# Loop Sketchpad — pilotaż na SFGPU, 4 grudnia 2026

**Decyzja produktowa. Zebrać sesje z basem i klawiszami od producentów.** Powstał badawczy adapter, który można uruchomić w przypiętym ace-synth. Pierwsze próbki Pulse zostały przez Michała ocenione negatywnie w całości, łącznie z perkusją, akordami i melodią. To ocena całego odsłuchu. Nie oddano ludzkiego głosu na zaszyfrowane modele ani na nowy checkpoint. Głosów automatycznych nie użyto do optymalizacji wag.

## Co odtworzyć

| Plik | Zawartość |
|---|---|
| studio/dark-trap/reference-AB.mp3 | Lokalna sesja WAVE z osobnymi stemami. Kolejno oryginalna 808 w aranżu, podkład bez 808, dwukrotne A, dwukrotne B i oba suche stemy. Każda sekcja trwa 7,111 s. Klucz w studio/dark-trap/key.json. |
| checkpoint-blind/Fupi-reference-AB.mp3 | Taki sam układ na Glitch Stairs, sekcje po 9,6 s. To backend Python. |
| native-blind/01.mp3 i 02.mp3 | Glitch Stairs na natywnym CPU. Trzy losowania na zestaw. W każdym zaczyna podkład, dalej miks A×2, miks B×2, A solo i B solo. Pierwszy plik porównuje Base z adapterem, drugi adapter z Turbo. Klucz w native-key.json. |
| Michal-10-MP3.zip | Dziesięć krótszych porównań z próbami kontrolnymi, bez nazw modeli i bez klucza. Osobno Michal-klucz.json. Bezstratne odpowiedniki w Michal. |
| adapters/step-0050 | PEFT dla Base. SHA256 adapter_model.safetensors wynosi d7b1f3398f82b6635ed4eb3496a85acea95789440061148f8931faef76c68ec7. Komenda powtórzenia w ODTWORZENIE.md. |
| audio/copper-step-120/bass oraz audio/glass-orbit-120/keyboard | Pierwsze A/B/C. backing.wav to podkład. turbo/loop.wav pochodzi z oryginalnego workera aplikacji. backing/loop.wav i swap/loop.wav to osobne partie z natywnego LEGO. W montażach porównano je również na tym samym podkładzie. Pełne WAV są w turbo/source.wav i odpowiednich katalogach z request0.wav. |
| train.jsonl, manifest.jsonl, manifest-fupi.jsonl, fingerprints.json | Manifest treningowy, pary deweloperskie i kontrola duplikatów. Dla par treningowych korzeniem ścieżek jest katalog eksperymentu na SFGPU. |
| HISTORIA.md, PRAWA.md, ODTWORZENIE.md | Poprzedni eksperyment GuitarSet, pochodzenie nagrań, odtworzenie i wznowienie. |

## Czas w realnym torze CPU

Windows, Intel Core i5-12400F, 6 rdzeni / 12 procesorów logicznych, ggml z 6 wątkami. Cztery takty przy 120 BPM. Każdy take uruchamia nowy proces i ładuje modele, jak w badanej wtyczce. Cache systemu plików był rozgrzany. Pomiary obejmują proces, generację, zapis WAV i wybór okna. Interakcja z GUI i ręczny odsłuch są poza czasem. Dla adaptera użyto tej samej funkcji obróbki w osobnym narzędziu CLI.

| Model | Pierwszy odsłuch | Drugi render | Trzeci render | Wszystkie trzy | Najwyższy obserwowany working set procesów |
|---|---:|---:|---:|---:|---:|
| Turbo Q4_K_M, 8 kroków | 21,28 s | 21,11 s | 20,78 s | 63,17 s | 1,71 GiB |
| Base LEGO Q4_K_M + LoRA 50, 50 kroków | 83,14 s | 82,70 s | 83,14 s | 248,98 s | 1,87 GiB |

Pierwszy odsłuch kosztował dodatkowe 61,86 s, prawie 3,91× czasu Turbo. Limit +25% wynosił 26,60 s. Osobny render identycznego Base bez adaptera zajął 69,81 s. W przebiegu z pierwszym adapterem scalanie kosztowało 13,75 s przy każdym uruchomieniu. cpu-bench/timings.jsonl zawiera polecenia, czasy i pomiary pamięci. Robocza instalacja Turbo pobiera 2 567 276 160 bajtów wag. Do istniejącej instalacji dodatkowy Base wymaga 1 445 710 208 bajtów, adapter kolejnych 44 089 608 bajtów plus mały JSON. Niezależny runtime na CPU SFGPU raportował 16 wątków. Jego czasów nie mieszano z wynikami i5.

## Czy model słucha

Kontrola na Copper Step nie rozróżniała dostatecznie podkładów przy użyciu oryginalnego basu. Neon wybrał ten sam bas po obu stronach zamiany groove’u. Na Glass Orbit zmiana kolejności taktów zmieniła wyjście, ale oba odsłuchy otrzymały remis. Z tego powodu przeprowadzono dodatkowy test na prawdziwej linii Fupi i dwóch samodzielnie zaaranżowanych stopach.

W tej próbie uderzenia stopy A pochodzą z ataków referencyjnego basu. B przesuwa akcenty o ósemkę. Przy kontroli referencyjnej F1 zgodności ataków w oknie ±50 ms wynosi 1,00 na właściwym podkładzie i 0,364 na drugim, w obu kierunkach. Na natywnym adapterze partia z podkładu A uzyskała 0,356 względem A i 0,324 względem B. Partia z podkładu B nadal lepiej trafiała w A (0,366) niż w B (0,250). Base miał ten sam problem. To diagnoza zadania podwajania stopy, a nie ogólny miernik muzykalności. Neon dał remis nawet obu porównaniom referencyjnym. Źródła w groove-onsets.txt, counterfactual i reference-judgments.

**Istotna cecha wtyczki.** Znacznik początku wybrany na podstawie transjentów instrumentu może odsunąć już zsynchronizowaną frazę od oryginalnej osi DAW. Dla pierwszego Rhodesa wybrał 1,625 s, a dla pierwszego Fupi z adapterem 2,195 s. Zachowano oryginalną obróbkę we wszystkich głównych A/B. Osobny Fupi-crop.mp3 porównuje dwa okna z jednego surowego pliku, A według aplikacji, B od próbki zero. Neon dał remis i odrzucił oba. Nie dowodzi to, że wybór okna był przyczyną negatywnej oceny Michała.

**Izolacja i barwa.** Na dwóch podstawowych parach Python wysoka część suchego renderu nie wykazała silnej korelacji próbka po próbce z podkładem (wartości bezwzględne poniżej 0,007). Rozpoznawalny akcent w podkładzie miał około −13,3 dBFS wysokiego pasma. W solówkach w tym samym czasie pomiary wynosiły od −52,9 do −35,9 dBFS. Późny akcent na basie wypadł w 99,8 percentylu energii wysokiego pasma solówki. Nie rozstrzyga to, czy model odtworzył bęben czy zagrał własny atak. Brak certyfikowanej izolacji. W odsłuchu natywnym Fupi sędzia opisał adapter jako rezonujący syntezator o słabym dole, a część odpowiedzi Turbo jako partię przypominającą pianino elektryczne. Nie odejmowano podkładu od wygenerowanego miksu.

## Co wniósł trening

Dziesięć czterotaktowych par, dziewięć projektów BabySlakh, pięć basowych i pięć klawiszowych, 94,30 s rozłącznych okien. Podkład jest sumą wszystkich pozostałych stemów. Żaden projekt użyty do odsłuchu nie występuje w treningu. Dla 16-kHz źródeł ograniczona jest ocena barwy. MIDI w jednym z plików miało zdarzenia tempa poza ścieżką zero; tempo w manifeście pochodzi z obliczonych downbeatów. Dokładna liczba autorów źródłowych MIDI i kompletność wykrycia współdzielonych sampli pozostają nieustalone.

W zwykłym trainerze upstream preprocess.py wiersz 252 podstawia None jako context_src dla LoRA, a latent celu dla LoKr. Pilotaż przechwytuje rzeczywiste argumenty wywołania dekodera z przygotowanego zadania LEGO. Podczas pierwszej próby kodowanie źródła wprowadzało losowość także przy stałym seedzie samej dyfuzji. Po ustawieniu RNG przed kodowaniem zmiana samego celu zachowuje kontekst dokładnie. Osobny cache, log i test realnego forwardu opisano w ODTWORZENIE.md. Pierwsze porównania rozwojowe w python-blind powstały przed tą poprawką. Panel checkpoint-blind powtarza seed przed całym kodowaniem dla obu modeli.

Błąd na ustalonym szumie dla zbioru uczącego spadł z 0,7420 do 0,3170 po 50 aktualizacjach. BF16, rank 16, alpha 32, LR 1e-4, microbatch 1, efektywny batch 8. 50 aktualizacji z krótkimi kontrolami zajęło 37,80 s (1,32 aktualizacji/s), peak alokacji PyTorch 7,09 GiB. Naiwna ekstrapolacja do 4 GPU-godzin to około 19 tys. aktualizacji przed kosztem regularnych odsłuchów. Wykonano wyłącznie małą próbę nadmiernego dopasowania. Predykcja czasu nie była uzasadnieniem dłuższego treningu.

Natywny loader zastosował 192 pary tensorów, pominął zero. Ten sam seed na CPU dał identyczne SHA po powtórzeniu gołego Base. Adapter w skali 0 pozostawił niewielką różnicę względem Base (RMS 0,00387), zgodną z ponowną kwantyzacją w implementacji adapter-merge.h. Skala 1 pierwszego checkpointu różniła się od skali 0 o RMS 0,00253. Dla kroku 50 różnica względem Base wynosiła 0,01179 w natywnym runtime i 0,04304 w Pythonie, na tym samym zadaniu basowym. Udział mocy poniżej 150 Hz wzrósł w obu backendach, w Pythonie z 1,01% do 6,45%, w natywnym tylko z 0,171% do 0,173%. RMS całego pliku zmienił się w przeciwnych kierunkach. Jedna próbka nie pozwala oddzielić wpływu kwantyzacji od różnic implementacji, początkowego szumu i VAE.

Round-trip VAE pierwszej pary badawczej dał SNR 16,35 dB, 575 928 próbek wejściowych i 574 080 wyjściowych. WAV wejścia i wyjścia są w audio/roundtrip*. Najbliższe okno badawcze dla sześciu walidacyjnych renderów znalazło się w basie Track00002, od 0,0 s, wobec basu z seeda 484 od 4,608 s. Wynik podobieństwa konturu widma 0,746 przy oknie 2,048 s. nearest.wav zawiera porównanie. Sam fingerprint nie rozstrzyga kopiowania.

## Kontrakt, awarie i presety

Wtyczka przyjmuje 1–8 taktów stałego 4/4, 30–300 BPM, stereo 48 kHz. W natywnym pilocie zachowano pełne 10 lub 12 s i wynik wycięcia, 384 000 lub 460 800 próbek na cztery takty. Główna seria natywna A/B/C wraz z próbą opisów dała 0/8 technicznie nieużywalnych pierwszych renderów i 0 ponowień. Sześć mierzonych renderów do benchmarku również zakończyło się poprawnie. To kontrola ciszy/DC i długości. Jakość aranżu ma odrębną ocenę. Trzy testy regresji workera przeszły. Historyczny PR raportował 2/15 błędnych pierwszych seedów i poprawne wyniki po retry. Pięć historycznych aranży miało 86, 104, 124, 142 i 164 BPM; nie odtworzono ich plików. Obecne nagrania stanowią nowy zestaw odniesienia.

Model generował różne sygnały dla trzech seedów. Na Fupi korelacje surowych wartości próbek po obróbce wyniosły od 0,002 do 0,005 dla Base i adaptera oraz od −0,019 do 0,021 dla Turbo. To nie jest pomiar różnorodności muzycznej. Liczby próbek, skoki na złączeniu, DC i szczyty zapisano w diversity.json.

Żądanie produkcyjnego workera odrzuca pełny pusty prompt. W badaniu pole tekstowe użytkownika było opcjonalne dzięki dopisaniu nazwy wybranego instrumentu do opisu. Bas elektryczny i Rhodes przeszły render ze samą nazwą; próba opisów użyła identycznego podkładu i seeda. Dla natywnego krótkiego/rzadkiego opisu aktywna część wyniosła 49,6%, dla długiego 54,5%, przy progu −20 dB względem szczytu obwiedni. Detektor naliczył odpowiednio 52 i 63 ataki, więc potwierdzenia specyficznej kontroli artykulacji brakuje. W Pythonie aktywność wyniosła 51,2% i 52,0%, a odsłuch Neon zakończył się remisem. Te pomiary dotyczą badawczego CLI; nie wdrażano nowego interfejsu.

| Preset lub kontrola | Materiał i stan |
|---|---|
| Sub, pianino, organy | Pojedyncze rzeczywiste rendery pod additional/preset-*. Bez oceny producenta. |
| Własne… | Przekazano „detuned hollow electric keys” przez ścieżkę keyboard. Jest plik WAV. Brak ogólnego testu arbitralnych instrumentów. |
| Gitara i pluck | Dwa rendery kontrolne, bez treningu na tych rolach. |

## Zakres decyzji

Trzy publiczne projekty, dwóch twórców źródłowych materiału odsłuchowego (StudioSphere Pulse i Fupi), jedna lokalna sesja użyta wyłącznie rozwojowo. Brakuje niezależnego panelu 40 projektów, ludzkiego głosu na checkpointy i próby wstawienia do aranżu na 10 świeżych bitach. Pierwszy odsłuch użytkownika dotyczył kompletnego przykładu. Udziału udanych wstawek 6/10 oraz progu wdrożeniowego nie można wyliczyć z tych głosów.

Następny materiał powinien obejmować oryginalne sesje kilku producentów, po dwa rzeczywiście zagrane basy albo partie klawiszy do dwóch groove’ów przy stałym BPM i tonacji. Należy zachować wspólną oś, MIDI gdy jest dostępne i zgodę obejmującą zastosowanie. Dwanaście podkładów do takich dogrywek i specyfikacja są gotowe w dogrywki/. Najpierw producent powinien zaakceptować jakość samych podkładów. Dalsza ocena generatora na materiale, którego producent nie użyłby nawet w wersji oryginalnej, ma ograniczoną wartość.

## Wynik ślepego panelu i kontrola rytmu

Gemini Neon oceniał trzy projekty dwóch twórców, po trzy seedy na projekt i jeden głos po przesłuchaniu zestawów. Wyniki w kolejności wygrane / remisy / przegrane adaptera:

| Porównanie | Wynik | Ocena |
|---|---:|---|
| Python, adapter wobec Base | 3 / 0 / 0 | Dwa projekty basowe i jeden klawiszowy |
| Natywny adapter wobec Base | 0 / 3 / 0 | We wszystkich trzech przypadkach sędzia odrzucił oba zestawy do aranżu |
| Natywny adapter wobec Turbo | 0 / 0 / 3 | Sędzia wybrał Turbo trzykrotnie, do aranżu przyjąłby dwa zestawy |

Przy remisie liczonym za pół punktu wyniki wynoszą 100%, 50% i 0%. Resampling projektów i grup twórców zwraca odpowiednio przedziały 95% [100,100], [50,50] i [0,0] procent, ponieważ wewnątrz każdego porównania wszystkie głosy są identyczne. Tak mały panel nie określa precyzji wyniku u nowych producentów. Szczegóły głosów w votes.json.

W obu wariantach próby z przerwami referencyjny bas miał 100% energii w aktywnych taktach. Dla natywnego adaptera wynik to 51,35% oraz 50,80%, dla Base 51,48% oraz 50,79%. Po zmianie podkładu zmienia się audio (korelacja ok. 0,36), lecz bas nadal gra przez pauzy. W próbie przesuniętej stopy na Glitch Stairs zgodność ataków oryginalnego basu z właściwym i zamienionym podkładem wyniosła odpowiednio F1 1,000 i 0,364. Bas wygenerowany dla wariantu B lepiej zgadzał się z A (0,366) niż z B (0,250). Wyniki są w stop-control/comparison.json i materiałach kontrolnych. Gemini zaliczył trzy z czterech kontroli: wykrył identyczne wersje, rozstrojenie i domieszkę perkusji, przy przesunięciu o ósemkę dał remis. Ocena rytmu przez sędziego ma więc ograniczoną czułość.
