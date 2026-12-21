# Synkopa website

Run `npm ci`, then `npm run dev` or `npm run build`. Pages overlays the build on the rest of `site/` to supply the docs, blog and comparison page.

- `index.html` and `src/studio/` implement the interactive homepage. Keep the photo, SVG masks and hotspot coordinates in the same 1672 × 941 coordinate system. Media in `public/studio/` loads on demand. The waveform peaks in `waves.js` describe the four bundled loops.
- `src/studio/motion.js` moves the speakers: a steady pulse while hovering, real hits while a sample plays. The other gear motion is CSS keyed on `data-focus`.
- `src/installer.js` picks the direct download.

When updating the homepage numbers, count visible entries in the engine's factory library, sounds in `ui/src/data/nebula.json`, and presets in the UI FX catalog. The effect picker groups FET under Compressor. The six instruments include the sampler. Downloadable packs come from `assets-manifest.json` and are separate from the bundled library.
