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
