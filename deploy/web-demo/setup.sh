#!/usr/bin/env bash
# One-time server setup for the browser demo (Ubuntu 24.04, run as root). Idempotent.
set -euo pipefail
if ! command -v caddy >/dev/null; then
  apt-get update -q
  DEBIAN_FRONTEND=noninteractive apt-get install -y -q caddy libasound2t64 libgtk-3-0t64 libwebkit2gtk-4.1-0 librsvg2-2 rsync
fi
id synkopa >/dev/null 2>&1 || useradd --system --home-dir /srv/synkopa/home --shell /usr/sbin/nologin synkopa
mkdir -p /srv/synkopa/bin /srv/synkopa/ui /srv/synkopa/home /srv/synkopa/reports
chown -R synkopa:synkopa /srv/synkopa/home /srv/synkopa/reports
install -m 644 "$(dirname "$0")/synkopa-web.service" /etc/systemd/system/synkopa-web.service
install -m 644 "$(dirname "$0")/synkopa-usage.service" /etc/systemd/system/synkopa-usage.service
install -m 644 "$(dirname "$0")/Caddyfile" /etc/caddy/Caddyfile
systemctl daemon-reload
systemctl enable synkopa-web caddy synkopa-usage
systemctl restart synkopa-usage
# it counts for itself: a start that fails must fail the deploy, or every launch is lost unnoticed
sleep 2 && systemctl is-active synkopa-usage
# A reload can hang on this Caddy (2.6), and systemd's own limit then fails the whole deploy. A
# restart always ends (its stop is limited to 5 s) and costs visitors a second. A broken
# Caddyfile must stop here: the running Caddy keeps serving with the old one.
caddy validate --config /etc/caddy/Caddyfile
timeout 20 systemctl reload-or-restart caddy || {
  echo "Caddy did not reload in time: restarting it" >&2
  timeout 60 systemctl restart caddy
}
