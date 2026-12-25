//! Persistent subscription management and Clash-compatible config generation for
//! the embedded Rust proxy core (meow-rs).

use serde::{Deserialize, Serialize};
use serde_json::json;
use std::env;
use std::fs;
use std::path::{Path, PathBuf};

pub const PROXY_CORE_API_SECRET: &str = "websearch-local";
pub const DEFAULT_PROXY_CORE_PORT: u16 = 29484;
pub const DEFAULT_PROXY_CORE_API_PORT: u16 = 29485;
pub const DEFAULT_PROXY_CORE_DATA_DIR: &str = "/data/mcp/proxy-core";

fn default_enabled() -> bool {
    true
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ProxySubscription {
    pub name: String,
    pub url: String,
    #[serde(default = "default_enabled")]
    pub enabled: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize, Default)]
pub struct ProxySubscriptionFile {
    #[serde(default)]
    pub subscriptions: Vec<ProxySubscription>,
}

pub fn data_dir_from_env() -> PathBuf {
    env::var("PROXY_CORE_DATA_DIR")
        .ok()
        .map(|value| value.trim().to_string())
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(DEFAULT_PROXY_CORE_DATA_DIR))
}

pub fn subscriptions_path(data_dir: &Path) -> PathBuf {
    data_dir.join("subscriptions.json")
}

pub fn reload_request_path(data_dir: &Path) -> PathBuf {
    data_dir.join("reload.request")
}

pub fn status_path(data_dir: &Path) -> PathBuf {
    data_dir.join("core-status.json")
}

pub fn core_config_path(data_dir: &Path) -> PathBuf {
    data_dir.join("config.yaml")
}

fn clean_name(raw: &str, index: usize) -> String {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        format!("sub{}", index + 1)
    } else {
        trimmed.chars().take(80).collect()
    }
}

pub fn parse_subscriptions_raw(raw: &str) -> Vec<ProxySubscription> {
    let mut output = Vec::new();
    for entry in raw.split([',', '\n', ';']) {
        let trimmed = entry.trim().trim_matches('"').trim_matches('\'');
        if trimmed.is_empty() {
            continue;
        }
        let (raw_name, url) = if trimmed.starts_with("http://") || trimmed.starts_with("https://") {
            (String::new(), trimmed.to_string())
        } else if let Some((name, url)) = trimmed.split_once('=') {
            let url = url.trim();
            if !(url.starts_with("http://") || url.starts_with("https://")) {
                continue;
            }
            (name.trim().to_string(), url.to_string())
        } else {
            continue;
        };
        output.push(ProxySubscription {
            name: clean_name(&raw_name, output.len()),
            url,
            enabled: true,
        });
    }
    output
}

pub fn load_subscriptions(data_dir: &Path) -> Vec<ProxySubscription> {
    let path = subscriptions_path(data_dir);
    if let Ok(text) = fs::read_to_string(&path) {
        if let Ok(file) = serde_json::from_str::<ProxySubscriptionFile>(&text) {
            return file.subscriptions;
        }
        if let Ok(list) = serde_json::from_str::<Vec<ProxySubscription>>(&text) {
            return list;
        }
    }
    parse_subscriptions_raw(&env::var("PROXY_SUBSCRIPTIONS").unwrap_or_default())
}

pub fn save_subscriptions(
    data_dir: &Path,
    subscriptions: &[ProxySubscription],
) -> Result<(), String> {
    fs::create_dir_all(data_dir).map_err(|error| error.to_string())?;
    let file = ProxySubscriptionFile {
        subscriptions: subscriptions.to_vec(),
    };
    let text = serde_json::to_string_pretty(&file).map_err(|error| error.to_string())?;
    let temporary = subscriptions_path(data_dir).with_extension("tmp");
    fs::write(&temporary, text).map_err(|error| error.to_string())?;
    fs::rename(&temporary, subscriptions_path(data_dir)).map_err(|error| error.to_string())
}

/// Stable provider key for each subscription. Only ASCII-safe names are kept;
/// other names fall back to `subN` to keep provider paths safe.
pub fn provider_keys(subscriptions: &[ProxySubscription]) -> Vec<String> {
    let mut keys: Vec<String> = Vec::new();
    for (index, subscription) in subscriptions.iter().enumerate() {
        let trimmed = subscription.name.trim();
        let candidate = if !trimmed.is_empty()
            && trimmed
                .chars()
                .all(|ch| ch.is_ascii_alphanumeric() || ch == '_' || ch == '-')
        {
            trimmed.to_string()
        } else {
            format!("sub{}", index + 1)
        };
        let mut key = candidate.clone();
        let mut suffix = 2;
        while keys.iter().any(|existing| existing == &key) {
            key = format!("{candidate}_{suffix}");
            suffix += 1;
        }
        keys.push(key);
    }
    keys
}

pub const PROXY_DIRECT_EXACT: &[&str] = &["cn.bing.com"];
pub const PROXY_DIRECT_SUFFIX: &[&str] = &[
    "so.com",
    "sogou.com",
    "baidu.com",
    "zhihu.com",
    "chiphell.com",
    "1688.com",
    "pconline.com.cn",
    "zol.com.cn",
    "csdn.net",
    "cnblogs.com",
    "smzdm.com",
    "douyin.com",
    "haokan.baidu.com",
    "feishu.cn",
    "weibo.com",
    "bilibili.com",
    "taobao.com",
    "jd.com",
    "qq.com",
    "163.com",
    "sina.com.cn",
    "cn",
];
pub const PROXY_SEARCH_ROUTES: &[(&str, &str)] = &[
    ("duckduckgo.com", "search-sg"),
    ("brave.com", "search-jp"),
    ("search.brave.com", "search-jp"),
    ("mojeek.com", "search-eu"),
    ("qwant.com", "search-eu"),
    ("yandex.com", "search-us"),
    ("yandex.net", "search-us"),
    ("startpage.com", "search-us"),
    ("api.github.com", "search-jp"),
    ("githubusercontent.com", "search-jp"),
    ("stackoverflow.com", "search-us"),
    ("stackexchange.com", "search-us"),
    ("arxiv.org", "search-us"),
    ("semanticscholar.org", "search-us"),
    ("pubmed.ncbi.nlm.nih.gov", "search-us"),
    ("crossref.org", "search-eu"),
    ("crates.io", "search-eu"),
    ("static.crates.io", "search-eu"),
    ("pypi.org", "search-us"),
    ("files.pythonhosted.org", "search-us"),
    ("npmjs.com", "search-sg"),
    ("npmjs.org", "search-sg"),
    ("packagist.org", "search-eu"),
    ("repo.packagist.org", "search-eu"),
];

pub fn group_label(name: &str) -> &'static str {
    match name {
        "search-sg" => "狮城 IP 组",
        "search-jp" => "日本 IP 组",
        "search-eu" => "欧盟 IP 组",
        "search-us" => "美国 IP 组",
        "search-hk" => "香港 IP 组",
        "search-default" => "通用抓取组",
        "DIRECT" => "核心直出",
        _ => "其他分组",
    }
}

fn host_matches_suffix(host: &str, suffix: &str) -> bool {
    host == suffix || host.ends_with(&format!(".{suffix}"))
}

/// Resolve the same domain rule order used in the generated meow config so fetch
/// history can record the actual group/line that handled the URL.
pub fn resolve_proxy_route(url: &str) -> (&'static str, &'static str) {
    let Ok(parsed) = url::Url::parse(url) else {
        return ("search-default", group_label("search-default"));
    };
    let host = parsed.host_str().unwrap_or("").trim_end_matches('.').to_lowercase();
    if PROXY_DIRECT_EXACT.iter().any(|domain| host == *domain)
        || PROXY_DIRECT_SUFFIX
            .iter()
            .any(|suffix| host_matches_suffix(&host, suffix))
    {
        return ("DIRECT", group_label("DIRECT"));
    }
    for (domain, group) in PROXY_SEARCH_ROUTES {
        if host_matches_suffix(&host, domain) {
            return (group, group_label(group));
        }
    }
    ("search-default", group_label("search-default"))
}

pub fn proxy_core_config(
    subscriptions: &[ProxySubscription],
    port: u16,
    api_port: u16,
) -> Result<String, String> {
    let keys = provider_keys(subscriptions);
    let info_exclude = "剩余|距离下次重置|到期|过期|套餐|官网|客服|网址|地址|订阅|邀请|返利|已用|邮箱|工单|通知|说明|教程|更新|支持|作者|加入|重置|试用|日起|自20\\d{2}|\\.(com|net|org|cn|xyz|top|cc|cfd)";
    let mut providers = serde_json::Map::new();
    let mut provider_count = 0usize;
    for (subscription, key) in subscriptions.iter().zip(keys.iter()) {
        if !subscription.enabled || subscription.url.trim().is_empty() {
            continue;
        }
        provider_count += 1;
        providers.insert(
            key.clone(),
            json!({
                "type": "http",
                "url": subscription.url.trim(),
                "path": format!("./providers/{key}.yaml"),
                "interval": 86400,
                "proxy": "DIRECT",
                "exclude-filter": info_exclude,
                "health-check": {
                    "enable": true,
                    "url": "https://www.gstatic.com/generate_204",
                    "interval": 600,
                    "lazy": true
                }
            }),
        );
    }
    if provider_count == 0 {
        return Err("至少需要启用一个代理订阅".to_string());
    }
    let filters: [(&str, &str); 6] = [
        ("search-hk", "(?i)(香港|🇭🇰|HK|Hong|HKG)"),
        ("search-sg", "(?i)(新加坡|狮城|🇸🇬|SG|Sing|SIN|XSP)"),
        ("search-jp", "(?i)(日本|东京|大阪|🇯🇵|JP|Japan|NRT|HND|KIX|CTS|FUK)"),
        (
            "search-us",
            "(?i)(美国|🇺🇸|USA|US|洛杉矶|圣何塞|JFK|SJC|LAX|ORD|ATL|DFW|SFO|MIA|SEA|IAD)",
        ),
        (
            "search-eu",
            "(?i)(德国|法国|英国|荷兰|芬兰|瑞典|爱尔兰|意大利|西班牙|波兰|奥地利|比利时|捷克|丹麦|🇩🇪|🇫🇷|🇬🇧|🇳🇱|🇫🇮|🇸🇪|🇮🇪|🇮🇹|🇪🇸|🇵🇱|🇦🇹|🇧🇪|🇨🇿|🇩🇰|GB|UK|DE|FR|NL|FI|SE|IE|IT|ES|PL|AT|BE|CZ|DK)",
        ),
        ("search-default", ""),
    ];
    let mut groups = Vec::new();
    for (name, filter) in &filters {
        let mut group = serde_json::Map::new();
        group.insert("name".to_string(), json!(name));
        group.insert("type".to_string(), json!("load-balance"));
        group.insert("strategy".to_string(), json!("consistent-hashing"));
        group.insert("include-all".to_string(), json!(true));
        if !filter.is_empty() {
            group.insert("filter".to_string(), json!(filter));
        } else {
            group.insert("exclude-filter".to_string(), json!(info_exclude));
        }
        group.insert(
            "url".to_string(),
            json!("https://www.gstatic.com/generate_204"),
        );
        group.insert("interval".to_string(), json!(300));
        group.insert("lazy".to_string(), json!(true));
        groups.push(serde_json::Value::Object(group));
    }
    let mut rules: Vec<String> = Vec::new();
    for domain in PROXY_DIRECT_EXACT {
        rules.push(format!("DOMAIN,{domain},DIRECT"));
    }
    for domain in PROXY_DIRECT_SUFFIX {
        rules.push(format!("DOMAIN-SUFFIX,{domain},DIRECT"));
    }
    for (domain, group) in PROXY_SEARCH_ROUTES {
        rules.push(format!("DOMAIN-SUFFIX,{domain},{group}"));
    }
    rules.push("MATCH,search-default".to_string());
    let config = json!({
        "mixed-port": port,
        "bind-address": "127.0.0.1",
        "allow-lan": false,
        "mode": "rule",
        "log-level": "error",
        "ipv6": false,
        "external-controller": format!("127.0.0.1:{api_port}"),
        "secret": PROXY_CORE_API_SECRET,
        "proxy-providers": providers,
        "proxy-groups": groups,
        "rules": rules
    });
    serde_yaml::to_string(&config).map_err(|error| error.to_string())
}

pub fn write_proxy_core_config(
    data_dir: &Path,
    port: u16,
    api_port: u16,
) -> Result<(), String> {
    let subscriptions = load_subscriptions(data_dir);
    let config = proxy_core_config(&subscriptions, port, api_port)?;
    fs::create_dir_all(data_dir).map_err(|error| error.to_string())?;
    fs::create_dir_all(data_dir.join("providers")).map_err(|error| error.to_string())?;
    fs::write(core_config_path(data_dir), config).map_err(|error| error.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_named_and_bare_subscriptions() {
        let subs = parse_subscriptions_raw(
            "机场A=https://example.com/sub?token=abc,https://example.com/b",
        );
        assert_eq!(subs.len(), 2);
        assert_eq!(subs[0].name, "机场A");
        assert_eq!(subs[1].url, "https://example.com/b");
        assert!(subs.iter().all(|item| item.enabled));
    }

    #[test]
    fn resolves_routes_for_fetch_history() {
        assert_eq!(resolve_proxy_route("https://arxiv.org/abs/1511.02992").0, "search-us");
        assert_eq!(resolve_proxy_route("https://pubmed.ncbi.nlm.nih.gov/38572751/").0, "search-us");
        assert_eq!(resolve_proxy_route("https://www.baidu.com/s?wd=x").0, "DIRECT");
        assert_eq!(resolve_proxy_route("https://example.org/").0, "search-default");
    }

    #[test]
    fn generates_config_with_groups_and_controller() {
        let subs = vec![ProxySubscription {
            name: "sub1".to_string(),
            url: "https://example.com/sub".to_string(),
            enabled: true,
        }];
        let yaml = proxy_core_config(&subs, 29484, 29485).unwrap();
        assert!(yaml.contains("mixed-port: 29484"));
        assert!(yaml.contains("external-controller: 127.0.0.1:29485"));
        assert!(yaml.contains("duckduckgo.com"));
        assert!(yaml.contains("MATCH,search-default"));
    }
}
