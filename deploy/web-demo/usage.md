# Desktop launches

The web deployment starts synkopa-usage on loopback. Caddy proxies POST /usage.
Keep request logging disabled on this route, including any upstream proxy.
Check the deployed service with an invalid message (expect HTTP 400).
Read the totals on the host as an administrator with Python's sqlite3 or the SQLite CLI.

    sqlite3 -readonly /var/lib/synkopa-usage/totals.db 'SELECT day,n FROM launches ORDER BY day DESC LIMIT 30;'

    sqlite3 -readonly /var/lib/synkopa-usage/totals.db 'SELECT day,kind,value,n FROM breakdown ORDER BY day DESC,kind,n DESC LIMIT 100;'

The first launch that day supplies the OS family and app version. A same-day upgrade
does not send another report. Separate OS and version totals each sum to the daily
count. Unknown platforms and nonstandard build versions appear as Other.

Each consenting desktop profile attempts one report per UTC day on launch or opt-in.
An app left running overnight does not send another report until reopened.
Failed requests are dropped. Clearing local storage can allow duplicate counts.
These are estimates for participating profiles. The public counter cannot verify
unique people or distinguish synthetic requests.

## Optional private dashboard

Open https://synkopa.vps3.simafri.cloud/stats after deployment. Only the login shell
is public. The token is sent in the Authorization header to GET /stats/data and
held in the tab's memory. Reload or log out to clear it. No third-party assets.
The dashboard reads up to 90 UTC days from the existing database in read-only mode.

### Installation on the existing VPS

1. Check the current host key against the web-demo workflow. Verify the live
   Caddyfile, usage service and script against the branch base. Back up those files
   outside the deployment tree. Preserve unrelated server changes.
2. Generate a dedicated token locally with Python secrets.token_hex(32). Keep the
   64 lowercase hex characters in a password manager. Compute the lowercase hex
   SHA-256 digest of that ASCII string without a newline. Send only the digest
   over SSH. As root create /etc/synkopa-stats.env with permissions 0600 containing
   one line SYNKOPA_STATS_SHA256=<digest>. Never print the token in logs, pass it
   as a command argument or put it in a URL. An absent or invalid digest disables
   the dashboard. Restart synkopa-usage after rotating the digest.
3. Run python3 -B -m unittest test_usage in deploy/web-demo. Install usage.py and
   stats.html under /srv/synkopa/deploy, the unit under /etc/systemd/system and the
   updated Caddyfile under /etc/caddy. Validate the candidate Caddyfile before
   replacing the active one. Do not copy the repository over the server or change
   database permissions. There is no migration or separate public port.
4. Run systemctl daemon-reload, systemctl restart synkopa-usage and systemctl
   reload caddy. Confirm both services are active. On failure restore the saved
   files and repeat the reload and restart. Keep the existing totals database.
5. Verify HTTPS /stats, 401 with no token and with a wrong token on /stats/data,
   200 with a valid token, no-store, and compare the latest counts with SQLite.
   Check the demo and verify POST /usage with an empty JSON object returns 400.
   Do not submit a real launch. Never enable request header logging.

A manual install from this branch lasts only until the next web-demo deploy
from main, which uses rsync --delete and reinstalls Caddy and the systemd unit.
For persistence include these files in the deployment source before the next deploy.
The credentials file lives outside the synced directories.
