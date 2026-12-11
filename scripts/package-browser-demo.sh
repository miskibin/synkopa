#!/usr/bin/env bash
# Assemble just the browser preview and its dependencies, without a build or a backend.
set -euo pipefail
repo="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.." && pwd)"
out="${1:?Usage: scripts/package-browser-demo.sh OUTPUT_DIRECTORY}"
mkdir -p -- "$out"/{demo,docs/audio,img}
install -m 644 "$repo"/site/demo/{index.html,demo.css} "$out/demo/"
install -m 644 "$repo/site/docs/drums.js" "$out/docs/"
install -m 644 "$repo"/site/docs/audio/{kick-808-short,clap-808,hat-808-closed}.mp3 "$out/docs/audio/"
install -m 644 "$repo/site/img/icon.png" "$out/img/"
