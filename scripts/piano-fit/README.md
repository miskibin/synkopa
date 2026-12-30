# Synkopa Piano's table

Makes `crates/engine/src/piano/table.bin` from the
[Salamander Grand Piano V3](https://github.com/sfzinstruments/SalamanderGrandPiano) (Alexander Holm, CC-BY-3.0):

1. Put its layers 4, 9 and 14 (`C4v9.flac`, …) into `sal/` here.
2. `pip install numpy scipy soundfile`
3. `python fit.py`: finds every string's damped modes, into `fit.pkl` (a few minutes on all cores).
4. `python export.py ../../crates/engine/src/piano/table.bin`: evens the keyboard out, voices it and writes the table.
