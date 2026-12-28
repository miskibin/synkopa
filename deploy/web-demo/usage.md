# Desktop counters

The web deployment starts synkopa-usage on loopback. Caddy proxies POST /usage.
Keep request logging disabled on this route, including any upstream proxy.
Check the service after deployment with an invalid counter (expect HTTP 400).
Read the totals on the host as an administrator with Python's sqlite3 or the SQLite CLI.

    sqlite3 -readonly /var/lib/synkopa-usage/totals.db 'SELECT * FROM totals ORDER BY day DESC,metric LIMIT 100;'

Each UTC day counts a consenting local profile at most once per metric, on launch or a
tracked action. Sum monthly increments within a calendar month. For day-7 retention
divide day7 by join seven UTC days earlier. This measures returns after consent,
including existing users who upgraded. It cannot measure all installations or people.
Opting out clears local state, so rejoining can count twice. Offline requests are dropped.
The public counters are estimates and can be inflated by synthetic requests.
