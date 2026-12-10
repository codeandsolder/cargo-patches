#!/usr/bin/env bash
set -euo pipefail
cargo test --locked -p oxc_sourcemap --lib
