# Synkopa website

Run `npm ci`, then `npm run dev` or `npm run build`. Pages overlays the build on the rest of `site/` to supply the docs, blog and comparison page.

- `index.html` and `src/studio/` implement the interactive homepage. Keep the photo, SVG masks and hotspot coordinates in the same 1672 × 941 coordinate system. Media in `public/studio/` loads on demand.
- `src/studio/motion.js` moves the speakers: a steady pulse while hovering, real hits while a sample plays. The other gear motion is CSS keyed on `data-focus`.
- `src/studio/sheets.js` runs the sheet music on the desk. `public/studio/score.svg` and `tab.svg` come from the app's own engraver: `score/march.mjs` holds the notes, `score/notation.json` is the engine's `staff_view` reply for them (key A minor, so D♯ is not written as E♭; the tab takes `melody` an octave lower), and `node score/render.mjs` draws the pages. `march.mp3` is the same notes on the Grand Piano with the Concert Hall reverb: `node score/ops.mjs > ops.json`, then `synkopa -p march.synkopa apply --file ops.json` and `render --pattern 9002 --tail 2.5`, brought to about -15 LUFS. Its tempo is `BPM` in `march.mjs` and `sheets.js`.
- `src/installer.js` picks the direct download.
- The header's GitHub count reads the latest daily public snapshot from the `stats` branch. If it is unavailable the Star link still works without a count. Run `npm run build && node tests/star-header.mjs` to test the header with the UI's Playwright installation.

When updating the homepage numbers, count visible entries in the engine's factory library, sounds in `ui/src/data/nebula.json`, and presets in the UI FX catalog. The effect picker groups FET under Compressor. The eight instruments include the sampler. Downloadable packs come from `assets-manifest.json` and are separate from the bundled library.


## Listening demos

"Luna" in "The next generation of instruments" is written for this project. The piano and the voices are the engine's own renders (`piano_render`, `choir_render`), balanced, equalised and limited offline to about −16 LUFS. `luna.strings` is the piano's `motion=` output and `luna.singers` the choir's `cast=` output of the same renders, at 20 frames a second. Strings: pedal, then for each string the halved struck level with held keys in the top bit, then the ringing along. Singers: level (0–24) and mouth (0–12) for 16 singers a part, the soprano and the baritone. Both are transposed to one row per byte, differences between frames, zlib. `src/studio/luna.js` draws them with the app's own `ui/src/lib/grandPiano.ts` and the places from `ui/src/lib/choir.ts`.

The effects are heard on a performance of the opening eleven bars of J. S. Bach’s Prelude in C major, BWV 846, from the public-domain [Franz Kroll edition, Leipzig, 1866, Bach-Gesellschaft XIV, p. 1](https://imslp.org/wiki/Special:ReverseLookup/2206). The timing and velocities are specific to this demo. `src/studio/prelude.svg` plots the MIDI note onsets, lengths and pitches over 34 seconds.

The MP3s use Synkopa’s offline renderer at 48 kHz, 88 BPM, 47 beats plus tail. Use the factory instrument settings (`KeysState::preset`) in the engine's `keys_midi` example. For the effects, use the same Grand Piano through one master insert with the factory preset index below (zero-based). Trim to 34 s, fade the end from 31.5 s, and match levels around −16.5 LUFS while leaving peak headroom.

- Grand Piano, Bloom (0), Patina (4) and Half-Speed (0) use [Salamander Grand Piano V3](https://github.com/sfzinstruments/SalamanderGrandPiano) by Alexander Holm, [CC BY 3.0](https://creativecommons.org/licenses/by/3.0/).

Run `npm run build && node tests/audition.mjs` from this directory with the UI dependencies and Playwright Chromium installed to check playback, instrument switching and retry.

## Downloads

In GoatCounter, filter events by `download` for header and footer clicks on the homepage. `download-docs` tracks the docs header, `download-packages` opens GitHub releases from the dialog, and `download-support` opens the contribution page. These are clicks. They do not confirm an install or payment. Blocked analytics can undercount them.

Run `npm run build && node tests/download.mjs` with the UI Playwright dependencies installed. The test intercepts all external requests.
