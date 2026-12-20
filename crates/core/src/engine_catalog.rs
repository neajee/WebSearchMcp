use serde::{Deserialize, Serialize};
use std::sync::OnceLock;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct CatalogEngine {
    pub name: String,
    #[serde(default)]
    pub shortcut: String,
    #[serde(default)]
    pub categories: Vec<String>,
    #[serde(default)]
    pub disabled: bool,
}

const BUNDLED_CATALOG: &str = include_str!("../assets/rustxng_engines.json");

static CATALOG: OnceLock<Vec<CatalogEngine>> = OnceLock::new();

pub fn bundled_engines() -> &'static [CatalogEngine] {
    CATALOG
        .get_or_init(|| serde_json::from_str(BUNDLED_CATALOG).unwrap_or_default())
        .as_slice()
}
