# Synkopa Piano's table

Makes `crates/instruments/src/piano/table.bin` from the
[Salamander Grand Piano V3](https://github.com/sfzinstruments/SalamanderGrandPiano) (Alexander Holm, CC-BY-3.0):

1. Put its layers 4, 9 and 14 (`C4v9.flac`, …) into `sal/` here.
2. `pip install numpy scipy soundfile`
3. `python fit.py`: finds every string's damped modes, into `fit.pkl` (a few minutes on all cores).
4. `python refit.py fit2.pkl`: fits every partial again by its own envelope, tail included, so held notes ring as long as the recorded ones (about ten minutes on eight cores).
5. `python export.py ../../crates/instruments/src/piano/table.bin`: evens the keyboard out, voices it and writes the table.
