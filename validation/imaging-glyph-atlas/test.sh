#!/usr/bin/env bash
set -euo pipefail
# A downstream application has no root patch overrides. The CPU and GPU
# implementations must still resolve exactly one shared font/atlas identity.
host=$(rustc -vV | sed -n 's/^host: //p')
cargo metadata --locked --format-version 1 --filter-platform "$host" | jq -e '
  .packages as $packages |
  ["glifo", "vello_cpu", "vello_gpu", "imaging", "imaging_wgpu", "imaging_vello_cpu", "imaging_vello_hybrid"] |
  all(. as $name | [$packages[] | select(.name == $name)] | length == 1 and .[0].source == null)
' >/dev/null
cargo test --locked --test glyph_atlas
