# StinStudio workspace (M0, lane D)

`workspace.toml` lists the free plugins and sound sets for a house-music setup in
StinStudio (Synkopa fork, VST3 + CLAP hosts, Apple Silicon Mac). Each entry records
license, cost and where that was checked, the official repo, the macOS download URL,
Apple Silicon status, account needs, and whether it is included and why.
Anything not confirmed on an official page is marked `UNVERIFIED`.

`install.py` installs the included entries. It never installs anything you haven't
approved, one item at a time:

- The default mode is a dry run. It shows each item's source, URL and size (HTTP HEAD)
  and downloads nothing.
- In `--install` mode, every item asks `y/N` before downloading. Anything but `y` skips it.
- If the publisher publishes a sha256 hash, the download is checked and aborted on a
  mismatch. If not, the computed hash is shown and you're asked again before install.
- VST3 and CLAP bundles go only to `~/Library/Audio/Plug-Ins/VST3` and `.../CLAP`.
  Sounds and MIDI go only to `~/Music/StinStudio/`. Archive entries that would land
  anywhere else are refused. AU components are never installed.
- It never uses `sudo`, `xattr` or Gatekeeper overrides. If a download is a `.pkg`, the
  installer verifies it and saves it to `~/Downloads/StinStudio-installers/` for you to
  open yourself.
- Paid, excluded, account-gated, and URL-less entries are skipped.

## Run

Works with the python3 that ships with macOS (3.9) or newer, standard library only. Run it as your normal user:

```sh
python3 workspace/install.py --list                 # what's in the manifest, no network
python3 workspace/install.py                        # dry run (default)
python3 workspace/install.py --install              # asks y/N per item
python3 workspace/install.py --install --only "Surge XT"
```

Tests (offline, urllib mocked):

```sh
python3 -I -B -m unittest discover -s workspace -p 'test_*.py'
```

Rolling releases (Airwindows Consolidated) and branch archives (smpldsnds sets)
change over time. If the HEAD check fails, refresh that URL from the official page.
