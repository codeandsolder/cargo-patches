#!/usr/bin/env bash
set -euo pipefail
# Netty owns its upstream workspace and lockfile. Its path dependency must
# resolve to the patched HTTP2 sibling, not a second registry/git instance.
cd netty
cargo test --locked --test client --features http2 -- http2_wire_observation_survives_reused_connection h2_response_body_reset_without_end_stream
