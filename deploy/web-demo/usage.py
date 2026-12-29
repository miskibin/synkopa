"""Loopback-only desktop launch counter behind Caddy."""
from contextlib import closing
from datetime import datetime, timezone, timedelta
from hashlib import sha256
from hmac import compare_digest
import json
import os
from pathlib import Path
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
import re
import sqlite3

# Accept only the compact wire format shown to the user.
BODY = re.compile(rb'{"opened":true,"os":"(Windows|macOS|Linux|Other)","version":"(Other|[0-9]{1,3}\.[0-9]{1,3}\.[0-9]{1,3})"}')


class Counter(BaseHTTPRequestHandler):
    timeout = 5

    def log_message(self, *args):
        pass

    def do_GET(self):
        digest = os.environ.get('SYNKOPA_STATS_SHA256', '')
        if not re.fullmatch('[a-f0-9]{64}', digest):
            return self.respond(404)
        if self.path == '/stats':
            return self.respond(200, Path(__file__).with_name('stats.html').read_bytes(), 'text/html')
        if self.path != '/stats/data':
            return self.respond(404)
        token = re.fullmatch(r'Bearer ([a-f0-9]{64})', self.headers.get('Authorization', ''))
        if not token or not compare_digest(sha256(token[1].encode()).hexdigest(), digest):
            return self.respond(401)

        now = datetime.now(timezone.utc)
        bounds = ((now.date() - timedelta(days=89)).isoformat(), now.date().isoformat())
        uri = Path(self.server.database).resolve().as_uri() + '?mode=ro'
        try:
            with closing(sqlite3.connect(uri, uri=True)) as db:
                db.execute('BEGIN')
                daily = dict(db.execute('SELECT day,n FROM launches WHERE day BETWEEN ? AND ?', bounds))
                parts = db.execute('SELECT day,kind,value,n FROM breakdown WHERE day BETWEEN ? AND ?', bounds).fetchall()
        except sqlite3.Error:
            return self.respond(503)
        data = dict(time=now.strftime('%Y-%m-%d %H:%M'), daily=daily, parts=parts)
        self.respond(200, json.dumps(data).encode(), 'application/json')

    def respond(self, status, body=b'', mime='text/plain'):
        self.send_response(status)
        self.send_header('Cache-Control', 'no-store')
        self.send_header('X-Robots-Tag', 'noindex, nofollow')
        self.send_header('X-Content-Type-Options', 'nosniff')
        self.send_header('Referrer-Policy', 'no-referrer')
        self.send_header('Content-Security-Policy', "default-src 'none'; script-src 'unsafe-inline'; "
                         "style-src 'unsafe-inline'; connect-src 'self'; frame-ancestors 'none'; "
                         "base-uri 'none'; form-action 'none'")
        self.send_header('Content-Type', mime + '; charset=utf-8')
        self.send_header('Content-Length', str(len(body)))
        self.end_headers()
        self.wfile.write(body)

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
