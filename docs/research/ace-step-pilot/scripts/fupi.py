import hashlib
import io
import json
import zipfile
from pathlib import Path

import numpy as np
import soundfile as sf
from scipy.signal import resample_poly

root = Path.cwd()
archive = root / "data/fupi/source.zip"
folder = root / "audio/fupi/bass"
folder.mkdir(exist_ok=True, parents=True)
with zipfile.ZipFile(archive) as z:
    tracks = {}
    for role in ("Bass", "Drums", "Flute", "Melody"):
        x, sr = sf.read(
            io.BytesIO(z.read("Stems/Stem" + role + ".wav")), always_2d=True
        )
        tracks[role] = x
    sizes = {r: len(x) for r, x in tracks.items()}
    n = min(sizes.values())
    offsets = np.arange(0, n - round(9.6 * sr), round(2.4 * sr))
    offset = int(
        max(
            offsets,
            key=lambda i: min(
                np.mean(tracks["Bass"][i : i + round(9.6 * sr)] ** 2),
                np.mean(tracks["Drums"][i : i + round(9.6 * sr)] ** 2),
            ),
        )
    )
    import math

    g = math.gcd(sr, 48000)

    def window(x):
        return resample_poly(
            x[offset : offset + round(9.6 * sr)], 48000 // g, sr // g, axis=0
        )

    target = window(tracks["Bass"])
    bk = sum(window(tracks[r]) for r in tracks if r != "Bass")
    gain = min(
        1.0, 0.85 / max(abs(bk + target).max(), abs(bk).max(), abs(target).max())
    )
    row = dict(
        project_id="glitch-stairs",
        creator_id="Fupi",
        source_url="https://opengameart.org/content/glitch-stairs",
        license="CC0-1.0",
        license_scope="full stems",
        duplicate_family="glitch-stairs",
        role="bass",
        bpm=100,
        meter="4/4",
        key=None,
        chords=None,
        metadata_source="author tempo; bar one assumed at file start",
        start_bar=round(offset / sr / 2.4) + 1,
        bars=4,
        offset_samples=offset,
        offset_sample_rate=sr,
        frames=len(bk),
        source_frames=sizes,
        split="development",
        reject_reason=None,
        archive_sha256=hashlib.sha256(archive.read_bytes()).hexdigest(),
    )
    for name, x in [
        ("target", target),
        ("backing", bk),
        ("reference-mix", bk + target),
    ]:
        path = folder / (name + ".wav")
        sf.write(path, x * gain, 48000, subtype="PCM_24")
        row[name] = str(path.relative_to(root))
        row[name + "_sha256"] = hashlib.sha256(path.read_bytes()).hexdigest()
    (root / "manifest-fupi.jsonl").write_text(json.dumps(row) + "\n")
    print(sizes, sr, offset, len(bk))
