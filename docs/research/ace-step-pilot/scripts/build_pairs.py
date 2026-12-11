import hashlib
import io
import json
import zipfile
from pathlib import Path

import numpy as np
import pretty_midi
import soundfile as sf
import yaml
from scipy.signal import resample_poly

root = Path.cwd()


def sha(x):
    return hashlib.sha256(x).hexdigest()


def main():
    archive = root / "research-data/baby.zip"
    with archive.open("rb") as stream:
        assert (
            hashlib.file_digest(stream, "md5").hexdigest()
            == "ea1797fc57689a0e33c759c17a2292f5"
        )
    rows = []
    seen = set()
    with zipfile.ZipFile(archive) as z:
        names = set(z.namelist())
        for meta in sorted(
            n for n in names if n.endswith("/metadata.yaml") and "__MACOSX" not in n
        ):
            prefix = meta.rsplit("/", 1)[0]
            m = yaml.safe_load(z.read(meta))
            midi = z.read(prefix + "/all_src.mid")
            pm = pretty_midi.PrettyMIDI(io.BytesIO(midi))
            bars = pm.get_downbeats()
            if any(
                x.numerator != 4 or x.denominator != 4
                for x in pm.time_signature_changes
            ):
                continue
            entries = m["stems"]
            for role, programs in [("bass", range(32, 40)), ("keyboard", range(4, 6))]:
                if sum(r["role"] == role for r in rows) >= 5:
                    continue
                ids = [
                    k
                    for k, v in entries.items()
                    if v.get("program_num") in programs
                    and not v.get("is_drum")
                    and prefix + "/stems/" + k + ".wav" in names
                ]
                if not ids:
                    continue
                tracks = {}
                for stem in entries:
                    name = prefix + "/stems/" + stem + ".wav"
                    if name in names:
                        x, sr = sf.read(io.BytesIO(z.read(name)), dtype="float32")
                        assert sr == 16000
                        tracks[stem] = x
                length = min(map(len, tracks.values()))
                target = sum(tracks[k][:length] for k in ids)
                backing = sum(v[:length] for k, v in tracks.items() if k not in ids)
                choices = []
                for j in range(0, len(bars) - 4, 4):
                    start, end = np.rint(bars[[j, j + 4]] * sr).astype(int)
                    if end > length or end - start < 4 * sr or end - start > 16 * sr:
                        continue
                    power = min(
                        np.mean(target[start:end] ** 2),
                        np.mean(backing[start:end] ** 2),
                    )
                    choices.append((power, j, start, end))
                if not choices:
                    continue
                power, j, start, end = max(choices)
                if power < 1e-6:
                    continue
                project = prefix.split("/")[-1]
                folder = root / "pairs" / project / role
                folder.mkdir(parents=True, exist_ok=True)

                def save(name, x):
                    x = resample_poly(x[start:end], 3, 1)
                    path = folder / (name + ".wav")
                    sf.write(
                        path, np.column_stack([x, x]) * gain, 48000, subtype="PCM_24"
                    )
                    return str(path.relative_to(root)), sha(path.read_bytes())

                gain = 0.8 / max(
                    1, np.max(abs(target[start:end])), np.max(abs(backing[start:end]))
                )
                bp, bh = save("backing", backing)
                tp, th = save("target", target)
                if th in seen or bh in seen:
                    continue
                seen.update([th, bh])
                rows.append(
                    dict(
                        project_id=project,
                        creator_id="Slakh synthesis; MIDI composer unknown",
                        source_url="https://zenodo.org/records/4603844",
                        license="CC-BY-4.0 dataset; underlying MIDI unverified",
                        license_scope="local research only",
                        duplicate_family=sha(midi),
                        role=role,
                        programs=[entries[k]["program_num"] for k in ids],
                        backing=bp,
                        backing_sha256=bh,
                        target=tp,
                        target_sha256=th,
                        bpm=round(960 / (bars[j + 4] - bars[j]), 2),
                        meter="4/4",
                        key=None,
                        chords=None,
                        metadata_source="aligned MIDI downbeats",
                        start_bar=j + 1,
                        bars=4,
                        offset_samples=int(start),
                        offset_sample_rate=16000,
                        frames=int((end - start) * 3),
                        split="train-research",
                        reject_reason=None,
                        genre=None,
                    )
                )
            if len(rows) >= 10:
                break
    print([(r["project_id"], r["role"]) for r in rows])
    assert 8 <= len(rows) <= 16
    (root / "train.jsonl").write_text("".join(json.dumps(r) + "\n" for r in rows))


if __name__ == "__main__":
    main()
