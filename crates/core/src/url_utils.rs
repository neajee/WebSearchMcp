use url::Url;

const TRACKING_PREFIXES: &[&str] = &[
    "utm_", "ga_", "fbclid", "gclid", "mc_cid", "mc_eid", "ref", "ref_src", "spm", "from",
];

pub fn normalize_url(input: &str) -> String {
    let trimmed = input.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    let Ok(mut url) = Url::parse(trimmed) else {
        return trimmed.to_lowercase();
    };
    let _ = url.set_scheme("https").or_else(|_| Ok::<(), ()>(()));
    let mut pairs: Vec<(String, String)> = url
        .query_pairs()
        .filter(|(key, _)| {
            let lower = key.to_lowercase();
            !TRACKING_PREFIXES
                .iter()
                .any(|prefix| lower == *prefix || lower.starts_with(prefix))
        })
        .map(|(key, value)| (key.into_owned(), value.into_owned()))
        .collect();
    pairs.sort();
    if pairs.is_empty() {
        url.set_query(None);
    } else {
        url.query_pairs_mut().clear().extend_pairs(pairs);
    }
    url.set_fragment(None);
    let mut path = url.path().trim_end_matches('/').to_string();
    if path.is_empty() {
        path = "/".to_string();
    }
    url.set_path(&path);
    let mut host = url.host_str().unwrap_or("").to_lowercase();
    if let Some(stripped) = host.strip_prefix("www.") {
        host = stripped.to_string();
    }
    let path_and_query = match url.query() {
        Some(query) => format!("{}?{}", path, query),
        None => path,
    };
    format!("{}{}", host, path_and_query)
}

pub fn query_key(normalized_query: &str, filters: &serde_json::Value) -> String {
    use sha2::{Digest, Sha256};
    let mut hasher = Sha256::new();
    hasher.update(normalized_query.as_bytes());
    hasher.update(b"|");
    hasher.update(
        serde_json::to_string(filters)
            .unwrap_or_default()
            .as_bytes(),
    );
    hex::encode(&hasher.finalize()[..8])
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn normalizes_tracking_and_trailing_slash() {
        let normalized = normalize_url("https://Example.com/path/?utm_source=x&b=2&a=1#frag");
        assert_eq!(normalized, "example.com/path?a=1&b=2");
        let normalized = normalize_url("https://www.example.com/path/#frag");
        assert_eq!(normalized, "example.com/path");
    }

    #[test]
    fn cache_key_is_stable() {
        let filters = json!({"category": "general"});
        assert_eq!(
            query_key("rust async", &filters),
            query_key("rust async", &filters)
        );
        assert_ne!(
            query_key("rust async", &filters),
            query_key("rust await", &filters)
        );
    }
}
