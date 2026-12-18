#!/usr/bin/env bash
# Keypress to pixels (BRIEF §3, within 1 frame): `myterm --bench-latency` types 50 keys into
# zsh and times each from the write to the PTY to the start of the first frame that draws its
# echo. zsh gets an empty config from a temporary ZDOTDIR.
set -euo pipefail
cd "$(dirname "$0")/.."

cargo build --release
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
touch "$tmp/.zshrc"
export MYTERM_CONFIG=$tmp/config.toml # never touch ~/.config/myterm
for run in 1 2 3; do
    ZDOTDIR=$tmp target/release/myterm --bench-latency
done
