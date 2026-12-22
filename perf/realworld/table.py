"""Prints the Synkopa vs FL Studio table from perf/results/realworld-{wave,fl}.json (Markdown)."""

import json
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]


def load(app):
    p = ROOT / f"perf/results/realworld-{app}.json"
    return json.loads(p.read_text()) if p.exists() else {}


def ms(v):
    if v is None:
        return "–"
    return f"{v / 1000:.2f} s" if v >= 1000 else f"{v:.0f} ms"


def p50(d, *path):
    for k in path:
        d = (d or {}).get(k)
    return None if not d or not d.get("n") else d["p50"]


def p95(d, *path):
    for k in path:
        d = (d or {}).get(k)
    return None if not d or not d.get("n") else d["p95"]


def row(task, w, f):
    return f"| {task} | {w} | {f} |"


def both(d, *path):
    """median / p95 of a per-input latency"""
    a, b = p50(d, *path), p95(d, *path)
    return "–" if a is None else f"{ms(a)} / {ms(b)}"


def toggle(d, name):
    """open / close of a window"""
    a, b = p50(d, "windows", name, "open_ms"), p50(d, "windows", name, "close_ms")
    return "–" if a is None else f"{ms(a)} / {ms(b)}"


def main():
    W, F = load("wave"), load("fl")
    rows = [
        row("Cold startup (launch to idle UI)", ms(p50(W, "startup", "ready_ms")), ms(p50(F, "startup", "ready_ms"))),
        row("Open a large project", ms(p50(W, "open", "loaded_ms")), ms(p50(F, "open", "loaded_ms"))),
        row("Open piano roll", ms(p50(W, "roll", "open_ms")), ms(p50(F, "roll", "open_ms"))),
        row("Add an effect and open its UI", ms(p50(W, "fx", "ready_ms")), ms(p50(F, "fx", "ready_ms"))),
        row(
            "Move clips (input → screen, median / p95)",
            f"{ms(p50(W, 'drag', 'clip_ms'))} / {ms(p95(W, 'drag', 'clip_ms'))}",
            f"{ms(p50(F, 'drag', 'clip_ms'))} / {ms(p95(F, 'drag', 'clip_ms'))}",
        ),
    ]
    day = [
        ("Channel rack F6 (open / close)", lambda d: toggle(d, "rack")),
        ("Mixer F9 (show / hide)", lambda d: toggle(d, "mixer")),
        ("Piano roll F7 (open / close)", lambda d: toggle(d, "roll")),
        ("Next pattern in the Piano roll (numpad +)", lambda d: ms(p50(d, "pattern", "switch_ms"))),
        ("Play → first sound", lambda d: ms(p50(d, "play", "sound_ms"))),
        ("Undo / redo a clip move", lambda d: "–" if p50(d, "undo", "undo_ms") is None else f"{ms(p50(d, 'undo', 'undo_ms'))} / {ms(p50(d, 'undo', 'redo_ms'))}"),
        ("Scroll the Playlist, per wheel notch (median / p95)", lambda d: both(d, "scroll", "scroll_ms")),
        ("Zoom the Playlist, per Ctrl+wheel notch (median / p95)", lambda d: both(d, "scroll", "zoom_ms")),
        ("Move notes in the Piano roll (median / p95)", lambda d: both(d, "notes", "note_ms")),
        ("Click a step in the Channel rack (median / p95)", lambda d: both(d, "steps", "step_ms")),
        ("Drag a mixer fader (median / p95)", lambda d: both(d, "fader", "fader_ms")),
        ("Save (Ctrl+S → file written)", lambda d: ms(p50(d, "save", "save_ms"))),
    ]
    for name, f in day:
        if any(f(x) != "–" for x in (W, F)):
            rows.append(row(name, f(W), f(F)))
    if W.get("dropouts") or F.get("dropouts"):
        d = lambda x: "–" if not x.get("dropouts") else f"{x['dropouts']['dropouts']} in {x['dropouts']['seconds'] / 60:.0f} min"
        rows.append(row("Audio dropouts during 10 min of editing", d(W), d(F)))
    print("| Real-world task | Synkopa | FL Studio |\n|---|---:|---:|")
    print("\n".join(rows))


if __name__ == "__main__":
    sys.exit(main())
