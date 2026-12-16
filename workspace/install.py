#!/usr/bin/env python3
"""StinStudio workspace installer (macOS, Python 3.9+, standard library only).

Reads workspace.toml and, for each included item, shows what it is and where it
comes from, then asks y/N before downloading anything. Default mode is a dry run.

Safety rules this script keeps:
  * nothing is downloaded without a per-item "y" (and never in --dry-run)
  * https only, including after redirects
  * published sha256 is checked; otherwise the computed hash is shown and the
    user is asked again before anything is installed
  * plugins go only to ~/Library/Audio/Plug-Ins/{VST3,CLAP}, sounds and MIDI only
    to ~/Music/StinStudio; archive members that would land elsewhere are refused
  * no sudo, no xattr, no Gatekeeper changes; .pkg installers are verified and
    handed to the user to open themselves
"""

from __future__ import annotations

import argparse
import hashlib
import os
import re
import shutil
import stat
import subprocess
import sys
import tempfile
try:
    import tomllib  # Python 3.11+
except ModuleNotFoundError:  # the python3 that ships with macOS is 3.9
    tomllib = None
import urllib.request
import zipfile
from dataclasses import dataclass
from pathlib import Path
from urllib.parse import urlparse

HERE = Path(__file__).resolve().parent
DEFAULT_MANIFEST = HERE / "workspace.toml"
HEX64 = re.compile(r"^[0-9a-fA-F]{64}$")
MAX_DOWNLOAD_BYTES = 3 * 1024**3  # refuse anything over 3 GB
CHUNK = 1024 * 1024
USER_AGENT = "StinStudio-installer/0.1"

GATEKEEPER_NOTE = (
    "Note: this installer does not change quarantine attributes or Gatekeeper settings. "
    "If a host refuses to load an unsigned plugin, read the developer's own instructions "
    "and decide yourself; this script will not do it for you."
)


class InstallError(Exception):
    """Aborts the current item only."""


@dataclass(frozen=True)
class Paths:
    vst3: Path
    clap: Path
    sounds: Path
    handoff: Path  # verified .pkg installers left here for the user to open

    @classmethod
    def for_home(cls, home: Path) -> "Paths":
        return cls(
            vst3=home / "Library" / "Audio" / "Plug-Ins" / "VST3",
            clap=home / "Library" / "Audio" / "Plug-Ins" / "CLAP",
            sounds=home / "Music" / "StinStudio",
            handoff=home / "Downloads" / "StinStudio-installers",
        )


# ------------------------------------------------------------------ manifest


_TOML_TABLE = re.compile(r"^[A-Za-z0-9_-]+$")
_TOML_INT = re.compile(r"^-?(0|[1-9][0-9]*)$")
_TOML_KEY = re.compile(r"^([A-Za-z0-9_]+)\s*=\s*(.+?)\s*$")
_TOML_STR = re.compile(r'^"([^"\\]*)"\s*(#.*)?$')


def parse_manifest_toml(text: str) -> dict:
    """The TOML subset workspace.toml uses, for Pythons without tomllib: comments, [table],
    [[array-of-tables]], and keys holding a plain "string" (no escapes), true/false or an
    integer. Anything else is refused rather than guessed at."""
    data: dict = {}
    cur = data
    # TOML ends lines at \n only (splitlines would also break at U+2028, NEL or a form feed),
    # and allows no control characters but tab
    for n, raw in enumerate(text.split("\n"), 1):
        raw = raw[:-1] if raw.endswith("\r") else raw
        if any(ord(c) < 0x20 and c != "\t" or ord(c) == 0x7F for c in raw):
            raise InstallError(f"manifest line {n}: control character")
        line = raw.strip(" \t")
        if not line or line.startswith("#"):
            continue
        if line.startswith("[["):
            name = line[2:-2].strip(" \t")
            if not line.endswith("]]") or not _TOML_TABLE.match(name):
                raise InstallError(f"manifest line {n}: bad table header (plain names only without Python 3.11)")
            if not isinstance(data.setdefault(name, []), list):
                raise InstallError(f"manifest line {n}: [[{name}]] after [{name}]")
            cur = {}
            data[name].append(cur)
            continue
        if line.startswith("["):
            name = line[1:-1].strip(" \t")
            if not line.endswith("]") or not _TOML_TABLE.match(name):
                raise InstallError(f"manifest line {n}: bad table header (plain names only without Python 3.11)")
            if name in data:
                raise InstallError(f"manifest line {n}: [{name}] defined twice")
            cur = data[name] = {}
            continue
        m = _TOML_KEY.match(line)
        if not m:
            raise InstallError(f"manifest line {n}: not a key = value line")
        key, val = m.group(1), m.group(2)
        sm = _TOML_STR.match(val)
        if sm:
            value = sm.group(1)
        else:
            bare = val.split("#", 1)[0].strip(" \t")
            if bare in ("true", "false"):
                value = bare == "true"
            elif _TOML_INT.match(bare):
                value = int(bare)
            else:
                raise InstallError(f"manifest line {n}: value type not supported without Python 3.11")
        if key in cur:
            raise InstallError(f"manifest line {n}: {key} given twice")
        cur[key] = value
    return data


def load_manifest(path: Path) -> list[dict]:
    if tomllib is not None:
        with open(path, "rb") as fh:
            data = tomllib.load(fh)
    else:
        data = parse_manifest_toml(path.read_text(encoding="utf-8"))
    items = data.get("item", [])
    if not isinstance(items, list):
        raise SystemExit("manifest: [[item]] entries missing")
    return items


def skip_reason(item: dict) -> str | None:
    """Return why an item is skipped, or None if it may be offered."""
    if str(item.get("cost", "")).lower() == "paid":
        return "paid (always excluded)"
    if item.get("included") is not True:
        return "excluded: " + str(item.get("reason", "no reason given"))
    if item.get("needs_account") is not False:
        return "needs an account (or unverified)"
    if not item.get("download_url"):
        return "no verified download URL; see " + str(item.get("price_source_url", ""))
    return None


def slugify(name: str) -> str:
    slug = re.sub(r"[^A-Za-z0-9._-]+", "-", name).strip("-.")
    return slug or "item"


# ------------------------------------------------------------------ paths


def safe_join(base: Path, *parts: str) -> Path:
    """Join parts under base; raise if the result escapes base."""
    base_r = base.resolve()
    target = base_r.joinpath(*parts).resolve()
    if target != base_r and not target.is_relative_to(base_r):
        raise InstallError(f"refusing path outside {base}: {'/'.join(parts)}")
    return target


def is_mac_junk(name: str) -> bool:
    """Finder metadata a zip or disk image made on a Mac carries along: the __MACOSX folder,
    AppleDouble ._ files and .DS_Store. Never a plugin, so never installed."""
    parts = Path(name.replace("\\", "/")).parts
    return any(p == "__MACOSX" or p.startswith("._") or p == ".DS_Store" for p in parts)


def _skip_mac_junk(_dir: str, names: list[str]) -> list[str]:
    """copytree's ignore: Finder metadata inside a bundle stays behind."""
    return [n for n in names if is_mac_junk(n)]


def safe_extract_zip(zip_path: Path, dest: Path) -> list[Path]:
    """Extract a zip, refusing absolute paths, '..' and anything outside dest."""
    dest.mkdir(parents=True, exist_ok=True)
    out: list[Path] = []
    with zipfile.ZipFile(zip_path) as zf:
        members = zf.infolist()
        for info in members:  # validate everything before writing anything
            name = info.filename
            if name.startswith(("/", "\\")) or re.match(r"^[A-Za-z]:", name):
                raise InstallError(f"archive member has an absolute path: {name}")
            if ".." in Path(name.replace("\\", "/")).parts:
                raise InstallError(f"archive member escapes destination: {name}")
            safe_join(dest, name)
        for info in members:
            if is_mac_junk(info.filename):
                continue
            target = safe_join(dest, info.filename)
            if info.is_dir():
                target.mkdir(parents=True, exist_ok=True)
                continue
            target.parent.mkdir(parents=True, exist_ok=True)
            mode = (info.external_attr >> 16) & 0xFFFF
            if stat.S_ISLNK(mode):
                # macOS bundles keep framework symlinks (Versions/Current); a link is made
                # only when it points somewhere inside this extraction
                link = zf.read(info).decode("utf-8", "replace")
                if link.startswith("/") or not (target.parent / link).resolve().is_relative_to(dest.resolve()):
                    raise InstallError(f"archive symlink points outside destination: {info.filename} -> {link}")
                if target.is_symlink() or target.exists():
                    target.unlink()
                os.symlink(link, target)
                out.append(target)
                continue
            with zf.open(info) as src, open(target, "wb") as dst:
                shutil.copyfileobj(src, dst)
            # keep the executable bit: a plugin's binary in Contents/MacOS must stay runnable
            if mode & 0o111:
                target.chmod(0o755)
            out.append(target)
    return out


# ------------------------------------------------------------------ network


def _require_https(url: str) -> None:
    if urlparse(url).scheme != "https":
        raise InstallError(f"refusing non-https URL: {url}")


def _request(url: str, method: str) -> urllib.request.Request:
    _require_https(url)
    return urllib.request.Request(url, method=method, headers={"User-Agent": USER_AGENT})


def head_size(url: str) -> int | None:
    """Size in bytes from an HTTP HEAD (follows redirects), or None."""
    try:
        with urllib.request.urlopen(_request(url, "HEAD"), timeout=30) as resp:
            _require_https(resp.geturl())
            length = resp.headers.get("Content-Length")
            return int(length) if length else None
    except InstallError:
        raise
    except Exception as exc:  # network trouble only affects the size display
        print(f"    (HEAD failed: {exc})")
        return None


def download(url: str, dest: Path) -> str:
    """Stream url to dest over https; return the sha256 hex digest."""
    digest = hashlib.sha256()
    total = 0
    with urllib.request.urlopen(_request(url, "GET"), timeout=60) as resp:
        _require_https(resp.geturl())
        with open(dest, "wb") as fh:
            while True:
                chunk = resp.read(CHUNK)
                if not chunk:
                    break
                total += len(chunk)
                if total > MAX_DOWNLOAD_BYTES:
                    raise InstallError("download larger than the 3 GB limit")
                digest.update(chunk)
                fh.write(chunk)
    return digest.hexdigest()


def published_hash(item: dict, filename: str) -> str | None:
    """Expected sha256 from the manifest or the publisher's checksum file."""
    value = str(item.get("sha256", "UNPUBLISHED")).strip()
    if HEX64.match(value):
        return value.lower()
    if value == "PUBLISHED_FILE" and item.get("sha256_url"):
        with urllib.request.urlopen(_request(item["sha256_url"], "GET"), timeout=30) as resp:
            _require_https(resp.geturl())
            text = resp.read(1024 * 1024).decode("utf-8", "replace")
        for line in text.splitlines():
            parts = line.strip().split()
            if len(parts) >= 2 and HEX64.match(parts[0]):
                if parts[-1].lstrip("*").rsplit("/", 1)[-1] == filename:
                    return parts[0].lower()
        print(f"    publisher checksum file has no line for {filename}")
    return None


# ------------------------------------------------------------------ prompts


def ask(question: str) -> bool:
    try:
        answer = input(f"{question} [y/N] ")
    except EOFError:
        return False
    return answer.strip().lower() in ("y", "yes")


def human(n: int | None) -> str:
    if n is None:
        return "unknown size"
    size = float(n)
    for unit in ("B", "KB", "MB", "GB"):
        if size < 1024 or unit == "GB":
            return f"{size:.1f} {unit}" if unit != "B" else f"{int(size)} B"
        size /= 1024
    return f"{n} B"


# ------------------------------------------------------------------ install


def find_bundles(root: Path, suffixes: tuple[str, ...]) -> list[Path]:
    """Top-most bundle directories under root with a given suffix (no symlink follow)."""
    found: list[Path] = []
    for dirpath, dirnames, _ in os.walk(root, followlinks=False):
        keep = []
        for d in dirnames:
            p = Path(dirpath) / d
            if p.is_symlink() or is_mac_junk(d):
                continue
            if d.lower().endswith(suffixes):
                found.append(p)
            else:
                keep.append(d)
        dirnames[:] = keep
    return sorted(found)


def find_files(root: Path, suffix: str) -> list[Path]:
    return sorted(
        p
        for p in root.rglob(f"*{suffix}")
        if p.is_file() and not p.is_symlink() and not is_mac_junk(str(p.relative_to(root)))
    )


def copy_bundle(bundle: Path, dest_dir: Path) -> Path | None:
    name = bundle.name
    if "/" in name or name in ("", ".", ".."):
        raise InstallError(f"bad bundle name: {name}")
    dest_dir.mkdir(parents=True, exist_ok=True)
    dest = safe_join(dest_dir, name)
    if dest.exists():
        if not ask(f"    {dest} exists. Replace it?"):
            print("    kept existing copy")
            return None
        if dest.is_dir() and not dest.is_symlink():
            shutil.rmtree(dest)
        else:
            dest.unlink()
    shutil.copytree(bundle, dest, symlinks=True, ignore=_skip_mac_junk)
    print(f"    installed {dest}")
    return dest


def wanted_suffixes(fmt: str) -> tuple[str, ...]:
    return {"vst3": (".vst3",), "clap": (".clap",), "both": (".vst3", ".clap")}.get(fmt, ())


def run(cmd: list[str]) -> subprocess.CompletedProcess:
    if cmd and cmd[0] in ("sudo", "xattr", "spctl"):
        raise InstallError(f"refusing to run {cmd[0]}")
    return subprocess.run(cmd, check=True, capture_output=False)


def install_plugins_from_tree(root: Path, item: dict, paths: Paths, work: Path) -> list[Path]:
    """Copy plugin bundles found under root. Handles nested zip/dmg one level deep."""
    installed: list[Path] = []
    suffixes = wanted_suffixes(item["format"])
    bundles = find_bundles(root, suffixes)
    if not bundles:
        for nested_zip in find_files(root, ".zip"):
            sub = work / f"nested-{nested_zip.stem}"
            safe_extract_zip(nested_zip, sub)
            bundles += find_bundles(sub, suffixes)
    if not bundles:
        for nested_dmg in find_files(root, ".dmg"):
            installed += install_from_dmg(nested_dmg, item, paths, work, nested=True)
        if installed:
            return installed
        pkgs = find_files(root, ".pkg") + find_bundles(root, (".pkg", ".mpkg"))
        if pkgs:
            for pkg in pkgs:
                hand_off_pkg(pkg, item, paths)
            return installed
        raise InstallError(f"no {'/'.join(suffixes)} bundle or .pkg found in the download")
    for bundle in bundles:
        dest_dir = paths.vst3 if bundle.name.lower().endswith(".vst3") else paths.clap
        done = copy_bundle(bundle, dest_dir)
        if done:
            installed.append(done)
    return installed


def install_from_dmg(dmg: Path, item: dict, paths: Paths, work: Path, nested: bool = False) -> list[Path]:
    mount = work / ("mnt-nested" if nested else "mnt")
    mount.mkdir(exist_ok=True)
    print("    mounting disk image read-only (if it shows a licence, that answer is yours)")
    run(["hdiutil", "attach", "-nobrowse", "-readonly", "-noautoopen", "-mountpoint", str(mount), str(dmg)])
    try:
        return install_plugins_from_tree(mount, item, paths, work)
    finally:
        subprocess.run(["hdiutil", "detach", str(mount)], check=False)


def hand_off_pkg(pkg: Path, item: dict, paths: Paths) -> Path:
    paths.handoff.mkdir(parents=True, exist_ok=True)
    dest = safe_join(paths.handoff, pkg.name)
    if pkg.is_dir():
        if dest.exists():
            shutil.rmtree(dest)
        shutil.copytree(pkg, dest, symlinks=True, ignore=_skip_mac_junk)
    else:
        shutil.copy2(pkg, dest)
    print(f"    {item['name']} ships a macOS installer package. It was NOT run.")
    print(f"    Saved to {dest}. Open it in Finder when you are ready; macOS Installer")
    print("    shows the developer's signature and asks for your password itself.")
    return dest


def install_sounds(archive: Path, item: dict, paths: Paths) -> Path:
    dest = safe_join(paths.sounds, slugify(item["name"]))
    if dest.exists() and any(dest.iterdir()):
        if not ask(f"    {dest} already has files. Extract over them?"):
            raise InstallError("kept existing sound folder")
    if archive.suffix.lower() == ".zip":
        safe_extract_zip(archive, dest)
    else:
        dest.mkdir(parents=True, exist_ok=True)
        shutil.copy2(archive, safe_join(dest, archive.name))
    print(f"    installed to {dest}")
    return dest


def process_item(item: dict, paths: Paths, dry_run: bool) -> str:
    """Offer one item. Returns a short status string."""
    name = item.get("name", "?")
    url = item["download_url"]
    print(f"\n== {name}  ({item.get('kind')}, {item.get('format')}, {item.get('license')})")
    print(f"    source:   {item.get('official_repo') or item.get('price_source_url')}")
    print(f"    download: {url}")
    if item.get("download_url_status"):
        print(f"    note:     {item['download_url_status']}")
    print(f"    Apple Silicon: {item.get('apple_silicon')} ({item.get('apple_silicon_source', '')})")
    print(f"    size:     {human(head_size(url))}")
    if dry_run:
        print("    dry run: nothing downloaded")
        return "dry-run"
    if not ask(f"    Download {name}?"):
        print("    skipped")
        return "declined"

    filename = Path(urlparse(url).path).name or slugify(name)
    filename = slugify(filename)
    with tempfile.TemporaryDirectory(prefix="stinstudio-") as tmp:
        work = Path(tmp)
        target = safe_join(work, filename)
        try:
            actual = download(url, target)
            expected = published_hash(item, Path(urlparse(url).path).name)
            if expected:
                if actual != expected:
                    raise InstallError(f"sha256 mismatch: expected {expected}, got {actual}")
                print(f"    sha256 OK ({actual})")
            else:
                print(f"    publisher hash: none. computed sha256: {actual}")
                if not ask("    Install this exact file?"):
                    print("    not installed")
                    return "declined-after-hash"
            kind = item.get("kind")
            if kind in ("sounds", "midi"):
                install_sounds(target, item, paths)
            else:
                suffix = target.suffix.lower()
                if suffix == ".pkg":
                    hand_off_pkg(target, item, paths)
                elif suffix == ".dmg":
                    install_from_dmg(target, item, paths, work)
                elif suffix == ".zip":
                    extracted = work / "unzipped"
                    safe_extract_zip(target, extracted)
                    install_plugins_from_tree(extracted, item, paths, work)
                else:
                    raise InstallError(f"unknown download type: {suffix}")
                print("    " + GATEKEEPER_NOTE)
        except (InstallError, subprocess.CalledProcessError, zipfile.BadZipFile) as exc:
            # one item failing (a disk image that would not mount, a download that is not the
            # zip it claimed) must not stop the run: the rest are still offered
            print(f"    ABORTED {name}: {exc}")
            return "aborted"
    return "installed"


# ------------------------------------------------------------------ cli


def list_items(items: list[dict]) -> None:
    for it in items:
        why = skip_reason(it)
        mark = "offer" if why is None else "skip "
        print(f"[{mark}] {it.get('name')}: {it.get('kind')}/{it.get('format')}, "
              f"{it.get('cost')}, Apple Silicon {it.get('apple_silicon')}")
        if why:
            print(f"        {why}")


def main(argv: list[str] | None = None, home: Path | None = None) -> int:
    ap = argparse.ArgumentParser(description="StinStudio workspace installer (macOS)")
    ap.add_argument("--manifest", type=Path, default=DEFAULT_MANIFEST)
    mode = ap.add_mutually_exclusive_group()
    mode.add_argument("--dry-run", action="store_true", help="show what would be offered (default)")
    mode.add_argument("--install", action="store_true", help="offer each item and ask y/N")
    mode.add_argument("--list", action="store_true", help="list all items, no network")
    ap.add_argument("--only", action="append", default=[], help="limit to item name(s)")
    args = ap.parse_args(argv)

    items = load_manifest(args.manifest)
    if args.only:
        wanted = {n.lower() for n in args.only}
        items = [i for i in items if str(i.get("name", "")).lower() in wanted]
    if args.list:
        list_items(items)
        return 0

    dry_run = not args.install
    if os.geteuid() == 0:
        print("Run this as your normal user, not root.")
        return 2
    paths = Paths.for_home(home or Path.home())
    if dry_run:
        print("DRY RUN (default). Nothing will be downloaded. Use --install to be asked per item.")
    results: dict[str, str] = {}
    for item in items:
        why = skip_reason(item)
        if why:
            print(f"\n-- skip {item.get('name')}: {why}")
            results[item.get("name", "?")] = "skipped"
            continue
        results[item["name"]] = process_item(item, paths, dry_run)
    print("\nSummary:")
    for name, status in results.items():
        print(f"  {status:20} {name}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
