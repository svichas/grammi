#!/usr/bin/env bash
# Startup budget (BRIEF §3, ≤ 150 ms warm): hyperfine times `grammi --bench-startup`, which exits
# once the first frame with shell output is drawn. zsh gets an empty config from a temporary
# ZDOTDIR, so this measures the terminal, not the user's shell setup.
set -euo pipefail
cd "$(dirname "$0")/.."
export PATH="$PATH:$HOME/.cargo/bin" # hyperfine, if it is not on PATH already

cargo build --release
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
touch "$tmp/.zshrc"
export GRAMMI_CONFIG=$tmp/config.toml # never touch ~/.config/grammi
export ZDOTDIR=$tmp

hyperfine --warmup 3 --runs 20 --export-csv "$tmp/startup.csv" "target/release/grammi --bench-startup"
# Times are in seconds; hyperfine 1.x names the columns mean and min, 2.x time_wall_clock_mean...
awk -F, 'NR == 1 { for (i = NF; i > 0; i--) { if ($i ~ /mean$/) m = i; if ($i ~ /min$/) n = i } }
    NR == 2 { printf "startup: mean %.0f ms, min %.0f ms (budget 150 ms)\n", $m * 1000, $n * 1000 }' \
    "$tmp/startup.csv"
