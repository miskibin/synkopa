#!/usr/bin/env bash
# apt-get install that survives a flaky Ubuntu mirror: each download is retried by apt itself,
# and the whole install is tried three times (with a fresh package list) before the step fails.
# A mirror answering 503 / dropping connections used to fail CI for nothing in the code.
set -u
echo 'Acquire::Retries "5"; Acquire::http::Timeout "30"; Acquire::https::Timeout "30";' | sudo tee /etc/apt/apt.conf.d/80-ci-retries >/dev/null
for attempt in 1 2 3; do
  if sudo apt-get update -q && sudo apt-get install -y -q "$@"; then
    exit 0
  fi
  echo "::warning::apt-get install failed (attempt $attempt of 3); retrying in $((attempt * 30)) s"
  sleep $((attempt * 30))
done
echo "::error::apt-get install $* failed three times"
exit 1
