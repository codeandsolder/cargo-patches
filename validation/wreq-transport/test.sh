#!/usr/bin/env bash
set -euo pipefail
validation=$(cd -- "$(dirname -- "$0")" && pwd -P)
# The upstream HTTP2 workspace does not publish a lockfile; qualify its
# actual frame implementation against an independently locked test graph.
cp -- "$validation/http2.Cargo.lock" http2/Cargo.lock
(
    cd http2
    cargo test --locked -p http2 --features unstable --lib -- observes_raw_settings_without_losing_header_table_transition test_repeated_header_table_size
)
# Netty owns its upstream workspace and lockfile. Its path dependency must
# resolve to the patched HTTP2 sibling, not a second registry/git instance.
cd netty
cargo test --locked --test client --features http2 -- http2_wire_observation_survives_reused_connection h2_response_body_reset_without_end_stream
