#!/usr/bin/env bash
set -euo pipefail
cp "$(dirname -- "$0")/validate.rs" validate.rs
cargo test --locked --lib
if cargo tree --locked -e normal,build --prefix none --format '{p}' |
    rg '^(itertools v0\.13|thiserror v1\.|walkdir v2\.)'; then exit 1; fi
