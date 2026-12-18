#!/usr/bin/env bash
# Idle budgets (BRIEF §3, ≤ 80 MB RSS with one tab, ~0% CPU): starts myterm, waits until it has
# used no CPU time for 3 s, then prints RSS, phys_footprint, and top's CPU % and idle wake-ups.
# zsh gets an empty config from a temporary ZDOTDIR, so the user's shell setup is not measured.
set -euo pipefail
cd "$(dirname "$0")/.."

cargo build --release
tmp=$(mktemp -d)
pid=
trap 'kill "$pid" 2>/dev/null || true; wait "$pid" 2>/dev/null || true; rm -rf "$tmp"' EXIT
touch "$tmp/.zshrc"
export MYTERM_CONFIG=$tmp/config.toml # never touch ~/.config/myterm
ZDOTDIR=$tmp target/release/myterm &
pid=$!

# Idle means the CPU time ps reports (in 10 ms steps) stays the same for 3 s; give up after 30 s.
last=$(ps -o time= -p "$pid")
still=0
for _ in $(seq 30); do
    sleep 1
    now=$(ps -o time= -p "$pid")
    if [[ $now == "$last" ]]; then still=$((still + 1)); else still=0; fi
    last=$now
    if ((still == 3)); then break; fi
done
if ((still < 3)); then echo "warning: still using CPU after 30 s"; fi

echo "RSS: $(($(ps -o rss= -p "$pid") / 1024)) MB"
footprint "$pid" | grep phys_footprint:
# top's second sample covers the 3 s after the first.
top -l 2 -s 3 -pid "$pid" -stats pid,cpu,idlew | tail -2
