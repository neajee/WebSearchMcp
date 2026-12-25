use std::collections::HashMap;
use std::sync::Mutex;
use std::time::{Duration, Instant};

const FAILURE_THRESHOLD: u32 = 1;
const BASE_COOLDOWN: Duration = Duration::from_secs(120);
const MAX_COOLDOWN: Duration = Duration::from_secs(21_600);

fn base_cooldown_for_reason(reason: &str) -> Duration {
    let lower = reason.to_lowercase();
    if lower.contains("captcha")
        || lower.contains("access denied")
        || lower.contains("too many")
        || lower.contains("rate")
        || lower.contains("denied")
    {
        Duration::from_secs(3_600)
    } else if lower.contains("timeout") || lower.contains("timed out") {
        Duration::from_secs(180)
    } else {
        BASE_COOLDOWN
    }
}

#[derive(Clone, Debug)]
struct BreakerState {
    consecutive_failures: u32,
    open_until: Option<Instant>,
    last_reason: String,
}

/// Lightweight per-engine circuit breaker for engines reported as unresponsive
/// or suspended by RustXNG. Once an engine trips, it is omitted from
/// subsequent strict engine lists until its cooldown expires.
#[derive(Default)]
pub struct EngineBreaker {
    states: Mutex<HashMap<String, BreakerState>>,
}

impl EngineBreaker {
    pub fn new() -> Self {
        Self::default()
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, HashMap<String, BreakerState>> {
        self.states
            .lock()
            .unwrap_or_else(|error| error.into_inner())
    }

    pub fn filter_allowed(&self, engines: &[String]) -> (Vec<String>, Vec<String>) {
        let now = Instant::now();
        let states = self.lock();
        let mut allowed = Vec::new();
        let mut skipped = Vec::new();
        for engine in engines {
            let key = engine.to_lowercase();
            let is_open = states
                .get(&key)
                .and_then(|state| state.open_until)
                .map(|until| until > now)
                .unwrap_or(false);
            if is_open {
                skipped.push(engine.clone());
            } else {
                allowed.push(engine.clone());
            }
        }
        (allowed, skipped)
    }

    pub fn record_unresponsive(&self, name: &str, reason: &str) {
        let now = Instant::now();
        let mut states = self.lock();
        let state = states
            .entry(name.to_lowercase())
            .or_insert_with(|| BreakerState {
                consecutive_failures: 0,
                open_until: None,
                last_reason: String::new(),
            });
        state.consecutive_failures = state.consecutive_failures.saturating_add(1);
        if state.consecutive_failures >= FAILURE_THRESHOLD {
            let exponent = state
                .consecutive_failures
                .saturating_sub(FAILURE_THRESHOLD)
                .min(4);
            let cooldown = base_cooldown_for_reason(reason)
                .saturating_mul(1u32 << exponent)
                .min(MAX_COOLDOWN);
            state.open_until = Some(now + cooldown);
        }
        state.last_reason = reason.to_string();
    }

    pub fn record_suspended(&self, name: &str, reason: &str, seconds_remaining: u64) {
        let now = Instant::now();
        let mut states = self.lock();
        let state = states
            .entry(name.to_lowercase())
            .or_insert_with(|| BreakerState {
                consecutive_failures: 0,
                open_until: None,
                last_reason: String::new(),
            });
        state.consecutive_failures = state.consecutive_failures.max(1);
        let cooldown = Duration::from_secs(seconds_remaining)
            .max(base_cooldown_for_reason(reason))
            .min(MAX_COOLDOWN);
        state.open_until = Some(now + cooldown);
        state.last_reason = reason.to_string();
    }

    pub fn record_success(&self, names: &[String]) {
        let mut states = self.lock();
        for name in names {
            states.remove(&name.to_lowercase());
        }
    }

    pub fn open_engines(&self) -> Vec<String> {
        let now = Instant::now();
        let states = self.lock();
        let mut names: Vec<String> = states
            .iter()
            .filter(|(_, state)| state.open_until.map(|until| until > now).unwrap_or(false))
            .map(|(name, _)| name.clone())
            .collect();
        names.sort();
        names
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn trips_unresponsive_engine_and_clears_on_success() {
        let breaker = EngineBreaker::new();
        let engines = vec!["bing".to_string(), "wiby".to_string()];
        let (allowed, skipped) = breaker.filter_allowed(&engines);
        assert_eq!(allowed, engines);
        assert!(skipped.is_empty());

        breaker.record_unresponsive("wiby", "Timeout");
        let (allowed, skipped) = breaker.filter_allowed(&engines);
        assert_eq!(allowed, vec!["bing".to_string()]);
        assert_eq!(skipped, vec!["wiby".to_string()]);

        breaker.record_success(&["bing".to_string()]);
        assert!(breaker.open_engines().contains(&"wiby".to_string()));
    }
}
