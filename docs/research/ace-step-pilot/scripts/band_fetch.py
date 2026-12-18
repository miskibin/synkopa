import pathlib
import struct
import zlib

import requests
from remotezip import RemoteZip

u = "https://zenodo.org/api/records/1117372/files/musdb18.zip/content"
with RemoteZip(u + "?central=11", timeout=30) as z:
    for label, needle in [("falcon", "Falcon 69"), ("sdrnr", " - SDRNR")]:
        i = next(
            i
            for i in z.infolist()
            if needle in i.filename and not i.filename.startswith("__")
        )
        start = i.header_offset

        def get(a, b):
            r = requests.get(
                u + f"?entry={label}&offset={a}&stop={b}",
                headers={"Range": f"bytes={a}-{b}"},
                timeout=60,
            )
            r.raise_for_status()
            assert r.status_code == 206 and len(r.content) == b - a + 1
            return r.content

        header = get(start, start + 29)
        ns, es = struct.unpack_from("<HH", header, 26)
        a = start + 30 + ns + es
        import concurrent.futures

        chunks = [
            (j, min(j + 2097152, a + i.compress_size) - 1)
            for j in range(a, a + i.compress_size, 2097152)
        ]
        with concurrent.futures.ThreadPoolExecutor(5) as pool:
            packed = b"".join(pool.map(lambda p: get(*p), chunks))
        raw = zlib.decompress(packed, -15) if i.compress_type == 8 else packed
        assert zlib.crc32(raw) == i.CRC
        pathlib.Path("band-edits", label + ".mp4").write_bytes(raw)
        print(i.filename, len(raw), flush=True)
