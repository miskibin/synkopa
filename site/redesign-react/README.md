# Synkopa website

Run `npm ci`, then `npm run dev` or `npm run build`. Pages overlays the build on the rest of `site/` to supply the docs, blog and comparison page.

- `index.html` and `src/studio/` implement the interactive homepage. Keep the photo, SVG masks and hotspot coordinates in the same 1672 × 941 coordinate system. Media in `public/studio/` loads on demand.
- `src/studio/motion.js` moves the speakers: a steady pulse while hovering, real hits while a sample plays. The other gear motion is CSS keyed on `data-focus`.
- `src/studio/sheets.js` runs the sheet music on the desk. `public/studio/score.svg` and `tab.svg` come from the app's own engraver: `score/march.mjs` holds the notes, `score/notation.json` is the engine's `staff_view` reply for them (key A minor, so D♯ is not written as E♭; the tab takes `melody` an octave lower), and `node score/render.mjs` draws the pages. `march.mp3` is the same notes on the Grand Piano with the Concert Hall reverb: `node score/ops.mjs > ops.json`, then `synkopa -p march.synkopa apply --file ops.json` and `render --pattern 9002 --tail 2.5`, brought to about -15 LUFS. Its tempo is `BPM` in `march.mjs` and `sheets.js`.
- `src/installer.js` picks the direct download.
- The header's GitHub count reads the latest daily public snapshot from the `stats` branch. If it is unavailable the Star link still works without a count. Run `npm run build && node tests/star-header.mjs` to test the header with the UI's Playwright installation.

When updating the homepage numbers, count visible entries in the engine's factory library, sounds in `ui/src/data/nebula.json`, and presets in the UI FX catalog. The effect picker groups FET under Compressor. The seven instruments include the sampler. Downloadable packs come from `assets-manifest.json` and are separate from the bundled library.


## Listening demos

The Synkopa Piano at the top plays Chopin's Nocturne in C-sharp minor, op. posth., from a MIDI performance in the [MAESTRO dataset](https://magenta.tensorflow.org/datasets/maestro) v3 (0:18 to 1:05), [CC BY-NC-SA 4.0](https://creativecommons.org/licenses/by-nc-sa/4.0/); keep the credit under the player. `nocturne.mp3` is the engine's `piano_render` example with default settings and a constant gain, no other processing. `nocturne.strings` is the same run's `motion=` output at 20 frames a second: held keys in the top bit of the halved struck levels, transposed to one row per string, differences between frames, zlib. `src/studio/piano.js` draws it with the app's own `ui/src/lib/grandPiano.ts`.

`public/studio/prelude.mid` is a performance of the opening eleven bars of J. S. Bach’s Prelude in C major, BWV 846, from the public-domain [Franz Kroll edition, Leipzig, 1866, Bach-Gesellschaft XIV, p. 1](https://imslp.org/wiki/Special:ReverseLookup/2206). The timing and velocities are specific to this demo. `src/studio/prelude.svg` plots the MIDI note onsets, lengths and pitches over 34 seconds.

The instrument demo opens with Concert Harp and ensemble. The three `prelude-ensemble-*.mp3` takes share a new accompaniment timed to the lead’s rubato. Their matching type 1 MIDI files contain the lead, Solo Cello, three String Section parts, Flute and Clarinet on separate channels. The celesta lead is transposed up an octave in its ensemble MIDI. The solo selector uses the original source MIDI for all three leads.

Each part was rendered in Synkopa. The ensemble mix adds gain rides, EQ, stereo placement and a shared generated room response offline. For the final pass, the time-aligned solo renders bring the lead up by 0.9–1.45 dB relative to the backing. The backing has a broad 1.7 dB cut at 305 Hz and slightly reduced tails. The MIDI contains notes and velocities. It does not include that mix. Solo Cello uses [Karoryfer × bigcat cello](https://github.com/sfzinstruments/karoryfer-bigcat.cello) by Karoryfer Samples and bigcat instruments, played by Kamila Borowiak (CC0). String Section, Flute and Clarinet use the same CC0 VSCO 2 library as Concert Harp.

The MP3s use Synkopa’s offline renderer at 48 kHz, 88 BPM, 47 beats plus tail. Use the factory instrument settings (`KeysState::preset`) in the engine's `keys_midi` example. The celesta sounds an octave up. For the effects, use the same Grand Piano through one master insert with the factory preset index below (zero-based). Trim to 34 s, fade the end from 31.5 s, and match levels around −16.5 LUFS while leaving peak headroom.

- Grand Piano, Bloom (0), Patina (4) and Half-Speed (0) use [Salamander Grand Piano V3](https://github.com/sfzinstruments/SalamanderGrandPiano) by Alexander Holm, [CC BY 3.0](https://creativecommons.org/licenses/by/3.0/).
- Concert Harp uses [VSCO 2 Community Edition](https://github.com/sgossner/VSCO-2-CE) by Versilian Studios, CC0.
- Celesta uses [Celeste Samples](https://freesound.org/people/stamperadam/packs/6166/) by stamperadam, CC0.

Run `npm run build && node tests/audition.mjs` from this directory with the UI dependencies and Playwright Chromium installed to check playback, instrument switching and retry.

## Downloads

In GoatCounter, filter events by `download` for header and footer clicks on the homepage. `download-docs` tracks the docs header, `download-packages` opens GitHub releases from the dialog, and `download-support` opens the contribution page. These are clicks. They do not confirm an install or payment. Blocked analytics can undercount them.

Run `npm run build && node tests/download.mjs` with the UI Playwright dependencies installed. The test intercepts all external requests.
