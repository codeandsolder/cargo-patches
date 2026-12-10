#!/usr/bin/env bash
set -euo pipefail
# Exercise real multi-insert followed by search, including thread invariance.
# These fixtures are included in the checksum-pinned registry archive.
tests=$(cargo test --locked -p diskann --lib -- --list)
printf '%s\n' "$tests" | rg 'graph::test::cases::grid_insert::batch_'
printf '%s\n' "$tests" | rg 'graph::test::cases::grid_insert::thread_invariant_batch_'
cargo test --locked -p diskann --lib graph::test::cases::grid_insert::batch_
cargo test --locked -p diskann --lib graph::test::cases::grid_insert::thread_invariant_batch_
