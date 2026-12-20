/// Lightweight, dependency-free token estimate used for context budget caps.
/// CJK characters count as one token; other characters count as roughly 4 chars/token.
pub fn estimate_tokens(text: &str) -> usize {
    let mut tokens = 0.0_f64;
    for ch in text.chars() {
        tokens += token_weight(ch);
    }
    tokens.ceil() as usize
}

fn is_cjk(ch: char) -> bool {
    matches!(
        ch as u32,
        0x3040..=0x30ff | 0x3400..=0x9fff | 0xac00..=0xd7af | 0xf900..=0xfaff
    )
}

fn token_weight(ch: char) -> f64 {
    if is_cjk(ch) {
        1.0
    } else {
        0.25
    }
}

pub fn truncate_to_token_budget(text: &str, max_tokens: usize) -> (String, bool) {
    if max_tokens == 0 {
        return (String::new(), !text.is_empty());
    }
    let mut tokens = 0.0_f64;
    let mut output = String::new();
    let mut truncated = false;
    for ch in text.chars() {
        let cost = token_weight(ch);
        if tokens + cost > max_tokens as f64 + 1e-9 {
            truncated = true;
            break;
        }
        tokens += cost;
        output.push(ch);
    }
    (output, truncated)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn estimates_and_truncates_budget() {
        assert!(estimate_tokens("hello world") >= 1);
        assert_eq!(estimate_tokens("一二三四"), 4);
        let (text, truncated) = truncate_to_token_budget("abcdefgh", 1);
        assert!(truncated);
        assert!(text.chars().count() <= 4);
        let (text, truncated) = truncate_to_token_budget("hello", 100);
        assert_eq!(text, "hello");
        assert!(!truncated);
    }
}
