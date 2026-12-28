import sqlite3
import unittest
from datetime import date
from usage import count


class UsageTest(unittest.TestCase):
    def test_only_aggregate_counters(self):
        db = sqlite3.connect(':memory:')
        db.execute('CREATE TABLE totals(day TEXT, metric TEXT, n INTEGER, PRIMARY KEY(day,metric))')
        day = date(2026, 12, 28)
        for label in ['audio', 'audio', 'os-windows', 'v0.9.70']:
            self.assertTrue(count(db, label, day))
        for label in ['project.wav', 'audio\n', 'os-some-host', '123', 'v1.2.3-beta', 'ip=192.0.2.1']:
            self.assertFalse(count(db, label, day))
        self.assertEqual(db.execute('SELECT * FROM totals ORDER BY metric').fetchall(),
                         [('2026-12-28', 'audio', 2), ('2026-12-28', 'os-windows', 1),
                          ('2026-12-28', 'v0.9.70', 1)])
        db.close()
