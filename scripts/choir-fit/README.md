# Synkopa Choir's table

Makes `crates/instruments/src/choir/table.bin` from [VocalSet](https://zenodo.org/records/1442513) (Wilkins,
Seetharaman, Wahl, Pardo; CC BY 4.0):

1. Put its recordings of the vowels a, e, i, o, u (long tones, scales and arpeggios) as `.wav` into `vocalset/`
   here, each named by its path in the archive with `__` for `/` (`FULL__female1__arpeggios__straight__f1_arpeggios_straight_a.wav`).
2. `pip install numpy soundfile praat-parselmouth`
3. `python measure.py`: the level of every harmonic and of the air between them, into `an/`.
4. `python fit.py ../../crates/instruments/src/choir/table.bin`: one smooth curve per singer, vowel, register and
   loudness, and the table.
