use std::collections::HashSet;
use unicode_normalization::UnicodeNormalization;

fn cjk_chunk_tokens(text: &str) -> Vec<String> {
    let chars: Vec<char> = text.chars().collect();
    if chars.len() <= 1 {
        return chars.into_iter().map(|c| c.to_string()).collect();
    }
    (0..chars.len() - 1)
        .map(|index| format!("{}{}", chars[index], chars[index + 1]))
        .collect()
}

pub fn tokens(text: &str) -> Vec<String> {
    let folded: String = text
        .nfkc()
        .collect::<String>()
        .to_lowercase()
        .chars()
        .map(|c| {
            if c.is_alphanumeric() || c == '_' {
                c
            } else {
                ' '
            }
        })
        .collect();
    let mut output = Vec::new();
    for chunk in folded.split_whitespace() {
        let mut ascii = String::new();
        let mut cjk = String::new();
        for ch in chunk.chars() {
            if ch.is_ascii() {
                if !cjk.is_empty() {
                    output.extend(cjk_chunk_tokens(&cjk));
                    cjk.clear();
                }
                ascii.push(ch);
            } else if ('\u{3400}'..='\u{9fff}').contains(&ch) {
                if !ascii.is_empty() {
                    output.push(std::mem::take(&mut ascii));
                }
                cjk.push(ch);
            } else {
                if !ascii.is_empty() {
                    output.push(std::mem::take(&mut ascii));
                }
                if !cjk.is_empty() {
                    output.extend(cjk_chunk_tokens(&cjk));
                    cjk.clear();
                }
                output.push(ch.to_string());
            }
        }
        if !ascii.is_empty() {
            output.push(ascii);
        }
        if !cjk.is_empty() {
            output.extend(cjk_chunk_tokens(&cjk));
        }
    }
    output
}

fn is_ascii_modifier(part: &str) -> bool {
    matches!(
        part,
        "latest"
            | "today"
            | "todays"
            | "today's"
            | "recent"
            | "recently"
            | "breaking"
            | "current"
            | "currently"
    )
}

fn is_cjk_modifier(part: &str) -> bool {
    matches!(
        part,
        "最新"
            | "最新的"
            | "今天"
            | "今天的"
            | "今日"
            | "今日的"
            | "最近"
            | "最近的"
            | "目前"
            | "目前的"
            | "现在"
            | "现在的"
            | "当前"
            | "当前的"
            | "刚刚"
            | "刚刚的"
            | "实时"
            | "实时的"
    )
}

pub fn normalize_query(input: &str) -> String {
    let folded: String = input.nfkc().collect::<String>().to_lowercase();
    let mut parts: Vec<String> = folded
        .split(|c: char| !(c.is_alphanumeric() || ('\u{3400}'..='\u{9fff}').contains(&c)))
        .filter(|part| !part.is_empty())
        .map(str::to_string)
        .collect();
    while parts
        .first()
        .map(|part| is_ascii_modifier(part) || is_cjk_modifier(part))
        .unwrap_or(false)
    {
        parts.remove(0);
    }
    while parts
        .last()
        .map(|part| is_ascii_modifier(part) || is_cjk_modifier(part))
        .unwrap_or(false)
    {
        parts.pop();
    }
    if parts.is_empty() {
        return folded
            .split(|c: char| !(c.is_alphanumeric() || ('\u{3400}'..='\u{9fff}').contains(&c)))
            .filter(|part| !part.is_empty())
            .collect::<Vec<_>>()
            .join(" ");
    }
    parts.join(" ")
}

pub fn jaccard(a: &[String], b: &[String]) -> f64 {
    if a.is_empty() && b.is_empty() {
        return 1.0;
    }
    let set_a: HashSet<&str> = a.iter().map(String::as_str).collect();
    let set_b: HashSet<&str> = b.iter().map(String::as_str).collect();
    let intersection = set_a.intersection(&set_b).count();
    let union = set_a.union(&set_b).count().max(1);
    intersection as f64 / union as f64
}

pub fn sequence_similarity(a: &str, b: &str) -> f64 {
    if a == b {
        return 1.0;
    }
    let left: Vec<char> = a.chars().collect();
    let right: Vec<char> = b.chars().collect();
    if left.is_empty() || right.is_empty() {
        return 0.0;
    }
    let mut previous: Vec<usize> = (0..=right.len()).collect();
    let mut current = vec![0; right.len() + 1];
    for (i, lc) in left.iter().enumerate() {
        current[0] = i + 1;
        for (j, rc) in right.iter().enumerate() {
            let cost = usize::from(lc != rc);
            current[j + 1] = (previous[j] + cost)
                .min(previous[j + 1] + 1)
                .min(current[j] + 1);
        }
        std::mem::swap(&mut previous, &mut current);
    }
    let distance = previous[right.len()];
    let max_len = left.len().max(right.len()).max(1);
    1.0 - distance as f64 / max_len as f64
}

pub fn bm25_scores(query: &str, results: &[crate::models::SearchResult]) -> Vec<f64> {
    let query_tokens: HashSet<String> = tokens(query).into_iter().collect();
    if query_tokens.is_empty() || results.is_empty() {
        return vec![0.0; results.len()];
    }
    // Weight title matches higher by indexing title tokens twice, then snippet and URL.
    let docs: Vec<Vec<String>> = results
        .iter()
        .map(|item| {
            let mut doc = tokens(&item.title);
            doc.extend(tokens(&item.title));
            doc.extend(tokens(&item.snippet));
            doc.extend(tokens(&item.url));
            doc
        })
        .collect();
    let n = docs.len() as f64;
    let avg_len = docs.iter().map(Vec::len).sum::<usize>() as f64 / n;
    let mut document_frequency = std::collections::HashMap::<String, usize>::new();
    for doc in &docs {
        let unique: HashSet<&String> = doc.iter().collect();
        for token in unique {
            if query_tokens.contains(token) {
                *document_frequency.entry(token.clone()).or_default() += 1;
            }
        }
    }
    let k1 = 1.2_f64;
    let b = 0.75_f64;
    docs.iter()
        .map(|doc| {
            let len = doc.len() as f64;
            let mut term_frequencies = std::collections::HashMap::<String, f64>::new();
            for token in doc.iter().filter(|token| query_tokens.contains(*token)) {
                *term_frequencies.entry(token.clone()).or_default() += 1.0;
            }
            term_frequencies
                .into_iter()
                .map(|(token, tf)| {
                    let df = document_frequency.get(&token).copied().unwrap_or(0) as f64;
                    // Smoothed BM25 IDF kept positive even when a query term is
                    // present in every candidate, which is common for small pages.
                    let idf = ((n - df + 0.5) / (df + 0.5) + 1.0).ln();
                    idf * (tf * (k1 + 1.0))
                        / (tf + k1 * (1.0 - b + b * len / avg_len.max(1.0)))
                })
                .sum()
        })
        .collect()
}

pub fn bm25_rerank(query: &str, results: &mut [crate::models::SearchResult]) {
    if results.is_empty() {
        return;
    }
    let scores = bm25_scores(query, results);
    let mut scored: Vec<(usize, f64)> = scores.into_iter().enumerate().collect();
    scored.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal));
    let original = results.to_vec();
    for (slot, (original_index, _)) in scored.into_iter().enumerate() {
        results[slot] = original[original_index].clone();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strips_edge_recency_modifiers() {
        assert_eq!(normalize_query("最新的 Rust 教程 今天"), "rust 教程");
        assert_eq!(normalize_query("latest rust guide"), "rust guide");
    }

    #[test]
    fn tokenizes_cjk_bigrams() {
        let tokens = tokens("搜索缓存");
        assert!(tokens.contains(&"搜索".to_string()));
        assert!(tokens.contains(&"缓存".to_string()));
    }

    #[test]
    fn similarity_bounds() {
        assert_eq!(jaccard(&["a".to_string()], &["a".to_string()]), 1.0);
        assert!(sequence_similarity("rust", "rust") == 1.0);
    }

    #[test]
    fn bm25_scores_rank_rare_query_terms_higher() {
        let items = vec![
            crate::models::SearchResult {
                title: "50mm 指示灯 批发".to_string(),
                url: "https://example.com/led".to_string(),
                snippet: "指示灯 产品".to_string(),
                engine: None,
                engines: vec![],
                score: Some(1.0),
                published_date: None,
                query_index: 0,
                rank: 0,
                content: None,
            },
            crate::models::SearchResult {
                title: "MI50 显卡 指示灯 说明".to_string(),
                url: "https://example.com/mi50".to_string(),
                snippet: "MI50 指示灯 状态".to_string(),
                engine: None,
                engines: vec![],
                score: Some(1.0),
                published_date: None,
                query_index: 0,
                rank: 0,
                content: None,
            },
        ];
        let scores = bm25_scores("MI50 指示灯", &items);
        assert!(scores[1] > scores[0]);
        assert!(scores[0] > 0.0);
    }
}
