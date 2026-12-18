#!/usr/bin/env bash
# `cat` throughput (BRIEF §3, within 2× of Alacritty): hyperfine times myterm typing
# `cat <100 MB file>; exit` into zsh (the app exits with the shell) and the same with a tiny file;
# the difference is the time the 100 MB took. Then the same with Alacritty, if it is installed.
# zsh gets an empty config from a temporary ZDOTDIR, so the user's shell setup is not measured.
set -euo pipefail
cd "$(dirname "$0")/.."
export PATH="$PATH:$HOME/.cargo/bin" # hyperfine, if it is not on PATH already

cargo build --release
mkdir -p target/bench
big=$PWD/target/bench/cat-100mb.txt
# Two plain lines, then one with 256-color and truecolor runs, until there are 100 MB.
LC_ALL=C awk 'BEGIN {
    for (i = 0; size < 100000000; i++) {
        if (i % 3 < 2)
            line = sprintf("%08d The quick brown fox jumps over the lazy dog; pack my box with jugs.\n", i)
        else
            line = sprintf("\033[33mcommit %08x\033[m \033[1;34mdir/\033[0m \033[38;5;%dmmain.rs\033[0m \033[38;2;%d;%d;200mlib.rs\033[0m\n",
                i, i % 256, i % 256, i * 7 % 256)
        printf "%s", line
        size += length(line)
    }
}' >"$big"
mb=$(($(stat -f %z "$big") / 1000000))

tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
touch "$tmp/.zshrc"
export MYTERM_CONFIG=$tmp/config.toml # never touch ~/.config/myterm
export ZDOTDIR=$tmp
tiny=$tmp/tiny.txt
echo tiny >"$tiny"
# `--script` files for myterm; it types `\n` as a newline.
printf '%s\n' "cat '$tiny'; exit\\n" >"$tmp/tiny.script"
printf '%s\n' "cat '$big'; exit\\n" >"$tmp/big.script"

# Prints how many seconds longer the second command takes than the first, on average.
extra_seconds() {
    hyperfine --warmup 1 --runs 5 --export-csv "$tmp/times.csv" "$1" "$2" >&2
    # Mean seconds per command (rows 2 and 3); hyperfine 1.x calls the column mean, 2.x
    # time_wall_clock_mean.
    awk -F, 'NR == 1 { for (i = NF; i > 0; i--) if ($i ~ /mean$/) m = i }
        NR == 2 { first = $m } NR == 3 { print $m - first }' "$tmp/times.csv"
}

ours=$(extra_seconds "target/release/myterm --script $tmp/tiny.script" \
    "target/release/myterm --script $tmp/big.script")
awk -v s="$ours" -v mb="$mb" 'BEGIN { printf "myterm: %.0f MB/s (%d MB in %.2f s)\n", mb / s, mb, s }'

alacritty=$(command -v alacritty || true)
if [[ -z $alacritty && -x /Applications/Alacritty.app/Contents/MacOS/alacritty ]]; then
    alacritty=/Applications/Alacritty.app/Contents/MacOS/alacritty
fi
if [[ -n $alacritty ]]; then
    theirs=$(extra_seconds "$alacritty -e sh -c 'cat $tiny'" "$alacritty -e sh -c 'cat $big'")
    awk -v s="$theirs" -v ours="$ours" -v mb="$mb" 'BEGIN {
        printf "alacritty: %.0f MB/s; myterm takes %.2fx as long (budget 2x)\n", mb / s, ours / s
    }'
else
    echo "alacritty: not installed, so the 2x comparison is pending"
fi
