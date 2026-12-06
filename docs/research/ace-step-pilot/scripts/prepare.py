import hashlib
import io
import json
import zipfile
from pathlib import Path

import numpy as np
import soundfile as sf
from scipy.signal import resample_poly

ROOT = Path.cwd()


def sha(data):
    return hashlib.sha256(data).hexdigest()


def save(path, x):
    sf.write(path, np.column_stack((x, x)), 48000, subtype="PCM_24")
    return sha(path.read_bytes())


def main():
    rows = []
    for z in sorted((ROOT / "data").glob("*.zip")):
        with zipfile.ZipFile(z) as archive:
            meta = json.loads(archive.read("manifest.json"))
            tracks = {}
            for part in meta["parts"]:
                raw = archive.read(part["file"])
                assert sha(raw) == part["sha256"]
                x, sr = sf.read(io.BytesIO(raw))
                assert sr == 44100 and x.shape == (352800,)
                tracks[part["role"]] = resample_poly(x, 160, 147)
        for role, stem in [("bass", "bass"), ("keyboard", "chords")]:
            folder = ROOT / "audio" / z.stem / role
            folder.mkdir(parents=True, exist_ok=True)
            stems = {k: v * 0.22 for k, v in tracks.items()}
            backing = sum(v for k, v in stems.items() if k != stem)
            target = stems[stem]
            # Kick band only: move the lowest percussion component; preserve the snare and harmonic stems.
            from scipy.signal import butter, sosfiltfilt

            if role == "bass":
                low = sosfiltfilt(
                    butter(6, 115, fs=48000, output="sos"), stems["drums"]
                )
                swap = backing - low + np.roll(low, 12000)
            else:
                bass = stems["bass"].reshape(4, -1)
                swap = backing - stems["bass"] + bass[[2, 3, 0, 1]].ravel()
            row = dict(
                project_id=z.stem,
                creator_id="StudioSphere Pulse",
                source_url="https://pulse.studiosphere.space/open-loops/kits/" + z.stem,
                archive_sha256=sha(z.read_bytes()),
                license=meta["license"],
                license_scope="all four original synthesized tracks",
                duplicate_family=meta["name"],
                role=role,
                bpm=120,
                meter="4/4",
                key=meta["key"],
                metadata_source="kit manifest",
                chords=None,
                start_bar=1,
                bars=4,
                offset_samples=0,
                frames=384000,
                sample_rate=48000,
                split="development",
                reject_reason=None,
                genre=None,
            )
            for name, signal in [
                ("backing", backing),
                ("target", target),
                ("swap", swap),
            ]:
                p = folder / (name + ".wav")
                row[name] = str(p.relative_to(ROOT))
                row[name + "_sha256"] = save(p, signal)
                row[name + "_peak"] = float(abs(signal).max())
                row[name + "_dc"] = float(signal.mean())
            rows.append(row)
    (ROOT / "manifest.jsonl").write_text("".join(json.dumps(r) + "\n" for r in rows))


if __name__ == "__main__":
    main()
