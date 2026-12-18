#!/usr/bin/env bash
# The review gate: everything here must pass before a task is merged.
set -euo pipefail
cd "$(dirname "$0")/.."
export PATH="$HOME/.cargo/bin:$PATH" # cargo-deny may live here

cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
cargo deny check
cargo build --release
echo "check.sh: all green"
