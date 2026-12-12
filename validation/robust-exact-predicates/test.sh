#!/usr/bin/env bash
set -euo pipefail
cargo test --locked --release -p robust --lib
cargo test --locked --release -p robust --lib --features no_std
