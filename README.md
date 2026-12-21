<p align="center"><img src="site/img/icon.png" width="96" alt="Synkopa logo"></p>
<h1 align="center">Synkopa</h1>
<p align="center">
  <b>Make music. Skip the busywork.</b><br>
  A free, open-source music studio with the FL Studio workflow, curated sounds<br>
  and tools that take the tedious parts off your hands, so you finish tracks.
</p>

<p align="center">
<a href="https://upstar.dev/t/audio/week/2026-11-30"><picture><source media="(prefers-color-scheme: dark)" srcset="https://upstar.dev/badge/miskibin/synkopa/award/audio-dark.svg"><img alt="Upstar: #3 Riser Of The Week in Audio, November 30 – December 6, 2026" src="https://upstar.dev/badge/miskibin/synkopa/award/audio.svg" width="250" height="55"></picture></a>
</p>

<p align="center">
  <a href="https://github.com/miskibin/synkopa/releases/latest"><img src="https://img.shields.io/badge/Download-Windows%20%C2%B7%20macOS%20%C2%B7%20Linux-E09600?style=for-the-badge" alt="Download for Windows, macOS and Linux"></a>
  &nbsp;
  <a href="https://www.youtube.com/watch?v=wtuHDyIQpYk"><img src="https://img.shields.io/badge/Watch%20the%20demo-FF0000?style=for-the-badge&logo=youtube&logoColor=white" alt="Watch the demo on YouTube"></a>
  &nbsp;
  <a href="https://miskibin.github.io/synkopa/"><img src="https://img.shields.io/badge/Website-2B2D31?style=for-the-badge" alt="Website"></a>
  &nbsp;
  <a href="https://discord.gg/zHMjE3fCY"><img src="https://img.shields.io/badge/Discord-5865F2?style=for-the-badge&logo=discord&logoColor=white" alt="Join the Synkopa Discord"></a>
</p>

<p align="center">
  <a href="https://miskibin.github.io/synkopa/docs/"><img src="https://img.shields.io/badge/docs-user%20guide" alt="User guide"></a>
    <a href="https://github.com/miskibin/synkopa/releases/latest"><img src="https://img.shields.io/github/v/release/miskibin/synkopa?label=release" alt="Latest release"></a>
  <a href="https://github.com/miskibin/synkopa/tree/stats"><img src="https://img.shields.io/badge/dynamic/json?url=https%3A%2F%2Fraw.githubusercontent.com%2Fmiskibin%2Fsynkopa%2Fstats%2Fhistory.json&amp;query=%24.release_asset_downloads&amp;label=release%20asset%20downloads&amp;color=blue" alt="Tracked release asset downloads"></a>
</p>

<p align="center">
  <a href="https://www.youtube.com/watch?v=wtuHDyIQpYk">
    <img src="site/img/readme-hero.webp" width="100%" alt="Synkopa with the demo song open: patterns, the playlist with audio and automation clips, the mixer, and the Parametric EQ drawing the vocal's spectrum">
  </a>
</p>

<p align="center">
  <a href="https://synkopa.vps3.simafri.cloud"><b>Try Synkopa in your browser (Early Preview)</b></a><br>
  Not all features work in the browser yet. For the full experience, download the desktop app.
</p>

## Install

Get the package for your system from the [latest release](https://github.com/miskibin/synkopa/releases/latest):

| Platform | Package | Audio | Third-party plugins |
| --- | --- | --- | --- |
| **Windows** | `-setup.exe` installer | WASAPI, ASIO | VST3 & CLAP instruments & effects |
| **Linux** | `.deb`, `.rpm`, `.AppImage` | ALSA, JACK (incl. PipeWire JACK) | VST3 & CLAP instruments & effects, LV2 effects |
| **macOS** | `.dmg` (Apple Silicon, macOS 13.4+) | Core Audio | VST3 & CLAP instruments & effects |

> [!NOTE]
> **First launch.** The macOS build is not notarized yet: open it once, then allow it in System Settings → Privacy & Security → **Open Anyway**, or run `xattr -dr com.apple.quarantine /Applications/Synkopa.app`. The AppImage needs `chmod +x`. If Windows SmartScreen appears, choose **More info → Run anyway**.

A finished song ships with the app (**File → Open demo project**), so you can press Space before you write a note. The [user guide](https://miskibin.github.io/synkopa/docs/) covers setup, recording and sharing projects.

<details>
<summary>Focusrite ASIO on Windows</summary>

If a Focusrite USB interface is disconnected, use **Switch to WASAPI** in the audio notification or Settings → Audio to resume playback through the default output, then switch back to ASIO when it is reconnected. With Focusrite USB ASIO installed, Synkopa waits for Windows to detect the interface before probing ASIO drivers.
</details>

## Why Synkopa

Not another general-purpose DAW: one built to shorten the way from an idea to a finished track.

**Familiar workflow.** Patterns on a free playlist, a Channel Rack with a step sequencer and a piano roll per channel. If you know FL Studio, your hands already know it: right-click deletes, middle-button drag pans, `Ctrl+Q` quantizes, `F9` opens the mixer. Unlike LMMS it also records audio, with loop takes and comping, and unlike FL Studio it runs on Linux.

**Ready out of the box.** A finished demo song, a wavetable synth with presets, 17 sampled instruments from open recordings, a drum and sample library, and 26 effects that share one set of controls. Everything is in the one free build, so the first beat does not start with a plugin hunt.

**Less manual work.** Detect tempo, key and chords from any audio and send them to the piano roll. Split a clip into stems. Auto Vocal measures a take and builds its chain. Master listens to the whole song and brings it to a loudness target. Recordings land where you played them, with the round trip measured for you.

**You're in control.** Everything runs on your machine: no account, no subscription, no cloud. Every automated step is one `Ctrl+Z`. AI agents are optional, and the source is open.

## What you will not find elsewhere

<table>
  <tr>
    <td width="50%" valign="top"><img src="site/img/readme/pitch.webp" alt="Pitch editor with the notes of a vocal take"><br><b>Pitch editor and Tune to Reference</b><br>Edit a vocal note by note, or pull a take onto a guide vocal in one step. It is in the free build, next to live pitch correction and one-command Auto Vocal.</td>
    <td width="50%" valign="top"><img src="site/img/readme/detect.webp" alt="Tempo, key and chords dialog with detected chords"><br><b>Tempo, key and chords from any audio</b><br>Right-click a clip to read its tempo, key and chord progression, then send the voiced chords to the piano roll. It runs offline on your machine.</td>
  </tr>
  <tr>
    <td width="50%" valign="top"><img src="site/img/readme/chordsfx.webp" alt="Chords effect showing the current and next chord on piano and guitar"><br><b>Chords: play along with your own song</b><br>Shows the chord that sounds now and the one coming next, as piano keys and a guitar shape with capo, read from the audio or from your patterns.</td>
    <td width="50%" valign="top"><img src="site/img/readme/master.webp" alt="Master effect with tone curve, loudness target and meters"><br><b>A Master that listens first</b><br>It hears the whole song, then sets tone, glue and width and brings the track to a loudness target you pick, such as Streaming −14.</td>
  </tr>
  <tr>
    <td width="50%" valign="top"><img src="site/img/readme/resonator.webp" alt="Resonator physical-modeling instrument"><br><b>Resonator</b><br>A physical-modeling instrument: strike, pluck, bow or dust a string, wood, glass, metal or membrane body, and Mutate when you want a new sound.</td>
    <td width="50%" valign="top"><img src="site/img/readme/compressor.webp" alt="FET Compressor with a gain reduction needle"><br><b>Effects that show their work</b><br>Every built-in effect draws from the live signal, so you see the gain reduction, the added harmonics and the reverb tail instead of guessing.</td>
  </tr>
</table>

And one thing no screenshot shows: a [`synkopa` command](#scripting-and-ai-agents-optional) that lets a script or a coding agent edit the project you have open, with every change one `Ctrl+Z` away.

**Nine of the 26 built-in effects:**

<p align="center"><img src="site/img/readme-plugins.webp" width="100%" alt="Nine built-in effects: FET Compressor, Saturator, Master, Pitch Correct, Reverb, Half-Speed, Stereo, Pump and Delay"></p>

In the box: a wavetable synth, 17 sampled instruments from open recordings, a slice-mode sampler and 26 effects. The full list is in [FEATURES.md](FEATURES.md); more instrument and effect windows are on the [website](https://miskibin.github.io/synkopa/#plugins).

**Need more? Free plugins in one click.** **File ▸ Get free plugins…** installs free VST3 instruments and effects from [awesome-free-vst](https://github.com/miskibin/awesome-free-vst) ([browse it](https://miskibin.github.io/awesome-free-vst/)), an open catalog where every plugin is installed and played in Synkopa on Windows and Linux before it is listed. You see whether it works on your system, its editor and its GitHub stars before you click **Install**, and the download is checked against the catalog's SHA-256. Plugins are tested to work, not audited: they run with your permissions, so install only ones you trust. Know a plugin that is missing? [Submit it](https://github.com/miskibin/awesome-free-vst/issues/new?template=submit-plugin.yml); a bot tests it and opens the pull request.

<p align="center"><img src="site/img/readme/plugin-store.webp" width="100%" alt="The Free plugins window: free VST3 plugins with their editor screenshots and GitHub stars, OB-Xf selected with a Works in Synkopa result and an Install button"></p>

## Who makes it, and how

![From the first FL Studio in 2010 to Synkopa in 2026](site/img/journey.svg)

I have made music in FL Studio since 2010, went through music school (cello, guitar, piano), and sold beats to rappers in Poland for six years. Since 2022 I work at Nokia on noise cancellation for telecom radios, which is DSP math all day. I wanted a DAW where every instrument and effect feels like part of the same application, and I ended up using Synkopa more than FL Studio itself. That is why it keeps getting releases: it is the tool I make my own music in.

**Most of the code is written with AI coding agents, and I say so up front.** What I do not delegate is deciding what gets built, how it should sound, and whether it is good enough to ship. The written quality bar is in [AGENTS.md](AGENTS.md) and applies to people and agents alike. Every change runs engine tests for clicks, aliasing and loudness and a benchmark that fails if the audio thread allocates. Other contributors review the architecture and add their own work; see [Credits](#credits).

**You do not need AI to use Synkopa.** It is a normal DAW driven by mouse, keyboard and MIDI, with no chat sidebar and no song generator. The design rules and non-goals are in [docs/philosophy.md](docs/philosophy.md).

## Performance

The audio callback never allocates, locks or touches a file, and moving a knob never rebuilds the audio graph. Sixteen synth voices with seven-voice unison on both oscillators and every effect on take about 17% of one core at 48 kHz with 64-sample blocks. The oscillators stay more than 60 dB above their aliasing up to C7. Measurements: [synth](docs/synth.md), [architecture](docs/architecture.md).

On a matched 89-channel project, Synkopa 0.9.64 opens it in 0.36 s and shows a 62-note piano roll in 110 ms. FL Studio 20.7.2 on the same PC takes 11.13 s and 449 ms. Opening the Channel rack, Mixer or Piano roll takes 64–119 ms in Synkopa and 317–560 ms in FL Studio, and saving takes 22 ms vs 73 ms. Clip dragging is a tie at a 10–11 ms median. FL Studio answers step clicks, fader drags and undo faster (17 vs 38 ms, 16 vs 36 ms, 25 vs 50 ms). That FL Studio version is from 2020, so read it as a reference point rather than a verdict on the current release. The full table, the method and the scripts to rerun it are in [`perf/realworld/README.md`](perf/realworld/README.md).

## Scripting and AI agents (optional)

Synkopa installs a `synkopa` command that edits the project you have open, or a `.synkopa` file headless with `-p`. A script or a coding agent can read the project as JSON, write notes, route sidechains, bounce offline and read back peak, LUFS and clipping to check its own work. Every command is one step in your undo history. [This trap beat](https://miskibin.github.io/synkopa/#listen) was made that way.

```sh
synkopa context --pretty                                # tracks, inserts, patterns, channels
synkopa pattern --id 2 --ch hat --steps "x.x. x.x. x.x5 x.x9"
synkopa sidechain --from 1 --to 3                       # duck the bass from the kick
synkopa render --out check.wav --to 16                  # offline bounce + peak/LUFS/clipping
```

The same commands are MCP tools for Claude Code, Codex, Cursor and VS Code:

```sh
claude mcp add --scope user synkopa -- synkopa mcp
codex mcp add synkopa -- synkopa mcp
```

**Using Claude?** The Synkopa plugin is in Claude's plugin directory, for Claude Code, Cowork and the Claude apps: search for *Synkopa* there or [open its page](https://claude.ai/customize/plugins/id/af9ecf48-f74e-4f5b-9f05-04235c0bcd22%40anthropic-plugin-directory). It teaches Claude the workflow and drives Synkopa on your computer.

Full reference and other hosts: [`docs/cli.md`](docs/cli.md).

## Where it stands

Version 0.9, with frequent releases. It covers a complete beat and vocal session. Not there yet:

- no import of FL Studio projects (`.flp`); bring stems, MIDI or samples over instead;
- no AU or LV2 instruments yet;
- no Session view or clip launching, so it does not replace Ableton Live or Bitwig for that;
- macOS is Apple Silicon only and not notarized yet.

How it compares with FL Studio, LMMS, Nota and Ardour: [FEATURES.md](FEATURES.md#how-synkopa-fits-next-to-other-daws) and the [sourced table](https://miskibin.github.io/synkopa/compare.html). The [changelog](CHANGELOG.md) is written for musicians.

## FAQ

**Can I release and sell music made in Synkopa?**
Yes. AGPL-3.0 covers Synkopa's source code, not the audio, stems or MIDI you export. A few sampled instruments use CC-BY-3.0 recordings; the exact credit is shown in that instrument's window and in [`THIRD_PARTY_NOTICES.md`](THIRD_PARTY_NOTICES.md).

<details>
<summary><b>Can it replace FL Studio?</b></summary>

For beatmaking, recording, vocal tuning and mixing with the built-in tools and VST3/CLAP/LV2 plugins, it covers the core FL Studio workflow, including on Linux where FL Studio has no native build. It cannot open `.flp` files or run FL Studio's own stock plugins.
</details>

<details>
<summary><b>Do stems, chord detection and vocal tuning work offline?</b></summary>

Yes. There is no account, subscription or cloud API. Stem separation (HTDemucs, ~90 MB), chord detection (ChordMini, ~17 MB) and pitch analysis run locally after a one-time model download. Both models are MIT-licensed.
</details>

<details>
<summary><b>Which audio interfaces, MIDI controllers and plugins are supported?</b></summary>

WASAPI and ASIO on Windows, ALSA and JACK (including PipeWire's JACK) on Linux, Core Audio on macOS, with duplex recording and measured latency compensation. Standard MIDI keyboards and controllers work for live input and recording. Plugins: VST3 and CLAP instruments and effects on all three systems and LV2 effects on Linux (needs `liblilv`, which the `.deb` and `.rpm` install), scanned out of process, with plugin delay compensation.
</details>

## Build and contribute

```sh
pnpm --dir ui install
cargo install tauri-cli --version "^2"
cd app && cargo tauri dev
```

Prerequisites, ASIO, the repository layout and tests are in [BUILDING.md](BUILDING.md). Pull requests are welcome: start with [CONTRIBUTING.md](CONTRIBUTING.md) and [`docs/architecture.md`](docs/architecture.md). Found a bug or miss something from FL? [Open an issue](https://github.com/miskibin/synkopa/issues) or join the [Discord](https://discord.gg/zHMjE3fCY).

## Credits

Special thanks to [@rebizu](https://github.com/rebizu) for architectural reviews, engine/mock parity tests, the Piano Roll tool refactor and ongoing plugin UX work. Thanks to everyone contributing code, reviews and bug reports: see the [contributors](https://github.com/miskibin/synkopa/graphs/contributors).

Hosting sponsored by [Simafri](https://www.simafri.com/en/managed-vps/) (managed VPS)

The VPS hosts [Synkopa’s public browser demo](https://synkopa.vps3.simafri.cloud).

Third-party components and sample credits are in [`THIRD_PARTY_NOTICES.md`](THIRD_PARTY_NOTICES.md). FL Studio is a trademark of Image-Line; Synkopa is not affiliated with it.



[![Synkopa MCP server on Glama](https://glama.ai/mcp/servers/miskibin/synkopa/badges/score.svg)](https://glama.ai/mcp/servers/miskibin/synkopa)
