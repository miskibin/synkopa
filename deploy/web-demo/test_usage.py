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
                    report = b'{"opened":true,"os":"Windows","version":"0.9.70"}'
                    for body, expected in [(report, 204), (report.replace(b'Windows', b'Linux'), 204),
                                           (report.replace(b'Windows', b'Win32'), 400),
                                           (report.replace(b'0.9.70', b'0.9.70-dev'), 400),
                                           (report.replace(b'true', b'false'), 400),
                                           (report[:-1] + b',"id":1}', 400),
                                           (b'{"opened":true}', 400), (b'audio', 400)]:
                        with closing(HTTPConnection(*server.server_address, timeout=3)) as client:
                            client.request('POST', '/usage', body)
                            self.assertEqual(client.getresponse().status, expected)
                finally:
                    server.shutdown()
                    thread.join()
            with closing(sqlite3.connect(path)) as db:
                self.assertEqual(db.execute('SELECT SUM(n) FROM launches').fetchone(), (2,))
                rows = db.execute('SELECT kind,value,SUM(n) FROM breakdown GROUP BY kind,value').fetchall()
                self.assertCountEqual(rows, [('os', 'Linux', 1), ('os', 'Windows', 1), ('version', '0.9.70', 2)])
