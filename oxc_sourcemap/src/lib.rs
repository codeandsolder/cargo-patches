mod compose;
mod concat_sourcemap_builder;
mod decode;
mod encode;
mod error;
mod lookup_cursor;
mod owned_sourcemap;
mod scopes;
mod sourcemap;
mod sourcemap_builder;
mod sourcemap_visualizer;
mod token;

#[cfg(feature = "napi")]
pub mod napi;

pub use concat_sourcemap_builder::ConcatSourceMapBuilder;
pub use decode::JSONSourceMap;
pub use error::Error;
pub use lookup_cursor::LookupCursor;
pub use owned_sourcemap::OwnedSourceMap;
pub use scopes::{
    Binding, GeneratedRange, OriginalPosition, OriginalScope, Position, ScopeDecodeMode, ScopeInfo,
    ScopeRef, StackFrameType,
};
pub use sourcemap::{SourceMap, SourceMapParts};
pub use sourcemap_builder::SourceMapBuilder;
pub use sourcemap_visualizer::SourcemapVisualizer;
pub use token::{SourceViewToken, Token, TokenChunk};

fn encode_base64(input: &[u8], prefix: &str) -> String {
    use base64::Engine;
    let encoded_len = base64::encoded_len(input.len(), true).expect("base64 length overflow");
    let capacity = prefix
        .len()
        .checked_add(encoded_len)
        .expect("base64 URL length overflow");
    let mut output = String::with_capacity(capacity);
    output.push_str(prefix);
    #[cfg(any(
        target_arch = "x86_64",
        all(target_arch = "aarch64", target_feature = "neon"),
        all(target_arch = "wasm32", target_feature = "simd128")
    ))]
    {
        static ENGINE: std::sync::LazyLock<base64::engine::Simd> = std::sync::LazyLock::new(|| {
            base64::engine::Simd::standard(base64::engine::general_purpose::PAD)
        });
        ENGINE.encode_string(input, &mut output);
    }
    #[cfg(not(any(
        target_arch = "x86_64",
        all(target_arch = "aarch64", target_feature = "neon"),
        all(target_arch = "wasm32", target_feature = "simd128")
    )))]
    {
        base64::engine::general_purpose::STANDARD.encode_string(input, &mut output);
    }
    output
}

#[cfg(test)]
mod base64_url_tests {
    use super::{SourceMapBuilder, SourcemapVisualizer};
    use base64::{Engine, engine::general_purpose::STANDARD};

    #[test]
    fn public_urls_round_trip_source_map_and_visualizer_payloads() {
        for length in (0..=96).chain([127, 128, 129, 255, 256, 257, 1024, 4096]) {
            let code = format!("{}\\nλ😀", "x".repeat(length));
            let mut builder = SourceMapBuilder::default();
            let source = builder.add_source_and_content("source.js", &code);
            builder.add_token(0, 0, 0, 0, Some(source), None);
            let map = builder.into_sourcemap();
            let json = map.to_json_string();

            let data_url = map.to_data_url();
            let payload = data_url
                .strip_prefix("data:application/json;charset=utf-8;base64,")
                .expect("source-map data URL prefix");
            assert_eq!(STANDARD.decode(payload).unwrap(), json.as_bytes());

            let visualizer_url = SourcemapVisualizer::new(&code, &map).get_url();
            let payload = visualizer_url
                .strip_prefix("https://evanw.github.io/source-map-visualization/#")
                .expect("visualizer URL prefix");
            let decoded = STANDARD.decode(payload).unwrap();
            let code_length_end = decoded.iter().position(|&b| b == 0).unwrap();
            let code_length = std::str::from_utf8(&decoded[..code_length_end])
                .unwrap()
                .parse::<usize>()
                .unwrap();
            assert_eq!(code_length, code.len());
            let code_start = code_length_end + 1;
            let code_end = code_start + code_length;
            assert_eq!(&decoded[code_start..code_end], code.as_bytes());
            let map_length_end =
                code_end + decoded[code_end..].iter().position(|&b| b == 0).unwrap();
            let map_length = std::str::from_utf8(&decoded[code_end..map_length_end])
                .unwrap()
                .parse::<usize>()
                .unwrap();
            assert_eq!(map_length, json.len());
            assert_eq!(&decoded[map_length_end + 1..], json.as_bytes());
        }
    }
}
