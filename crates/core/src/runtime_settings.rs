use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, RwLock};

fn env_f64(name: &str, default: f64) -> f64 {
    std::env::var(name)
        .ok()
        .and_then(|value| value.trim().parse::<f64>().ok())
        .unwrap_or(default)
}

fn env_u64(name: &str, default: u64) -> u64 {
    std::env::var(name)
        .ok()
        .and_then(|value| value.trim().parse::<u64>().ok())
        .unwrap_or(default)
}

fn env_list(name: &str) -> Vec<String> {
    std::env::var(name)
        .unwrap_or_default()
        .split(',')
        .map(str::trim)
        .filter(|item| !item.is_empty())
        .map(str::to_string)
        .collect()
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct TtlHours {
    pub default: u64,
    pub year: u64,
    pub month: u64,
    pub week: u64,
    pub day: u64,
}

impl Default for TtlHours {
    fn default() -> Self {
        Self {
            default: 720,
            year: 168,
            month: 24,
            week: 6,
            day: 1,
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct RuntimeSettings {
    pub ttl_hours: TtlHours,
    pub stale_grace_hours: u64,
    pub fetch_cache_hours: u64,
    pub fuzzy_min_jaccard: f64,
    pub fuzzy_min_sequence: f64,
    pub fetch_proxies: Vec<String>,
    pub allow_domains: Vec<String>,
    pub deny_domains: Vec<String>,
}

impl Default for RuntimeSettings {
    fn default() -> Self {
        Self {
            ttl_hours: TtlHours::default(),
            stale_grace_hours: env_u64("STALE_GRACE_HOURS", 168),
            fetch_cache_hours: env_u64("FETCH_CACHE_HOURS", 24),
            fuzzy_min_jaccard: env_f64("FUZZY_MIN_JACCARD", 0.55),
            fuzzy_min_sequence: env_f64("FUZZY_MIN_SEQUENCE", 0.68),
            fetch_proxies: env_list("FETCH_PROXIES"),
            allow_domains: Vec::new(),
            deny_domains: Vec::new(),
        }
    }
}

impl RuntimeSettings {
    pub fn merge_update(&mut self, value: &Value) -> Result<(), String> {
        if let Some(ttl) = value.get("ttl_hours") {
            let object = ttl.as_object().ok_or("Invalid TTL rules")?;
            for key in object.keys() {
                if !matches!(key.as_str(), "default" | "day" | "week" | "month" | "year") {
                    return Err("Invalid TTL rules".to_string());
                }
            }
            if let Some(v) = object.get("default") {
                self.ttl_hours.default = clamp_u64(v, 1, 87_600)?;
            }
            if let Some(v) = object.get("day") {
                self.ttl_hours.day = clamp_u64(v, 1, 87_600)?;
            }
            if let Some(v) = object.get("week") {
                self.ttl_hours.week = clamp_u64(v, 1, 87_600)?;
            }
            if let Some(v) = object.get("month") {
                self.ttl_hours.month = clamp_u64(v, 1, 87_600)?;
            }
            if let Some(v) = object.get("year") {
                self.ttl_hours.year = clamp_u64(v, 1, 87_600)?;
            }
        }
        for key in ["stale_grace_hours", "fetch_cache_hours"] {
            if let Some(v) = value.get(key) {
                let n = clamp_u64(v, 0, 87_600)?;
                if key == "stale_grace_hours" {
                    self.stale_grace_hours = n;
                } else {
                    self.fetch_cache_hours = n;
                }
            }
        }
        for key in ["fuzzy_min_jaccard", "fuzzy_min_sequence"] {
            if let Some(v) = value.get(key) {
                let n = v
                    .as_f64()
                    .ok_or_else(|| format!("{} must be a number", key))?;
                let clamped = (n.clamp(0.3, 0.99) * 100.0).round() / 100.0;
                if key == "fuzzy_min_jaccard" {
                    self.fuzzy_min_jaccard = clamped;
                } else {
                    self.fuzzy_min_sequence = clamped;
                }
            }
        }
        for key in ["fetch_proxies", "allow_domains", "deny_domains"] {
            if let Some(v) = value.get(key) {
                let list = v
                    .as_array()
                    .ok_or_else(|| format!("{} must be a list", key))?;
                if list.len() > 50 {
                    return Err(format!("{} must be a list of at most 50 items", key));
                }
                let values: Vec<String> = list
                    .iter()
                    .filter_map(|item| item.as_str())
                    .map(str::trim)
                    .filter(|item| !item.is_empty())
                    .map(str::to_string)
                    .collect();
                if key == "fetch_proxies" {
                    for proxy in &values {
                        let parsed = url::Url::parse(proxy)
                            .map_err(|_| "Proxy URLs must use http or https")?;
                        if !matches!(parsed.scheme(), "http" | "https")
                            || parsed.host_str().is_none()
                        {
                            return Err("Proxy URLs must use http or https".to_string());
                        }
                    }
                    self.fetch_proxies = values;
                } else if key == "allow_domains" {
                    if values
                        .iter()
                        .any(|domain| domain.contains('/') || domain.contains(' '))
                    {
                        return Err("Domain rules must contain hostnames only".to_string());
                    }
                    self.allow_domains = values;
                } else {
                    if values
                        .iter()
                        .any(|domain| domain.contains('/') || domain.contains(' '))
                    {
                        return Err("Domain rules must contain hostnames only".to_string());
                    }
                    self.deny_domains = values;
                }
            }
        }
        Ok(())
    }
}

fn clamp_u64(value: &Value, min: u64, max: u64) -> Result<u64, String> {
    let number = value
        .as_f64()
        .ok_or_else(|| "Invalid settings values".to_string())?;
    if !number.is_finite() {
        return Err("Invalid settings values".to_string());
    }
    Ok((number.round() as i64).clamp(min as i64, max as i64) as u64)
}

#[derive(Clone)]
pub struct SettingsStore {
    path: PathBuf,
    inner: Arc<RwLock<RuntimeSettings>>,
}

impl SettingsStore {
    pub fn load(database_path: &Path) -> Self {
        let path = database_path
            .parent()
            .unwrap_or_else(|| Path::new("."))
            .join("runtime-settings.json");
        let stored = fs::read_to_string(&path)
            .ok()
            .and_then(|text| serde_json::from_str::<Value>(&text).ok());
        let mut settings = RuntimeSettings::default();
        if let Some(value) = stored {
            let _ = settings.merge_update(&value);
        }
        Self {
            path,
            inner: Arc::new(RwLock::new(settings)),
        }
    }

    pub fn snapshot(&self) -> RuntimeSettings {
        self.inner.read().unwrap_or_else(|e| e.into_inner()).clone()
    }

    pub fn update(&self, value: &Value) -> Result<RuntimeSettings, String> {
        let mut current = self.snapshot();
        current.merge_update(value)?;
        let text = serde_json::to_string_pretty(&current).map_err(|e| e.to_string())?;
        if let Some(parent) = self.path.parent() {
            let _ = fs::create_dir_all(parent);
        }
        let temporary = self.path.with_extension("tmp");
        fs::write(&temporary, text).map_err(|e| e.to_string())?;
        let _ = fs::rename(&temporary, &self.path);
        *self.inner.write().unwrap_or_else(|e| e.into_inner()) = current.clone();
        Ok(current)
    }
}
