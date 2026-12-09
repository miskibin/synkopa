# Shorts video prototype

A throwaway prototype of vertical (1080×1920) music-video templates for YouTube Shorts,
TikTok and Reels. It is the visual spec for replacing the spectrum/oscilloscope look of
`crates/video`. It is not shipped. The production renderer will live in `crates/video`
(tiny-skia, shared by the GUI and `synkopa render --video`).

Every frame is a pure function of (template, frame, project data). Nothing is guessed from
the mix. The templates read:

- each stem's loudness and onsets, one stem per mixer insert (`Engine::render_stem`);
- the arrangement: tracks, clips, patterns and notes;
- tempo and key;
- section names and lyrics from the Notebook. A `[Header]` line starts a section, and each
  other line is one bar.

## Templates

| name | what it shows |
| --- | --- |
| `splitTop` | A Synkopa window on the upper half. The camera cuts on bar lines between the Playlist (follows the playhead), the Channel rack (steps light on the current step) and the Piano roll. A hook band sits on top, and cover art plus the lyric line sit below. |
| `playlist` | A simplified Playlist with 7 thick lanes. Clips light while they sound, and notes under the playhead flash. It also shows a section label with a countdown and a song minimap. |
| `object` | An illustration drawn as parts. The kick punches it, the 808 sways it, each bell or lead note emits a ring and the hats drive the motion ticks. Stem meters and a scrolling waveform sit below. |
| `cover` | Cover art with a slow zoom and pan that reframes at every section. Notebook lyrics are revealed across each bar, with a waveform and stem tabs below. |
| `notes` | Pitched notes fall onto a keyboard. The scale is tinted, keys flash on the kick and the notes sounding now are named. |

## Run

```sh
cargo run -p wave-engine --example shorts_data --release -- <data_dir>
node scripts/shorts-prototype/render.mjs <data_dir> stills splitTop,playlist,object,notes 32.3
node scripts/shorts-prototype/render.mjs <data_dir> video splitTop 30 36
```

`<data_dir>` receives `data.json` and `mix.wav` (the demo song). Put an optional
`art/cover.png` there to use as cover art. Without one, the cover areas fall back to a
glow. The renderer needs `ui/node_modules` (Playwright) and `ffmpeg` on `PATH`. Bars are
0-based.

## Known shortcuts (fix before production)

- **Notes:** the prototype derives which notes play when from the patterns itself (looping
  at `minLen`). Production must take note events from the engine's sequencer so the
  picture always matches the audio.
- **Fixed values:**
  - The title, key label and the camera's cut list are fixed for the demo song.
  - The cut list should instead follow the data: drums at the drop, the Piano roll when a
    melodic part enters, the Playlist otherwise.
- **Lyrics:** the Notebook only knows lyrics per bar, so words are spread evenly across the bar.
