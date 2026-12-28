"""Loopback-only counter behind Caddy. Never write request bodies or headers to disk."""
from datetime import timezone, datetime
from http.server import BaseHTTPRequestHandler, HTTPServer
import re
import sqlite3

EVENTS = {'join', 'daily', 'monthly', 'day1', 'day7', 'day30', 'play', 'record',
          'open', 'save', 'audio', 'stems', 'video'}


def count(db, raw, today):
    # The only variable dimension is a public release number or an OS family.
    if raw not in EVENTS and not re.fullmatch(r'os-(windows|mac|linux|other)|v[0-9]{1,3}\.[0-9]{1,3}\.[0-9]{1,3}', raw):
        return False
    with db:
        db.execute('INSERT INTO totals VALUES (?, ?, 1) ON CONFLICT(day,metric) DO UPDATE SET n=n+1',
                   (today.isoformat(), raw))
    return True


class Counter(BaseHTTPRequestHandler):
    def log_message(self, *args):
        pass

    def do_POST(self):
        size = self.headers.get('Content-Length', '')
        if self.path != '/usage' or not re.fullmatch('[1-9]|1[0-6]', size) or self.headers.get('Transfer-Encoding'):
            return self.send_error(400)
        raw = self.rfile.read(int(size)).decode('ascii', 'replace')
        ok = count(self.server.db, raw, datetime.now(timezone.utc).date())
        self.send_response(204 if ok else 400)
        self.send_header('Access-Control-Allow-Origin', '*')
        self.end_headers()


if __name__ == '__main__':
    with HTTPServer(('127.0.0.1', 8789), Counter) as server:
        server.db = sqlite3.connect('totals.db')
        server.db.execute('CREATE TABLE IF NOT EXISTS totals(day TEXT, metric TEXT, n INTEGER, PRIMARY KEY(day,metric))')
        server.serve_forever()
