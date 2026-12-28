from contextlib import closing
from http.client import HTTPConnection
from pathlib import Path
import sqlite3
import tempfile
import threading
import unittest
from usage import counter


class UsageTest(unittest.TestCase):
    def test_only_daily_launch_totals(self):
        with tempfile.TemporaryDirectory() as folder:
            path = Path(folder) / 'totals.db'
            with counter(0, path) as server:
                thread = threading.Thread(target=server.serve_forever, daemon=True)
                thread.start()
                try:
                    for body, expected in [(b'{"opened":true}', 204), (b'{"opened":true}', 204),
                                           (b'{"opened":null}', 400), (b'v0.9.70', 400),
                                           (b'os-linux', 400), (b'audio', 400)]:
                        with closing(HTTPConnection(*server.server_address, timeout=3)) as client:
                            client.request('POST', '/usage', body)
                            self.assertEqual(client.getresponse().status, expected)
                finally:
                    server.shutdown()
                    thread.join()
            with closing(sqlite3.connect(path)) as db:
                self.assertEqual(db.execute('SELECT SUM(n) FROM launches').fetchone(), (2,))
