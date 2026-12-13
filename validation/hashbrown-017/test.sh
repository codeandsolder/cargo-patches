#!/usr/bin/env bash
set -euo pipefail
cargo test --locked --release -p spade --lib
cargo check --locked -p spade --no-default-features
