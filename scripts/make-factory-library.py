#!/usr/bin/env python3
"""Builds the factory sample library that ships inside the app.

The committed SESSION_FILES are finished masters preserved on rebuild.
Every other pick is a recording free to redistribute (CC0, or the Unlicense for the steel drum),
pinned: a file of a kit in assets-manifest.json (`<kit id>/<file>`), a path in one of the
repositories of SOURCES at a pinned commit (`vcsl:<path>` …), or a Freesound sound by its id
(`fs:<id>`, its public high-quality preview, see FREESOUND), whose SHA-256 is pinned under
`factory` in the same manifest. The script downloads what it needs
into a cache and refuses a file that does not match its pin. For every pick it trims
silence before the hit and the dead tail, fades the end, normalises the peak to -1 dBFS and
writes 16-bit FLAC without the 8 KiB of padding ffmpeg reserves (it is embedded in the app). A loop (option `loop`) is instead cut to a whole number of bars at its
tempo, from its first sample and without fades, so it repeats in time, and stored as Ogg
Vorbis: the Freesound loops are lossy previews already, and FLAC would make them five times
bigger for nothing. A drum edit uses a tuple of two earlier factory files.
A pick can also be a list of layers, each tuned to a key and mixed (the
orchestra hits). It also writes the table the engine embeds
(crates/engine/src/factory_files.rs) and the credits of the files by other authors than
Versilian and the TR-808 set (THIRD_PARTY_NOTICES.md, between the `factory-credits` marks).

    python3 scripts/make-factory-library.py            # rebuild
    python3 scripts/make-factory-library.py --pin      # after adding picks: record their hashes

A file whose audio did not change is left as it is, so a rebuild with another ffmpeg does not
rewrite the whole folder (an Ogg file is rewritten only when its source or options changed:
its tag names them). Needs ffmpeg (with libvorbis), curl and numpy.
"""
import argparse, hashlib, json, os, subprocess, sys, urllib.parse
import numpy as np

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
OUT = os.path.join(ROOT, "crates", "engine", "library")
MANIFEST = os.path.join(ROOT, "assets-manifest.json")
SR = 44100

# Repositories picks are taken from directly (the manifest's kits pin their own): repo, commit,
# licence, and for the credits who made the recordings (None: credited in the notices' text).
SOURCES = {
    "808": ("tidalcycles/sounds-tr808-fischer", "85fbecf1bec32553395625ea659e2a56dfd7c0e1", "CC0-1.0", None),
    "vcsl": ("sgossner/VCSL", "c1ea7bcc3c7309650ab0da9d15c9cd1fbc4a4c7e", "CC0-1.0", None),
    "vsco": ("sgossner/VSCO-2-CE", "440300901dfe9275fd84e0b7763af1f8443ae62e", "CC0-1.0", None),
    "stargate": ("stargatedaw/stargate-sample-pack", "dbfd6ec52d4ed53b60bdbea5fc6adf295127c027", "CC0-1.0", "Kevin B. (Fugue State Audio), Stargate DAW sample pack"),
    "mck": ("MckAudio/MckSamplePacks", "5db40e8fe26785c256845a5bb38921b2654a887f", "CC0-1.0", "MckAudio, recorded from a Roland TR-8"),
    "omi": ("Yale-OMI/sample-pack-vol-1", "9ad3da067dff97aa4bd8588a97ee0419b02c0acc", "CC0-1.0", "Yale Open Music Initiative, Sample Pack Vol. 1"),
    "steeldrum": ("sfzinstruments/jlearman.SteelDrum", "dc15a36ad69a43b0d240fcbd0cc78fbc61b2b47e", "Unlicense", "Jeff Learman, SteelDrum"),
    "vd": ("sfzinstruments/virtuosity_drums", "9f04cf9a734527edfbb0a4eee1f674e45bbf71bc", "CC0-1.0", "Versilian Studios and Karoryfer Samples, Virtuosity Drums"),
}
LICENSE_URL = {"CC0-1.0": "https://creativecommons.org/publicdomain/zero/1.0/", "Unlicense": "https://unlicense.org/"}
# Freesound sounds released under CC0 (each one's page shows the licence): id -> (high-quality
# preview, uploader, title). The preview is public, the original needs a login; its SHA-256 is
# pinned in the manifest like any other source file.
FREESOUND = {
    "514880": ("https://cdn.freesound.org/previews/514/514880_3173681-hq.mp3", "tkky", "Sorrow State zay 808.wav"),
    "729532": ("https://cdn.freesound.org/previews/729/729532_15200476-hq.mp3", "James_KuKu", "XXX - C"),
    "501761": ("https://cdn.freesound.org/previews/501/501761_4600366-hq.mp3", "kbeezy88", "MPC_808_F1.aif"),
    "353396": ("https://cdn.freesound.org/previews/353/353396_6397561-hq.mp3", "TechGeekMusic", "Kick - Proper Bottom.wav"),
    "190942": ("https://cdn.freesound.org/previews/190/190942_2661752-hq.mp3", "Elektronikz", "808 Kick (wav format)"),
    "240893": ("https://cdn.freesound.org/previews/240/240893_4206277-hq.mp3", "OllieOllie", "trappy kick"),
    "517297": ("https://cdn.freesound.org/previews/517/517297_10137963-hq.mp3", "muffin3k", "Trap Snare 2"),
    "355065": ("https://cdn.freesound.org/previews/355/355065_1973065-hq.mp3", "eryps", "Clap Snare"),
    "75037": ("https://cdn.freesound.org/previews/75/75037_1151436-hq.mp3", "CBeeching", "Hat_04.wav"),
    "91791": ("https://cdn.freesound.org/previews/91/91791_1491361-hq.mp3", "zinzan_101", "short open.aif"),
    "816813": ("https://cdn.freesound.org/previews/816/816813_5511175-hq.mp3", "tboneaudio", "HellCat Hi Hats"),
    "132418": ("https://cdn.freesound.org/previews/132/132418_2412414-hq.mp3", "Sajmund", "Rimshot (sweet)"),
    "219266": ("https://cdn.freesound.org/previews/219/219266_170215-hq.mp3", "radiopassiveboy", "Tambourine_Single_Hit_1.wav"),
    "199823": ("https://cdn.freesound.org/previews/199/199823_3485902-hq.mp3", "connermusician", "Egg Shaker - 1 Throw"),
    "332604": ("https://cdn.freesound.org/previews/332/332604_167075-hq.mp3", "vckhaze", "Single Finger Snap"),
    "177242": ("https://cdn.freesound.org/previews/177/177242_3277771-hq.mp3", "a deleted account", "Cinematic Impact"),
    "428073": ("https://cdn.freesound.org/previews/428/428073_4067257-hq.mp3", "newagesoup", "Sub Drop Smooth.wav"),
    "561207": ("https://cdn.freesound.org/previews/561/561207_10825267-hq.mp3", "Rizzard", "Riser"),
    "240745": ("https://cdn.freesound.org/previews/240/240745_3215867-hq.mp3", "majoranman", "Choir One-Shot"),
    "574346": ("https://cdn.freesound.org/previews/574/574346_11532701-hq.mp3", "deadrobotmusic", "SOS Dark Piano Loop [148bpm] [C Minor]"),
    "428292": ("https://cdn.freesound.org/previews/428/428292_1117259-hq.mp3", "Djeuphoria", "DSV1_SuspensfulRhodes02_C#_70bpm.wav"),
    "663687": ("https://cdn.freesound.org/previews/663/663687_9959691-hq.mp3", "Orboram", "Soft Piano Loop 160BPM"),
    "491285": ("https://cdn.freesound.org/previews/491/491285_4882128-hq.mp3", "Xinematix", "Emotional Piano 005 (Am-80)"),
    "484645": ("https://cdn.freesound.org/previews/484/484645_10392137-hq.mp3", "Loop_Cult", "LCCPTL_140_Synth_Am_ThinPluck.wav"),
    "697731": ("https://cdn.freesound.org/previews/697/697731_9839964-hq.mp3", "harrisonlace", "guitar_loop_heatwave_129_F#min.wav"),
    "474961": ("https://cdn.freesound.org/previews/474/474961_10100847-hq.mp3", "skratan", "guitar [fmin 148 bpm].wav"),
    "521664": ("https://cdn.freesound.org/previews/521/521664_10327019-hq.mp3", "urmom123543", "Blade runner pads (Free)"),
    "713120": ("https://cdn.freesound.org/previews/713/713120_14632469-hq.mp3", "DYEKHO", "Arabic Flute 04 130BPM"),
    "852268": ("https://cdn.freesound.org/previews/852/852268_12574855-hq.mp3", "holizna", "Trap Melody Loop #5 Ebmin 165 BPM"),
    "646403": ("https://cdn.freesound.org/previews/646/646403_9839964-hq.mp3", "harrisonlace", "808_dalmation_C.wav"),
    "347136": ("https://cdn.freesound.org/previews/347/347136_369949-hq.mp3", "NovaSoundTechnology", "Custom Mini Lex Trap Snare - Nova Sound"),
    "647745": ("https://cdn.freesound.org/previews/647/647745_9839964-hq.mp3", "harrisonlace", "clap_caviar.wav"),
    "703686": ("https://cdn.freesound.org/previews/703/703686_11532701-hq.mp3", "deadrobotmusic", "Drk Vox Loop [120bpm] [D Minor]"),
    "542893": ("https://cdn.freesound.org/previews/542/542893_6414380-hq.mp3", "Rippleys_Circus", "Kick (19).wav"),
    "508909": ("https://cdn.freesound.org/previews/508/508909_10137963-hq.mp3", "muffin3k", "Trap Kick 2"),
    "542899": ("https://cdn.freesound.org/previews/542/542899_6414380-hq.mp3", "Rippleys_Circus", "Kick (4).wav"),
    "421108": ("https://cdn.freesound.org/previews/421/421108_8323444-hq.mp3", "Nilzner", "Gucci Kick.wav"),
    "666823": ("https://cdn.freesound.org/previews/666/666823_4819210-hq.mp3", "Johnnie_Holiday", "JH Trap Kick (F#).wav"),
    "501553": ("https://cdn.freesound.org/previews/501/501553_10137963-hq.mp3", "muffin3k", "Trap Kick 1"),
    "832660": ("https://cdn.freesound.org/previews/832/832660_17675683-hq.mp3", "CAT-FOX_ALEX", "Phonk Kick 4"),
    "542877": ("https://cdn.freesound.org/previews/542/542877_6414380-hq.mp3", "Rippleys_Circus", "Kick (11).wav"),
    "717631": ("https://cdn.freesound.org/previews/717/717631_15556857-hq.mp3", "nobody0101", "Short Kick"),
    "691738": ("https://cdn.freesound.org/previews/691/691738_4819210-hq.mp3", "Johnnie_Holiday", "JH Kick 6 (F 100 bpm).wav"),
    "866443": ("https://cdn.freesound.org/previews/866/866443_17675683-hq.mp3", "CAT-FOX_ALEX", "Rnb Kick 5"),
    "836743": ("https://cdn.freesound.org/previews/836/836743_17675683-hq.mp3", "CAT-FOX_ALEX", "Phonk Kick 1"),
    "704245": ("https://cdn.freesound.org/previews/704/704245_9839964-hq.mp3", "harrisonlace", "kick_uppercut.wav"),
    "542889": ("https://cdn.freesound.org/previews/542/542889_6414380-hq.mp3", "Rippleys_Circus", "Kick (7).wav"),
    "729513": ("https://cdn.freesound.org/previews/729/729513_15200476-hq.mp3", "James_KuKu", "Rough And Tumble - C"),
    "729507": ("https://cdn.freesound.org/previews/729/729507_15200476-hq.mp3", "James_KuKu", "Oak - C"),
    "729512": ("https://cdn.freesound.org/previews/729/729512_15200476-hq.mp3", "James_KuKu", "Poster - C"),
    "729508": ("https://cdn.freesound.org/previews/729/729508_15200476-hq.mp3", "James_KuKu", "Outer Edge - C"),
    "729468": ("https://cdn.freesound.org/previews/729/729468_15200476-hq.mp3", "James_KuKu", "Chill Blaster - C"),
    "729491": ("https://cdn.freesound.org/previews/729/729491_15200476-hq.mp3", "James_KuKu", "Heartless - C"),
    "729464": ("https://cdn.freesound.org/previews/729/729464_15200476-hq.mp3", "James_KuKu", "Box - C"),
    "729490": ("https://cdn.freesound.org/previews/729/729490_15200476-hq.mp3", "James_KuKu", "Gucci Gang - C"),
    "729484": ("https://cdn.freesound.org/previews/729/729484_15200476-hq.mp3", "James_KuKu", "Fort Night - C"),
    "679775": ("https://cdn.freesound.org/previews/679/679775_4819210-hq.mp3", "Johnnie_Holiday", "Drill 808 bass (JH).wav"),
    "679780": ("https://cdn.freesound.org/previews/679/679780_4819210-hq.mp3", "Johnnie_Holiday", "JH 808 2 C (1 sec).wav"),
    "635285": ("https://cdn.freesound.org/previews/635/635285_11990934-hq.mp3", "1LOVE", "Cuff 808 [1lovewav]"),
    "679781": ("https://cdn.freesound.org/previews/679/679781_4819210-hq.mp3", "Johnnie_Holiday", "JH 808 3 C (2 sec).wav"),
    "679779": ("https://cdn.freesound.org/previews/679/679779_4819210-hq.mp3", "Johnnie_Holiday", "JH 808 1 C (0.5 sec).wav"),
    "729480": ("https://cdn.freesound.org/previews/729/729480_15200476-hq.mp3", "James_KuKu", "Drop - C"),
    "506452": ("https://cdn.freesound.org/previews/506/506452_4600366-hq.mp3", "kbeezy88", "505 CLOSEDHH.wav"),
    "509965": ("https://cdn.freesound.org/previews/509/509965_8033171-hq.mp3", "blakengouda", "Hi-Hat Closed 10.mp3"),
    "509968": ("https://cdn.freesound.org/previews/509/509968_8033171-hq.mp3", "blakengouda", "Hi-Hat Closed 6.mp3"),
    "509971": ("https://cdn.freesound.org/previews/509/509971_8033171-hq.mp3", "blakengouda", "Hi-Hat Closed 9.mp3"),
    "542802": ("https://cdn.freesound.org/previews/542/542802_6414380-hq.mp3", "Rippleys_Circus", "Hihat 8.wav"),
    "542796": ("https://cdn.freesound.org/previews/542/542796_6414380-hq.mp3", "Rippleys_Circus", "Hihat 2.wav"),
    "513363": ("https://cdn.freesound.org/previews/513/513363_938351-hq.mp3", "pomeroyjoshua", "HH Cl 02.wav"),
    "513367": ("https://cdn.freesound.org/previews/513/513367_938351-hq.mp3", "pomeroyjoshua", "HH Cl 06.wav"),
    "588131": ("https://cdn.freesound.org/previews/588/588131_11532701-hq.mp3", "deadrobotmusic", "DR Hi Hat 049"),
    "509984": ("https://cdn.freesound.org/previews/509/509984_8033171-hq.mp3", "blakengouda", "Hi-Hat Open 1.mp3"),
    "612837": ("https://cdn.freesound.org/previews/612/612837_12074381-hq.mp3", "PopoMagoo", "Hat Open.wav"),
    "513383": ("https://cdn.freesound.org/previews/513/513383_938351-hq.mp3", "pomeroyjoshua", "HH Op 03.wav"),
    "240434": ("https://cdn.freesound.org/previews/240/240434_4181817-hq.mp3", "WillOlis", "Punchy Snare"),
    "399747": ("https://cdn.freesound.org/previews/399/399747_7079194-hq.mp3", "nbmusic098", "Trap Snare 1"),
    "169950": ("https://cdn.freesound.org/previews/169/169950_2875663-hq.mp3", "Musictart", "Punchy Snare 4 (Small Tail).wav"),
    "542850": ("https://cdn.freesound.org/previews/542/542850_6414380-hq.mp3", "Rippleys_Circus", "Snare (10).wav"),
    "632704": ("https://cdn.freesound.org/previews/632/632704_12672694-hq.mp3", "adh.dreaming", "Fly on the Wall Snare"),
    "542851": ("https://cdn.freesound.org/previews/542/542851_6414380-hq.mp3", "Rippleys_Circus", "Snare (1).wav"),
    "542866": ("https://cdn.freesound.org/previews/542/542866_6414380-hq.mp3", "Rippleys_Circus", "Snare (21).wav"),
    "542873": ("https://cdn.freesound.org/previews/542/542873_6414380-hq.mp3", "Rippleys_Circus", "Snare (22).wav"),
    "577235": ("https://cdn.freesound.org/previews/577/577235_11532701-hq.mp3", "deadrobotmusic", "DR Snare 058"),
    "577207": ("https://cdn.freesound.org/previews/577/577207_11532701-hq.mp3", "deadrobotmusic", "DR Snare 112"),
    "577226": ("https://cdn.freesound.org/previews/577/577226_11532701-hq.mp3", "deadrobotmusic", "DR Snare 102"),
    "320870": ("https://cdn.freesound.org/previews/320/320870_2381150-hq.mp3", "alexthegr81", "Dirty Snare.wav"),
    "252743": ("https://cdn.freesound.org/previews/252/252743_1939565-hq.mp3", "choomaque-crispydinner", "CRDN_UpgrSn_009.wav"),
    "355068": ("https://cdn.freesound.org/previews/355/355068_1973065-hq.mp3", "eryps", "Low Snare Hit"),
    "199266": ("https://cdn.freesound.org/previews/199/199266_1332991-hq.mp3", "Stumber", "Diamond_Clap_05.wav"),
    "542834": ("https://cdn.freesound.org/previews/542/542834_6414380-hq.mp3", "Rippleys_Circus", "Clap  (7).wav"),
    "513415": ("https://cdn.freesound.org/previews/513/513415_938351-hq.mp3", "pomeroyjoshua", "Anu Clap 01.wav"),
    "542837": ("https://cdn.freesound.org/previews/542/542837_6414380-hq.mp3", "Rippleys_Circus", "Clap  (9).wav"),
    "532248": ("https://cdn.freesound.org/previews/532/532248_473017-hq.mp3", "JoshuaPomeroy", "Snap Layered 05.wav"),
    "542831": ("https://cdn.freesound.org/previews/542/542831_6414380-hq.mp3", "Rippleys_Circus", "Clap  (2).wav"),
    "828843": ("https://cdn.freesound.org/previews/828/828843_17675683-hq.mp3", "CAT-FOX_ALEX", "Clap 1"),
    "513421": ("https://cdn.freesound.org/previews/513/513421_938351-hq.mp3", "pomeroyjoshua", "Anu Clap 09.wav"),
    "513413": ("https://cdn.freesound.org/previews/513/513413_938351-hq.mp3", "pomeroyjoshua", "Anu Clap 03.wav"),
    "513419": ("https://cdn.freesound.org/previews/513/513419_938351-hq.mp3", "pomeroyjoshua", "Anu Clap 05.wav"),
    "532245": ("https://cdn.freesound.org/previews/532/532245_473017-hq.mp3", "JoshuaPomeroy", "Snap Layered 08.wav"),
    "532246": ("https://cdn.freesound.org/previews/532/532246_473017-hq.mp3", "JoshuaPomeroy", "Snap Layered 07.wav"),
    "166190": ("https://cdn.freesound.org/previews/166/166190_3034882-hq.mp3", "madmike1", "Metal-Rock Kick Sample.wav"),
    "806079": ("https://cdn.freesound.org/previews/806/806079_3797507-hq.mp3", "Logicogonist", "kick gritty"),
    "685865": ("https://cdn.freesound.org/previews/685/685865_5383810-hq.mp3", "Sound_Bar_KK", "AD Kick.wav"),
    "634920": ("https://cdn.freesound.org/previews/634/634920_3379512-hq.mp3", "darcyadam", "Kick 1 DCA Tape Design.aif"),
    "556192": ("https://cdn.freesound.org/previews/556/556192_496775-hq.mp3", "SOOTHSAYER_ORCHESTRA", "kick 2.wav"),
    "805455": ("https://cdn.freesound.org/previews/805/805455_3797507-hq.mp3", "Logicogonist", "kick Tama Silverstar Mirage 22x16 inch 2010s acryl bassdrum - kicktrig 1"),
    "416204": ("https://cdn.freesound.org/previews/416/416204_8218607-hq.mp3", "exotonestudio", "funk rock kick.aif"),
    "223537": ("https://cdn.freesound.org/previews/223/223537_4030954-hq.mp3", "taylorevanmcalister", "My Kick.wav"),
    "808183": ("https://cdn.freesound.org/previews/808/808183_3797507-hq.mp3", "Logicogonist", "bassdrum 1b"),
    "860524": ("https://cdn.freesound.org/previews/860/860524_3661618-hq.mp3", "lennartgreen", "Big Rock Bass Drum 24in One Shot"),
    "508934": ("https://cdn.freesound.org/previews/508/508934_7473420-hq.mp3", "tripjazz", "Rock Snare Kick"),
    "695888": ("https://cdn.freesound.org/previews/695/695888_13576318-hq.mp3", "synxwtf", "Kick4.wav"),
    "646154": ("https://cdn.freesound.org/previews/646/646154_11532701-hq.mp3", "deadrobotmusic", "Peanut Butter Kick 1"),
    "529544": ("https://cdn.freesound.org/previews/529/529544_3677139-hq.mp3", "Uberproduktion", "KS Kick.wav"),
    "756782": ("https://cdn.freesound.org/previews/756/756782_2984522-hq.mp3", "ZarastaCro", "Hard Metal-Rock Kick"),
    "207170": ("https://cdn.freesound.org/previews/207/207170_3797507-hq.mp3", "Logicogonist", "snare_veiler_2013.wav"),
    "82281": ("https://cdn.freesound.org/previews/82/82281_1299633-hq.mp3", "KEVOY", "acoustic snare rimshot.wav"),
    "50759": ("https://cdn.freesound.org/previews/50/50759_179538-hq.mp3", "RutgerMuller", "Snare 1.wav"),
    "819642": ("https://cdn.freesound.org/previews/819/819642_17751407-hq.mp3", "sleephabits", "snare (tape)"),
    "19435": ("https://cdn.freesound.org/previews/19/19435_21830-hq.mp3", "Heigh-hoo", "pop.aif"),
    "176001": ("https://cdn.freesound.org/previews/176/176001_3193618-hq.mp3", "rossgalloway", "WHITE NOISE - SNARE - 2.wav"),
    "41355": ("https://cdn.freesound.org/previews/41/41355_27750-hq.mp3", "elnaturel", "Linn Snare hard.WAV"),
    "426832": ("https://cdn.freesound.org/previews/426/426832_8513272-hq.mp3", "StevenSampleMaker", "Snare_Rimshot.wav"),
    "375451": ("https://cdn.freesound.org/previews/375/375451_2475994-hq.mp3", "sgossner", "Snare (snare3_rimshot_ff_1.wav)"),
    "529542": ("https://cdn.freesound.org/previews/529/529542_3677139-hq.mp3", "Uberproduktion", "KS Snare.wav"),
    "84890": ("https://cdn.freesound.org/previews/84/84890_1321830-hq.mp3", "Toffa", "ArthurSnare#4.aiff"),
    "556182": ("https://cdn.freesound.org/previews/556/556182_496775-hq.mp3", "SOOTHSAYER_ORCHESTRA", "snare hard.wav"),
    "140534": ("https://cdn.freesound.org/previews/140/140534_177850-hq.mp3", "stomachache", "closedhatROOMPhrase 008.wav"),
    "321454": ("https://cdn.freesound.org/previews/321/321454_2884593-hq.mp3", "vacuumfan7072", "14CHH.wav"),
    "132415": ("https://cdn.freesound.org/previews/132/132415_2412414-hq.mp3", "Sajmund", "Hi-Hat Hit "),
    "93910": ("https://cdn.freesound.org/previews/93/93910_394391-hq.mp3", "pjcohen", "SkibaCustomHiHats1145Top1215BottomFootPedalCloseChick.wav"),
    "271422": ("https://cdn.freesound.org/previews/271/271422_2127539-hq.mp3", "soneproject", "hats (21).wav"),
    "566892": ("https://cdn.freesound.org/previews/566/566892_3661618-hq.mp3", "lennartgreen", "Acoustic Hi-Hat Open Vintage Hip Hop"),
    "104225": ("https://cdn.freesound.org/previews/104/104225_1531859-hq.mp3", "minorr", "HHAT Paiste 302+ 14'' open FF.wav"),
    "416249": ("https://cdn.freesound.org/previews/416/416249_8218607-hq.mp3", "exotonestudio", "open hat snake.aif"),
    "506450": ("https://cdn.freesound.org/previews/506/506450_4600366-hq.mp3", "kbeezy88", "HHFunk1.wav"),
    "104228": ("https://cdn.freesound.org/previews/104/104228_1531859-hq.mp3", "minorr", "HHAT Paiste 302+ 14'' open PP.wav"),
    "509985": ("https://cdn.freesound.org/previews/509/509985_8033171-hq.mp3", "blakengouda", "Hi-Hat Open 2.mp3"),
    "104219": ("https://cdn.freesound.org/previews/104/104219_1531859-hq.mp3", "minorr", "CRASH Zildian A Custom 16'' centr P.wav"),
    "104220": ("https://cdn.freesound.org/previews/104/104220_1531859-hq.mp3", "minorr", "CRASH Zildian A Custom 16'' centr PF.wav"),
    "104217": ("https://cdn.freesound.org/previews/104/104217_1531859-hq.mp3", "minorr", "CRASH Zildian A Custom 16'' centr F.wav"),
    "104218": ("https://cdn.freesound.org/previews/104/104218_1531859-hq.mp3", "minorr", "CRASH Zildian A Custom 16'' centr FF.wav"),
    "104209": ("https://cdn.freesound.org/previews/104/104209_1531859-hq.mp3", "minorr", "CRASH Paiste Pst5 17'' left F.wav"),
    "104210": ("https://cdn.freesound.org/previews/104/104210_1531859-hq.mp3", "minorr", "CRASH Paiste Pst5 17'' left FF.wav"),
    "104215": ("https://cdn.freesound.org/previews/104/104215_1531859-hq.mp3", "minorr", "CRASH Paiste Pst5 18'' rigtht P.wav"),
    "104214": ("https://cdn.freesound.org/previews/104/104214_1531859-hq.mp3", "minorr", "CRASH Paiste Pst5 18'' rigtht FF.wav"),
    "696226": ("https://cdn.freesound.org/previews/696/696226_2253220-hq.mp3", "ankealtd", "Meinl_Byzance_18__Medium_Thin_Crash_H_8.wav"),
    "45102": ("https://cdn.freesound.org/previews/45/45102_428371-hq.mp3", "Matias.Reccius", "crashB.wav"),
    "799423": ("https://cdn.freesound.org/previews/799/799423_3797507-hq.mp3", "Logicogonist", "ride bell 1 long"),
    "104238": ("https://cdn.freesound.org/previews/104/104238_1531859-hq.mp3", "minorr", "RIDE Zildian K Custom Session P.wav"),
    "104239": ("https://cdn.freesound.org/previews/104/104239_1531859-hq.mp3", "minorr", "RIDE Zildian K Custom Session PF.wav"),
    "171489": ("https://cdn.freesound.org/previews/171/171489_2565043-hq.mp3", "xIceCoffeex", "Savannah Ride.wav"),
    "104233": ("https://cdn.freesound.org/previews/104/104233_1531859-hq.mp3", "minorr", "RIDE Zildian K Custom Session Bell F.wav"),
    "104234": ("https://cdn.freesound.org/previews/104/104234_1531859-hq.mp3", "minorr", "RIDE Zildian K Custom Session Bell FF.wav"),
    "700811": ("https://cdn.freesound.org/previews/700/700811_10938187-hq.mp3", "HenKonen", "Ride bell p.wav"),
    "117003": ("https://cdn.freesound.org/previews/117/117003_1151436-hq.mp3", "CBeeching", "Ride_01.wav"),
    "488461": ("https://cdn.freesound.org/previews/488/488461_10527164-hq.mp3", "Trvth", "HiTom1Drum.wav"),
    "416292": ("https://cdn.freesound.org/previews/416/416292_8218607-hq.mp3", "exotonestudio", "tom3short.aif"),
    "53399": ("https://cdn.freesound.org/previews/53/53399_400592-hq.mp3", "calaudio", "attack Hi tom.wav"),
    "807368": ("https://cdn.freesound.org/previews/807/807368_3797507-hq.mp3", "Logicogonist", "kick tomlike 1"),
    "566894": ("https://cdn.freesound.org/previews/566/566894_3661618-hq.mp3", "lennartgreen", "Acoustic Floor Tom Vintage Hip Hop"),
    "171485": ("https://cdn.freesound.org/previews/171/171485_2565043-hq.mp3", "xIceCoffeex", "Savannah Floor Tom .wav"),
    "261410": ("https://cdn.freesound.org/previews/261/261410_3797507-hq.mp3", "Logicogonist", "tom 4.wav"),
    "488463": ("https://cdn.freesound.org/previews/488/488463_10527164-hq.mp3", "Trvth", "FloorTom1Drum.wav"),
    "112504": ("https://cdn.freesound.org/previews/112/112504_1985275-hq.mp3", "cdiupe", "new tom 1.wav"),
    "879767": ("https://cdn.freesound.org/previews/879/879767_15176424-hq.mp3", "Robo9418", "Rainstick Shaker 90bpm Loop"),
    "651231": ("https://cdn.freesound.org/previews/651/651231_14238989-hq.mp3", "trubalesk", "small-djembe-88bpm-loop.wav"),
    "456131": ("https://cdn.freesound.org/previews/456/456131_178421-hq.mp3", "funkologic", "Tambourine 2-bars loop 90BPM 44.1kHz"),
    "429539": ("https://cdn.freesound.org/previews/429/429539_8655249-hq.mp3", "stevysound", "Indian Percussion Loop 121 bpm"),
    "270737": ("https://cdn.freesound.org/previews/270/270737_5137234-hq.mp3", "bcnlab", "Song7_SHAKER_Fa_3:4_120bpms.wav"),
    "761490": ("https://cdn.freesound.org/previews/761/761490_15628574-hq.mp3", "BB_909", "Hi-Hat Loop 128bpm"),
    "610356": ("https://cdn.freesound.org/previews/610/610356_8667548-hq.mp3", "KJose", "120bpm_tumbao_on_bongos_1.flac"),
    "610360": ("https://cdn.freesound.org/previews/610/610360_8667548-hq.mp3", "KJose", "bongo_martillo_120bpm_var.flac"),
    "678284": ("https://cdn.freesound.org/previews/678/678284_14784311-hq.mp3", "msx2plus", "135bpm house hand percussion loop"),
    "165143": ("https://cdn.freesound.org/previews/165/165143_2997898-hq.mp3", "rhythmpeople", "Rpeople_126_TOPLOOP_07.wav"),
    "427469": ("https://cdn.freesound.org/previews/427/427469_28920-hq.mp3", "mikesh", "djembe grooves_kassa_120bpm.wav"),
    "868105": ("https://cdn.freesound.org/previews/868/868105_3173681-hq.mp3", "tkky", "120 BPM Funky Cowbell Drummer"),
    "276574": ("https://cdn.freesound.org/previews/276/276574_1823830-hq.mp3", "SeryLis", "Shaker 122 bpm.wav"),
    "44706": ("https://cdn.freesound.org/previews/44/44706_183905-hq.mp3", "uiop", "bongos_109bpm.aif"),
    "485401": ("https://cdn.freesound.org/previews/485/485401_9585786-hq.mp3", "Ancient.Sounds", "Djembe Loop 11 - 120 BPM.wav"),
    "539218": ("https://cdn.freesound.org/previews/539/539218_6043685-hq.mp3", "nnaudio", "Dirty Deeds Trippy Piano - 123bpm - Fmin"),
    "699085": ("https://cdn.freesound.org/previews/699/699085_11532701-hq.mp3", "deadrobotmusic", "KTHNXBYE Piano [104bpm Dsharp maj]"),
    "527327": ("https://cdn.freesound.org/previews/527/527327_3173681-hq.mp3", "tkky", "90 bpm wavey loop.wav"),
    "689911": ("https://cdn.freesound.org/previews/689/689911_15018884-hq.mp3", "deleted_user_15018884", "ATM Nowhere 1 (126BPM)"),
    "559453": ("https://cdn.freesound.org/previews/559/559453_4246353-hq.mp3", "Crabflag", "Spooky Loopy5_110BPM_F_Loop_PSS560.aif"),
    "684852": ("https://cdn.freesound.org/previews/684/684852_12701714-hq.mp3", "h3rb4", "Dark cowbell melody loop 85BPM.wav"),
    "277042": ("https://cdn.freesound.org/previews/277/277042_1743037-hq.mp3", "tmog.762", "Em 91-bpm Low Key Guitar Groove A.wav"),
    "411660": ("https://cdn.freesound.org/previews/411/411660_546044-hq.mp3", "deep into perspectives", "120bpmchodrprogrssion.wav"),
    "339982": ("https://cdn.freesound.org/previews/339/339982_6035865-hq.mp3", "FullMetalJedi", "Jazz01-140bpm.wav"),
}
I = "vcsl:Idiophones/Struck Idiophones/"
M = "vcsl:Membranophones/Struck Membranophones/"
VS = "vsco:Strings/"
VB = "vsco:Brass/"

# Layers of the orchestra hits: (source, pitch class it is tuned to, gain dB). The octave is
# the recording's own; the nearest key of that pitch class is used.
def hit(third):
    """Strings and brass on C and G over four octaves, timpani under them; `third` (3 = minor,
    4 = major, None = open fifths) is added in the middle."""
    L = [
        (VS + "Solo Contrabass/Spic/BKCtbss_Spic_C1_v3_rr1.wav", 0, -3),
        (VS + "Cello Section/spic/spic_C1_v2_RR1.wav", 0, -2),
        (VS + "Cello Section/spic/spic_G1_v2_RR1.wav", 7, -6),
        (VS + "Cello Section/spic/spic_C3_v2_RR1.wav", 0, -3),
        (VS + "Viola Section/spic/Violas_spic_G2_v2_rr1.wav", 7, -4),
        (VS + "Viola Section/spic/Violas_spic_C4_v2_rr1.wav", 0, -3),
        (VS + "Violin Section/Spic/VlnEns_Spic_G2_v2_rr1.wav", 7, -4),
        (VS + "Violin Section/Spic/VlnEns_Spic_C4_v2_rr1.wav", 0, -2),
        (VS + "Violin Section/Spic/VlnEns_Spic_G4_v2_rr1.wav", 7, -4),
        (VS + "Violin Section/Spic/VlnEns_Spic_D5_v2_rr1.wav", 0, -5),
        (VB + "Tuba/stac/Tuba3_stac_D2_v2_rr1_Sum.wav", 0, -5),
        (VB + "Tenor Trombone/stac/tenortbn_stac_D3_v4_rr1.wav", 0, -5),
        (VB + "Tenor Trombone/stac/tenortbn_stac_F2_v4_rr1.wav", 7, -7),
        (VB + "F Horn/stac/MOHorn_stac_C3_v3_rr1.wav", 0, -5),
        (VB + "F Horn/stac/MOHorn_stac_F2_v3_rr1.wav", 7, -7),
        (VB + "Trumpet/stac/Sum_SHTrumpet_stac_C3_v3_rr1.wav", 0, -5),
        (VB + "Trumpet/stac/Sum_SHTrumpet_stac_G3_v3_rr1.wav", 7, -7),
        (VB + "Trumpet/stac/Sum_SHTrumpet_stac_C5_v3_rr1.wav", 0, -8),
        ("vsco:Percussion/Timpani/Timpani2_Hit_v4_rr1_Sum.wav", 0, -6),
    ]
    if third is not None:
        L += [
            (VS + "Viola Section/spic/Violas_spic_E4_v2_rr1.wav", third, -4),
            (VS + "Violin Section/Spic/VlnEns_Spic_E4_v2_rr1.wav", third, -4),
            (VB + "F Horn/stac/MOHorn_stac_D4_v3_rr1.wav", third, -7),
            (VB + "Trumpet/stac/Sum_SHTrumpet_stac_D#3_v3_rr1.wav", third, -7),
        ]
    return L

STRINGS_STAB = [
    (VS + "Solo Contrabass/Spic/BKCtbss_Spic_C1_v3_rr1.wav", 0, -3),
    (VS + "Cello Section/spic/spic_C1_v2_RR1.wav", 0, 0),
    (VS + "Cello Section/spic/spic_C3_v2_RR1.wav", 0, -2),
    (VS + "Viola Section/spic/Violas_spic_C4_v2_rr1.wav", 0, -1),
    (VS + "Violin Section/Spic/VlnEns_Spic_C4_v2_rr1.wav", 0, 0),
    (VS + "Violin Section/Spic/VlnEns_Spic_D5_v2_rr1.wav", 0, -4),
]
BRASS_STAB = [
    (VB + "Tuba/stac/Tuba3_stac_D2_v2_rr1_Sum.wav", 0, -2),
    (VB + "Tenor Trombone/stac/tenortbn_stac_D3_v4_rr1.wav", 0, -1),
    (VB + "F Horn/stac/MOHorn_stac_C3_v3_rr1.wav", 0, -1),
    (VB + "Trumpet/stac/Sum_SHTrumpet_stac_C3_v3_rr1.wav", 0, 0),
    (VB + "Trumpet/stac/Sum_SHTrumpet_stac_C5_v3_rr1.wav", 0, -5),
]
PIZZ = [
    (VS + "Solo Contrabass/Pizz/BKCtbss_Pizz_C1_v3_rr1.wav", 0, -3),
    (VS + "Cello Section/pizzT/pizzT_C3_v2_RR1.wav", 0, 0),
    (VS + "Violin Section/Pizz/VlnEns_Pizz_C4_v2_rr1.wav", 0, -1),
]

# (output file, display name, group, source, max seconds, root key[, options])
# root key None = measured (`pitch`). Options: tune (resample so the note is exactly on the
# root key given), soft (keep a quiet start: swells), drive (dB into a tanh saturator),
# unlisted (keep embedded for saved projects, omit from the browser),
# loop ((bpm, bars): a loop of that many bars, see the module comment; max seconds unused),
# gemini ((score, note): how Gemini rated the sound for its use when it was picked, 1-10, and its
# few-word description; kept as metadata for a later search or tagging, not used by the build),
# tags ((instrument, genres, mood): Gemini's description of a loop, metadata like gemini).
T = {"tune": True}
SOFT = {"soft": True}
UNLISTED = {"unlisted": True}
SG = "stargate:stargate-sample-pack/fugue-state-audio/drums/"
TR8 = "mck:TR8/"


def loop(bpm, bars, **opt):
    return {"loop": (bpm, bars), **opt}


def g(score, note, **opt):
    return {"gemini": (score, note), **opt}


# Virtuosity Drums is recorded on several microphones at once: a pick sums one hit's files at
# unity gain, as the kit's own default mix does (kick, snare and overhead mics; "room" or "mid"
# adds that pair).
MICS = {"kit": ("kickmic", "snaremic", "oh"), "room": ("kickmic", "snaremic", "oh", "room"), "mid": ("kickmic", "snaremic", "oh", "mid")}


def vd(piece, hit, blend):
    return {"mix": [f"vd:Samples/{m}/{piece}/{m}_{hit}.flac" for m in MICS[blend]], "hit": hit, "blend": blend}
PICKS = [
    ("kick-808.flac", "808 Kick", "Kicks", "808-kit/kick-tone50-decay50.wav", 1.2, 60),
    ("kick-808-short.flac", "808 Kick Short", "Kicks", "808-kit/kick-tone00-decay25.wav", 0.5, 60),
    ("kick-808-tight.flac", "808 Kick Tight", "Kicks", "808-kit/kick-tone50-decay00.wav", 0.25, 60, UNLISTED),
    ("kick-808-bright.flac", "808 Kick Bright", "Kicks", "808-kit/kick-tone100-decay25.wav", 0.5, 60, UNLISTED),
    ("kick-studio.flac", "Studio Kick", "Kicks", "studio-drums/kick-v4.wav", 0.9, 60, UNLISTED),
    ("kick-studio-soft.flac", "Studio Kick Soft", "Kicks", "studio-drums/kick-v3.wav", 0.9, 60, UNLISTED),
    ("kick-cajon.flac", "Cajon Kick", "Kicks", "percussion-fx/cajon-bass-v3.wav", 0.9, 60),
    ("kick-808-long.flac", "808 Kick Long", "Kicks", "808:bd8/BD5075.WAV", 1.5, 60, UNLISTED),
    ("kick-808-boom.flac", "808 Kick Boom", "Kicks", "808:bd8/BD0010.WAV", 2.0, 60, UNLISTED),
    ("kick-808-deep.flac", "808 Kick Deep", "Kicks", "808:bd8/BD0075.WAV", 1.5, 60, UNLISTED),
    ("kick-808-punch.flac", "808 Kick Punch", "Kicks", "808:bd8/BD7550.WAV", 1.2, 60, UNLISTED),
    ("kick-808-click.flac", "808 Kick Click", "Kicks", "808:bd8/BD1000.WAV", 0.25, 60, UNLISTED),
    ("kick-trap.flac", "Trap Kick", "Kicks", "fs:353396", 0.8, 60, UNLISTED),
    ("kick-trap-knock.flac", "Trap Kick Knock", "Kicks", "fs:190942", 1.0, 60, UNLISTED),
    ("kick-trap-boom.flac", "Trap Kick Boom", "Kicks", "fs:240893", 1.6, 60, UNLISTED),
    ("kick-trap-rack.flac", "Trap Kick Rack", "Kicks", "fs:542893", 0.5, 60),
    ("kick-trap-knock-2.flac", "Trap Kick Knock 2", "Kicks", "fs:508909", 0.5, 60),
    ("kick-trap-clip.flac", "Trap Kick Clip", "Kicks", "fs:542899", 0.5, 60),
    ("kick-trap-hard.flac", "Trap Kick Hard", "Kicks", "fs:421108", 0.5, 60),
    ("kick-trap-punch.flac", "Trap Kick Punch", "Kicks", "fs:666823", 0.5, 60),
    ("kick-trap-top.flac", "Trap Kick Top", "Kicks", "fs:501553", 0.4, 60),
    ("kick-trap-phonk.flac", "Trap Kick Phonk", "Kicks", "fs:832660", 0.5, 60),
    ("kick-trap-tight.flac", "Trap Kick Tight", "Kicks", "fs:542877", 0.5, 60),
    ("kick-trap-bounce.flac", "Trap Kick Bounce", "Kicks", "fs:717631", 0.5, 60),
    ("kick-trap-stomp.flac", "Trap Kick Stomp", "Kicks", "fs:691738", 0.6, 60),
    ("kick-trap-clean.flac", "Trap Kick Clean", "Kicks", "fs:866443", 0.5, 60),
    ("kick-trap-brick.flac", "Trap Kick Brick", "Kicks", "fs:836743", 0.4, 60),
    ("kick-trap-heavy.flac", "Trap Kick Heavy", "Kicks", "fs:704245", 0.5, 60),
    ("kick-trap-dark.flac", "Trap Kick Dark", "Kicks", "fs:542889", 0.5, 60),
    ("kick-rock-tight.flac", "Rock Kick Tight", "Kicks", "fs:166190", 0.8, 60, g(9, "Tight crisp modern pop-rock kick, very clean")),
    ("kick-rock-deep.flac", "Rock Kick Deep", "Kicks", "fs:806079", 0.8, 60, g(9, "Full deep punchy acoustic rock kick")),
    ("kick-rock-punch.flac", "Rock Kick Punch", "Kicks", "fs:685865", 0.8, 60, g(9, "Full punchy acoustic rock kick, crisp attack")),
    ("kick-rock-tape.flac", "Rock Kick Tape", "Kicks", "fs:634920", 0.8, 60, g(9, "Full, punchy, clean kick for pop and rock")),
    ("kick-rock-warm.flac", "Rock Kick Warm", "Kicks", "fs:556192", 0.8, 60, g(8, "Punchy warm acoustic rock kick, solid low end")),
    ("kick-rock-beater.flac", "Rock Kick Beater", "Kicks", "fs:805455", 0.8, 60, g(8, "Punchy acoustic kick with clear beater slap")),
    ("kick-rock-snappy.flac", "Rock Kick Snappy", "Kicks", "fs:416204", 0.8, 60, g(8, "Snappy bright modern pop-rock kick, tight decay", unlisted=True)),
    ("kick-rock-natural.flac", "Rock Kick Natural", "Kicks", "fs:223537", 0.8, 60, g(8, "Clean natural acoustic kick, balanced warm tone")),
    ("kick-rock-knock.flac", "Rock Kick Knock", "Kicks", "fs:808183", 0.8, 60, g(8, "Thick punchy modern pop kick, strong knock")),
    ("kick-rock-big.flac", "Rock Kick Big", "Kicks", "fs:860524", 0.8, 60, g(8, "Big resonant classic rock kick, deep boom")),
    ("kick-rock-thump.flac", "Rock Kick Thump", "Kicks", "fs:508934", 0.8, 60, g(8, "Punchy acoustic rock kick, solid tight thump")),
    ("kick-rock-dry.flac", "Rock Kick Dry", "Kicks", "fs:695888", 0.8, 60, g(8, "Clean, tight dry kick with balanced punch")),
    ("kick-rock-modern.flac", "Rock Kick Modern", "Kicks", "fs:646154", 0.8, 60, g(8, "Crisp, punchy modern pop-rock kick drum")),
    ("kick-rock-muted.flac", "Rock Kick Muted", "Kicks", "fs:529544", 0.8, 60, g(7, "Warm dark muted kick, soft beater thump")),
    ("kick-rock-room.flac", "Rock Kick Room", "Kicks", "fs:756782", 0.8, 60, g(7, "Resonant acoustic rock kick with room sustain")),
    ("kick-rock-drive.flac", "Rock Kick Drive", "Kicks", ("kick-rock-thump.flac", "kick-rock-snappy.flac"), 0.26, 60, {
        "eq": "highpass=f=28,equalizer=f=65:t=q:w=1:g=2,equalizer=f=240:t=q:w=0.9:g=-3,"
              "equalizer=f=3500:t=q:w=0.7:g=3,equalizer=f=8200:t=q:w=0.8:g=2",
        "envelope": [(0, 1.5), (9, 1.5), (25, 0), (75, 1), (110, -1), (170, -12), (255, -70)],
        "saturation": (0.30, 2.2), "attack": (1400, 0.48, 0.023),
    }),
    ("snare-808.flac", "808 Snare", "Snares", "808-kit/snare-tone50-snap75.wav", 0.5, 60),
    ("snare-808-bright.flac", "808 Snare Bright", "Snares", "808-kit/snare-tone100-snap75.wav", 0.5, 60),
    ("snare-808-dark.flac", "808 Snare Dark", "Snares", "808-kit/snare-tone00-snap75.wav", 0.5, 60),
    ("rimshot-808.flac", "808 Rimshot", "Snares", "808-kit/rimshot.wav", 0.25, 60),
    ("snare-studio.flac", "Studio Snare", "Snares", "studio-drums/snare-v4.wav", 1.2, 60),
    ("snare-studio-2.flac", "Studio Snare 2", "Snares", "studio-drums/snare2-v3.wav", 1.0, 60),
    ("sidestick-studio.flac", "Studio Side Stick", "Snares", "studio-drums/side-stick.wav", 0.6, 60),
    ("cajon-slap.flac", "Cajon Slap", "Snares", "percussion-fx/cajon-slap-v2.wav", 0.8, 60),
    ("snare-808-soft.flac", "808 Snare Soft", "Snares", "808:sd8/SD5000.WAV", 0.5, 60),
    ("snare-808-snappy.flac", "808 Snare Snappy", "Snares", "808:sd8/SD5010.WAV", 0.5, 60),
    ("snare-808-low.flac", "808 Snare Low", "Snares", "808:sd8/SD2550.WAV", 0.5, 60),
    ("snare-808-tight.flac", "808 Snare Tight", "Snares", "808:sd8/SD7525.WAV", 0.5, 60),
    ("snare-studio-3.flac", "Studio Snare 3", "Snares", M + "Snare Drum, Modern 3/Snare4_HitSN_v5_rr1_Mid.wav", 1.0, 60),
    ("snare-studio-off.flac", "Studio Snare Wires Off", "Snares", M + "Snare Drum, Modern 1/Snare2_HitNS_v6_rr1_Mid.wav", 1.0, 60),
    ("rimshot-studio.flac", "Studio Rimshot", "Snares", M + "Snare Drum, Modern 3/Snare4_rimshot_v4_rr1_Mid.wav", 1.0, 60),
    ("crossstick-studio.flac", "Studio Cross Stick", "Snares", M + "Snare Drum, Modern 3/Snare4_Xstick_v2_rr1_Mid.wav", 0.6, 60),
    ("snare-rope.flac", "Rope Snare", "Snares", M + "Snare Drum, Rope Tension/Hi/RopeSnare_hi_sn_Main_vl4_rr1.wav", 1.2, 60),
    ("snare-field.flac", "Field Drum", "Snares", M + "Snare Drum, Rope Tension/Low/RopeSnare_low_sn_Main_vl3_rr1.wav", 1.4, 60),
    ("snare-trap.flac", "Trap Snare", "Snares", "fs:517297", 0.5, 60),
    ("snare-trap-crisp.flac", "Trap Snare Crisp", "Snares", "fs:347136", 0.6, 60),
    ("snare-tr8.flac", "TR-8 Snare", "Snares", TR8 + "SD/001_808_Snare_Drum_1.wav", 0.6, 60),
    ("rimshot-tight.flac", "Rimshot Tight", "Snares", "fs:132418", 1.1, 60),
    ("snare-trap-punch.flac", "Trap Snare Punch", "Snares", "fs:240434", 0.6, 60, g(9, "Clean punchy modern trap snare")),
    ("snare-trap-tight.flac", "Trap Snare Tight", "Snares", "fs:399747", 0.6, 60, g(9, "Crisp punchy tight trap snare")),
    ("snare-trap-hard.flac", "Trap Snare Hard", "Snares", "fs:169950", 0.6, 60, g(9, "Hard-hitting crisp Southside trap snare")),
    ("snare-trap-sharp.flac", "Trap Snare Sharp", "Snares", "fs:542850", 0.6, 60, g(9, "Razor-sharp crisp modern trap snare")),
    ("snare-trap-classic.flac", "Trap Snare Classic", "Snares", "fs:632704", 0.6, 60, g(9, "Crisp punchy classic trap snare")),
    ("snare-trap-layered.flac", "Trap Snare Layered", "Snares", "fs:542851", 0.6, 60, g(9, "Bright punchy layered trap snare")),
    ("snare-trap-clean.flac", "Trap Snare Clean", "Snares", "fs:542866", 0.6, 60, g(9, "Clean punchy classic trap snare")),
    ("snare-trap-smack.flac", "Trap Snare Smack", "Snares", "fs:542873", 0.6, 60, g(9, "Hard-hitting crisp trap snare")),
    ("snare-trap-clap.flac", "Trap Snare Clap", "Snares", "fs:577235", 0.6, 60, g(9, "Sharp cutting layered trap clap-snare")),
    ("snare-trap-round.flac", "Trap Snare Round", "Snares", "fs:577207", 0.6, 60, g(9, "Clean tight punchy classic trap snare")),
    ("snare-trap-snap.flac", "Trap Snare Snap", "Snares", "fs:577226", 0.6, 60, g(9, "Tight crisp punchy trap snare")),
    ("snare-trap-dirty.flac", "Trap Snare Dirty", "Snares", "fs:320870", 0.6, 60, g(8, "Short crispy high-pitched trap snare")),
    ("snare-trap-rage.flac", "Trap Snare Rage", "Snares", "fs:252743", 0.2, 60, g(8, "Snappy bright tonal rage snare")),
    ("snare-trap-low.flac", "Trap Snare Low", "Snares", "fs:355068", 0.6, 60, g(8, "Clean classic 808 trap snare")),
    ("snare-rock-full.flac", "Rock Snare Full", "Snares", "fs:207170", 0.9, 60, g(9, "Full punchy studio rock snare, clean tail")),
    ("snare-rock-rimshot.flac", "Rock Snare Rimshot", "Snares", "fs:82281", 0.9, 60, g(9, "Crisp bright studio pop-rock snare, balanced room")),
    ("snare-rock-crack.flac", "Rock Snare Crack", "Snares", "fs:50759", 0.9, 60, g(9, "Full cracking rock snare, rich wire sizzle")),
    ("snare-rock-tape.flac", "Rock Snare Tape", "Snares", "fs:819642", 0.9, 60, g(9, "Fat, tight, punchy modern pop-rock snare")),
    ("snare-pop-damped.flac", "Pop Snare Damped", "Snares", "fs:19435", 0.9, 60, g(9, "Crisp, well-damped studio snare, great balance")),
    ("snare-pop-bright.flac", "Pop Snare Bright", "Snares", "fs:176001", 0.9, 60, g(9, "Bright, punchy, clean pop-rock acoustic snare", unlisted=True)),
    ("snare-pop-80s.flac", "Pop Snare 80s", "Snares", "fs:41355", 0.9, 60, g(9, "Strong, punchy modern rock snare hit")),
    ("snare-pop-tight.flac", "Pop Snare Tight", "Snares", "fs:426832", 0.9, 60, g(9, "Crisp tight damped snare for modern pop")),
    ("snare-rock-balanced.flac", "Rock Snare Balanced", "Snares", "fs:375451", 0.9, 60, g(9, "Punchy balanced studio snare for pop rock")),
    ("snare-rock-live.flac", "Rock Snare Live", "Snares", vd("snare", "snare_center_vl36", "mid"), 0.9, 60, g(9, "Solid natural studio rock snare, crisp wires")),
    ("snare-rock-rim-close.flac", "Rock Snare Rim Close", "Snares", vd("snare", "snare_rimshot_vl12", "kit"), 0.9, 60, g(9, "Full bodied clean acoustic rock studio snare")),
    ("snare-rock-rim-room.flac", "Rock Snare Rim Room", "Snares", vd("snare", "snare_rimshot_vl12", "room"), 0.9, 60, g(9, "Hard crisp acoustic rock snare, bright crack")),
    ("crossstick-rock.flac", "Rock Cross Stick", "Snares", vd("snare", "snare_crossstick_vl16", "room"), 0.9, 60, g(9, "Snappy tight dry studio snare, sharp attack")),
    ("snare-rock-room.flac", "Rock Snare Room", "Snares", "fs:529542", 0.9, 60, g(8, "Punchy acoustic rock snare with natural room")),
    ("snare-rock-warm.flac", "Rock Snare Warm", "Snares", "fs:84890", 0.9, 60, g(8, "Warm full-bodied acoustic snare with clean decay")),
    ("snare-rock-mid.flac", "Rock Snare Mid", "Snares", "fs:556182", 0.9, 60, g(8, "Natural mid-tuned acoustic snare, clean wire decay")),
    ("snare-rock-cut.flac", "Rock Snare Cut", "Snares", ("snare-rock-mid.flac", "snare-rock-balanced.flac"), 0.36, 60, {
        "eq": "highpass=f=76,equalizer=f=185:t=q:w=1.7:g=1,equalizer=f=510:t=q:w=1.1:g=-4,"
              "equalizer=f=2200:t=q:w=0.9:g=2.3,equalizer=f=7400:t=q:w=0.7:g=5",
        "envelope": [(0, 0), (10, 0), (38, 1.3), (70, 0), (125, -3), (200, -11), (350, -65)],
        "saturation": (0.43, 3.1), "attack": (2450, 0.62, 0.08),
    }),
    ("clap-808.flac", "808 Clap", "Claps", "808-kit/clap.wav", 1.0, 60),
    ("clap-hand.flac", "Hand Clap", "Claps", "percussion-fx/clap-v4.wav", 0.45, 60),
    ("clap-hand-soft.flac", "Hand Clap Soft", "Claps", "percussion-fx/clap-v3.wav", 0.6, 60),
    ("clap-group.flac", "Group Clap", "Claps", I + "Claps/Clap_rr1.wav", 0.7, 60),
    ("clap-group-2.flac", "Group Clap 2", "Claps", I + "Claps/Clap_rr4.wav", 0.7, 60),
    ("whip.flac", "Whip Crack", "Claps", I + "Slapstick/slapstick_rr1.wav", 0.6, 60),
    ("clap-snare.flac", "Clap Snare", "Claps", "fs:355065", 0.7, 60),
    ("clap-trap-crisp.flac", "Trap Clap Crisp", "Claps", "fs:647745", 0.4, 60),
    ("clap-tr8.flac", "TR-8 Clap", "Claps", TR8 + "PERC/017_808_Hand_Clap.wav", 0.8, 60),
    ("clap-trap-punch.flac", "Trap Clap Punch", "Claps", "fs:199266", 0.5, 60, g(9, "Punchy tight classic trap clap")),
    ("clap-trap-warm.flac", "Trap Clap Warm", "Claps", "fs:542834", 0.5, 60, g(9, "Warm punchy classic 808 trap clap")),
    ("clap-trap-thick.flac", "Trap Clap Thick", "Claps", "fs:513415", 0.5, 60, g(9, "Thick punchy hard-hitting trap clap")),
    ("clap-trap-layered.flac", "Trap Clap Layered", "Claps", "fs:542837", 0.5, 60, g(9, "Crisp punchy layered trap clap")),
    ("clap-trap-tight.flac", "Trap Clap Tight", "Claps", "fs:532248", 0.5, 60, g(9, "Crisp tight classic trap clap")),
    ("clap-trap-bright.flac", "Trap Clap Bright", "Claps", "fs:542831", 0.5, 60, g(9, "Bright crisp classic 808 clap")),
    ("clap-trap-hard.flac", "Trap Clap Hard", "Claps", "fs:828843", 0.5, 60, g(9, "Hard-hitting crisp Southside trap clap")),
    ("clap-trap-short.flac", "Trap Clap Short", "Claps", "fs:513421", 0.5, 60, g(8, "Crisp bright modern trap clap")),
    ("clap-trap-gritty.flac", "Trap Clap Gritty", "Claps", "fs:513413", 0.5, 60, g(8, "Punchy mid-forward gritty trap clap")),
    ("clap-trap-sharp.flac", "Trap Clap Sharp", "Claps", "fs:513419", 0.5, 60, g(8, "Sharp bright snappy trap clap")),
    ("clap-trap-click.flac", "Trap Clap Click", "Claps", "fs:532245", 0.5, 60, g(8, "Crisp snappy bright trap clap")),
    ("clap-trap-clean.flac", "Trap Clap Clean", "Claps", "fs:532246", 0.5, 60, g(8, "Clean punchy tight trap clap")),
    ("finger-snap.flac", "Finger Snap", "Claps", "fs:332604", 0.4, 60),
    ("hat-808-closed.flac", "808 Closed Hat", "Hats", "808-kit/hat-closed.wav", 0.25, 60),
    ("hat-808-open.flac", "808 Open Hat", "Hats", "808-kit/hat-open-decay75.wav", 0.75, 60),
    ("hat-808-pedal.flac", "808 Pedal Hat", "Hats", "808-kit/hat-open-decay00.wav", 0.25, 60),
    ("hat-studio-closed.flac", "Studio Closed Hat", "Hats", "studio-drums/hat-closed-v4.wav", 0.5, 60),
    ("hat-studio-open.flac", "Studio Open Hat", "Hats", "studio-drums/hat-open.wav", 2.5, 60),
    ("hat-studio-pedal.flac", "Studio Pedal Hat", "Hats", "studio-drums/hat-pedal.wav", 0.5, 60),
    ("hat-808-open-short.flac", "808 Open Hat Short", "Hats", "808:oh8/OH25.WAV", 0.4, 60),
    ("hat-808-open-long.flac", "808 Open Hat Long", "Hats", "808:oh8/OH10.WAV", 1.5, 60),
    ("hat-studio-soft.flac", "Studio Closed Hat Soft", "Hats", I + "Hi-Hat Cymbal/HiHat_HitC_v2_rr1_Mid.wav", 0.5, 60),
    ("hat-studio-loose.flac", "Studio Loose Hat", "Hats", I + "Hi-Hat Cymbal/HiHat_HitLoose_rr1_Mid.wav", 1.2, 60),
    ("hat-studio-openclose.flac", "Studio Hat Open-Close", "Hats", I + "Hi-Hat Cymbal/HiHat_HitOC_rr5_Mid.wav", 1.2, 60),
    ("hat-trap-tick.flac", "Trap Hat Tick", "Hats", "fs:75037", 0.3, 60),
    ("hat-x0x.flac", "x0x Hat", "Hats", SG + "hihats/x0xproc2-hatclsd.wav", 0.2, 60),
    ("hat-tr8-closed.flac", "TR-8 Closed Hat", "Hats", TR8 + "HATS/004_808_Closed_HiHat_Short.wav", 0.3, 60),
    ("hat-tr8-open.flac", "TR-8 Open Hat", "Hats", TR8 + "HATS/001_808_Open_HiHat.wav", 1.0, 60),
    ("hat-open-choked.flac", "Open Hat Choked", "Hats", "fs:91791", 0.4, 60),
    ("hat-open-zildjian.flac", "Open Hat Zildjian", "Hats", "fs:816813", 1.6, 60),
    ("hat-trap-punch.flac", "Trap Hat Punch", "Hats", "fs:506452", 0.3, 60, g(9, "Classic punchy 808-style trap closed hat")),
    ("hat-trap-crisp.flac", "Trap Hat Crisp", "Hats", "fs:509965", 0.3, 60, g(9, "Sharp tight crisp trap closed hat")),
    ("hat-trap-sharp.flac", "Trap Hat Sharp", "Hats", "fs:509968", 0.3, 60, g(9, "Punchy razor-sharp modern trap hat")),
    ("hat-trap-bright.flac", "Trap Hat Bright", "Hats", "fs:509971", 0.3, 60, g(9, "Ultra-crisp cutting modern trap hat")),
    ("hat-trap-tight.flac", "Trap Hat Tight", "Hats", "fs:542802", 0.3, 60, g(9, "Crisp, tight classic trap hat")),
    ("hat-trap-snap.flac", "Trap Hat Snap", "Hats", "fs:542796", 0.3, 60, g(9, "Punchy, sharp modern trap hat")),
    ("hat-trap-cut.flac", "Trap Hat Cut", "Hats", "fs:513363", 0.3, 60, g(9, "Sharp, cutting punchy trap hat")),
    ("hat-trap-classic.flac", "Trap Hat Classic", "Hats", "fs:513367", 0.3, 60, g(9, "Crisp tight classic trap tick")),
    ("hat-trap-metal.flac", "Trap Hat Metal", "Hats", "fs:588131", 0.3, 60, g(9, "Sharp snappy tight metallic hat")),
    ("hat-trap-open-smooth.flac", "Trap Open Hat Smooth", "Hats", "fs:509984", 0.8, 60, g(9, "Smooth classic 808 synthesized open hat")),
    ("hat-trap-open-bright.flac", "Trap Open Hat Bright", "Hats", "fs:612837", 0.8, 60, g(9, "Crisp bright modern trap open hat")),
    ("hat-trap-open-short.flac", "Trap Open Hat Short", "Hats", "fs:513383", 0.8, 60, g(9, "Punchy bright tight trap open hat")),
    ("hat-rock-edge.flac", "Rock Hat Edge", "Hats", "fs:140534", 0.5, 60, g(9, "Punchy medium-tight acoustic edge closed hat")),
    ("hat-rock-tip.flac", "Rock Hat Tip", "Hats", "fs:321454", 0.5, 60, g(9, "Crisp acoustic tip hit, clean and balanced")),
    ("hat-rock-natural.flac", "Rock Hat Natural", "Hats", "fs:132415", 0.5, 60, g(9, "Strong, natural acoustic rock closed hi-hat", unlisted=True)),
    ("hat-rock-warm.flac", "Rock Hat Warm", "Hats", "fs:93910", 0.5, 60, g(9, "Full-bodied, punchy acoustic closed hat, warm attack")),
    ("hat-rock-full.flac", "Rock Hat Full", "Hats", "fs:271422", 0.5, 60, g(9, "Punchy, full acoustic closed hat, rock tone")),
    ("hat-rock-live.flac", "Rock Hat Live", "Hats", vd("hh", "hh_closed_vl4_rr1", "kit"), 0.5, 60, g(9, "Full, punchy acoustic closed hat with natural body")),
    ("hat-rock-room.flac", "Rock Hat Room", "Hats", vd("hh", "hh_closed_vl4_rr1", "room"), 0.5, 60, g(9, "Clean, solid acoustic rock closed hi-hat hit")),
    ("hat-rock-open-smooth.flac", "Rock Open Hat Smooth", "Hats", "fs:566892", 1.6, 60, g(9, "Clean full acoustic open hat with smooth decay")),
    ("hat-rock-open-loud.flac", "Rock Open Hat Loud", "Hats", "fs:104225", 1.6, 60, g(9, "Warm natural acoustic open hat, well recorded")),
    ("hat-rock-open-punch.flac", "Rock Open Hat Punch", "Hats", "fs:416249", 1.6, 60, g(9, "Punchy full-bodied rock open hi-hat")),
    ("hat-rock-open-bright.flac", "Rock Open Hat Bright", "Hats", "fs:506450", 1.6, 60, g(9, "Bright clean acoustic open hat, natural sustain")),
    ("hat-rock-open-soft.flac", "Rock Open Hat Soft", "Hats", "fs:104228", 1.6, 60, g(9, "Crisp warm acoustic open hat, great decay")),
    ("hat-rock-open-shimmer.flac", "Rock Open Hat Shimmer", "Hats", "fs:509985", 1.6, 60, g(9, "Clean shimmering acoustic open hi-hat")),
    ("cymbal-808.flac", "808 Cymbal", "Cymbals", "808-kit/cymbal-tone50-decay50.wav", 2.5, 60),
    ("crash-studio.flac", "Studio Crash", "Cymbals", "studio-drums/crash-v3.wav", 5.0, 60),
    ("ride-studio.flac", "Studio Ride", "Cymbals", "studio-drums/ride-v3.wav", 3.0, 60),
    ("ride-bell-studio.flac", "Studio Ride Bell", "Cymbals", "studio-drums/ride-bell-v2.wav", 2.5, 60),
    ("cymbal-808-short.flac", "808 Cymbal Short", "Cymbals", "808:cy8/CY5000.WAV", 1.0, 60),
    ("cymbal-808-bright.flac", "808 Cymbal Bright", "Cymbals", "808:cy8/CY1050.WAV", 2.5, 60),
    ("cymbal-suspended.flac", "Suspended Cymbal", "Cymbals", I + "Suspended Cymbal 1/susCymb1_hit_fff1.wav", 4.0, 60, UNLISTED),
    ("cymbal-bell.flac", "Cymbal Bell", "Cymbals", I + "Suspended Cymbal 1/susCymb1_hit_bell_fff1.wav", 3.0, 60, UNLISTED),
    ("crash-choke.flac", "Crash Choke", "Cymbals", I + "Clash Cymbals 1/cymbal_crash1_short1.wav", 1.5, 60),
    ("finger-cymbals.flac", "Finger Cymbals", "Cymbals", I + "Finger Cymbals/Fing_Cymb.wav", 2.0, 60),
    ("crash-rock-16-soft.flac", "Rock Crash 16 Soft", "Cymbals", "fs:104219", 4.0, 60, g(9, "Crisp shimmering acoustic crash with smooth long tail")),
    ("crash-rock-16-medium.flac", "Rock Crash 16 Medium", "Cymbals", "fs:104220", 4.0, 60, g(9, "Clean bright acoustic crash with natural full decay")),
    ("crash-rock-16.flac", "Rock Crash 16", "Cymbals", "fs:104217", 4.0, 60, g(9, "Warm medium acoustic crash, balanced and well recorded")),
    ("crash-rock-16-hard.flac", "Rock Crash 16 Hard", "Cymbals", "fs:104218", 4.0, 60, g(9, "Well-recorded classic rock crash, full and balanced")),
    ("crash-rock-17.flac", "Rock Crash 17", "Cymbals", "fs:104209", 4.0, 60, g(9, "Full-bodied acoustic crash, rich shimmer and clean decay")),
    ("crash-rock-17-hard.flac", "Rock Crash 17 Hard", "Cymbals", "fs:104210", 4.0, 60, g(9, "Clean bright classic crash with smooth natural sustain")),
    ("crash-rock-18-soft.flac", "Rock Crash 18 Soft", "Cymbals", "fs:104215", 4.0, 60, g(9, "Punchy balanced acoustic crash, great for pop rock")),
    ("crash-rock-18-hard.flac", "Rock Crash 18 Hard", "Cymbals", "fs:104214", 4.0, 60, g(9, "Crisp bright acoustic crash, clean stick attack")),
    ("crash-rock-thin.flac", "Rock Crash Thin", "Cymbals", "fs:696226", 4.0, 60, g(9, "Full warm rock crash with long natural decay")),
    ("crash-rock-punch.flac", "Rock Crash Punch", "Cymbals", "fs:45102", 4.0, 60, g(9, "Punchy full-bodied acoustic crash with smooth natural tail")),
    ("crash-rock-ride.flac", "Rock Crash Ride", "Cymbals", "fs:799423", 4.0, 60, g(9, "Full punchy acoustic rock crash, balanced and clean")),
    ("crash-rock-room.flac", "Rock Crash Room", "Cymbals", vd("crash", "crash_crash_vl3_rr1", "room"), 4.0, 60, g(9, "Full-bodied, rich acoustic rock crash, smooth sustain")),
    ("ride-rock-soft.flac", "Rock Ride Soft", "Cymbals", "fs:104238", 3.0, 60, g(9, "Crisp acoustic ride bow with smooth shimmer")),
    ("ride-rock-medium.flac", "Rock Ride Medium", "Cymbals", "fs:104239", 3.0, 60, g(9, "Clean acoustic ride hit, balanced ping and wash")),
    ("ride-rock-bright.flac", "Rock Ride Bright", "Cymbals", "fs:171489", 3.0, 60, g(9, "Bright full acoustic ride, great stick definition")),
    ("ride-rock-warm.flac", "Rock Ride Warm", "Cymbals", vd("ride", "ride_ride_vl3_rr1", "kit"), 3.0, 60, g(9, "Warm balanced acoustic ride hit, natural decay")),
    ("ride-rock-room.flac", "Rock Ride Room", "Cymbals", vd("ride", "ride_ride_vl3_rr1", "room"), 3.0, 60, g(9, "Crisp articulate acoustic ride hit, studio quality")),
    ("ride-rock-shoulder.flac", "Rock Ride Shoulder", "Cymbals", vd("ride", "ride_ride_vl3_rr1", "mid"), 3.0, 60, g(9, "Bright punchy acoustic ride shoulder hit")),
    ("ride-rock-bell.flac", "Rock Ride Bell", "Cymbals", "fs:104233", 3.0, 60, g(9, "Crisp dry ride ping with clean decay")),
    ("ride-rock-bell-hard.flac", "Rock Ride Bell Hard", "Cymbals", "fs:104234", 3.0, 60, g(9, "Crisp balanced ride ping, clean decay")),
    ("ride-rock-bell-soft.flac", "Rock Ride Bell Soft", "Cymbals", "fs:700811", 3.0, 60, g(9, "Clean studio acoustic ride bow hit")),
    ("ride-rock-bell-ring.flac", "Rock Ride Bell Ring", "Cymbals", "fs:117003", 3.0, 60, g(9, "Clear acoustic ride bell, natural ring")),
    ("ride-rock-bell-cut.flac", "Rock Ride Bell Cut", "Cymbals", vd("ride", "ride_bell_vl3_rr1", "kit"), 3.0, 60, g(9, "Strong cutting acoustic ride bell hit")),
    ("ride-rock-bell-room.flac", "Rock Ride Bell Room", "Cymbals", vd("ride", "ride_bell_vl3_rr1", "room"), 3.0, 60, g(9, "Clean articulate acoustic ride bell hit")),
    ("tom-808-low.flac", "808 Low Tom", "Toms", "808-kit/tom-low.wav", 1.0, 60),
    ("tom-808-mid.flac", "808 Mid Tom", "Toms", "808-kit/tom-mid.wav", 1.0, 60),
    ("tom-808-high.flac", "808 High Tom", "Toms", "808-kit/tom-high.wav", 1.0, 60),
    ("tom-studio-low.flac", "Studio Low Tom", "Toms", "studio-drums/tom-low-v3.wav", 1.8, 60),
    ("tom-studio-high.flac", "Studio High Tom", "Toms", "studio-drums/tom-high-v3.wav", 1.6, 60),
    ("tom-808-deep.flac", "808 Low Tom Deep", "Toms", "808:lt8/LT00.WAV", 1.0, 60),
    ("tom-808-bright.flac", "808 High Tom Bright", "Toms", "808:ht8/HT10.WAV", 1.0, 60),
    ("tom-studio-rim.flac", "Studio Tom Rim", "Toms", M + "Tom 1/TomH_rimS_v4_rr1_Mid.wav", 1.2, 60),
    ("tom-studio-floor.flac", "Studio Floor Tom", "Toms", M + "Tom 2/Mallet/TomL_HitM_v4_rr1_Mid.wav", 1.8, 60),
    ("tom-rock-rack.flac", "Rock Rack Tom", "Toms", "fs:488461", 1.8, 60, g(9, "Full punchy acoustic rack tom, great tone")),
    ("tom-rock-high.flac", "Rock Tom High", "Toms", "fs:416292", 1.8, 60, g(9, "Clean punchy tight mid-high rack tom")),
    ("tom-rock-attack.flac", "Rock Tom Attack", "Toms", "fs:53399", 1.8, 60, g(9, "Punchy studio rock tom with rich body")),
    ("tom-rock-kick.flac", "Rock Tom Kick", "Toms", "fs:807368", 1.8, 60, g(9, "Tight punchy modern rock tom, clean attack")),
    ("tom-rock-vintage.flac", "Rock Tom Vintage", "Toms", "fs:566894", 1.8, 60, g(9, "Clean punchy acoustic tom with natural decay")),
    ("tom-rock-floor-tight.flac", "Rock Floor Tom Tight", "Toms", "fs:171485", 1.8, 60, g(9, "Crisp tight studio mid rack tom")),
    ("tom-rock-floor-full.flac", "Rock Floor Tom Full", "Toms", "fs:261410", 1.8, 60, g(9, "Full resonant rock floor tom")),
    ("tom-rock-floor-round.flac", "Rock Floor Tom Round", "Toms", "fs:488463", 1.8, 60, g(9, "Warm round deep acoustic floor tom")),
    ("tom-rock-floor-deep.flac", "Rock Floor Tom Deep", "Toms", "fs:112504", 1.8, 60, g(9, "Deep punchy resonant floor tom")),
    ("tom-rock-floor-live.flac", "Rock Floor Tom Live", "Toms", vd("ltom", "ltom_center_vl16", "kit"), 1.8, 60, g(9, "Deep, punchy acoustic floor tom, clean decay")),
    ("tom-rock-floor-punch.flac", "Rock Floor Tom Punch", "Toms", vd("ltom", "ltom_center_vl16", "mid"), 1.8, 60, g(9, "Crisp, punchy acoustic tom with strong attack")),
    ("cowbell-808.flac", "808 Cowbell", "Percussion", "808-kit/cowbell.wav", 0.8, 60),
    ("conga-808-high.flac", "808 High Conga", "Percussion", "808-kit/conga-high.wav", 0.5, 60),
    ("conga-808-low.flac", "808 Low Conga", "Percussion", "808-kit/conga-low.wav", 0.5, 60),
    ("maracas-808.flac", "808 Maracas", "Percussion", "808-kit/maracas.wav", 0.25, 60),
    ("claves-808.flac", "808 Claves", "Percussion", "808-kit/claves.wav", 0.25, 60),
    ("shaker.flac", "Shaker", "Percussion", "percussion-fx/shaker-large.wav", 0.7, 60),
    ("tambourine.flac", "Tambourine", "Percussion", "percussion-fx/tambourine-v2.wav", 1.0, 60),
    ("bongo-high.flac", "High Bongo", "Percussion", "percussion-fx/bongo-high-v3.wav", 0.8, 60),
    ("bongo-low.flac", "Low Bongo", "Percussion", "percussion-fx/bongo-low-v3.wav", 0.9, 60),
    ("woodblock.flac", "Woodblock", "Percussion", "percussion-fx/woodblock-low-v2.wav", 0.5, 60),
    ("triangle.flac", "Triangle", "Percussion", "percussion-fx/triangle-open-v2.wav", 3.0, 60),
    ("cabasa.flac", "Cabasa", "Percussion", "percussion-fx/cabasa.wav", 0.6, 60),
    ("conga-808-mid.flac", "808 Mid Conga", "Percussion", "808:mc8/MC50.WAV", 0.5, 60),
    ("conga.flac", "Conga", "Percussion", M + "Conga/Conga_HitN_v3_rr1_Sum.wav", 1.0, 60),
    ("conga-quinto.flac", "Quinto", "Percussion", M + "Conga/Quinto_HitN_v3_rr1_Sum.wav", 1.0, 60),
    ("conga-tumba.flac", "Tumba", "Percussion", M + "Conga/Tumba_HitN_v4_rr1_Sum.wav", 1.2, 60),
    ("darbuka-dum.flac", "Darbuka Dum", "Percussion", M + "Darbuka/Darbuka_1_hit_vl2_rr1.wav", 1.0, 60),
    ("darbuka-tek.flac", "Darbuka Tek", "Percussion", M + "Darbuka/Darbuka_4_hit_vl2_rr1.wav", 0.8, 60),
    ("frame-drum.flac", "Frame Drum", "Percussion", M + "Frame Drum/HDrumL_Hit_v3_rr1_Sum.wav", 1.5, 60),
    ("frame-drum-muted.flac", "Frame Drum Muted", "Percussion", M + "Frame Drum/HDrumS_HitMuted_v3_rr1_Sum.wav", 0.8, 60),
    ("agogo-high.flac", "Agogo High", "Percussion", I + "Agogo Bells/Agogo_High_v3_rr1_Mid.wav", 1.0, 60),
    ("agogo-low.flac", "Agogo Low", "Percussion", I + "Agogo Bells/Agogo_Low_v2_rr1_Mid.wav", 1.0, 60),
    ("cowbell.flac", "Cowbell", "Percussion", I + "Cowbells/Cowbell1_Normal_v3_rr1_Mid.wav", 1.0, 60),
    ("cowbell-muted.flac", "Cowbell Muted", "Percussion", I + "Cowbells/Cowbell1_Muted_v3_rr1_Mid.wav", 0.5, 60),
    ("guiro.flac", "Guiro", "Percussion", I + "Guiro/Guiro_Med_rr1_Mid.wav", 1.0, 60),
    ("guiro-short.flac", "Guiro Short", "Percussion", I + "Guiro/Guiro_Hit_rr1_Mid.wav", 0.5, 60),
    ("vibraslap.flac", "Vibraslap", "Percussion", I + "Vibraslap/Legacy/vibraslap_rr1.wav", 1.5, 60),
    ("sleigh-bells.flac", "Sleigh Bells", "Percussion", I + "Sleigh Bells/Sleighbells_Hit_rr1_Mid.wav", 1.2, 60),
    ("shaker-small.flac", "Shaker Small", "Percussion", I + "Shaker, Small/Mid_ShakerHighFaster_Down_rr1.wav", 0.5, 60),
    ("log-drum-high.flac", "Log Drum High", "Percussion", I + "Slit Drum/LogDrumHi_MedM_v3_rr1_Sum.wav", 1.0, 60),
    ("log-drum-low.flac", "Log Drum Low", "Percussion", I + "Slit Drum/LogDrumLo_MedM_v3_rr1_Sum.wav", 1.0, 60),
    ("anvil.flac", "Anvil", "Percussion", I + "Anvil/Anvil_Hit1_v3_rr1_Mid.wav", 1.5, 60),
    ("brake-drum.flac", "Brake Drum", "Percussion", I + "Brake Drum/BrakeDrum1_Hammer_v3_rr1_Mid.wav", 2.0, 60),
    ("tambourine-hit.flac", "Tambourine Hit", "Percussion", "fs:219266", 1.2, 60),
    ("egg-shaker.flac", "Egg Shaker", "Percussion", "fs:199823", 0.5, 60),
    # Pitched 808s, using the measured root and octave.
    ("bass-808.flac", "808 Bass", "808", "808-bass/bass-tone100-decay100.wav", 3.0, None),
    ("bass-808-short.flac", "808 Bass Short", "808", "808-bass/bass-tone75-decay75.wav", 1.2, None),
    ("bass-808-zay.flac", "808 Zay Warm", "808", "fs:729513", 2.5, 24),
    ("bass-808-oak.flac", "808 Spinz Clean", "808", "fs:729507", 2.5, 24),
    ("bass-808-opium.flac", "808 Opium Growl", "808", "fs:729512", 3, 24),
    ("bass-808-mafia.flac", "808 Mafia Grit", "808", "fs:729508", 2.5, 24),
    ("bass-808-clip.flac", "808 Distorted Clip", "808", "fs:729468", 2.5, 24),
    ("bass-808-metro.flac", "808 Metro Deep", "808", "fs:729491", 3, 24),
    ("bass-808-pierre.flac", "808 Pierre Short", "808", "fs:729464", 1.2, 24),
    ("bass-808-roar.flac", "808 Overdrive Roar", "808", "fs:729490", 2.5, 24),
    ("bass-808-rage.flac", "808 Rage Buzz", "808", "fs:729484", 2.5, 24),
    ("bass-808-drill.flac", "808 Drill Glide", "808", "fs:679775", 2.5, 24),
    ("bass-808-ctm.flac", "808 CTM Tight", "808", "fs:679780", 1.5, 24),
    ("bass-808-cuff.flac", "808 Southside Dark", "808", "fs:635285", 3, 24),
    ("bass-808-pure.flac", "808 Sub Pure", "808", "fs:679781", 2.5, 24),
    ("bass-808-plugg.flac", "808 Plugg Short", "808", "fs:679779", 1.2, 24),
    ("bass-808-tube.flac", "808 Dark Tube", "808", "fs:729480", 3, 24),
    ("bass-808-deep.flac", "808 Bass Deep", "808", "808:bd8/BD0010.WAV", 3.0, None, UNLISTED),
    ("bass-808-mid.flac", "808 Bass Mid", "808", "808:bd8/BD5010.WAV", 3.0, None, UNLISTED),
    ("bass-808-punch.flac", "808 Bass Punch", "808", "808:bd8/BD7575.WAV", 1.5, None, UNLISTED),
    ("bass-808-drive.flac", "808 Bass Drive", "808", "808-bass/bass-tone100-decay100.wav", 3.0, None, {"drive": 14, "unlisted": True}),
    ("bass-808-sorrow.flac", "808 Bass Sorrow", "808", "fs:514880", 3.0, None, UNLISTED),
    ("bass-808-sub.flac", "808 Bass Sub", "808", "fs:729532", 2.5, None, UNLISTED),
    ("bass-808-mpc.flac", "808 Bass MPC", "808", "fs:501761", 1.0, None, UNLISTED),
    ("bass-808-sine.flac", "808 Bass Sine", "808", SG + "kicks/sdbkit-sub-a.wav", 2.0, None, UNLISTED),
    ("bass-808-tr8.flac", "808 Bass TR-8", "808", TR8 + "BD/008_808_Bass_Drum_Long_2.wav", 5.0, None, UNLISTED),
    ("bass-808-spin.flac", "808 Bass Spin", "808", "fs:646403", 2.0, None, UNLISTED),
    # Tonal instruments.
    ("marimba.flac", "Marimba", "Tonal", "marimba/marimba-C4-loud.wav", 2.5, 60),
    ("marimba-low.flac", "Marimba Low", "Tonal", "marimba/marimba-C2-loud.wav", 3.5, 36),
    ("glockenspiel.flac", "Glockenspiel", "Tonal", "glockenspiel/glockenspiel-C6-loud.wav", 3.0, 84),
    ("vibraphone.flac", "Vibraphone", "Tonal", I + "Vibraphone/Hard Mallets/Vibes_hard_C3_v3_rr1_Main.wav", 4.0, 60, T),
    ("vibraphone-high.flac", "Vibraphone High", "Tonal", I + "Vibraphone/Hard Mallets/Vibes_hard_C5_v3_rr1_Main.wav", 3.0, 84, T),
    ("xylophone.flac", "Xylophone", "Tonal", I + "Xylophone/Hard Mallets/Xylo_Hard_C5_ff_01_far.wav", 1.5, 84, T),
    ("balafon.flac", "Balafon", "Tonal", I + "Balafon/Hard Mallet/EthnicXylo_hardM_C4_vl3_rr1_Mid.wav", 1.5, 72, T),
    ("kalimba.flac", "Kalimba", "Tonal", "vcsl:Idiophones/Plucked Idiophones/Kalimba, Kenya/Mbira6_Normal_MainSpirit_B3_k3_vl3_rr2.wav", 3.0, 71, T),
    ("hand-chime.flac", "Hand Chime", "Tonal", I + "Hand Chimes/sus_C5_r01_main.wav", 4.0, 84, T),
    ("harpsichord.flac", "Harpsichord", "Tonal", "vcsl:Chordophones/Zithers/Harpsichord, French/Sustains/Harpsi2_Normal_C3_rr1_Main.wav", 3.0, 60, T),
    ("upright-piano.flac", "Upright Piano", "Tonal", "vcsl:Chordophones/Zithers/Upright Piano, Yamaha/Sustains/Upright1_Sus_C3_vl3_rr1.wav", 4.0, 60, T),
    ("fm-piano.flac", "FM Piano", "Tonal", "vcsl:Electrophones/TX81Z/FM Piano/FMPiano_C3_vl3.wav", 3.0, 48, T),
    ("fm-clav.flac", "FM Clav", "Tonal", "vcsl:Electrophones/TX81Z/Clavisynth/Clavisynth_C2_vl3.wav", 2.0, 48, T),
    ("pipe-organ.flac", "Pipe Organ", "Tonal", "vcsl:Aerophones/Edge-blown Aerophones/Pipe Organ/Loud/Rode_Man3Open_C3.wav", 3.0, 60, T),
    ("tenor-sax.flac", "Tenor Sax Staccato", "Tonal", "vcsl:Aerophones/Reed Aerophones/Tenor Saxophone/Staccato/BrettTenor_Staccato_Main_C3_vl2_rr4.wav", 1.5, 60, T),
    ("choir-shot.flac", "Choir Shot", "Tonal", "fs:240745", 2.0, 68, T),
    ("steel-drum.flac", "Steel Drum", "Tonal", "steeldrum:flac/SteelDrum_072__C5_3-2.flac", 2.5, 72, T),
    # orchestra: single notes are tuned, the stabs and hits are layers on C
    ("orch-hit.flac", "Orchestra Hit", "Orchestra", hit(None), 2.5, 60),
    ("orch-hit-minor.flac", "Orchestra Hit Minor", "Orchestra", hit(3), 2.5, 60, UNLISTED),
    ("orch-hit-major.flac", "Orchestra Hit Major", "Orchestra", hit(4), 2.5, 60, UNLISTED),
    ("strings-stab.flac", "Strings Stab", "Orchestra", STRINGS_STAB, 2.0, 60),
    ("brass-stab.flac", "Brass Stab", "Orchestra", BRASS_STAB, 2.0, 60),
    ("pizzicato.flac", "Pizzicato", "Orchestra", PIZZ, 2.0, 60),
    ("strings-tremolo.flac", "Strings Tremolo", "Orchestra", VS + "Violin Section/Trem/VlnEns_Trem_C4_v2.wav", 3.0, 72, T),
    ("cello-spiccato.flac", "Cello Spiccato", "Orchestra", VS + "Cello Section/spic/spic_C3_v2_RR1.wav", 1.5, 60, T),
    ("contrabass-pizz.flac", "Contrabass Pizzicato", "Orchestra", VS + "Solo Contrabass/Pizz/BKCtbss_Pizz_C1_v3_rr1.wav", 2.5, 36, T),
    ("trumpet-staccato.flac", "Trumpet Staccato", "Orchestra", VB + "Trumpet/stac/Sum_SHTrumpet_stac_C3_v3_rr1.wav", 1.5, 60, T),
    ("horn-staccato.flac", "Horn Staccato", "Orchestra", VB + "F Horn/stac/MOHorn_stac_C3_v3_rr1.wav", 1.5, 60, T),
    ("flute-staccato.flac", "Flute Staccato", "Orchestra", "vsco:Woodwinds/Flute/stac/LDFlute_stac_C5_v3_rr1.wav", 1.5, 84, T),
    ("harp.flac", "Harp", "Orchestra", "vcsl:Chordophones/Composite Chordophones/Concert Harp/KSHarp_C3_f2.wav", 4.0, 48, T),
    ("harp-high.flac", "Harp High", "Orchestra", "vcsl:Chordophones/Composite Chordophones/Concert Harp/KSHarp_C5_f1.wav", 3.0, 72, T),
    ("tubular-bell.flac", "Tubular Bell", "Orchestra", I + "Tubular Bells 1/chimes_C4_ff_rr2.wav", 4.0, 60, {"pitched": True}),
    ("timpani-low.flac", "Timpani Low", "Orchestra", "vsco:Percussion/Timpani/Timpani2_Hit_v4_rr1_Sum.wav", 4.0, 47, T),
    ("timpani-high.flac", "Timpani High", "Orchestra", "vsco:Percussion/Timpani/Timpani4_Hit_v4_rr1_Sum.wav", 4.0, 49, T),
    ("concert-bass-drum.flac", "Concert Bass Drum", "Orchestra", M + "Bass Drum 1/BDrumNew_hit_v7_rr1_Sum.wav", 3.5, 60),
    ("orch-crash.flac", "Orchestral Crash", "Orchestra", I + "Clash Cymbals 1/cymbal_crash1_ff2.wav", 4.0, 60),
    ("gong.flac", "Gong", "Orchestra", I + "Gong 1/gong_fff.wav", 5.0, 60),
    # effects: swells keep their quiet start
    ("cymbal-swell.flac", "Cymbal Swell", "FX", I + "Suspended Cymbal 1/susCymb1_cresc_2s.wav", 5.0, 60, SOFT),
    ("cymbal-swell-long.flac", "Cymbal Swell Long", "FX", I + "Suspended Cymbal 1/susCymb1_cresc_4s.wav", 7.0, 60, SOFT),
    ("bass-drum-swell.flac", "Bass Drum Swell", "FX", M + "Bass Drum 2/bassdrum_cresc_short.wav", 4.0, 60, SOFT),
    ("timpani-roll.flac", "Timpani Roll", "FX", "vsco:Percussion/Timpani/Rolls/Timpani2_Roll_v5_rr1_Sum.wav", 3.0, 60, SOFT),
    ("snare-roll.flac", "Snare Roll", "FX", M + "Snare Drum, Modern 1/Snare2_rollSN_v5_rr2_Mid.wav", 2.5, 60, SOFT),
    ("wind-chimes-up.flac", "Wind Chimes Up", "FX", I + "Mark Trees/Legacy/windchimes_asc1.wav", 4.0, 60, SOFT),
    ("bell-tree.flac", "Bell Tree", "FX", I + "Bell Tree/Stroke/BellTree_Stroke_1_Mid.wav", 3.0, 60, SOFT),
    ("zap.flac", "Zap", "FX", "vsco:Percussion/zap1_v1.wav", 1.5, 60),
    ("cinematic-impact.flac", "Cinematic Impact", "FX", "fs:177242", 8.0, 60),
    ("sub-drop.flac", "Sub Drop", "FX", "fs:428073", 4.0, 60),
    ("downlifter-dark.flac", "Dark Downlifter", "FX", "omi:OMI_FX/OMI_fx_downlifter_melodic.wav", 6.0, 60),
    ("riser-drone.flac", "Drone Riser", "FX", "fs:561207", 2.5, 60, SOFT),
    # percussion loops (to layer over a beat), then melodic loops: tempo and key are in the name
    # (the library has no fields for them)
    ("loop-perc-shaker-rainstick-90.ogg", "Shaker Rainstick 90", "Perc Loops", "fs:879767", 0, 60, loop(90, 4, **g(9, "Crisp, dynamic shaker top loop with great pocket and seam", tags=("shaker + cabasa", "house, pop, hip-hop", "groovy, crisp, upbeat")))),
    ("loop-perc-djembe-small-88.ogg", "Djembe Small 88", "Perc Loops", "fs:651231", 0, 60, loop(88, 4, **g(9, "Well-recorded, musical hand drum groove with tight timing", tags=("tabla-like hand drum", "hip-hop, film, pop", "organic, rhythmic, expressive")))),
    ("loop-perc-tambourine-90.ogg", "Tambourine 90", "Perc Loops", "fs:456131", 0, 60, loop(90, 2, **g(8, "Clean 16th-note groove with natural accents, seamless loop", tags=("tambourine / shaker", "pop, house, lo-fi", "crisp, steady, tight")))),
    ("loop-perc-indian-121.ogg", "Indian Percussion 121", "Perc Loops", "fs:429539", 0, 60, loop(121, 2, **g(8, "Clean hand drum and woodblock groove that loops seamlessly", tags=("tabla + woodblock", "film, house, hip-hop", "organic, rhythmic, earthy")))),
    ("loop-perc-shaker-song-120.ogg", "Shaker Song 120", "Perc Loops", "fs:270737", 0, 60, loop(120, 16, **g(8, "Warm, natural acoustic shaker groove with seamless loop transition", tags=("shaker", "pop, house, lo-fi", "organic, chugging, steady")))),
    ("loop-perc-hat-top-128.ogg", "Hat Top 128", "Perc Loops", "fs:761490", 0, 60, loop(128, 2, **g(8, "Clean sixteenth-note jingle top loop that repeats seamlessly", tags=("hi-hat / tambourine", "house, pop, rock", "energetic, bright, driving")))),
    ("loop-perc-bongo-tumbao-120.ogg", "Bongo Tumbao 120", "Perc Loops", "fs:610356", 0, 60, loop(120, 2, **g(8, "Clean, tight bongo pattern with clear tone and seamless loop", tags=("bongos", "house, film, lo-fi", "organic, playful, woody")))),
    ("loop-perc-bongo-martillo-120.ogg", "Bongo Martillo 120", "Perc Loops", "fs:610360", 0, 60, loop(120, 2, **g(8, "Clean, melodic bongo pattern with steady groove", tags=("bongos", "lo-fi, house, film", "warm, minimal, organic")))),
    ("loop-perc-house-hand-135.ogg", "House Hand Perc 135", "Perc Loops", "fs:678284", 0, 60, loop(135, 4, **g(8, "Crisp syncopated Latin percussion top loop, seamless and musical", tags=("shaker + conga + woodblock", "house, pop, hip-hop", "energetic, driving, tight")))),
    ("loop-perc-top-126.ogg", "Top Loop 126", "Perc Loops", "fs:165143", 0, 60, loop(126, 2, **g(8, "Tight tambourine, shaker and clap top loop", tags=("tambourine + shaker + clap", "house, pop, hip-hop", "crisp, driving, bright")))),
    ("loop-perc-djembe-kassa-120.ogg", "Djembe Kassa 120", "Perc Loops", "fs:427469", 0, 60, loop(120, 4, **g(8, "Clean, natural hand drum groove that loops and layers well", tags=("djembe", "house, lo-fi, film", "organic, warm, steady")))),
    ("loop-perc-cowbell-funky-120.ogg", "Cowbell Funky 120", "Perc Loops", "fs:868105", 0, 60, loop(120, 4, **g(8, "Clean syncopated percussion groove, tight timing", tags=("cowbell + shaker + clap", "house, pop, hip-hop", "groovy, tight, playful")))),
    ("loop-perc-shaker-122.ogg", "Shaker 122", "Perc Loops", "fs:276574", 0, 60, loop(122, 4, unlisted=True, **g(7, "Clean, steady sixteenth-note shaker that loops smoothly", tags=("shaker", "house, pop, lo-fi", "steady, driving, crisp")))),
    ("loop-perc-bongos-109.ogg", "Bongos 109", "Perc Loops", "fs:44706", 0, 60, loop(109, 2, **g(7, "Live hand drum and bell groove with natural acoustic feel", tags=("bongos + bell", "film, house, lo-fi", "raw, organic, lively")))),
    ("loop-perc-djembe-120.ogg", "Djembe 120", "Perc Loops", "fs:485401", 0, 60, loop(120, 2, **g(7, "Clean, dry hand drum phrase, simple and well recorded", tags=("djembe", "hip-hop, lo-fi, pop", "sparse, warm, clean")))),
    ("loop-keys-sinister-148-cmin.ogg", "Keys Sinister 148 Cm", "Loops", "fs:574346", 0, 60, loop(148, 16)),
    ("loop-rhodes-suspense-70-csharpmin.ogg", "Rhodes Suspense 70 C#m", "Loops", "fs:428292", 0, 60, loop(70, 4)),
    ("loop-rhodes-dream-160.ogg", "Rhodes Dream 160", "Loops", "fs:663687", 0, 60, loop(160, 8)),
    ("loop-piano-emotional-80-amin.ogg", "Piano Emotional 80 Am", "Loops", "fs:491285", 0, 60, loop(80, 4)),
    ("loop-piano-arp-165-ebmin.ogg", "Piano Arp 165 Ebm", "Loops", "fs:852268", 0, 60, loop(165, 16)),
    ("loop-pluck-eerie-140-amin.ogg", "Pluck Eerie 140 Am", "Loops", "fs:484645", 0, 60, loop(140, 4)),
    ("loop-guitar-acoustic-129-fsharpmin.ogg", "Guitar Acoustic 129 F#m", "Loops", "fs:697731", 0, 60, loop(129, 4)),
    ("loop-guitar-nylon-148-fmin.ogg", "Guitar Nylon 148 Fm", "Loops", "fs:474961", 0, 60, loop(148, 8)),
    ("loop-pad-cinematic-110-ebmin.ogg", "Pad Cinematic 110 Ebm", "Loops", "fs:521664", 0, 60, loop(110, 4)),
    ("loop-flute-eastern-130-cmin.ogg", "Flute Eastern 130 Cm", "Loops", "fs:713120", 0, 60, loop(130, 8)),
    ("loop-vox-dark-120-dmin.ogg", "Vox Dark 120 Dm", "Loops", "fs:703686", 0, 60, loop(120, 4)),
    ("loop-piano-trippy-123-fmin.ogg", "Piano Trippy 123 Fm", "Loops", "fs:539218", 0, 60, loop(123, 8, **g(8, "Clean, seamless dark bell-like arpeggio; simple trap starter", tags=("bell piano arpeggio", "trap, hip-hop, lo-fi", "melancholic, hypnotic, nocturnal")))),
    ("loop-piano-ambient-104-dsharp.ogg", "Piano Ambient 104 D#", "Loops", "fs:699085", 0, 60, loop(104, 8, **g(8, "Warm, spacious reverberant piano chords; emotive", tags=("reverberant piano", "lo-fi, film, hip-hop", "melancholic, intimate, spacious")))),
    ("loop-synth-wavey-90.ogg", "Synth Wavey 90", "Loops", "fs:527327", 0, 60, loop(90, 4, **g(8, "Warm retro polysynth chord progression, musical", tags=("polysynth chords + synth bass", "pop, synthwave, hip-hop", "nostalgic, warm, dreamy")))),
    ("loop-pluck-nowhere-126.ogg", "Pluck Nowhere 126", "Loops", "fs:689911", 0, 60, loop(126, 8, **g(8, "Warm melodic pluck arpeggio, slight bass dip at the seam", tags=("synth pluck + sub bass", "pop, lo-fi, film", "gentle, warm, hypnotic")))),
    ("loop-pluck-spooky-110.ogg", "Pluck Spooky 110", "Loops", "fs:559453", 0, 60, loop(110, 4, **g(8, "Catchy syncopated chordal pluck riff that loops cleanly", tags=("synth pluck", "pop, house, hip-hop", "upbeat, playful, clean")))),
    ("loop-cowbell-dark-85.ogg", "Cowbell Dark 85", "Loops", "fs:684852", 0, 60, loop(85, 2, **g(8, "Musical pitched percussion pattern, clean and seamless", tags=("tuned cowbell / hand percussion", "film, lo-fi, trap", "hypnotic, mystical, warm")))),
    ("loop-guitar-lowkey-91-emin.ogg", "Guitar Low Key 91 Em", "Loops", "fs:277042", 0, 60, loop(91, 2, **g(8, "Clean soulful guitar riff with tight pocket", tags=("clean electric guitar", "lo-fi, hip-hop, pop", "smooth, chill, soulful")))),
    ("loop-keys-progression-120.ogg", "Keys Progression 120", "Loops", "fs:411660", 0, 60, loop(120, 12, unlisted=True, **g(8, "Lush, warm ambient keys and pad progression", tags=("synth pad + keys", "lo-fi, hip-hop, film", "warm, dreamy, nostalgic")))),
    ("loop-guitar-jazz-140.ogg", "Guitar Jazz 140", "Loops", "fs:339982", 0, 60, loop(140, 4, unlisted=True, **g(7, "Fingerstyle jazz guitar with fret noise, slightly rushed turnaround", tags=("acoustic guitar", "lo-fi, hip-hop, pop", "intimate, jazzy, warm")))),
]


def manifest():
    with open(MANIFEST) as f:
        return json.load(f)


class Fetch:
    """Source files by pick name, downloaded into the cache and checked against their pins."""

    def __init__(self, cache, pin):
        self.cache, self.pin, self.m = cache, pin, manifest()
        self.kits = {k["id"]: {s["file"]: s for s in k["samples"]} for k in self.m["instruments"]}
        self.pins = {(e["source"], e["path"]): e for e in self.m.get("factory", {}).get("files", [])}
        self.used = {}

    def path(self, src):
        if ":" in src:
            key, rel = src.split(":", 1)
            if key == "fs":
                url = FREESOUND[rel][0]
            else:
                repo, commit = SOURCES[key][:2]
                url = f"https://raw.githubusercontent.com/{repo}/{commit}/{urllib.parse.quote(rel)}"
            e = self.pins.get((key, rel))
            if e is None and not self.pin:
                sys.exit(f"{src} is not pinned in assets-manifest.json; run with --pin")
            want = e and e["sha256"]
        else:
            key, rel = src.split("/", 1)
            s = self.kits[key][rel]
            url, want = s["url"], s["sha256"]
        dst = os.path.join(self.cache, key, rel)
        if not os.path.isfile(dst):
            os.makedirs(os.path.dirname(dst), exist_ok=True)
            subprocess.run(["curl", "-sSfL", "--retry", "4", "-o", dst + ".part", url], check=True)
            os.replace(dst + ".part", dst)
        with open(dst, "rb") as f:
            data = f.read()
        got = hashlib.sha256(data).hexdigest()
        if want and got != want:
            sys.exit(f"{src}: checksum mismatch (have {got}, pinned {want})")
        if ":" in src:
            self.used[(key, rel)] = {"source": key, "path": rel, "sha256": got, "bytes": len(data)}
        return dst

    def write_pins(self):
        """The `factory` section: the repositories and exactly the files the picks use."""
        self.m["factory"] = {
            "sources": {
                **{k: {"repo": f"https://github.com/{r}", "commit": c, "license": lic} for k, (r, c, lic, _) in SOURCES.items()},
                "fs": {"site": "https://freesound.org", "license": "CC0-1.0", "files": "high-quality previews of CC0 sounds"},
            },
            "files": [self.used[k] for k in sorted(self.used)],
        }
        with open(MANIFEST, "w", newline="\n") as f:
            json.dump(self.m, f, indent=2)
            f.write("\n")


def read(path, rate=SR):
    raw = subprocess.run(["ffmpeg", "-v", "error", "-i", path, "-f", "f32le", "-ac", "2", "-ar", str(rate), "-"], capture_output=True, check=True).stdout
    return np.frombuffer(raw, dtype=np.float32).reshape(-1, 2).astype(np.float64)


def pitch(x):
    """MIDI key (float) of the fundamental, by autocorrelation of the sustained part."""
    m = x.mean(axis=1)
    a = m[int(0.08 * SR):int(0.08 * SR) + 16384]
    a = a - a.mean()
    ac = np.correlate(a, a, "full")[len(a) - 1:]
    lo, hi = int(SR / 400), int(SR / 25)
    lag = lo + int(np.argmax(ac[lo:hi]))
    # parabolic refinement
    y0, y1, y2 = ac[lag - 1], ac[lag], ac[lag + 1]
    lag += 0.5 * (y0 - y2) / (y0 - 2 * y1 + y2)
    return 69 + 12 * np.log2(SR / lag / 440)


def pitch_wide(x):
    """Like `pitch` for notes up to C7 and short ones: the first strong autocorrelation peak
    after the hit, so a multiple of the period is not taken for it."""
    m = x.mean(axis=1)
    on = int(np.argmax(np.abs(m) > np.abs(m).max() * 0.1))
    a = m[on + int(0.03 * SR):on + int(0.03 * SR) + 16384]
    a = a - a.mean()
    n = len(a)
    f = np.fft.rfft(a, 2 * n)
    ac = np.fft.irfft(f * np.conj(f))[:n]
    ac = ac / (ac[0] * (1 - np.arange(n) / n) + 1e-12)  # unbiased, 1 at lag 0
    lo, hi = int(SR / 2200), min(int(SR / 28), n // 2)
    seg = ac[lo:hi]
    peaks = [i for i in range(1, len(seg) - 1) if seg[i] > seg[i - 1] and seg[i] >= seg[i + 1]]
    best = max(seg[i] for i in peaks)
    lag = lo + next(i for i in peaks if seg[i] >= 0.9 * best)
    y0, y1, y2 = ac[lag - 1], ac[lag], ac[lag + 1]
    lag += 0.5 * (y0 - y2) / (y0 - 2 * y1 + y2)
    return 69 + 12 * np.log2(SR / lag / 440)


def key_near(x, expected):
    """MIDI key (float) of the partial within 1.2 semitones of `expected`: exact where
    autocorrelation is misled by loud overtones (mallets, timpani)."""
    m = x.mean(axis=1)
    on = int(np.argmax(np.abs(m) > np.abs(m).max() * 0.1))
    a = m[on + int(0.03 * SR):on + int(0.03 * SR) + 32768]
    n = 1 << 18
    mag = np.abs(np.fft.rfft(a * np.hanning(len(a)), n))
    hz = lambda k: 440 * 2 ** ((k - 69) / 12)
    lo, hi = int(hz(expected - 1.2) * n / SR), int(hz(expected + 1.2) * n / SR) + 1
    i = lo + int(np.argmax(mag[lo:hi]))
    if i in (lo, hi - 1):
        sys.exit(f"no partial near key {expected}")
    # a section is several players a few cents apart: the centre of the energy around the peak
    peak = 69 + 12 * np.log2(i * SR / n / 440)
    j = np.arange(int(hz(peak - 0.6) * n / SR), int(hz(peak + 0.6) * n / SR) + 1)
    keys = 69 + 12 * np.log2(j * SR / n / 440)
    return float((keys * mag[j] ** 2).sum() / (mag[j] ** 2).sum())


def retuned(path, x, semis):
    """The file `semis` semitones higher: decoded at another rate and played at ours."""
    return x if abs(semis) < 0.03 else read(path, int(round(SR / 2 ** (semis / 12))))


def layers(fetch, spec):
    """Mix of layers, each moved to the nearest key of its pitch class and lined up on its hit."""
    parts = []
    for src, pc, db in spec:
        p = fetch.path(src)
        x = read(p)
        key = key_near(x, round(pitch_wide(x)))
        target = pc + 12 * round((key - pc) / 12)
        if abs(target - key) > 3.2:
            sys.exit(f"{src}: measured key {key:.2f} is too far from pitch class {pc}")
        x = retuned(p, x, target - key)
        env = np.abs(x).max(axis=1)
        x = x[max(0, int(np.argmax(env > env.max() * 10 ** (-30 / 20))) - int(0.002 * SR)):]
        parts.append(x / np.abs(x).max() * 10 ** (db / 20))
        print(f"    layer {os.path.basename(src):44} {key:6.2f} -> {target}")
    mix = np.zeros((max(len(p) for p in parts), 2))
    for p in parts:
        mix[:len(p)] += p
    # partials of many instruments meet on every C, each a few cents off: centre the sum
    off, power = zip(*(centre(mix, c) for c in (48, 60, 72)))
    semis = -float(np.dot(off, power) / sum(power))
    print(f"    mix moved {semis * 100:+.0f} cents")
    rate = int(round(SR * 2 ** (semis / 12)))
    raw = subprocess.run(["ffmpeg", "-v", "error", "-f", "f32le", "-ar", str(rate), "-ac", "2", "-i", "-", "-f", "f32le", "-ar", str(SR), "-"], input=mix.astype("<f4").tobytes(), capture_output=True, check=True).stdout
    return np.frombuffer(raw, dtype=np.float32).reshape(-1, 2).astype(np.float64)


def mix(fetch, srcs):
    """Sum of the files at unity gain (the microphones of one hit, already aligned)."""
    xs = [read(fetch.path(src)) for src in srcs]
    out = np.zeros((max(len(x) for x in xs), 2))
    for x in xs:
        out[:len(x)] += x
    return out


def centre(x, key):
    """(offset in semitones, power) of the energy within 0.7 semitones of `key` in the first second."""
    a = x.mean(axis=1)[:SR]
    n = 1 << 18
    mag = np.abs(np.fft.rfft(a * np.hanning(len(a)), n)) ** 2
    hz = lambda k: 440 * 2 ** ((k - 69) / 12)
    j = np.arange(int(hz(key - 0.7) * n / SR), int(hz(key + 0.7) * n / SR) + 1)
    keys = 69 + 12 * np.log2(j * SR / n / 440)
    return float((keys * mag[j]).sum() / mag[j].sum()) - key, float(mag[j].sum())


def filter_stereo(x, graph):
    raw = subprocess.run(["ffmpeg", "-v", "error", "-f", "f32le", "-ar", str(SR), "-ac", "2",
                          "-i", "-", "-af", graph, "-f", "f32le", "-"],
                         input=x.astype("<f4").tobytes(), stdout=subprocess.PIPE, check=True).stdout
    return np.frombuffer(raw, dtype="<f4").reshape(-1, 2).astype(float)


def drum_edit(main, accent, *, eq, envelope, saturation, attack):
    """Shape a previously rendered hit and add just the high end of a second hit."""
    x = read(os.path.join(OUT, main))
    y = filter_stereo(x, eq)
    # Both channels follow the same gain envelope (ms, dB).
    ms, db = zip(*envelope)
    t = np.arange(len(y)) / SR
    y *= 10 ** (np.interp(t * 1000, ms, db)[:, None] / 20)
    mix_amount, drive = saturation
    y /= np.abs(y).max()
    y = (1 - mix_amount) * y + mix_amount * np.tanh(drive * y) / np.tanh(drive)
    y /= np.abs(y).max()

    cutoff, gain, decay = attack
    z = filter_stereo(read(os.path.join(OUT, accent)), f"highpass=f={cutoff}:p=2")[:len(y)]
    z *= np.exp(-t[:len(z), None] / decay)
    y[:len(z)] += z * (gain / np.abs(z).max())
    return y


def prepare(x, max_s, soft=False):
    env = np.abs(x).max(axis=1)
    peak = env.max()
    # start half a millisecond before the hit (a swell: before its first audible sample)
    first = int(np.argmax(env > peak * 10 ** ((-60 if soft else -40) / 20)))
    start = max(0, first - int(0.0005 * SR))
    x = x[start:]
    env = env[start:]
    # drop the tail once it stays 60 dB under the peak, and cap the length
    loud = np.nonzero(env > peak * 1e-3)[0]
    end = min(len(x), int(loud[-1]) + int(0.02 * SR), int(max_s * SR))
    x = x[:end].copy()
    fade = max(int(0.02 * SR), int(0.15 * len(x))) if end < len(env) else int(0.01 * SR)
    fade = min(fade, len(x))
    x[-fade:] *= (np.cos(np.linspace(0, np.pi, fade)) * 0.5 + 0.5)[:, None]
    lead = min(int((0.005 if soft else 0.0003) * SR), len(x))
    if start > 0:
        x[:lead] *= np.linspace(0, 1, lead)[:, None]
    x *= 10 ** (-1 / 20) / np.abs(x).max()
    mono = np.abs(x[:, 0] - x[:, 1]).max() < 1e-4
    return (x[:, :1] if mono else x), mono


def strip_padding(path):
    """Drop the FLAC's PADDING blocks (ffmpeg reserves 8 KiB in every file for tags written
    later; the embedded library never gets any). The audio frames are untouched. True if the
    file changed."""
    with open(path, "rb") as f:
        b = f.read()
    assert b[:4] == b"fLaC", path
    i, keep, padded = 4, [], False
    while True:
        h, n = b[i], int.from_bytes(b[i + 1:i + 4], "big")
        if h & 0x7F == 1:
            padded = True
        else:
            keep.append(bytearray(b[i:i + 4 + n]))
        i += 4 + n
        if h & 0x80:
            break
    if not padded:
        return False
    for k in keep:
        k[0] &= 0x7F
    keep[-1][0] |= 0x80
    with open(path, "wb") as f:
        f.write(b"fLaC" + b"".join(keep) + b[i:])
    return True


def decoded(path):
    return subprocess.run(["ffmpeg", "-v", "error", "-i", path, "-f", "s16le", "-"], capture_output=True, check=True).stdout


def cut_loop(x, bpm, bars):
    """The first `bars` bars of 4/4 at `bpm`, unfaded: the source starts on the downbeat (the
    decoder drops the MP3 encoder's padding), so the cut repeats in time. A source up to 1% short
    of the bars (exported a few milliseconds early) is stretched to them by resampling, a pitch
    change of under 17 cents, rather than padded with a gap at the loop point."""
    n = int(round(bars * 4 * 60 / bpm * SR))
    if n - int(0.01 * SR) > len(x) >= n * 0.99:
        t = np.linspace(0, len(x) - 1, n)
        x = np.stack([np.interp(t, np.arange(len(x)), x[:, c]) for c in range(2)], axis=1)
    if len(x) < n - int(0.01 * SR):
        sys.exit(f"loop is {len(x) / SR:.3f} s, {bars} bars at {bpm} BPM need {n / SR:.3f} s")
    x = np.concatenate([x, np.zeros((max(0, n - len(x)), 2))])[:n].copy()
    return x * (10 ** (-1 / 20) / np.abs(x).max())


def write_ogg(dst, y, mono, tag):
    """Ogg Vorbis (quality 6, about 190 kbit/s stereo) peaking at -1 dBFS once decoded: lossy
    coding moves the peak, so the gain is corrected from a decode and the file written again.
    `tag` (stored as a comment) names the source and cut, so an unchanged file is kept."""
    if os.path.isfile(dst):
        have = subprocess.run(["ffprobe", "-v", "error", "-show_entries", "stream_tags=wave_src", "-of", "csv=p=0", dst], capture_output=True, text=True).stdout.strip()
        if have == tag:
            return False
    ch = "1" if mono else "2"
    best = None
    for _ in range(12):
        pcm = np.clip(y, -1, 1).astype("<f4").tobytes()
        subprocess.run(["ffmpeg", "-v", "error", "-y", "-f", "f32le", "-ar", str(SR), "-ac", ch, "-i", "-", "-c:a", "libvorbis", "-q:a", "6",
                        "-map_metadata", "-1", "-metadata:s:a", f"WAVE_SRC={tag}", "-bitexact", dst], input=pcm, check=True)
        dec = subprocess.run(["ffmpeg", "-v", "error", "-i", dst, "-f", "f32le", "-"], capture_output=True, check=True).stdout
        peak = float(np.abs(np.frombuffer(dec, dtype="<f4")).max())
        err = 20 * np.log10(peak) + 1
        with open(dst, "rb") as f:
            data = f.read()
        if best is None or abs(err) < best[0]:
            best = (abs(err), data)
        if abs(err) < 0.03:
            break
        y = y * 10 ** (-0.8 * err / 20)
    with open(dst, "wb") as f:
        f.write(best[1])
    return True


# Finished edits from the Night Tram session. Keep the committed audio intact on
# library rebuilds: the piano's filtering and the guitar's cut are part of the song.
SESSION_FILES = [
    ("vox-ooh-em.flac", "Ooh Em", "Tonal", 59, "true", 1.9, 1),
    ("loop-guitar-lowkey-b-91-emin.ogg", "Guitar Low Key B 91 Em", "Loops", 60, "false", 232615 / SR, 2),
    ("upright-c4-pp.flac", "Upright C4 pp", "Tonal", 60, "true", 4.2, 2),
    ("upright-c5-mf.flac", "Upright C5 mf", "Tonal", 72, "true", 4.2, 2),
]


# Finished edits from the live room session. As with Night Tram, the committed
# audio is the master. The final field lists the recordings used for each edit.
LIVE_ROOM = [
    ("kick-pocket.flac", "Pocket Kick", "Kicks", 60, "false", 15876 / SR, 1, "`kick-rock-beater.flac`, `kick-rock-tight.flac`, Virtuosity Drums"),
    ("kick-felt.flac", "Felt Kick", "Kicks", 60, "false", 18522 / SR, 1, "`kick-rock-warm.flac`, Virtuosity Drums"),
    ("snare-chest.flac", "Chest Snare", "Snares", 60, "false", 18522 / SR, 1, "`clap-hand-soft.flac`, `snare-rock-warm.flac`, Virtuosity Drums"),
    ("snare-paper.flac", "Paper Snare", "Snares", 60, "false", 9967 / SR, 1, "Virtuosity Drums"),
    ("snare-ghost.flac", "Ghost Snare", "Snares", 60, "false", 12348 / SR, 1, "Virtuosity Drums"),
    ("hat-velvet.flac", "Velvet Hat", "Hats", 60, "false", 6615 / SR, 1, "Virtuosity Drums"),
    ("hat-tip.flac", "Dry Tip Hat", "Hats", 60, "false", 9085 / SR, 1, "Virtuosity Drums"),
    ("clap-loft.flac", "Loft Clap", "Claps", 60, "false", 11907 / SR, 2, "`clap-group.flac`, `clap-hand.flac`, `clap-hand-soft.flac`"),
    ("tone-nylon.flac", "Nylon Guitar Finger", "Tonal", 60, "true", 108045 / SR, 1, "Meta Nylon Guitar"),
    ("tone-steel.flac", "Steel Guitar Pick", "Tonal", 62, "true", 108045 / SR, 1, "Meta Steel Guitar"),
    ("tone-piano.flac", "Soft Hammer Piano", "Tonal", 60, "true", 108045 / SR, 1, "Meta Piano"),
    ("stab-noir.flac", "Noir Strings Stab Cm", "Orchestra", 60, "true", 25578 / SR, 2, "VSCO 2 CE"),
    ("stab-fanfare.flac", "Fanfare Brass Stab C", "Orchestra", 60, "true", 22491 / SR, 2, "VSCO 2 CE"),
    ("stab-tension.flac", "Tension Brass Stab C", "Orchestra", 60, "true", 29988 / SR, 2, "VSCO 2 CE"),
    ("stab-chamber.flac", "Chamber Stab C", "Orchestra", 60, "true", 18522 / SR, 2, "`pizzicato.flac`, VSCO 2 CE"),
    ("stab-impact.flac", "Orchestra Hit Impact C", "Orchestra", 60, "true", 52038 / SR, 2, "VSCO 2 CE, `concert-bass-drum.flac`, `orch-crash.flac`"),
    ("loop-perc-hats-late-86.ogg", "Late Hats 86", "Perc Loops", 60, "false", 246140 / SR, 2, "`hat-rock-open-soft.flac`, Virtuosity Drums"),
    ("loop-perc-shaker-sun-98.ogg", "Sun Shaker 98", "Perc Loops", 60, "false", 216000 / SR, 2, "`egg-shaker.flac`, `shaker-small.flac`, `tambourine-hit.flac`"),
    ("loop-perc-conga-step-112.ogg", "Conga Step 112", "Perc Loops", 60, "false", 189000 / SR, 2, "`cabasa.flac`, `conga.flac`, `conga-quinto.flac`, `conga-tumba.flac`, `finger-snap.flac`"),
    ("loop-perc-hats-lift-124.ogg", "Lift Hats 124", "Perc Loops", 60, "false", 170710 / SR, 2, "`cowbell-muted.flac`, `hat-rock-open-punch.flac`, Virtuosity Drums"),
    ("loop-perc-wood-skip-104.ogg", "Wood Skip 104", "Perc Loops", 60, "false", 203538 / SR, 2, "`crossstick-rock.flac`, `finger-snap.flac`, `woodblock.flac`"),
    ("loop-perc-tom-fill-112.ogg", "Tom Fill 112", "Perc Loops", 60, "false", 94500 / SR, 2, "`snare-chest.flac`, `snare-ghost.flac`, `snare-paper.flac`, `tom-rock-floor-full.flac`, `tom-rock-floor-tight.flac`, `tom-rock-rack.flac`"),
    ("loop-perc-snare-fill-146.ogg", "Snare Fill 146", "Perc Loops", 60, "false", 72493 / SR, 2, "`clap-loft.flac`, `snare-chest.flac`, `snare-ghost.flac`, `snare-paper.flac`"),
    ("loop-perc-drums-late-86.ogg", "Late Drums 86", "Perc Loops", 60, "false", 246140 / SR, 2, "`hat-rock-open-soft.flac`, Virtuosity Drums, `kick-pocket.flac`, `snare-chest.flac`, `snare-ghost.flac`"),
    ("loop-perc-drums-step-112.ogg", "Step Drums 112", "Perc Loops", 60, "false", 189000 / SR, 2, "`hat-rock-open-soft.flac`, Virtuosity Drums, `kick-pocket.flac`, `snare-ghost.flac`, `snare-paper.flac`"),
    ("loop-piano-late-86-dmin.ogg", "Late Piano 86 Dm", "Loops", 60, "false", 492279 / SR, 2, "Meta Piano"),
    ("loop-nylon-sun-98-amin.ogg", "Sun Nylon Guitar 98 Am", "Loops", 60, "false", 432000 / SR, 2, "Meta Nylon Guitar"),
    ("loop-steel-run-146-emin.ogg", "Run Steel Guitar 146 Em", "Loops", 60, "false", 289973 / SR, 2, "Meta Steel Guitar"),
    ("loop-piano-lift-124-fmin.ogg", "Lift House Piano 124 Fm", "Loops", 60, "false", 341419 / SR, 2, "Meta Piano"),
    ("loop-strings-skip-104-cmin.ogg", "Skip Strings Spiccato 104 Cm", "Loops", 60, "false", 407077 / SR, 2, "VSCO 2 CE"),
    ("loop-harp-step-112-gmin.ogg", "Step Harp 112 Gm", "Loops", 60, "false", 378000 / SR, 2, "`harp.flac`, `harp-high.flac`, `vibraphone.flac`"),
]
SESSION_FILES.extend(row[:-1] for row in LIVE_ROOM)


def credits(picks):
    """Markdown list of the files by other authors than the notices' text names."""
    lines = []
    for out, name, group, src, *_ in picks:
        if isinstance(src, tuple):
            lines.append(f"* `{out}`: edited from `{src[0]}` and `{src[1]}` credited above (CC0-1.0)")
            continue
        if isinstance(src, dict):
            repo, commit, lic, who = SOURCES["vd"]
            lines.append(f"* `{out}`: `{src['hit']}` ({src['blend']} microphones) by {who} "
                         f"([source](https://github.com/{repo}/tree/{commit}/Samples)), [{lic}]({LICENSE_URL[lic]})")
            continue
        if isinstance(src, list) or ":" not in src:
            continue
        key, rel = src.split(":", 1)
        if key == "fs":
            url, who, title = FREESOUND[rel]
            page = f"https://freesound.org/s/{rel}/"
            lines.append(f"* `{out}`: \"{title}\" by {who} on [Freesound]({page}), "
                         f"[CC0-1.0]({LICENSE_URL['CC0-1.0']}) (from its high-quality preview)")
        elif SOURCES[key][3]:
            repo, commit, lic, who = SOURCES[key]
            lines.append(f"* `{out}`: `{rel.rsplit('/', 1)[-1]}` by {who} "
                         f"([source](https://github.com/{repo}/blob/{commit}/{urllib.parse.quote(rel)})), [{lic}]({LICENSE_URL[lic]})")
    lines.append('* `loop-guitar-lowkey-b-91-emin.ogg`: "Em 91-bpm Low Key Guitar Groove B.wav" by tmog.762 on [Freesound](https://freesound.org/s/277041/), [CC0-1.0](https://creativecommons.org/publicdomain/zero/1.0/)')
    lines.append('* `vox-ooh-em.flac`: trimmed and filtered "Ooh-aha" by ellenmentor on [Freesound](https://freesound.org/s/419161/), [CC0-1.0](https://creativecommons.org/publicdomain/zero/1.0/) (via [sample.cloud](https://sample.cloud/sounds/ast_01M8Z7Y02RF6T8556K52R7A71S))')
    for piano in ("upright-c4-pp.flac", "upright-c5-mf.flac"):
        lines.append(f"* `{piano}`: edited Upright No. 1 from [VSCO 2 CE](https://github.com/sgossner/VSCO-2-CE/tree/440300901d) by Versilian Studios (CC0-1.0)")
    for file, *_, sources in LIVE_ROOM:
        lines.append(f"* `{file}`: Synkopa session edit of {sources} (CC0-1.0)")
    return "\n".join(lines)


def write_credits(picks):
    path = os.path.join(ROOT, "THIRD_PARTY_NOTICES.md")
    with open(path, encoding="utf-8") as f:
        text = f.read()
    a, b = "<!-- factory-credits:begin -->", "<!-- factory-credits:end -->"
    head, rest = text.split(a, 1)
    _, tail = rest.split(b, 1)
    with open(path, "w", encoding="utf-8", newline="\n") as f:
        f.write(f"{head}{a}\n{credits(picks)}\n{b}{tail}")


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--cache", default=os.path.join(ROOT, "target", "factory-sources"), help="where downloaded source files are kept")
    ap.add_argument("--pin", action="store_true", help="record the hashes of the source files in assets-manifest.json")
    a = ap.parse_args()
    fetch = Fetch(a.cache, a.pin)
    os.makedirs(OUT, exist_ok=True)
    assert len({p[0] for p in PICKS}) == len(PICKS), "two picks write the same file"
    rows, total, kept = [], 0, 0
    for out, name, group, src, max_s, root, *rest in PICKS:
        opt = rest[0] if rest else {}
        pitched = group in ("808", "Tonal") or isinstance(src, list) or bool(opt.get("tune") or opt.get("pitched"))
        if isinstance(src, tuple):
            if not set(src).issubset({row[0] for row in rows}):
                raise ValueError(f"{out}: drum sources must precede the edit")
            x = drum_edit(*src, **opt)
        elif isinstance(src, dict):
            x = mix(fetch, src["mix"])
        elif isinstance(src, list):
            x = layers(fetch, src)
        else:
            path = fetch.path(src)
            x = read(path)
            if opt.get("tune"):
                x = retuned(path, x, root - key_near(x, root))
            elif root is None:
                root = int(round(pitch(x)))
        if "drive" in opt:
            x = np.tanh(x / np.abs(x).max() * 10 ** (opt["drive"] / 20))
        dst = os.path.join(OUT, out)
        if "loop" in opt:
            assert out.endswith(".ogg"), out
            y = cut_loop(x, *opt["loop"])
            mono = np.abs(y[:, 0] - y[:, 1]).max() < 1e-4
            y = y[:, :1] if mono else y
            if not write_ogg(dst, y, mono, f"{src} {opt['loop'][0]} {opt['loop'][1]}"):
                kept += 1
            total += os.path.getsize(dst)
            rows.append((out, name, group, root, str(pitched).lower(), len(y) / SR, 1 if mono else 2))
            print(f"{out:28} {len(y) / SR:5.2f} s  {'mono' if mono else 'stereo':6} loop       {os.path.getsize(dst) // 1024:4} K")
            continue
        y, mono = prepare(x, max_s, opt.get("soft", False))
        pcm = (np.clip(y, -1, 1) * 32767).round().astype("<i2").tobytes()
        if os.path.isfile(dst) and decoded(dst) == pcm:
            kept += 1
        else:
            subprocess.run(["ffmpeg", "-v", "error", "-y", "-f", "s16le", "-ar", str(SR), "-ac", "1" if mono else "2", "-i", "-", "-compression_level", "8", "-bitexact", "-map_metadata", "-1", dst], input=pcm, check=True)
        strip_padding(dst)  # also files kept from a build before padding was stripped
        total += os.path.getsize(dst)
        rows.append((out, name, group, root, str(pitched).lower(), len(y) / SR, 1 if mono else 2))
        print(f"{out:28} {len(y) / SR:5.2f} s  {'mono' if mono else 'stereo':6} root {root:3} {os.path.getsize(dst) // 1024:4} K")
    for row in SESSION_FILES:
        total += os.path.getsize(os.path.join(OUT, row[0]))
        rows.append(row)
        kept += 1
    for f in set(os.listdir(OUT)) - {r[0] for r in rows}:
        os.remove(os.path.join(OUT, f))
    if a.pin:
        fetch.write_pins()
    write_credits(PICKS)
    with open(os.path.join(ROOT, "crates", "engine", "src", "factory_files.rs"), "w", newline="\n") as f:
        f.write("// Generated by scripts/make-factory-library.py; do not edit by hand.\n\n")
        f.write("use super::FactoryFile;\n\n")
        f.write("pub(super) const FILES: &[FactoryFile] = &[\n")
        for out, name, group, root, pitched, dur, ch in rows:
            f.write(f'    FactoryFile {{ file: "{out}", name: "{name}", group: "{group}", root: {root}, pitched: {pitched}, dur: {dur:.4f}, ch: {ch}, bytes: include_bytes!("../library/{out}") }},\n')
        f.write("];\n")
        f.write("\npub(super) const UNLISTED: &[&str] = &[\n")
        for out, _, _, _, _, _, *rest in PICKS:
            if rest and rest[0].get("unlisted"):
                f.write(f'    "{out}",\n')
        f.write("];\n")
    print(f"{len(rows)} files ({kept} unchanged), {total / 1e6:.2f} MB")


if __name__ == "__main__":
    sys.exit(main())
