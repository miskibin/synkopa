"""Loopback-only desktop launch counter behind Caddy."""
from contextlib import closing
from datetime import datetime, timezone
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
import re
import sqlite3

# Accept only the compact wire format shown to the user.
BODY = re.compile(rb'{"opened":true,"os":"(Windows|macOS|Linux|Other)","version":"(Other|[0-9]{1,3}\.[0-9]{1,3}\.[0-9]{1,3})"}')


class Counter(BaseHTTPRequestHandler):
    timeout = 5

    def log_message(self, *args):
        pass

    def do_POST(self):
        sizes = self.headers.get_all('Content-Length', [])
        if (self.path != '/usage' or len(sizes) != 1 or 'Transfer-Encoding' in self.headers
                or not re.fullmatch('[0-9]{1,2}', sizes[0]) or int(sizes[0]) > 64):
            return self.send_error(400)
        size = int(sizes[0])
        body = self.rfile.read(size)
        match = BODY.fullmatch(body)
        if not match or len(body) != size:
            return self.send_error(400)
        os, version = (value.decode('ascii') for value in match.groups())
        day = datetime.now(timezone.utc).date().isoformat()
        with closing(sqlite3.connect(self.server.database)) as db, db:
            db.execute('INSERT INTO launches VALUES (?, 1) ON CONFLICT(day) DO UPDATE SET n=n+1', (day,))
            db.executemany('INSERT INTO breakdown VALUES (?, ?, ?, 1) '
                           'ON CONFLICT(day,kind,value) DO UPDATE SET n=n+1',
                           [(day, 'os', os), (day, 'version', version)])
        self.send_response(204)
        self.send_header('Access-Control-Allow-Origin', '*')
        self.end_headers()


def counter(port=8789, database='totals.db'):
    with closing(sqlite3.connect(database)) as db:
        db.execute('CREATE TABLE IF NOT EXISTS launches(day TEXT PRIMARY KEY, n INTEGER NOT NULL)')
        db.execute('CREATE TABLE IF NOT EXISTS breakdown(day TEXT, kind TEXT, value TEXT, '
                   'n INTEGER NOT NULL, PRIMARY KEY(day,kind,value))')
    server = ThreadingHTTPServer(('127.0.0.1', port), Counter)
    server.database = database
    return server


if __name__ == '__main__':
    with counter() as server:
        server.serve_forever()
