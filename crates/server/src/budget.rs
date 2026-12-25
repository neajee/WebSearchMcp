use serde_json::{json, Value};
use websearch_core::budget::estimate_tokens;

fn result_tokens(item: &Value) -> usize {
    let title = item.get("title").and_then(Value::as_str).unwrap_or("");
    let url = item.get("url").and_then(Value::as_str).unwrap_or("");
    let snippet = item.get("snippet").and_then(Value::as_str).unwrap_or("");
    let content = item.get("content").and_then(Value::as_str).unwrap_or("");
    estimate_tokens(&format!("{title}\n{url}\n{snippet}\n{content}"))
}

/// Apply an optional max_tokens context budget to a search response in place.
pub fn apply_search_budget(value: &mut Value, max_tokens: Option<usize>) -> bool {
    let Some(limit) = max_tokens.filter(|limit| *limit > 0) else {
        return false;
    };
    let Some(object) = value.as_object_mut() else {
        return false;
    };
    let query_indexes: Vec<usize> = object
        .get("per_query")
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .enumerate()
                .map(|(index, item)| {
                    item.get("query_index")
                        .and_then(Value::as_u64)
                        .map(|value| value as usize)
                        .unwrap_or(index)
                })
                .collect()
        })
        .unwrap_or_default();
    let (before, keep, counts) = {
        let Some(results) = object.get_mut("results").and_then(Value::as_array_mut) else {
            return false;
        };
        let before = results.len();
        if before == 0 {
            return false;
        }
        let mut used = 0_usize;
        let mut keep = 0_usize;
        for item in results.iter() {
            let cost = result_tokens(item);
            if used + cost > limit {
                break;
            }
            used += cost;
            keep += 1;
        }
        if keep >= before {
            return false;
        }
        results.truncate(keep);
        let counts: Vec<(usize, usize)> = query_indexes
            .iter()
            .map(|query_index| {
                let count = results
                    .iter()
                    .filter(|result| {
                        result
                            .get("query_index")
                            .and_then(Value::as_u64)
                            .map(|v| v as usize)
                            .unwrap_or(0)
                            == *query_index
                    })
                    .count();
                (*query_index, count)
            })
            .collect();
        (before, keep, counts)
    };
    let removed = before - keep;
    let warning = format!("max_tokens={limit} budget trimmed {removed} result(s).");
    if let Some(warnings) = object.get_mut("warnings").and_then(Value::as_array_mut) {
        if !warnings
            .iter()
            .any(|item| item.as_str() == Some(warning.as_str()))
        {
            warnings.push(Value::String(warning.clone()));
        }
    }
    if let Some(per_query) = object.get_mut("per_query").and_then(Value::as_array_mut) {
        for item in per_query.iter_mut() {
            if let Some(map) = item.as_object_mut() {
                let query_index = map
                    .get("query_index")
                    .and_then(Value::as_u64)
                    .map(|v| v as usize)
                    .unwrap_or(0);
                if let Some((_, count)) = counts.iter().find(|(idx, _)| *idx == query_index) {
                    map.insert("result_count".to_string(), json!(count));
                }
                if let Some(warnings) = map.get_mut("warnings").and_then(Value::as_array_mut) {
                    if !warnings
                        .iter()
                        .any(|item| item.as_str() == Some(warning.as_str()))
                    {
                        warnings.push(Value::String(warning.clone()));
                    }
                }
            }
        }
    }
    if keep == 0 {
        let explanation =
            format!("All {before} result(s) were trimmed by max_tokens={limit} budget.");
        if let Some(diagnostics) = object.get_mut("diagnostics").and_then(Value::as_object_mut) {
            diagnostics.insert("code".to_string(), json!("filtered_out"));
            diagnostics.insert("explanation".to_string(), json!(explanation));
        }
        if let Some(per_query) = object.get_mut("per_query").and_then(Value::as_array_mut) {
            for item in per_query.iter_mut() {
                if let Some(diagnostics) =
                    item.get_mut("diagnostics").and_then(Value::as_object_mut)
                {
                    diagnostics.insert("code".to_string(), json!("filtered_out"));
                    diagnostics.insert("explanation".to_string(), json!(explanation));
                }
            }
        }
    }
    true
}
