"""Install the optional local renderer for Synkopa. Requires Python 3, Git, CMake and a C++ compiler."""
import hashlib
import os
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile
from urllib.request import urlopen

ACE = "973517be024ff8b6bbd50e0adc9e308ab2ed71b3"
MODELS = "https://huggingface.co/Serveurperso/ACE-Step-1.5-GGUF/resolve/666ac70204440867d8c01ba4b119cc79c95b370a/"
FILES = {
    "acestep-v15-turbo-Q4_K_M.gguf": "55b4d8514850f3d0f82536f37e99673aaf48df802b5ae5b153eea32a2e2daa5e",
    "Qwen3-Embedding-0.6B-Q8_0.gguf": "972f23255e46adfe744a0eb9a0039f3c63988f65753b0968d776e8b27168c321",
    "vae-BF16.gguf": "0599862ac5d15cd308e1d2e368373aea6c02e25ebd1737ad4a4562a0901b0ef8",
}


def runtime_dir():
    if "SYNKOPA_SKETCHPAD_HOME" in os.environ:
        return Path(os.environ["SYNKOPA_SKETCHPAD_HOME"]).resolve()
    if sys.platform == "win32":
        data = Path(os.environ["LOCALAPPDATA"])
    elif sys.platform == "darwin":
        data = Path.home() / "Library/Application Support"
    else:
        data = Path(os.environ.get("XDG_DATA_HOME", Path.home() / ".local/share"))
    return data / "WAVE/Loop Sketchpad"


def digest(path):
    result = hashlib.sha256()
    with path.open("rb") as stream:
        for chunk in iter(lambda: stream.read(1024 * 1024), b""):
            result.update(chunk)
    return result.hexdigest()


def build_renderer(work, dest, name):
    source, build = work / "source", work / "build"
    subprocess.run(["git", "init", "-q", str(source)], check=True)
    for args in [
        ["fetch", "--depth", "1", "https://github.com/ServeurpersoCom/acestep.cpp.git", ACE],
        ["checkout", "--detach", "FETCH_HEAD"],
        ["submodule", "update", "--init", "--recursive", "--depth", "1"],
    ]:
        subprocess.run(["git", "-C", str(source), *args], check=True)
    if sys.platform == "darwin":
        # Xcode can provide a new libc++ while targeting macOS 13.4. Floating
        # from_chars requires macOS 26, so select upstream's portable parser.
        ops = source / "src/pipeline-synth-ops.cpp"
        code = ops.read_text(encoding="utf-8")
        guard = "#if defined(_LIBCPP_VERSION) && _LIBCPP_VERSION < 200000"
        if code.count(guard) != 1:
            raise RuntimeError("Review the ACE-Step portable float parser for this revision")
        ops.write_text(code.replace(guard, "#if defined(__APPLE__) || (defined(_LIBCPP_VERSION) && _LIBCPP_VERSION < 200000)"), encoding="utf-8")
    subprocess.run(["cmake", "-S", str(source), "-B", str(build), "-DCMAKE_BUILD_TYPE=Release",
                    "-DBUILD_SHARED_LIBS=OFF", "-DGGML_NATIVE=OFF", "-DGGML_OPENMP=OFF", "-DGGML_METAL=OFF", "-DGGML_BLAS=OFF"], check=True)
    subprocess.run(["cmake", "--build", str(build), "--target", "ace-synth", "--config", "Release", "--parallel", "4"], check=True)
    binary = next(build.rglob(name))
    # Exercise the loader on each runner before the installer ships the executable.
    probe = subprocess.run([str(binary)], capture_output=True)
    if b"--request" not in probe.stderr or ACE[:7].encode() not in probe.stderr:
        raise RuntimeError(f"Built renderer failed its startup probe: {probe.stderr[-1000:]!r}")
    shutil.copy2(binary, dest / name)
    for src, label in [(source / "LICENSE", "ACE-Step"), (source / "ggml/LICENSE", "ggml")]:
        shutil.copy2(src, dest / (label + "-LICENSE.txt"))
    for rel, label in [("vendor/minimp3/minimp3.h", "minimp3"), ("vendor/yyjson/yyjson.h", "yyjson")]:
        header = (source / rel).read_text(encoding="utf-8").split("*/", 1)[0]
        (dest / (label + "-NOTICE.txt")).write_text(header + "*/", encoding="utf-8")


def install():
    root = runtime_dir()
    models = root / "models"
    models.mkdir(exist_ok=True, parents=True)
    name = "ace-synth.exe" if os.name == "nt" else "ace-synth"
    print(f"Installing local CPU renderer and 2.57 GB of weights in {root}", flush=True)
    with tempfile.TemporaryDirectory(dir=root) as work:
        work = Path(work)
        build_renderer(work, work, name)
        for filename, sha in FILES.items():
            dest = models / filename
            if dest.is_file() and digest(dest) == sha:
                continue
            print(f"Downloading {filename}", flush=True)
            partial = work / filename
            with urlopen(MODELS + filename, timeout=120) as stream, partial.open("wb") as out:
                shutil.copyfileobj(stream, out, length=1024 * 1024)
            if digest(partial) != sha:
                raise RuntimeError(f"Checksum mismatch: {filename}")
            partial.replace(dest)
        (work / name).replace(root / name)
    print("Ready. Open Library → Loop Sketchpad in Synkopa.")


if __name__ == "__main__":
    if sys.argv[1:] == ["--bundle"]:
        dest = Path(__file__).resolve().parents[1] / "app/resources/sketchpad"
        dest.mkdir(parents=True, exist_ok=True)
        with tempfile.TemporaryDirectory() as work:
            build_renderer(Path(work), dest, "ace-synth.exe" if os.name == "nt" else "ace-synth")
    else:
        install()
