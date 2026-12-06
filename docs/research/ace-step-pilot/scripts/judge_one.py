import hashlib
import json
import shutil
import subprocess
import tempfile
from pathlib import Path

r = Path.cwd()


def ask(src, role, bpm, sec, mode, outdir):
    text = f"Jesteś producentem. Wysłuchaj całego audio @take.mp3. {role}, {bpm} BPM. Jedna sekcja trwa {sec}s. W bloku słyszysz podkład, dwa powtórzenia miksu A, dwa powtórzenia miksu B, partię A solo, partię B solo. {mode} Oceń groove względem stopy i werbla, harmonię, miejsce, barwę, obce dźwięki i szew. Dopuszczaj swing, pickup i pauzy. Zwróć JSON z winner A/B/tie, would_use A/B/both/neither, seconds, reason, confidence. Jeśli nie słyszysz audio powiedz to. Bez skryptów."
    key = hashlib.sha256(
        src.read_bytes() + text.encode() + b"gemini-4-neon-high/agy1.5.18"
    ).hexdigest()
    d = outdir / (key + ".json")
    d.parent.mkdir(parents=True, exist_ok=True)
    if d.exists():
        return
    with tempfile.TemporaryDirectory() as td:
        shutil.copyfile(src, Path(td) / "take.mp3")
        p = subprocess.run(
            [
                "agy",
                "-p",
                text,
                "--sandbox",
                "--model",
                "gemini-4-neon-high",
                "--output-format",
                "json",
                "--print-timeout",
                "200s",
            ],
            cwd=td,
            capture_output=True,
            encoding="utf-8",
            timeout=240,
        )
    d.write_text(
        json.dumps(
            dict(
                audio=src.name,
                model="gemini-4-neon-high",
                prompt=text,
                code=p.returncode,
                response=p.stdout,
                stderr=p.stderr,
            ),
            ensure_ascii=False,
            indent=2,
        ),
        encoding="utf-8",
    )


if __name__ == "__main__":
    ask(
        r / "checkpoint-blind/Fupi-crop.mp3",
        "bas",
        100,
        9.6,
        "Jedno losowanie.",
        r / "crop-judgment",
    )
