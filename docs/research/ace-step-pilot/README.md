# ACE-Step clip editing and Loop Sketchpad pilot

**Draft research record, 4–6 December 2026.** The producer liked editing a selected bar with Repaint and preferred the audited Medium Cover to our earlier Cover. Neither preference establishes a production-ready bass generator. Start any UI study with a reversible Repaint preview on an existing clip. Keep Cover as a separately auditioned variation. Pause adapter training.

## What reached the model

| Action | Audio input | Output and placement |
|---|---|---|
| Current Sketchpad | Caption, BPM and key, optional timbre reference through native `--ref-audio` | Turbo generates extra audio and Synkopa selects a loop window. |
| LEGO | Backing built from the other stems via `src_audio`, requested role, synchronized target region | Candidate missing instrument. Test solo isolation and fit against the actual backing. |
| Cover | The selected bass clip via `src_audio` | A new take across the entire clip. We added the original drums, voice and other tracks **after** inference. Groove in the mix cannot establish that Cover followed the kick. |
| Repaint | The selected bass clip plus start/end seconds and an explicit mask | A replacement inside the requested interval with the source surrounding it. The comparison mixes use the original backing. |

The pilot used Synkopa `537d1eaebf436d17a4a0ee2e3e08671920d2760d`, native `973517be024ff8b6bbd50e0adc9e308ab2ed71b3`, Python ACE-Step `ca1e85fe9430179831e6bc6be790c332190a3866`. Base revision `e432212fec32b8965a14ffa57ae653438d6abd14`, VAE/text encoder `19671f406d603126926c1b7e2adc169acbcade22`, GGUF `666ac70204440867d8c01ba4b119cc79c95b370a`. XL SFT revision `d06de46b4622f781cf07f4a013a67d591ca52819`, audit 0.6B LM `148d8ea0225bdab342ee1ae3a354275ccd60ca80`.

## Clip edits on real stems

**Fupi, Glitch Stairs** (CC0). Eight bars at 100 BPM, beginning 31.2 s into the full bass stem, 19.2 s total, 48 kHz stereo. Source bass plays through the first three bars and then falls almost silent. The intended fifth bar was silent, so the evaluated edit covers the **active second bar, 2.4–4.8 s**. Both tasks start independently from the original bass. XL SFT in Python on remote CPU, 12 Torch threads, 50 steps, CFG 7, shift 1, seed 805, instrumental, thinking/CoT off. Cover strength 0.8. Repaint balanced, strength 0.5, explicit mask. Prompts are captured verbatim in `scripts/daw_edits_active.py`.

* Cover spent 28.46% of its energy after 7.2 s, where the source had about 0.0001%. In the blind solo comparison Neon liked the more articulate slap-like sound, but identified different notes, rests and groove.
* Repaint outside the mask correlated 0.999896 with the source, residual −36.83 dB after scalar level matching (−83.4 dB excluding 0.4 s either side of the boundaries). Inside the mask correlation was −0.0554. At 3.2–3.4 s the edited bass dropped about 47 dB relative to the source. Neon preferred the original and heard a dropout; its estimate of the location extended beyond the measured dropout. Locality worked. The requested descending fill was musically weak. CPU times were 265.5 s for Cover and 252.1 s for Repaint; different hardware from the native i5 benchmark.

**The Easton Ellises.** Six groups of four estimated beats per extract, from the c't remixes in MUSDB18 (CC BY-NC-SA 3.0). Stream 2 is the target bass. The backing is the sum of streams 1, 3 and 4. We aligned inputs to the extracted drum pulse and chose active sections with vocals and bass, rather than assuming a published BPM or a score-verified downbeat. Model parameters follow the Fupi experiment; per-song timings and the new prompts are in `band_prepare.py` / `band_render.py`. Cover was RMS-matched, Repaint was matched on the surrounding source and the backing had identical gain across versions. Raw outputs can differ slightly in length after decode; the audition aligns at sample zero and trims or pads to source length.

| Recording | Start in song | Estimated BPM / actual excerpt | Repaint interval within excerpt | Blind mix preference |
|---|---:|---|---|---|
| Falcon 69 | 56.483 s | 117.6 / 12.245 s | 4.082–6.122 s | Tie; dense guitars, drums and vocal masked differences |
| SDRNR (Baumi) | 80.509 s | 121.275 / 11.874 s | 3.958–5.937 s | Tie; no clear rhythmic clash or hole under the synths and drums |

Each listening montage includes original, Cover and Repaint. The separate Neon test used anonymized six-second mix excerpts and shuffled that order. On Falcon the correlation **inside** the Repaint edit was 0.029 despite the mix tie. The producer subsequently described Repaint as useful and the initial Cover as weak. This was informal feedback, not a counted blinded vote.

## Correction to the Cover experiment

The earlier 0.8 render did not reproduce the DAW's Medium setting. The public Enhance panel maps High/Medium/Low consistency to 0.25/0.50/0.75. Its project default is shift 3. For blobs >=500,000 bytes its browser prepares 16 kHz mono PCM16. Cover prefers the selected clip's isolated audio, falling back to stored cumulative audio when needed. The open DAW source establishes the request contract; the commercial ACE Studio and the acestep.io Standard pipeline remain unverified. [Panel](https://github.com/ACE-Music/ACE-Step-DAW/blob/2bebdd2cbaaef1092a06ff613c7868c9f3bd4b6c/src/hooks/useEnhancePanelState.ts#L19-L23) · [Request](https://github.com/ACE-Music/ACE-Step-DAW/blob/2bebdd2cbaaef1092a06ff613c7868c9f3bd4b6c/src/services/generationPipeline.ts#L1934-L2018) · [Upload conversion](https://github.com/ACE-Music/ACE-Step-DAW/blob/2bebdd2cbaaef1092a06ff613c7868c9f3bd4b6c/src/utils/audioDownsample.ts#L3-L40)

| Falcon 69 | Earlier Cover | Audited Medium Cover |
|---|---|---|
| Client and source | Direct Python; 48 kHz stereo | Multipart POST /release_task, field src_audio; 16 kHz mono PCM16 (SciPy resampler, equivalent format to browser) |
| DiT / sampler settings | XL SFT, 50 steps, CFG 7, shift 1 | Same DiT, steps and CFG; shift 3 |
| Cover strength / seed | 0.8 / 805 | 0.5 / server-chosen 1259470174 |
| Metadata | Rounded 118 BPM, 4/4 | BPM, key and meter omitted; 12.2448958333 s requested |
| Thinking / language model | False, no LM | True; 0.6B LM loaded on CPU. The API rejected this request without initialized LM. Generation log confirmed Cover bypassed the LM and used DiT directly. |
| Result | Neon heard dropped/thin bass notes around 1.5–5.5 s | Producer preferred Medium. Neon heard better-preserved notes and groove, but accompaniment-like sounds throughout the six-second solo excerpt. It rejected both as clean bass replacements. |

Same source, caption and lyrics, batch 1, WAV. Mean-centered 20 ms RMS-envelope correlations with the source were −0.043 and −0.031 respectively. The Medium job reported 206.61 s generation time on server CPU. Multiple settings and seed changed together. Neither that correlation nor this preference isolates the effect of the slider. Repaint and Cover preferences answer different questions.

## Text-only controls

The producer disliked the entire early beat, including drums, harmony and melody. XL SFT was judged better than Base for one 20 s guitar generation at 96 BPM, seed 9632, 60 steps, CFG 7, shift 1. The producer still heard a shaker. Reproducing the website screenshot's literal prompt, instrumental and 15 s duration on XL with two seeds (9632/9633) was judged worse. The site's checkpoint and processing were unknown.

Six subsequent XL takes changed seed, prompt (steel fingerstyle, nylon, flatpick), CFG (4/6/7) or shift (1/3); see the complete settings in `guitar_search.py`. In three blinded panels Neon favored steel seed 3218, nylon seed 3218/shift 1 and flatpick seed 7861 against the old steel take. The takes resolved and decayed before the loop boundary. Two attempts at a final cross-panel ranking timed out. Cleaner solos did not reliably predict human preference.

Four uncurated 90 s XL first takes used 50 steps, CFG 7, default shift 1, seeds 83017–83020, no tempo/key specification, direct DiT. Polish indie pop and English southern soul had supplied lyrics. UK garage and desert rock were instrumental. Neon assessed only 30–42 s: it recognized Polish lyrics, heard country in the soul request, found the garage mix dense and the rock mix dark. The producer rated the collection mediocre.

## Missing-part training and native results

The earlier GuitarSet effort addressed degraded guitar to cleaned guitar. Historical validation timing moved from 20.0 to 15.6 ms while MR-STFT worsened from 1.74 to 1.91 and chroma agreement fell from 0.976 to 0.958. The reported twelve hours describe agent work; aggregate GPU time and the precise historical weights are unknown.

The paired LEGO overfit used ten BabySlakh examples from nine projects, five bass and five keys, totalling 94.30 s. Base, BF16, rank 16, alpha 32, LR 1e-4, microbatch 1 × accumulation 8, 50 updates; only decoder q/k/v/o adapters trained. Torch 2.10.0+cu128 on RTX PRO 6000, 7.09 GiB peak, 37.80 s. Source and target encoded separately; cache keyed by both source hashes, window, role, BPM and pipeline version. Fixing RNG before encoding removed spurious source variation. Fixed-target forward prediction changed by 0.0310 on source swap. Fixed-noise error fell from 0.742 to 0.317. Adapter SHA256 d7b1f3398f82b6635ed4eb3496a85acea95789440061148f8931faef76c68ec7. Native loader applied 192 tensor pairs, skipped zero.

Three projects, two source creators, three draws and one automatic vote per project. Python adapter vs Base: 3 wins. Native adapter vs Base: 3 ties, neither set usable on all three. Native adapter vs Turbo: 3 losses. In the stop-time control the original put 100% of energy in active bars; native adapter 51.35% / 50.80% and Base 51.48% / 50.79%. Four bars on i5-12400F, six threads: first take 21.28 s Turbo vs 83.14 s Base+adapter; three takes 63.17 vs 248.98 s. No closed forty-project panel or ten-project human insertion study. The budgeted longer training run was not justified. For preset-level results, VAE, crop offsets, leakage probes, controls, resource costs and limits see the [detailed pilot ledger](lego-pilot-pl.md). Artifact names in that ledger refer to local research outputs.

## Reproduction

Run scripts by absolute path **from a fresh external experiment directory**. It owns the caches, models and listening files. Use the pinned ACE-Step checkout as its `upstream/` subdirectory, with the upstream frozen Python environment, checkpoint folders for the selected DiT, VAE and Qwen text encoder, and the 0.6B LM for the HTTP audit. The analysis scripts use NumPy, SciPy, SoundFile, requests and FFmpeg; the BabySlakh path additionally uses pretty-midi, PyYAML, PEFT and safetensors. Commands below use a POSIX shell and `S` pointing to this PR's scripts. The test scripts capture the historical runs; several write fixed output names or reuse existing renders.

~~~bash
# Supply the licensed MUSDB18 STEMS files as band-edits/falcon.mp4 and band-edits/sdrnr.mp4.
python "$S/band_prepare.py"
EDIT_DEVICE=cpu HF_HUB_OFFLINE=1 upstream/.venv/bin/python "$S/band_render.py"
python "$S/band_listen.py" final
# Same source through the public DAW request format on a temporary loopback API.
HF_HUB_OFFLINE=1 upstream/.venv/bin/python "$S/audit_cover_http.py"
~~~

The HTTP audit uses Linux process groups, a local-only port (19867), SciPy resampling, and the exact recorded Medium request without forcing a seed. Inspect `band-edits/falcon/audit-result.json` for the actual seed, model, parameters and job status on each run. To listen to the archived comparison run `audit_cover_listen.py` after rendering both versions. That script, `band_neon.py` and `judge_daw_edits.py` send excerpt audio to the configured external agy judge; use them only with material cleared for that use. The other render and mix commands run locally. Recorded judge: agy 1.5.18, gemini-4-neon-high.

For Fupi, place the public Glitch Stairs ZIP at `research-data/fupi.zip` and run `daw_edits_active.py` then `judge_daw_edits.py`. For the earlier data pipeline put Pulse Copper Step/Glass Orbit ZIPs in `data/`, run `prepare.py`, and put BabySlakh in `research-data/baby.zip` for `build_pairs.py`. Training and resume entry points are `train.py --steps 50` and `train.py --resume --steps N`. They are recorded for reproducibility; the training investigation is paused. Use `checkpoint_render.py base` or `checkpoint_render.py step-0050` for Python validation on the paired controls. The optional historical `offline-crop.patch` adds a CLI example exposing the worker's crop for native comparisons. Apply in a disposable Synkopa checkout. Native runs use a CPU build and the pinned Base GGUF with `native_adapter.py --help` for the accepted paths. Model outputs, model weights, raw recordings and private sessions stay in the local archive.

[Recording and stem provenance](https://sigsep.github.io/datasets/musdb.html) · [The Easton Ellises remixes, CC BY-NC-SA 3.0](https://cdnpcf.heise.de/ctsp1610/html/stem.htm) · [Fupi, CC0](https://opengameart.org/content/glitch-stairs) · [Pulse source kits](https://pulse.studiosphere.space/open-loops/kits) · [BabySlakh research data](https://zenodo.org/records/4603844)

## Next product test

Audition a producer-approved source, the original and a Repaint on the timeline with identical backing gain. Keep the original available, audition in mix and solo, and commit a chosen take through one undoable edit. Cover Medium is the first variation to audition for a whole clip. Test seed-matched and otherwise identical settings separately before attributing the user's preference to Medium. Broader claims about clean isolated instruments or conditioning on the beat require independent projects and human selection.
