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


class StatsTest(unittest.TestCase):
    def test_stats_are_off_by_default_and_require_a_token_for_data(self):
        import hashlib
        import json
        import os
        from unittest.mock import patch

        with tempfile.TemporaryDirectory() as folder, patch.dict(os.environ):
            os.environ.pop('SYNKOPA_STATS_SHA256', None)
            with counter(0, Path(folder) / 'totals.db') as server:
                thread = threading.Thread(target=server.serve_forever, daemon=True)
                thread.start()

                def get(path, token=''):
                    with closing(HTTPConnection(*server.server_address, timeout=3)) as client:
                        headers = {'Authorization': 'Bearer ' + token} if token else {}
                        client.request('GET', path, headers=headers)
                        response = client.getresponse()
                        self.assertEqual(response.getheader('Cache-Control'), 'no-store')
                        self.assertIsNone(response.getheader('Access-Control-Allow-Origin'))
                        return response.status, response.read()

                try:
                    self.assertEqual(get('/stats'), (404, b''))
                    key = os.urandom(32).hex()
                    os.environ['SYNKOPA_STATS_SHA256'] = hashlib.sha256(key.encode()).hexdigest()
                    self.assertEqual(get('/stats')[0], 200)
                    self.assertEqual(get('/stats/data'), (401, b''))
                    self.assertEqual(get('/stats/data', '0' * 64), (401, b''))
                    self.assertEqual(get('/stats/data?token=' + key), (404, b''))
                    status, payload = get('/stats/data', key)
                    self.assertEqual(status, 200)
                    self.assertEqual(json.loads(payload)['daily'], {})
                    self.assertNotIn(key.encode(), payload)
                finally:
                    server.shutdown()
                    thread.join()
