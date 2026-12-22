"""Synkopa vs FL Studio: real-world task timings on this machine.

    python perf/realworld/bench.py --app wave|fl --tasks startup,open,roll,fx,drag,dropouts [--runs 5]

Run on an otherwise idle desktop at 1920x1080, nothing over the app (the script takes the
mouse and keyboard). Results go to perf/results/realworld-<app>.json; `table.py` prints the
comparison. What each task measures and how the two apps are set up is in README.md.
"""

from __future__ import annotations

import argparse
import json
import os
import shutil
import subprocess
import sys
import time
from pathlib import Path

import numpy as np

import rw

ROOT = Path(__file__).resolve().parents[2]
SONG = ROOT / "perf/.cache/song/song.wave"
FL_EXE = Path(os.environ.get("FL_EXE", r"C:\Program Files\Image-Line\FL Studio 20\FL64.exe"))
FL_SONG = FL_EXE.parent / "Data/Demo projects/Demo songs/WiseLabs - Nahash (Original Mix).flp"
WAVE_EXE = Path(os.environ.get("WAVE_EXE", ROOT / "target/release/wave-app.exe"))
# Synkopa runs on a profile of its own (it keeps its data under %LOCALAPPDATA%): no "What's
# new" or "Recover unsaved project?" from the user's own sessions, and the copies of the
# sessions the script kills never land among the user's.
WAVE_PROFILE = ROOT / "perf/.cache/profile"
WAVE_SETTINGS = WAVE_PROFILE / "WAVE/settings.json"
USER_SETTINGS = Path(os.environ["LOCALAPPDATA"]) / "WAVE/settings.json"

# toasts (bottom right) and the taskbar never count as the app's own changes
SCREEN = (0, 0, 1920, 1030)
BELOW_BAR = (0, 120, 1920, 1030)  # without either app's top bars (meters, the hint line)


def region_without_toasts(r):
    return r


REF = Path(__file__).parent / "ref"


STARTED: list[subprocess.Popen] = []  # every app this script launched


class App:
    image: str
    exe: Path
    song: Path
    tag: str

    def __init__(self, scr: rw.Screen):
        self.scr = scr
        self._refs: dict[str, np.ndarray] = {}

    def has(self, what: str) -> bool:
        """Whether a window or panel shows: its header, cut from an earlier screenshot, in
        ref/<app>-<what>.png."""
        import cv2

        if what not in self._refs:
            self._refs[what] = cv2.imread(str(REF / f"{self.tag}-{what}.png"), cv2.IMREAD_GRAYSCALE)
        return self.scr.seen(self._refs[what], SCREEN)

    def win(self) -> rw.Win:
        w = rw.main_window(self.image)
        assert w, f"{self.image} has no window"
        return w

    def front(self):
        rw.focus(self.win().hwnd)

    env: dict | None = None

    def launch(self, *args) -> subprocess.Popen:
        p = subprocess.Popen([str(self.exe), *map(str, args)], env=self.env)
        STARTED.append(p)
        return p

    def prepare_cold(self):
        pass

    def after_open(self):
        pass


class Wave(App):
    image = WAVE_EXE.name
    tag = "wave"
    exe = WAVE_EXE
    song = SONG
    env = {**os.environ, "LOCALAPPDATA": str(WAVE_PROFILE)}
    if os.environ.get("WAVE_CDP"):  # DevTools protocol on this port, to profile the UI (not for timing runs)
        env["WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS"] = f"{os.environ.get('WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS', '')} --remote-debugging-port={os.environ['WAVE_CDP']}".strip()

    def prepare_cold(self):
        # the song exactly as generated (an earlier run may have saved edits into it)
        pristine = SONG.with_suffix(".pristine")
        if not pristine.exists():
            shutil.copyfile(SONG, pristine)
        shutil.copyfile(pristine, SONG)
        # a launch with no project to reopen (like FL Studio starting on its template), the
        # user's audio setup, this version's notes already seen, no update check
        s = json.loads(USER_SETTINGS.read_text(encoding="utf-8")) if USER_SETTINGS.exists() else {}
        # (a version past any build's: the timed exe may be newer than this checkout, and a
        # later "seen" version shows no notes)
        s.update(lastProject=None, recent=[], seenVersion="999.0.0", noAutoUpdate=True)
        WAVE_SETTINGS.parent.mkdir(parents=True, exist_ok=True)
        WAVE_SETTINGS.write_text(json.dumps(s, indent=2), encoding="utf-8")
        # the copies left by the sessions this script killed (they would offer a recovery), and
        # the mark of a project being opened when one was killed (it would offer to reopen it
        # without plugins: Synkopa clears it 20 s after an open)
        shutil.rmtree(WAVE_PROFILE / "WAVE/Recovery", ignore_errors=True)
        (WAVE_PROFILE / "WAVE/opening.json").unlink(missing_ok=True)

    def after_open(self):
        # the Channel rack window opens on top of the Playlist after a load: F6 closes it
        for _ in range(20):
            if self.has("rack"):
                break
            time.sleep(0.25)
        self.close("rack")
        assert self.has("playlist"), "the Playlist is not in front after the load"

    def wait_for(self, what: str, timeout: float = 4) -> bool:
        t = rw.now()
        while rw.now() - t < timeout:
            if self.has(what):
                return True
            time.sleep(0.1)
        return False

    def close(self, what: str):
        """Closes the rack / roll if it is open (F6 / F7 toggle them)."""
        for _ in range(3):
            if not self.has(what):
                return
            rw.key({"rack": "f6", "roll": "f7"}[what])
            time.sleep(0.6)
        assert not self.has(what), f"the {what} would not close"

    def setup_roll(self):
        # Pattern 52, the song's first synth part (8 bars, 62 notes of channel 1): Pattern 0,
        # current after a load, is a drum pattern, so the roll would open empty. Numpad + steps
        # to the next pattern (as in FL Studio) and shows it in the Channel rack.
        self.close("roll")
        for _ in range(52):
            rw.key("add")
            time.sleep(0.03)
        time.sleep(0.6)
        assert self.has("rack"), "the Channel rack did not open on the pattern"
        # select its synth channel: click its name (opens the synth), close the synth, hide
        # the rack
        rw.click(300, 179)  # channel 1
        time.sleep(0.8)
        rw.key("esc")
        time.sleep(0.4)
        self.close("rack")

    def roll_key(self):
        return "f7"

    def undo_key(self):
        return "ctrl+z"

    def redo_key(self):
        return "ctrl+shift+z"

    def open_rack(self):
        self.close("roll")
        if not self.has("rack"):
            rw.key("f6")
        assert self.wait_for("rack"), "the Channel rack did not open"

    def open_mixer(self):
        self.close("roll")
        self.close("rack")
        if not self.has("mixer"):
            rw.key("f9")
        assert self.wait_for("mixer"), "the Mixer is not docked under the Playlist"

    def saved_path(self) -> Path:
        return SONG

    mixer_docked = True  # under the Playlist, shown after a load

    def play(self):
        return rw.key("space")  # (the toolbar shifts right once the project has unsaved changes)

    def stop(self):
        return rw.key("space")

    def song_mode(self):
        # SONG lit (the mode is a saved preference, PAT by default like FL's); L switches, as in FL
        if not self.has("song"):
            rw.key("l")
            time.sleep(0.5)
        assert self.has("song"), "could not switch to SONG mode"

    def fx_prepare(self, k: int):
        rw.key("shift+f9")
        time.sleep(0.8)
        rw.type_text("parametric")
        time.sleep(0.6)

    def fx_commit(self) -> float:
        return rw.key("enter")

    def fx_close(self):
        rw.click(1357, 130)  # the effect window's close button (where it opens)
        time.sleep(0.5)


FL_COPY = ROOT / "perf/.cache/fl/Nahash.flp"


class Fl(App):
    image = "FL64.exe"
    tag = "fl"
    exe = FL_EXE
    song = FL_COPY  # a copy of the demo: Ctrl+S saves it (the bundled one is under Program Files)

    def prepare_cold(self):
        FL_COPY.parent.mkdir(parents=True, exist_ok=True)
        shutil.copyfile(FL_SONG, FL_COPY)

    def after_open(self):
        rw.click(960, 520)  # the demo project's info card
        time.sleep(0.5)
        rw.key("f6")  # the Channel rack, open over the Playlist after a load
        time.sleep(0.5)

    def setup_roll(self):
        # select the Harmor channel in the Channel rack (its selection LED), rack closed after
        rw.key("f6")
        time.sleep(0.6)
        rw.click(652, 949)
        time.sleep(0.3)
        rw.key("f6")
        time.sleep(0.5)

    def roll_key(self):
        return "f7"

    def undo_key(self):
        return "ctrl+z"

    def redo_key(self):
        return "ctrl+z"  # FL Studio: Ctrl+Z toggles the last undo

    def open_rack(self):
        rw.key("f6")
        time.sleep(0.8)

    def open_mixer(self):
        rw.key("f9")  # closed after a load
        time.sleep(1.0)

    def saved_path(self) -> Path:
        return self.song

    mixer_docked = False

    def play(self):
        return rw.key("space")

    def stop(self):
        return rw.key("space")

    def song_mode(self):
        pass  # a demo project opens in SONG mode

    SLOTS = [428, 465, 502, 539]

    def fx_prepare(self, k: int):
        rw.click(1720, self.SLOTS[k % 4])  # an empty slot of the master: its menu lists the effects
        time.sleep(0.8)

    def fx_commit(self) -> float:
        return rw.click(1308, 833)  # Fruity Parametric EQ 2

    def fx_close(self):
        rw.key("esc")
        time.sleep(0.5)


# ------------------------------------------------------------------ tasks


def proof(app: App, name: str):
    """What the screen showed after a task, to check the clicks landed where they should."""
    import cv2

    d = ROOT / "perf/results/realworld-proof"
    d.mkdir(parents=True, exist_ok=True)
    cv2.imwrite(str(d / f"{app.image.split(chr(46))[0]}-{name}.png"), app.scr.snapshot())


def fmt(sec: float | None) -> str:
    return "–" if sec is None else f"{sec * 1000:.0f} ms"


def park():
    """The pointer over the taskbar, outside the measured area: a tooltip under it would count."""
    rw.move(150, 1060)  # (left of the taskbar icons: hovering an icon pops up its thumbnail)


def settle_window(app: App, since: float, quiet: float, timeout: float, min_px: int, first=None):
    return app.scr.wait_settle(SCREEN, since, quiet=quiet, timeout=timeout, min_px=min_px, first=first)


def task_startup(app: App, runs: int) -> dict:
    out = []
    for i in range(runs):
        kill_started()
        app.prepare_cold()
        rw.clear_desktop()
        time.sleep(2)
        base = app.scr.snapshot()
        t0 = rw.now()
        app.launch()
        w = None
        while rw.now() - t0 < 60 and w is None:
            w = rw.main_window(app.image)
            time.sleep(0.01)
        t_win = rw.now() - t0
        last = app.scr.wait_settle(SCREEN, t0, quiet=2.0, timeout=90, min_px=3000, first=base, hwnd=w.hwnd)
        ready = max(t_win, last or 0)
        ok = rw.responsive(rw.main_window(app.image).hwnd)
        out.append({"window_s": round(t_win, 3), "ready_s": round(ready, 3), "responsive": ok})
        print(f"  startup {i + 1}: window {t_win:.2f} s, ready {ready:.2f} s", flush=True)
    return {"runs": out, "ready_ms": rw.stats([r["ready_s"] * 1000 for r in out])}


def kill_started():
    while STARTED:
        rw.kill(STARTED.pop())


def check_alone(app: App):
    """Another instance would take the song this script opens (Synkopa hands it to the one
    already running) and its window could be the one measured."""
    others = rw.process_ids(app.image)
    assert not others, f"{app.image} is already running (pid {sorted(others)}): close it first, or time a renamed exe built with its own identifier (see README)"


def task_open(app: App, runs: int) -> dict:
    out = []
    for i in range(runs):
        kill_started()
        app.prepare_cold()
        rw.clear_desktop()
        app.launch()
        time.sleep(1)
        while rw.main_window(app.image) is None:
            time.sleep(0.1)
        time.sleep(8)  # let it finish starting
        app.front()
        rw.maximize(app.win().hwnd)
        time.sleep(2)
        hwnd = app.win().hwnd
        base = app.scr.snapshot()
        t0 = rw.now()
        app.launch(app.song)  # handed to the running instance, as a double-click would
        last = app.scr.wait_settle(SCREEN, t0, quiet=3.0, timeout=120, min_px=3000, first=base, hwnd=hwnd)
        ok = rw.responsive(app.win().hwnd)
        out.append({"loaded_s": round(last or -1, 3), "responsive": ok})
        print(f"  open {i + 1}: {last:.2f} s", flush=True)
    return {"runs": out, "loaded_ms": rw.stats([r["loaded_s"] * 1000 for r in out if r["loaded_s"] > 0])}


def ensure_song_open(app: App):
    """A fresh instance with the song open, maximized, in front: every task starts the same."""
    kill_started()
    app.prepare_cold()
    rw.clear_desktop()
    app.launch(app.song)
    time.sleep(3)
    while rw.main_window(app.image) is None:
        time.sleep(0.2)
    time.sleep(15)
    for k in range(4):
        app.front()
        w = app.win()
        if w.w >= 1900:
            break
        if app.tag == "wave":
            # Synkopa draws its own title bar: its maximize button (SW_MAXIMIZE does not stick)
            rw.click(w.rect[2] - 70, w.rect[1] + 27)
        else:
            rw.maximize(w.hwnd)
        time.sleep(1.5)
    assert app.win().w >= 1900, "could not maximize the window"
    app.after_open()
    app.front()
    time.sleep(0.5)


def task_roll(app: App, runs: int) -> dict:
    ensure_song_open(app)
    app.setup_roll()
    opens, closes = [], []
    for i in range(runs):
        park()
        time.sleep(1.0)
        base = app.scr.snapshot()
        t0 = rw.key(app.roll_key())
        a = settle_window(app, t0, quiet=0.8, timeout=10, min_px=2000, first=base)
        time.sleep(0.6)
        base = app.scr.snapshot()
        t1 = rw.key(app.roll_key())
        b = settle_window(app, t1, quiet=0.8, timeout=10, min_px=2000, first=base)
        opens.append(a and a * 1000)
        closes.append(b and b * 1000)
        print(f"  piano roll {i + 1}: open {a and a * 1000:.0f} ms, close {b and b * 1000:.0f} ms", flush=True)
        if i == 0:
            rw.key(app.roll_key()); time.sleep(1.5); proof(app, "roll"); rw.key(app.roll_key()); time.sleep(1)
    return {"open_ms": rw.stats(opens), "close_ms": rw.stats(closes)}


def task_fx(app: App, runs: int) -> dict:
    ensure_song_open(app)
    rw.key("f9")
    time.sleep(1.5)
    res = []
    for i in range(runs):
        app.fx_prepare(i)
        if app.tag == "wave":
            park()  # (FL's pick is a click: the pointer is on the menu)
            time.sleep(0.3)
        base = app.scr.snapshot()
        t0 = app.fx_commit()
        first = app.scr.wait_change(SCREEN, base, t0, timeout=5, min_px=2000)
        done = settle_window(app, t0, quiet=0.8, timeout=10, min_px=2000, first=base)
        res.append({"first_ms": first and first * 1000, "ready_ms": done and done * 1000})
        if i == 0:
            time.sleep(1.0); proof(app, "fx")
        print(f"  fx {i + 1}: first change {first and first * 1000:.0f} ms, window ready {done and done * 1000:.0f} ms", flush=True)
        app.fx_close()
        time.sleep(0.8)
    rw.key("f9")
    return {"first_ms": rw.stats([r["first_ms"] for r in res]), "ready_ms": rw.stats([r["ready_ms"] for r in res])}


def drag_latency(app: App, x: int, y: int, steps: int = 30, dx: int = 48, dy: int = 0, undo: bool = True, rel: bool = False) -> list[float]:
    """Holds the mouse on (x, y) and moves it (`dx`, `dy`) px at a time, back and forth; for
    each move the time until the screen around it changes."""
    reg = (x - 400, y - 200, x + 400, y + 200)
    rw.move(x, y)
    time.sleep(0.3)
    rw.down()
    time.sleep(0.3)
    if rel:  # a pointer-locked drag ignores the move that enters the lock
        rw.move_rel(0, 1)
        time.sleep(0.2)
    lat = []
    px, py = x, y
    for k in range(steps):
        s = 1 if (k // 5) % 2 == 0 else -1  # every move crosses a snap line
        px, py = px + s * dx, py + s * dy
        base = app.scr.snapshot()
        t = rw.move_rel(s * dx, s * dy) if rel else rw.move(px, py)
        v = app.scr.wait_change(reg, base, t, timeout=0.5, min_px=40)
        lat.append(v * 1000 if v is not None else None)
        time.sleep(0.12)
    rw.up()
    time.sleep(0.3)
    if undo:
        rw.key("ctrl+z")
        time.sleep(0.3)
    return lat


def task_drag(app: App, runs: int, clip: tuple[int, int], note: tuple[int, int] | None) -> dict:
    ensure_song_open(app)
    out = {}
    lat = []
    for _ in range(max(1, runs // 2)):
        lat += drag_latency(app, *clip)
    proof(app, "drag")
    out["clip_ms"] = rw.stats(lat)
    out["clip_missed"] = sum(v is None for v in lat)
    print(f"  clip drag: {out['clip_ms']}", flush=True)
    if note:
        app.setup_roll()
        rw.key(app.roll_key())
        time.sleep(1.5)
        lat = []
        for _ in range(max(1, runs // 2)):
            lat += drag_latency(app, *note)
        rw.key(app.roll_key())
        out["note_ms"] = rw.stats(lat)
        out["note_missed"] = sum(v is None for v in lat)
        print(f"  note drag: {out['note_ms']}", flush=True)
    return out


def task_dropouts(app: App, minutes: float, clip: tuple[int, int]) -> dict:
    """Plays the song while the script edits for `minutes`; counts the gaps in the output."""
    ensure_song_open(app)
    app.setup_roll()
    rec = rw.Loopback()
    rec.start()
    time.sleep(1)
    app.song_mode()
    app.play()
    t_end = rw.now() + minutes * 60
    actions = 0
    while rw.now() < t_end:
        # one round of a producer's editing: piano roll, mixer, a clip moved and undone, scrolling
        rw.key(app.roll_key()); time.sleep(1.2)
        rw.key(app.roll_key()); time.sleep(0.8)
        rw.key("f9"); time.sleep(1.2)
        rw.key("f9"); time.sleep(0.8)
        x, y = clip
        rw.move(x, y); time.sleep(0.1); rw.down()
        for k in range(20):
            rw.move(x + k * 5, y); time.sleep(0.03)
        rw.up(); time.sleep(0.3)
        rw.key("ctrl+z"); time.sleep(0.6)
        rw.wheel(1100, 600, -3); time.sleep(0.4)
        rw.wheel(1100, 600, 3); time.sleep(0.6)
        actions += 1
    app.play()
    time.sleep(0.5)
    audio = rec.stop()
    gaps = rw.find_dropouts(audio, rec.sr)
    loud = float(np.mean(np.abs(audio).max(axis=1) > 1e-4)) if len(audio) else 0
    print(f"  dropouts: {len(gaps)} in {len(audio) / rec.sr:.0f} s of output ({loud:.0%} non-silent), {actions} edit rounds", flush=True)
    return {"dropouts": len(gaps), "gaps": gaps[:50], "seconds": round(len(audio) / rec.sr, 1), "non_silent": round(loud, 3), "edit_rounds": actions}


def toggle_times(app: App, keyname: str, runs: int, region=SCREEN) -> tuple[list, list]:
    """A window's toggle key, pressed `runs` times each way: time until each state has
    finished drawing."""
    opens, closes = [], []
    for i in range(runs):
        for out in (opens, closes):
            park()
            time.sleep(0.8)
            base = app.scr.snapshot()
            t0 = rw.key(keyname)
            v = settle_window(app, t0, quiet=0.8, timeout=10, min_px=2000, first=base)
            out.append(v and v * 1000)
    return opens, closes


def task_windows(app: App, runs: int) -> dict:
    """Channel rack (F6), Mixer (F9), Piano roll (F7): the windows a producer flips between."""
    ensure_song_open(app)
    app.setup_roll()
    out = {}
    for name, k in (("rack", "f6"), ("mixer", "f9"), ("roll", "f7")):
        o, c = toggle_times(app, k, runs)
        if name == "mixer" and app.mixer_docked:
            o, c = c, o  # it starts shown: the first press hides it
        out[name] = {"open_ms": rw.stats(o), "close_ms": rw.stats(c)}
        print(f"  {name}: open {out[name]['open_ms']}, close {out[name]['close_ms']}", flush=True)
    return out


def task_pattern(app: App, runs: int) -> dict:
    """Numpad + with the Piano roll open: the next pattern's notes drawn (synth patterns)."""
    ensure_song_open(app)
    app.setup_roll()
    rw.key(app.roll_key())
    time.sleep(1.5)
    res = []
    for i in range(runs * 2):
        park()
        time.sleep(0.8)
        base = app.scr.snapshot()
        t0 = rw.key("add" if i % 2 == 0 else "subtract")
        v = settle_window(app, t0, quiet=0.8, timeout=10, min_px=500, first=base)
        res.append(v and v * 1000)
    proof(app, "pattern")
    print(f"  pattern switch: {rw.stats(res)}", flush=True)
    return {"switch_ms": rw.stats(res)}


def task_play(app: App, runs: int) -> dict:
    """Play: the first sound after the key (WASAPI loopback of the default output) and the
    first screen change."""
    ensure_song_open(app)
    app.song_mode()
    rec = rw.Loopback()
    rec.start()
    time.sleep(1.0)
    starts, screen = [], []
    for i in range(runs):
        park()
        time.sleep(1.0)
        if app.tag == "wave":
            rw.key("home")  # back to the start of the song (FL's Stop goes back there itself)
        time.sleep(0.6)
        # a song's reverb and delay tails ring on after Stop (FL Studio's demo for over 2.5 s):
        # the next start is timed from silence, else its first sound is already there
        rec.edges(rw.now(), timeout=15, sound=False)
        base = app.scr.snapshot()
        t0 = app.play()
        sc = app.scr.wait_change(SCREEN, base, t0, timeout=3, min_px=10)
        a = rec.edges(t0, timeout=3)
        time.sleep(2.5)
        app.stop()
        time.sleep(2.5)  # (how long the sound rings on after Stop depends on the song's instruments and effects)
        starts.append(a and a * 1000)
        screen.append(sc and sc * 1000)
        print(f"  play {i + 1}: sound after {fmt(a)} (screen {fmt(sc)})", flush=True)
    rec.stop()
    return {"sound_ms": rw.stats(starts), "screen_ms": rw.stats(screen)}


def task_undo(app: App, runs: int, clip: tuple[int, int]) -> dict:
    """A clip moved, then Undo and Redo: time until each has finished drawing."""
    ensure_song_open(app)
    x, y = clip
    undo, redo = [], []
    for i in range(runs):
        rw.move(x, y); time.sleep(0.2); rw.down(); time.sleep(0.15)
        for k in range(1, 7):
            rw.move(x + k * 32, y); time.sleep(0.04)
        rw.up()
        for k, out in ((app.undo_key(), undo), (app.redo_key(), redo)):
            park()
            time.sleep(0.8)
            base = app.scr.snapshot()
            t0 = rw.key(k)
            # below the toolbar: FL Studio's CPU and memory meters in it change on every frame
            v = app.scr.wait_settle(BELOW_BAR, t0, quiet=0.6, timeout=5, min_px=100, first=base)
            out.append(v and v * 1000)
        rw.key(app.undo_key())
        time.sleep(0.5)
    print(f"  undo {rw.stats(undo)}, redo {rw.stats(redo)}", flush=True)
    return {"undo_ms": rw.stats(undo), "redo_ms": rw.stats(redo)}


def wheel_latency(app: App, x: int, y: int, ticks: int, mod: str | None = None) -> list[float]:
    lat = []
    for k in range(ticks):
        d = -1 if (k // 5) % 2 == 0 else 1
        base = app.scr.snapshot()
        if mod:
            with rw.hold(mod):
                base = app.scr.snapshot()
                t = rw.wheel(x, y, d)
                v = app.scr.wait_change(SCREEN, base, t, timeout=0.5, min_px=200)
        else:
            t = rw.wheel(x, y, d)
            v = app.scr.wait_change(SCREEN, base, t, timeout=0.5, min_px=200)
        lat.append(v * 1000 if v is not None else None)
        time.sleep(0.25)
    return lat


def task_scroll(app: App, runs: int, at: tuple[int, int]) -> dict:
    """Mouse wheel over the Playlist: scroll (wheel) and zoom (Ctrl+wheel), each notch until
    the view has moved on screen."""
    ensure_song_open(app)
    rw.move(*at)
    time.sleep(0.5)
    sc = wheel_latency(app, *at, ticks=runs * 6)
    zm = wheel_latency(app, *at, ticks=runs * 6, mod="ctrl")
    proof(app, "scroll")
    out = {"scroll_ms": rw.stats(sc), "scroll_missed": sum(v is None for v in sc),
           "zoom_ms": rw.stats(zm), "zoom_missed": sum(v is None for v in zm)}
    print(f"  scroll {out['scroll_ms']}, zoom {out['zoom_ms']}", flush=True)
    return out


def task_notes(app: App, runs: int, note: tuple[int, int]) -> dict:
    """Notes dragged in the Piano roll (Pattern 52's), like clips in the Playlist."""
    ensure_song_open(app)
    app.setup_roll()
    rw.key(app.roll_key())
    time.sleep(1.5)
    lat = []
    for _ in range(max(1, runs // 2)):
        lat += drag_latency(app, *note)
    proof(app, "notes")
    out = {"note_ms": rw.stats(lat), "note_missed": sum(v is None for v in lat)}
    print(f"  note drag: {out['note_ms']}", flush=True)
    return out


def task_steps(app: App, runs: int, steps: tuple[int, int, int]) -> dict:
    """Steps clicked on (left button) and off (right button) in the Channel rack: time until
    each lights or clears."""
    ensure_song_open(app)
    app.open_rack()
    x0, y, dx = steps
    lat = []
    for k in range(runs * 4):
        x = int(x0 + (k // 2) * dx)  # each step on, then off again
        rw.move(x, y)
        time.sleep(0.25)
        base = app.scr.snapshot()
        right = k % 2 == 1
        t = rw.down(right)
        # watched while the button is held (a hand's click holds it ~80 ms), then after
        v = app.scr.wait_change((x - 30, y - 30, x + 30, y + 30), base, t, timeout=0.08, min_px=20)
        while rw.now() - t < 0.08:
            time.sleep(0.001)
        rw.up(right)
        if v is None:
            v = app.scr.wait_change((x - 30, y - 30, x + 30, y + 30), base, t, timeout=0.5, min_px=20)
        lat.append(v * 1000 if v is not None else None)
        time.sleep(0.25)
    proof(app, "steps")
    out = {"step_ms": rw.stats(lat), "step_missed": sum(v is None for v in lat)}
    print(f"  steps: {out['step_ms']}", flush=True)
    return out


def task_fader(app: App, runs: int, fader: tuple[int, int]) -> dict:
    """A mixer insert's volume fader dragged up and down: each move until it shows."""
    ensure_song_open(app)
    app.open_mixer()
    lat = []
    for _ in range(max(1, runs // 2)):
        lat += drag_latency(app, *fader, dx=0, dy=8, undo=False, rel=True)  # down first: it starts at 0 dB
    proof(app, "fader")
    rw.key(app.undo_key())
    out = {"fader_ms": rw.stats(lat), "fader_missed": sum(v is None for v in lat)}
    print(f"  fader: {out['fader_ms']}", flush=True)
    return out


def task_save(app: App, runs: int, clip: tuple[int, int]) -> dict:
    """Ctrl+S after an edit: until the project file on disk has changed."""
    ensure_song_open(app)
    path = app.saved_path()
    x, y = clip
    res = []
    for i in range(runs):
        rw.move(x, y); time.sleep(0.2); rw.down(); time.sleep(0.15)
        rw.move(x + 64 * (1 if i % 2 == 0 else -1), y); time.sleep(0.1)
        rw.up(); time.sleep(1.0)
        m0 = path.stat().st_mtime_ns
        t0 = rw.key("ctrl+s")
        done = None
        while rw.now() - t0 < 30:
            try:
                st = path.stat()
            except OSError:  # a save that replaces the file
                time.sleep(0.001)
                continue
            if st.st_mtime_ns != m0:
                done = rw.now() - t0
                break
            time.sleep(0.001)
        res.append(done and done * 1000)
        print(f"  save {i + 1}: {fmt(done)}", flush=True)
        time.sleep(1.5)
    return {"save_ms": rw.stats(res), "bytes": path.stat().st_size}


COORDS = {
    # screen pixels at 1920x1080, maximized
    "wave": {
        "clip": (900, 192),  # the title bar of the first track's clip
        "note": (284, 500),  # Pattern 52's first E3 in the Piano roll
        "wheel": (1100, 420),  # over the Playlist's clips
        "steps": (428, 179, 30),  # channel 1's first step in the Channel rack, step pitch
        "fader": (364, 886),  # Bus 1's fader cap in the docked Mixer (Bus 0's volume is automated)
    },
    "fl": {
        "clip": (1300, 376),  # the clip's title bar (its body edits the curve)
        "note": None,  # the demo's Piano roll shows no notes in view for the Harmor channel
        "wheel": (1100, 600),
        "steps": (680, 432, 20.3),  # kik1's first step in the Channel rack (groups of 4 add a gap)
        "fader": (580, 645),  # insert 3's fader cap in the Mixer
    },
}


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--app", choices=["wave", "fl"], required=True)
    ap.add_argument("--tasks", default="startup,open,roll,fx,drag")
    ap.add_argument("--runs", type=int, default=5)
    ap.add_argument("--minutes", type=float, default=10)
    ap.add_argument("--out", default=None)
    a = ap.parse_args()
    scr = rw.Screen()
    app = Wave(scr) if a.app == "wave" else Fl(scr)
    out_path = Path(a.out or ROOT / f"perf/results/realworld-{a.app}.json")
    check_alone(app)
    res = json.loads(out_path.read_text()) if out_path.exists() else {}
    res["meta"] = {"date": time.strftime("%Y-%m-%d %H:%M"), "exe": str(app.exe), "song": str(app.song),
                   "display": f"{'no monitor (fallback output)' if scr.headless else 'monitor'} at {rw.refresh_hz()} Hz"}
    c = COORDS[a.app]
    for t in a.tasks.split(","):
        print(f"[{a.app}] {t}", flush=True)
        if t == "startup":
            res[t] = task_startup(app, a.runs)
        elif t == "open":
            res[t] = task_open(app, a.runs)
        elif t == "roll":
            res[t] = task_roll(app, a.runs)
        elif t == "fx":
            res[t] = task_fx(app, min(a.runs, 3))  # FL: three free master slots line up with the menu
        elif t == "drag":
            res[t] = task_drag(app, a.runs, c["clip"], c["note"])
        elif t == "dropouts":
            res[t] = task_dropouts(app, a.minutes, c["clip"])
        elif t == "windows":
            res[t] = task_windows(app, a.runs)
        elif t == "pattern":
            if c["note"] is None:
                print("  (its Piano roll shows no notes to switch between)")
                continue
            res[t] = task_pattern(app, a.runs)
        elif t == "play":
            res[t] = task_play(app, a.runs)
        elif t == "undo":
            res[t] = task_undo(app, a.runs, c["clip"])
        elif t == "scroll":
            res[t] = task_scroll(app, a.runs, c["wheel"])
        elif t == "notes":
            if c["note"] is None:
                print("  (no notes to drag in this app's project)")
                continue
            res[t] = task_notes(app, a.runs, c["note"])
        elif t == "steps":
            res[t] = task_steps(app, a.runs, c["steps"])
        elif t == "fader":
            res[t] = task_fader(app, a.runs, c["fader"])
        elif t == "save":
            res[t] = task_save(app, a.runs, c["clip"])
        out_path.parent.mkdir(parents=True, exist_ok=True)
        out_path.write_text(json.dumps(res, indent=2))
    print(f"wrote {out_path}")
    kill_started()  # before the screen capture closes: its teardown can take the script down


if __name__ == "__main__":
    try:
        main()
    finally:
        kill_started()
