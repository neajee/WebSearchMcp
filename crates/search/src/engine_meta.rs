use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

#[derive(Clone, Debug)]
pub struct EngineMeta {
    pub name: String,
    pub enabled: bool,
    pub categories: Vec<String>,
    pub paging: bool,
    pub language_support: bool,
    pub time_range_support: bool,
    pub safesearch: bool,
}

#[derive(Clone, Debug, Default)]
pub struct EngineCatalog {
    pub engines: Vec<EngineMeta>,
    pub categories: Vec<String>,
}

impl EngineCatalog {
    pub fn from_config(config: &Value) -> Self {
        let categories = config
            .get("categories")
            .and_then(Value::as_array)
            .map(|items| {
                items
                    .iter()
                    .filter_map(|item| match item {
                        Value::String(text) => Some(text.clone()),
                        Value::Object(map) => {
                            map.get("name").and_then(Value::as_str).map(str::to_string)
                        }
                        _ => None,
                    })
                    .map(|item| item.to_lowercase())
                    .collect()
            })
            .unwrap_or_default();
        let engines = config
            .get("engines")
            .and_then(Value::as_array)
            .map(|items| {
                items
                    .iter()
                    .filter_map(|item| {
                        let name = item.get("name").and_then(Value::as_str)?.to_string();
                        let categories = item
                            .get("categories")
                            .and_then(Value::as_array)
                            .map(|values| {
                                values
                                    .iter()
                                    .filter_map(|value| match value {
                                        Value::String(text) => Some(text.to_lowercase()),
                                        Value::Object(map) => map
                                            .get("name")
                                            .and_then(Value::as_str)
                                            .map(str::to_lowercase),
                                        _ => None,
                                    })
                                    .collect()
                            })
                            .unwrap_or_default();
                        let flag =
                            |key: &str| item.get(key).and_then(Value::as_bool).unwrap_or(false);
                        Some(EngineMeta {
                            name,
                            enabled: item.get("enabled").and_then(Value::as_bool).unwrap_or(true),
                            categories,
                            paging: flag("paging"),
                            language_support: flag("language_support"),
                            time_range_support: flag("time_range_support"),
                            safesearch: flag("safesearch"),
                        })
                    })
                    .collect()
            })
            .unwrap_or_default();
        Self {
            engines,
            categories,
        }
    }

    pub fn names(&self) -> HashSet<String> {
        self.engines
            .iter()
            .map(|engine| engine.name.to_lowercase())
            .collect()
    }

    pub fn by_name(&self) -> HashMap<String, &EngineMeta> {
        self.engines
            .iter()
            .map(|engine| (engine.name.to_lowercase(), engine))
            .collect()
    }

    pub fn enabled_categories(&self) -> BTreeSet<String> {
        self.engines
            .iter()
            .filter(|engine| engine.enabled)
            .flat_map(|engine| engine.categories.iter().cloned())
            .collect()
    }
}

fn normalized_list(values: &Option<Vec<String>>, lowercase: bool) -> Vec<String> {
    let mut seen = HashSet::new();
    let mut output = Vec::new();
    for value in values.iter().flatten() {
        let trimmed = value.trim();
        if trimmed.is_empty() {
            continue;
        }
        let item = if lowercase {
            trimmed.to_lowercase()
        } else {
            trimmed.to_string()
        };
        if seen.insert(item.clone()) {
            output.push(item);
        }
    }
    output
}

fn normalized_option(value: &Option<String>, lowercase: bool) -> Option<String> {
    value
        .as_ref()
        .map(|item| item.trim())
        .filter(|item| !item.is_empty())
        .map(|item| {
            if lowercase {
                item.to_lowercase()
            } else {
                item.to_string()
            }
        })
}

pub fn requested_filters_json(
    categories: &Option<Vec<String>>,
    engines: &Option<Vec<String>>,
    language: &Option<String>,
    time_range: &Option<String>,
    safesearch: i64,
) -> Value {
    json!({
        "categories": normalized_list(categories, true),
        "engines": normalized_list(engines, false),
        "language": normalized_option(language, false),
        "time_range": normalized_option(time_range, true),
        "safesearch": safesearch,
    })
}

pub struct FilterAnalysis {
    pub applied_filters: Value,
    pub requested_filters: Value,
    pub unsupported_filters: Vec<String>,
    pub unsupported_details: BTreeMap<String, String>,
    pub warnings: Vec<String>,
    pub unknown_engines: Vec<String>,
    pub selected_engines: Vec<String>,
    pub selection_narrowed: bool,
    pub fatal_error: Option<String>,
}

fn unsupported_engines_for(
    selected_meta: &[&EngineMeta],
    supports: impl Fn(&EngineMeta) -> bool,
) -> Option<Vec<String>> {
    if selected_meta.is_empty() {
        return Some(Vec::new());
    }
    let lacking: Vec<String> = selected_meta
        .iter()
        .filter(|engine| !supports(engine))
        .map(|engine| engine.name.clone())
        .collect();
    if lacking.is_empty() {
        None
    } else {
        Some(lacking)
    }
}

pub fn analyze_filters(
    catalog: &EngineCatalog,
    categories: &Option<Vec<String>>,
    engines: &Option<Vec<String>>,
    language: &Option<String>,
    time_range: &Option<String>,
    safesearch: i64,
    pageno: i64,
) -> FilterAnalysis {
    let requested_categories = normalized_list(categories, true);
    let requested_engines = normalized_list(engines, false);
    let requested_language = normalized_option(language, false);
    let requested_time_range = normalized_option(time_range, true);

    let known = catalog.names();
    let mut unknown_engines = Vec::new();
    let mut valid_engines = Vec::new();
    for engine in &requested_engines {
        if known.contains(&engine.to_lowercase()) {
            valid_engines.push(engine.clone());
        } else {
            unknown_engines.push(engine.clone());
        }
    }

    let mut fatal_error = None;
    let mut warnings = Vec::new();
    if !requested_engines.is_empty() && valid_engines.is_empty() {
        fatal_error = Some(format!(
            "Unknown engines: {}. No RustXNG engine matched the requested names.",
            requested_engines.join(", ")
        ));
        warnings.push(format!(
            "Available engines include: {}",
            catalog
                .engines
                .iter()
                .map(|engine| engine.name.as_str())
                .take(20)
                .collect::<Vec<_>>()
                .join(", ")
        ));
    } else if !unknown_engines.is_empty() {
        warnings.push(format!(
            "Unknown engines ignored: {}",
            unknown_engines.join(", ")
        ));
    }

    let by_name = catalog.by_name();
    let mut selected_meta: Vec<&EngineMeta> = Vec::new();
    let mut selection_narrowed = false;
    let mut narrowed_excluded: Vec<String> = Vec::new();
    let mut narrowed_filters: Vec<&str> = Vec::new();
    if !requested_engines.is_empty() {
        for engine in &valid_engines {
            if let Some(meta) = by_name.get(&engine.to_lowercase()) {
                selected_meta.push(*meta);
            }
        }
    } else {
        let selection_categories = if requested_categories.is_empty() {
            vec!["general".to_string()]
        } else {
            requested_categories.clone()
        };
        let base: Vec<&EngineMeta> = catalog
            .engines
            .iter()
            .filter(|engine| engine.enabled)
            .filter(|meta| {
                meta.categories
                    .iter()
                    .any(|category| selection_categories.contains(category))
            })
            .collect();
        if base.is_empty() && !requested_categories.is_empty() {
            fatal_error = Some(format!(
                "No enabled RustXNG engines match categories: {}",
                requested_categories.join(", ")
            ));
            let available = catalog
                .enabled_categories()
                .into_iter()
                .collect::<Vec<_>>()
                .join(", ");
            warnings.push(format!("Available categories: {available}"));
        } else if base.is_empty() {
            selected_meta = catalog
                .engines
                .iter()
                .filter(|engine| engine.enabled)
                .collect();
        } else {
            let needs_narrowing =
                requested_language.is_some() || requested_time_range.is_some() || safesearch > 0;
            if needs_narrowing {
                let supporting: Vec<&EngineMeta> = base
                    .iter()
                    .copied()
                    .filter(|meta| {
                        (requested_language.is_none() || meta.language_support)
                            && (requested_time_range.is_none() || meta.time_range_support)
                            && (safesearch <= 0 || meta.safesearch)
                    })
                    .collect();
                if !supporting.is_empty() {
                    selection_narrowed = supporting.len() != base.len();
                    if selection_narrowed {
                        narrowed_excluded = base
                            .iter()
                            .filter(|meta| {
                                !supporting.iter().any(|selected| selected.name == meta.name)
                            })
                            .map(|meta| meta.name.clone())
                            .collect();
                        if requested_language.is_some() {
                            narrowed_filters.push("language");
                        }
                        if requested_time_range.is_some() {
                            narrowed_filters.push("time_range");
                        }
                        if safesearch > 0 {
                            narrowed_filters.push("safesearch");
                        }
                    }
                    selected_meta = supporting;
                } else {
                    selected_meta = base;
                }
            } else {
                selected_meta = base;
            }
        }
    }
    let selected_engines: Vec<String> =
        selected_meta.iter().map(|meta| meta.name.clone()).collect();
    if selection_narrowed && !narrowed_excluded.is_empty() {
        warnings.push(format!(
            "Requested filters ({}) narrowed engine selection to {}; excluded {} engine(s) that do not support all requested filters: {}.",
            narrowed_filters.join(", "),
            selected_engines.join(", "),
            narrowed_excluded.len(),
            narrowed_excluded.join(", ")
        ));
    }

    let mut unsupported_filters = Vec::new();
    let mut unsupported_details: BTreeMap<String, String> = BTreeMap::new();
    let mut applied = serde_json::Map::new();
    if !requested_categories.is_empty() && !selected_meta.is_empty() {
        applied.insert(
            "categories".to_string(),
            json!(requested_categories.clone()),
        );
    }
    if !valid_engines.is_empty() {
        applied.insert("engines".to_string(), json!(valid_engines.clone()));
    }
    if fatal_error.is_none() {
        if let Some(value) = requested_language.clone() {
            match unsupported_engines_for(&selected_meta, |meta| meta.language_support) {
                None => {
                    applied.insert("language".to_string(), json!(value));
                }
                Some(lacking) => {
                    unsupported_filters.push("language".to_string());
                    let detail = if lacking.is_empty() {
                        "Language filter could not be verified because engine capability metadata is unavailable.".to_string()
                    } else {
                        format!(
                            "Language filter is not supported by all selected engines ({}); it was not treated as applied.",
                            lacking.join(", ")
                        )
                    };
                    warnings.push(detail.clone());
                    unsupported_details.insert("language".to_string(), detail);
                }
            }
        }
        if let Some(value) = requested_time_range.clone() {
            match unsupported_engines_for(&selected_meta, |meta| meta.time_range_support) {
                None => {
                    applied.insert("time_range".to_string(), json!(value));
                }
                Some(lacking) => {
                    unsupported_filters.push("time_range".to_string());
                    let detail = if lacking.is_empty() {
                        "time_range filter could not be verified because engine capability metadata is unavailable.".to_string()
                    } else {
                        format!(
                            "time_range filter is not supported by all selected engines ({}); it was not treated as applied.",
                            lacking.join(", ")
                        )
                    };
                    warnings.push(detail.clone());
                    unsupported_details.insert("time_range".to_string(), detail);
                }
            }
        }
        if safesearch > 0 {
            match unsupported_engines_for(&selected_meta, |meta| meta.safesearch) {
                None => {
                    applied.insert("safesearch".to_string(), json!(safesearch));
                }
                Some(lacking) => {
                    unsupported_filters.push("safesearch".to_string());
                    let detail = if lacking.is_empty() {
                        "safesearch filter could not be verified because engine capability metadata is unavailable.".to_string()
                    } else {
                        format!(
                            "safesearch filter is not supported by all selected engines ({}); it was not treated as applied.",
                            lacking.join(", ")
                        )
                    };
                    warnings.push(detail.clone());
                    unsupported_details.insert("safesearch".to_string(), detail);
                }
            }
        }
    }
    applied.insert("pageno".to_string(), json!(pageno.max(1)));
    let requested = requested_filters_json(categories, engines, language, time_range, safesearch);
    FilterAnalysis {
        applied_filters: Value::Object(applied),
        requested_filters: requested,
        unsupported_filters,
        unsupported_details,
        warnings,
        unknown_engines,
        selected_engines,
        selection_narrowed,
        fatal_error,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn catalog() -> EngineCatalog {
        EngineCatalog::from_config(&json!({
            "categories": ["general", "it"],
            "engines": [
                {
                    "name": "bing",
                    "enabled": true,
                    "categories": ["general"],
                    "language_support": true,
                    "time_range_support": true,
                    "safesearch": true
                },
                {
                    "name": "mwmbl",
                    "enabled": true,
                    "categories": ["general"],
                    "language_support": false,
                    "time_range_support": false,
                    "safesearch": false
                },
                {
                    "name": "github",
                    "enabled": true,
                    "categories": ["it"],
                    "language_support": false,
                    "time_range_support": true,
                    "safesearch": false
                }
            ]
        }))
    }

    #[test]
    fn implicit_selection_narrows_to_filter_capable_engines() {
        let analysis = analyze_filters(
            &catalog(),
            &None,
            &None,
            &None,
            &Some("month".to_string()),
            0,
            1,
        );
        assert!(analysis.fatal_error.is_none());
        assert_eq!(analysis.selected_engines, vec!["bing".to_string()]);
        assert!(analysis.selection_narrowed);
        assert_eq!(analysis.unsupported_filters, Vec::<String>::new());
        assert_eq!(analysis.applied_filters["time_range"], json!("month"));
    }

    #[test]
    fn explicit_mixed_engines_mark_filter_unsupported() {
        let analysis = analyze_filters(
            &catalog(),
            &None,
            &Some(vec!["bing".to_string(), "mwmbl".to_string()]),
            &Some("en".to_string()),
            &Some("month".to_string()),
            0,
            1,
        );
        assert!(analysis
            .unsupported_filters
            .contains(&"language".to_string()));
        assert!(analysis
            .unsupported_filters
            .contains(&"time_range".to_string()));
        assert!(analysis.applied_filters.get("language").is_none());
        assert!(analysis.applied_filters.get("time_range").is_none());
        let requested = &analysis.requested_filters;
        assert!(requested["categories"].is_array());
        assert_eq!(requested["categories"], json!([]));
    }
}
