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
install -m 644 "$(dirname "$0")/Caddyfile" /etc/caddy/Caddyfile
systemctl daemon-reload
systemctl enable synkopa-web caddy
systemctl reload-or-restart caddy
