#!/usr/bin/env bash
set -euo pipefail
cat > validate.rs <<'RS'
#[test]
fn trace_roundtrip() {
    use opentelemetry_proto::tonic::{collector::trace::v1::ExportTraceServiceRequest, trace::v1::{ResourceSpans, ScopeSpans, Span}};
    use prost::Message;
    let span = Span { name: "compile".into(), trace_id: vec![1; 16], span_id: vec![2; 8], ..Default::default() };
    let request = ExportTraceServiceRequest { resource_spans: vec![ResourceSpans { scope_spans: vec![ScopeSpans { spans: vec![span], ..Default::default() }], ..Default::default() }] };
    assert_eq!(ExportTraceServiceRequest::decode(request.encode_to_vec().as_slice()).unwrap(), request);
}
RS
if cargo tree --locked -e normal,build --prefix none --format '{p}' | rg '^(opentelemetry|opentelemetry_sdk) v'; then
    echo 'OTLP wire messages unexpectedly require SDK' >&2; exit 1
fi
cargo test --locked --lib
