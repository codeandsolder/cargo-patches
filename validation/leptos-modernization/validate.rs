#[cfg(all(test, feature = "ssr"))]
mod tests {
    use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};
    use leptos::prelude::*;

    #[test]
    fn ssr_preserves_keyed_content_and_escaping() {
        let owner = Owner::new();
        let html = owner.with(|| {
            view! {
                <ul>
                    <For each=|| vec![(1, "a & b"), (2, "<c>")]
                         key=|item| item.0
                         children=|(_, text)| view! { <li>{text}</li> }/>
                </ul>
            }.to_html()
        });
        assert!(html.contains("a &amp; b"), "{html}");
        assert!(html.contains("&lt;c&gt;"), "{html}");
        assert!(html.find("a &amp; b") < html.find("&lt;c&gt;"), "{html}");
    }

    #[test]
    fn nonce_has_128_bits_and_url_safe_encoding() {
        let first = leptos::nonce::Nonce::new().to_string();
        let second = leptos::nonce::Nonce::new().to_string();
        assert_eq!(URL_SAFE_NO_PAD.decode(&first).unwrap().len(), 16);
        assert_eq!(URL_SAFE_NO_PAD.decode(&second).unwrap().len(), 16);
        assert_ne!(first, second);
    }

    #[test]
    fn config_keeps_kebab_case_environment_keys() {
        use config::{Case, Config, Environment};
        let source = Environment::default()
            .convert_case(Case::Kebab)
            .source(Some([("HELLO_WORLD".to_owned(), "value".to_owned())].into()));
        let config = Config::builder().add_source(source).build().unwrap();
        assert_eq!(config.get_string("hello-world").unwrap(), "value");
    }

    #[test]
    fn wasm_split_stamp_preserves_sha256_identity() {
        use sha2::{Digest, Sha256};
        let stamp = wasm_split_macros::version_stamp!();
        let digest = Sha256::digest(env!("CARGO_MANIFEST_PATH").as_bytes());
        let hex: String = digest[..8].iter().map(|b| format!("{b:02x}")).collect();
        assert_eq!(stamp, format!("_WASM_SPLIT_MARKER_{hex}"));
    }
}
