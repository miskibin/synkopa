"""Loopback-only desktop launch counter behind Caddy."""
from contextlib import closing
from datetime import datetime, timezone
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
import sqlite3

BODY = b'{"opened":true}'


class Counter(BaseHTTPRequestHandler):
    timeout = 5

    def log_message(self, *args):
        pass

    def do_POST(self):
        if (self.path != '/usage' or self.headers.get_all('Content-Length') != [str(len(BODY))]
                or 'Transfer-Encoding' in self.headers or self.rfile.read(len(BODY)) != BODY):
            return self.send_error(400)
        day = datetime.now(timezone.utc).date().isoformat()
        with closing(sqlite3.connect(self.server.database)) as db, db:
            db.execute('INSERT INTO launches VALUES (?, 1) ON CONFLICT(day) DO UPDATE SET n=n+1', (day,))
        self.send_response(204)
        self.send_header('Access-Control-Allow-Origin', '*')
        self.end_headers()


def counter(port=8789, database='totals.db'):
    with closing(sqlite3.connect(database)) as db:
        db.execute('CREATE TABLE IF NOT EXISTS launches(day TEXT PRIMARY KEY, n INTEGER NOT NULL)')
    server = ThreadingHTTPServer(('127.0.0.1', port), Counter)
    server.database = database
    return server


if __name__ == '__main__':
    with counter() as server:
        server.serve_forever()
