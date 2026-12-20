use crate::runtime_settings::{RuntimeSettings, SettingsStore};
use std::net::IpAddr;
use tokio::net::lookup_host;
use url::Url;

fn domain_matches(host: &str, rule: &str) -> bool {
    let domain = rule
        .trim()
        .trim_start_matches('.')
        .trim_end_matches('.')
        .to_lowercase();
    !domain.is_empty() && (host == domain || host.ends_with(&format!(".{}", domain)))
}

pub fn validate_public_url_sync(url: &str, settings: &RuntimeSettings) -> Result<(), String> {
    let parsed = Url::parse(url)
        .map_err(|_| "Only absolute http:// and https:// URLs are allowed".to_string())?;
    if !matches!(parsed.scheme(), "http" | "https") || parsed.host_str().is_none() {
        return Err("Only absolute http:// and https:// URLs are allowed".to_string());
    }
    if !parsed.username().is_empty() || parsed.password().is_some() {
        return Err("URLs with embedded credentials are not allowed".to_string());
    }
    let host = parsed
        .host_str()
        .unwrap_or("")
        .trim_end_matches('.')
        .to_lowercase();
    if settings
        .deny_domains
        .iter()
        .any(|rule| domain_matches(&host, rule))
    {
        return Err("Target domain is blocked".to_string());
    }
    if !settings.allow_domains.is_empty()
        && !settings
            .allow_domains
            .iter()
            .any(|rule| domain_matches(&host, rule))
    {
        return Err("Target domain is not allowlisted".to_string());
    }
    if host == "localhost"
        || host.ends_with(".localhost")
        || host.ends_with(".local")
        || host.ends_with(".internal")
    {
        return Err("Local and internal hosts are not allowed".to_string());
    }
    if let Ok(address) = host.parse::<IpAddr>() {
        if !is_public_ip(address) {
            return Err("Private, loopback, and reserved IP addresses are not allowed".to_string());
        }
        return Ok(());
    }
    Ok(())
}

fn is_public_ip(address: IpAddr) -> bool {
    match address {
        IpAddr::V4(v4) => {
            let octets = v4.octets();
            !(v4.is_loopback()
                || v4.is_private()
                || v4.is_link_local()
                || v4.is_broadcast()
                || v4.is_documentation()
                || v4.is_unspecified()
                || v4.is_multicast()
                || octets[0] == 0
                || (octets[0] == 100 && (64..=127).contains(&octets[1]))
                || (octets[0] == 198 && (octets[1] == 18 || octets[1] == 19))
                || (octets[0] == 192 && octets[1] == 88 && octets[2] == 99)
                || (octets[0] == 192
                    && octets[1] == 0
                    && octets[2] == 0
                    && octets[3] != 9
                    && octets[3] != 10)
                || octets[0] >= 240)
        }
        IpAddr::V6(v6) => {
            if v6.is_loopback()
                || v6.is_unspecified()
                || v6.is_unique_local()
                || v6.is_unicast_link_local()
                || v6.is_multicast()
            {
                return false;
            }
            if let Some(v4) = v6.to_ipv4_mapped().or_else(|| v6.to_ipv4()) {
                return is_public_ip(IpAddr::V4(v4));
            }
            true
        }
    }
}

pub async fn validate_public_url(url: &str, store: &SettingsStore) -> Result<(), String> {
    let settings = store.snapshot();
    validate_public_url_sync(url, &settings)?;
    let parsed = Url::parse(url)
        .map_err(|_| "Only absolute http:// and https:// URLs are allowed".to_string())?;
    let host = parsed.host_str().unwrap_or("").to_string();
    let port = parsed.port_or_known_default().unwrap_or(443);
    let addresses = lookup_host((host.as_str(), port))
        .await
        .map_err(|_| "Could not resolve the target host".to_string())?;
    let mut any = false;
    for address in addresses {
        any = true;
        if !is_public_ip(address.ip()) {
            return Err("Private, loopback, and reserved IP addresses are not allowed".to_string());
        }
    }
    if !any {
        return Err("Could not resolve the target host".to_string());
    }
    Ok(())
}
