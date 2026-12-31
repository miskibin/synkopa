# Synkopa Guitar's tables

**`touch.bin`**, the sounds of the hands, from "Lágrima" (Tárrega) on
[Mark Bodino – Classical Guitar Works](https://archive.org/details/jamendo-170782), CC BY 3.0. Take the first 22.3 s
as `lagrima.wav`; `lagrima.csv` says where its notes are.

```sh
pip install numpy scipy soundfile
python touch.py lagrima.wav lagrima.csv ../../crates/instruments/src/guitar/touch.bin
```

**`travel.bin`**, skin on the strings while the hand slides, from the same album's "Romance" and "Lágrima" (the same
22.3 s), as 48 kHz 16-bit stereo `refs/romance.wav` and `refs/ref_lag.wav` in the checkout's root: `node
scripts/guitar-fit/travel.mjs`.

**`g0.bin`, `g16.bin`**, two boxes, from `qualified_selected_impulses.mat` of
[Robert Mores' archive of classical guitars](https://zenodo.org/records/4604577), CC BY 4.0 (rows 0 and 16). Put it in
`refs/mores_ir/` and see the first lines of `fit.mjs` and `box33.mjs` (Node, no packages).

**`body.bin`**, the third box, was fitted to the Raimundo 118 of the
[University of Iowa Musical Instrument Samples](https://theremin.music.uiowa.edu/MISguitar.html) and then voiced by
hand and ear against the recording above. No script reproduces it exactly.
