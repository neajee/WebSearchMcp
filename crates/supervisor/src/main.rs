//! All-in-one process supervisor for RustXNG, resident Obscura services and the MCP server.

use chrono::{SecondsFormat, Utc};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::env;
use std::fs;
use std::io::{Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::{Duration, Instant};

static STOP_REQUESTED: AtomicBool = AtomicBool::new(false);

extern "C" fn handle_signal(_: libc::c_int) {
    STOP_REQUESTED.store(true, Ordering::SeqCst);
}

fn env_value(name: &str, default: &str) -> String {
    env::var(name).unwrap_or_else(|_| default.to_string())
}

fn env_u16(name: &str, default: u16) -> u16 {
    env_value(name, &default.to_string())
        .parse()
        .unwrap_or(default)
}

fn env_usize(name: &str, default: usize) -> usize {
    env_value(name, &default.to_string())
        .parse()
        .unwrap_or(default)
}

fn now_iso() -> String {
    Utc::now().to_rfc3339_opts(SecondsFormat::Millis, true)
}

fn atomic_json(path: &Path, value: &Value) {
    if let Some(parent) = path.parent() {
        let _ = fs::create_dir_all(parent);
    }
    let temporary = path.with_extension("tmp");
    let _ = fs::write(
        &temporary,
        serde_json::to_string_pretty(value).unwrap_or_default(),
    );
    let _ = fs::rename(&temporary, path);
}

fn set_engine_status(path: &Path, status: &str, error: Option<&str>) {
    atomic_json(
        path,
        &json!({
            "status": status,
            "updated_at": now_iso(),
            "error": error,
        }),
    );
}

fn set_proxy_core_status(path: &Path, status: &str, error: Option<&str>) {
    atomic_json(
        path,
        &json!({
            "status": status,
            "updated_at": now_iso(),
            "error": error,
        }),
    );
}

fn read_overrides(path: &Path) -> BTreeMap<String, bool> {
    let mut result = BTreeMap::new();
    let Ok(text) = fs::read_to_string(path) else {
        return result;
    };
    let Ok(value) = serde_json::from_str::<Value>(&text) else {
        return result;
    };
    if let Some(engines) = value.get("engines").and_then(Value::as_object) {
        for (name, enabled) in engines {
            if let Some(enabled) = enabled.as_bool() {
                result.insert(name.clone(), enabled);
            }
        }
    }
    result
}

fn write_rustxng_config(base: &Path, generated: &Path, overrides: &BTreeMap<String, bool>) {
    let content = fs::read_to_string(base).unwrap_or_default();
    let mut document: serde_yaml::Value = serde_yaml::from_str(&content)
        .unwrap_or_else(|_| serde_yaml::Value::Mapping(serde_yaml::Mapping::new()));
    if !overrides.is_empty() {
        let root = document
            .as_mapping_mut()
            .expect("rustxng base config must be a mapping");
        let engines_key = serde_yaml::Value::String("engines".to_string());
        if !root.contains_key(&engines_key) {
            root.insert(engines_key.clone(), serde_yaml::Value::Sequence(Vec::new()));
        }
        let engines = root
            .get_mut(&engines_key)
            .and_then(serde_yaml::Value::as_sequence_mut)
            .expect("rustxng engines config must be a sequence");
        for (name, enabled) in overrides {
            let disabled = !*enabled;
            let existing = engines.iter_mut().find(|entry| {
                entry
                    .get("name")
                    .and_then(serde_yaml::Value::as_str)
                    .map(|value| value == name)
                    .unwrap_or(false)
            });
            if let Some(entry) = existing {
                if let Some(mapping) = entry.as_mapping_mut() {
                    mapping.insert(
                        serde_yaml::Value::String("disabled".to_string()),
                        serde_yaml::Value::Bool(disabled),
                    );
                }
            } else {
                let mut entry = serde_yaml::Mapping::new();
                entry.insert(
                    serde_yaml::Value::String("name".to_string()),
                    serde_yaml::Value::String(name.clone()),
                );
                entry.insert(
                    serde_yaml::Value::String("disabled".to_string()),
                    serde_yaml::Value::Bool(disabled),
                );
                engines.push(serde_yaml::Value::Mapping(entry));
            }
        }
    }
    if let Some(parent) = generated.parent() {
        let _ = fs::create_dir_all(parent);
    }
    let output = serde_yaml::to_string(&document).unwrap_or(content);
    let _ = fs::write(generated, output);
}

fn prepare_rustxng_config(base: &Path, generated: &Path, overrides_path: &Path) {
    let overrides = read_overrides(overrides_path);
    write_rustxng_config(base, generated, &overrides);
}

fn write_overrides(path: &Path, overrides: &BTreeMap<String, bool>) {
    atomic_json(path, &json!({"engines": overrides}));
}

fn known_engine_states(port: u16) -> Option<BTreeMap<String, bool>> {
    let config = http_get_json(port, "/config")?;
    let states = config
        .get("engines")
        .and_then(Value::as_array)?
        .iter()
        .filter_map(|engine| {
            let name = engine.get("name").and_then(Value::as_str)?;
            let enabled = engine
                .get("enabled")
                .and_then(Value::as_bool)
                .unwrap_or(true);
            Some((name.to_string(), enabled))
        })
        .collect();
    Some(states)
}

fn obscura_proxies() -> Vec<String> {
    let configured: Vec<String> = env::var("OBSCURA_PROXY")
        .unwrap_or_default()
        .split(',')
        .map(str::trim)
        .filter(|item| !item.is_empty())
        .map(str::to_string)
        .collect();
    if !configured.is_empty() {
        return configured;
    }
    let outbound = env_value("OUTBOUND_PROXY", "");
    if !outbound.is_empty() {
        return vec![outbound];
    }
    if let Some(first) = env::var("FETCH_PROXIES")
        .unwrap_or_default()
        .split(',')
        .map(str::trim)
        .find(|item| !item.is_empty())
    {
        if let Ok(url) = url::Url::parse(first) {
            if let Some(host) = url.host_str() {
                let host_part = if host.contains(':') && !host.starts_with('[') {
                    format!("[{}]", host)
                } else {
                    host.to_string()
                };
                return vec![format!("http://{}:7890", host_part)];
            }
        }
        return vec![first.to_string()];
    }
    vec!["http://host.docker.internal:7890".to_string()]
}

fn wait_port(port: u16, timeout: Duration) -> bool {
    let deadline = Instant::now() + timeout;
    let address: SocketAddr = format!("127.0.0.1:{}", port).parse().unwrap();
    while Instant::now() < deadline {
        if TcpStream::connect_timeout(&address, Duration::from_millis(300)).is_ok() {
            return true;
        }
        thread::sleep(Duration::from_millis(100));
    }
    false
}

struct Service {
    child: Option<Child>,
}

impl Service {
    fn spawn(
        name: &str,
        command: Vec<String>,
        envs: Vec<(String, String)>,
        cwd: Option<PathBuf>,
    ) -> Self {
        let mut builder = Command::new(&command[0]);
        builder.args(&command[1..]);
        builder.stdin(Stdio::null());
        builder.stdout(Stdio::inherit());
        builder.stderr(Stdio::inherit());
        for (key, value) in envs {
            builder.env(key, value);
        }
        if let Some(cwd) = cwd {
            builder.current_dir(cwd);
        }
        match builder.spawn() {
            Ok(child) => Self { child: Some(child) },
            Err(error) => {
                eprintln!("[supervisor] failed to start {}: {}", name, error);
                Self { child: None }
            }
        }
    }

    fn stop(&mut self) {
        if let Some(mut child) = self.child.take() {
            let pid = child.id() as i32;
            unsafe {
                libc::kill(pid, libc::SIGTERM);
            }
            let deadline = Instant::now() + Duration::from_secs(8);
            loop {
                match child.try_wait() {
                    Ok(Some(_)) => break,
                    Ok(None) if Instant::now() < deadline => {
                        thread::sleep(Duration::from_millis(100))
                    }
                    _ => {
                        let _ = child.kill();
                        let _ = child.wait();
                        break;
                    }
                }
            }
        }
    }

    fn exited(&mut self) -> bool {
        match self.child.as_mut() {
            Some(child) => matches!(child.try_wait(), Ok(Some(_)) | Err(_)),
            None => true,
        }
    }
}

fn http_get_json(port: u16, path: &str) -> Option<Value> {
    let address: SocketAddr = format!("127.0.0.1:{}", port).parse().ok()?;
    let mut stream = TcpStream::connect_timeout(&address, Duration::from_secs(1)).ok()?;
    stream.set_read_timeout(Some(Duration::from_secs(2))).ok()?;
    let request = format!(
        "GET {} HTTP/1.0\r\nHost: 127.0.0.1\r\nConnection: close\r\n\r\n",
        path
    );
    stream.write_all(request.as_bytes()).ok()?;
    let mut response = String::new();
    stream.read_to_string(&mut response).ok()?;
    let body = response.split("\r\n\r\n").nth(1)?;
    serde_json::from_str(body).ok()
}

fn wait_for_engines(port: u16, overrides_path: &Path, timeout: Duration) -> bool {
    let deadline = Instant::now() + timeout;
    let overrides = read_overrides(overrides_path);
    while Instant::now() < deadline {
        if let Some(config) = http_get_json(port, "/config") {
            let live: BTreeMap<String, bool> = config
                .get("engines")
                .and_then(Value::as_array)
                .map(|items| {
                    items
                        .iter()
                        .filter_map(|item| {
                            let name = item.get("name").and_then(Value::as_str)?;
                            let enabled = item.get("enabled").and_then(Value::as_bool)?;
                            Some((name.to_string(), enabled))
                        })
                        .collect()
                })
                .unwrap_or_default();
            if overrides
                .iter()
                .all(|(name, enabled)| live.get(name).copied().unwrap_or(false) == *enabled)
            {
                return true;
            }
        }
        thread::sleep(Duration::from_millis(300));
    }
    false
}

fn main() {
    unsafe {
        libc::signal(libc::SIGTERM, handle_signal as *const () as usize);
        libc::signal(libc::SIGINT, handle_signal as *const () as usize);
    }
    let rustxng_bin = env_value("RUSTXNG_BIN", "/opt/rustxng/rustxng");
    let rustxng_port = env_u16("RUSTXNG_PORT", 29483);
    let rustxng_fetch_port_base = env_u16("RUSTXNG_FETCH_PORT_BASE", 29486);
    let rustxng_fetch_instances = env_usize("RUSTXNG_FETCH_INSTANCES", 5).clamp(1, 8);
    let rustxng_research_port = env_u16("RUSTXNG_RESEARCH_PORT", 29491);
    let obscura_bin = env_value("OBSCURA_BIN", "/opt/obscura/obscura");
    let obscura_port = env_u16("OBSCURA_MCP_PORT", 3000);
    let render_base = env_u16("OBSCURA_RENDER_PORT_BASE", 3100);
    let render_workers = env_usize("RENDER_CONCURRENCY", 20).clamp(1, 20);
    let render_nav_ms = env_usize("RENDER_TIMEOUT_MS", 8_000).max(500) as u64;
    let base_config = PathBuf::from(env_value(
        "RUSTXNG_BASE_CONFIG",
        "/opt/rustxng-settings.yml",
    ));
    let generated_config = PathBuf::from(env_value(
        "RUSTXNG_GENERATED_CONFIG",
        "/data/mcp/rustxng-settings.yml",
    ));
    let overrides_path = PathBuf::from(env_value(
        "SEARXNG_ENGINE_OVERRIDES",
        "/data/mcp/searxng-engine-overrides.json",
    ));
    let restart_request = PathBuf::from(env_value(
        "SEARXNG_RESTART_REQUEST",
        "/data/mcp/searxng-restart.request",
    ));
    let engine_status = PathBuf::from(env_value(
        "SEARXNG_ENGINE_STATUS",
        "/data/mcp/searxng-engine-status.json",
    ));
    let mcp_bin = env::var("WEBSEARCH_MCP_BIN").unwrap_or_else(|_| {
        env::current_exe()
            .ok()
            .and_then(|path| path.parent().map(|parent| parent.join("websearch-mcp")))
            .map(|path| path.to_string_lossy().to_string())
            .unwrap_or_else(|| "/opt/websearch/websearch-mcp".to_string())
    });

    let proxy_core_port = env_u16("PROXY_CORE_PORT", websearch_core::proxy::DEFAULT_PROXY_CORE_PORT);
    let proxy_core_api_port = env_u16(
        "PROXY_CORE_API_PORT",
        websearch_core::proxy::DEFAULT_PROXY_CORE_API_PORT,
    );
    let proxy_core_data_dir = websearch_core::proxy::data_dir_from_env();
    let proxy_subscriptions = websearch_core::proxy::load_subscriptions(&proxy_core_data_dir);
    if !proxy_subscriptions.is_empty()
        && !websearch_core::proxy::subscriptions_path(&proxy_core_data_dir).exists()
    {
        let _ = websearch_core::proxy::save_subscriptions(&proxy_core_data_dir, &proxy_subscriptions);
    }
    let proxy_core_active = proxy_subscriptions.iter().any(|item| item.enabled);
    let proxy_core_status = websearch_core::proxy::status_path(&proxy_core_data_dir);
    let mut proxy_core_service: Option<Service> = None;
    let mut proxy_core_command: Option<Vec<String>> = None;
    if proxy_core_active {
        let core_bin = env_value("PROXY_CORE_BIN", "/opt/meow/meow");
        let core_config = websearch_core::proxy::core_config_path(&proxy_core_data_dir);
        if let Err(error) = websearch_core::proxy::write_proxy_core_config(
            &proxy_core_data_dir,
            proxy_core_port,
            proxy_core_api_port,
        ) {
            set_proxy_core_status(&proxy_core_status, "error", Some(&error));
            eprintln!("[supervisor] failed to write proxy core config: {}", error);
            std::process::exit(1);
        }
        let command = vec![
            core_bin,
            "-d".to_string(),
            proxy_core_data_dir.to_string_lossy().to_string(),
            "-f".to_string(),
            core_config.to_string_lossy().to_string(),
        ];
        let service = Service::spawn("proxy-core", command.clone(), Vec::new(), None);
        if !wait_port(proxy_core_port, Duration::from_secs(25)) {
            set_proxy_core_status(
                &proxy_core_status,
                "error",
                Some("proxy core failed to listen"),
            );
            eprintln!("[supervisor] proxy-core failed to listen on port {}; refusing direct egress", proxy_core_port);
            std::process::exit(1);
        }
        set_proxy_core_status(&proxy_core_status, "applied", None);
        proxy_core_service = Some(service);
        proxy_core_command = Some(command);
    }
    let outbound_proxy = if proxy_core_active {
        format!("http://127.0.0.1:{}", proxy_core_port)
    } else {
        env_value("OUTBOUND_PROXY", "")
    };
    let mut rustxng_env: Vec<(String, String)> = Vec::new();
    if !outbound_proxy.is_empty() {
        for key in ["HTTP_PROXY", "HTTPS_PROXY", "http_proxy", "https_proxy"] {
            rustxng_env.push((key.to_string(), outbound_proxy.clone()));
        }
    }
    rustxng_env.push((
        "NO_PROXY".to_string(),
        "localhost,127.0.0.1,host.docker.internal".to_string(),
    ));
    rustxng_env.push((
        "no_proxy".to_string(),
        "localhost,127.0.0.1,host.docker.internal".to_string(),
    ));
    // RustXNG page reads refuse to run with configured proxies because SSRF
    // destination validation requires direct connections. Dedicated direct
    // instances handle read_page, scrape_page and research.
    let direct_rustxng_env: Vec<(String, String)> = [
        ("HTTP_PROXY", ""),
        ("HTTPS_PROXY", ""),
        ("ALL_PROXY", ""),
        ("http_proxy", ""),
        ("https_proxy", ""),
        ("all_proxy", ""),
        ("NO_PROXY", "localhost,127.0.0.1,host.docker.internal"),
        ("no_proxy", "localhost,127.0.0.1,host.docker.internal"),
    ]
    .iter()
    .map(|(key, value)| (key.to_string(), value.to_string()))
    .collect();

    let rustxng_command = || -> Vec<String> {
        vec![
            rustxng_bin.clone(),
            "--config".to_string(),
            generated_config.to_string_lossy().to_string(),
            "--bind".to_string(),
            "127.0.0.1".to_string(),
            "--port".to_string(),
            rustxng_port.to_string(),
        ]
    };
    // Bootstrap with base settings first so stale overrides from older engines can be
    // validated against the engine set RustXNG actually provides.
    write_rustxng_config(&base_config, &generated_config, &BTreeMap::new());
    let mut rustxng = Service::spawn("rustxng", rustxng_command(), rustxng_env.clone(), None);
    if wait_port(rustxng_port, Duration::from_secs(8)) {
        if let Some(live_states) = known_engine_states(rustxng_port) {
            let catalog = websearch_core::engine_catalog::bundled_engines();
            let mut defaults: BTreeMap<String, bool> = catalog
                .iter()
                .map(|engine| (engine.name.clone(), !engine.disabled))
                .collect();
            // Live states reflect the base config (including deploy/settings.yml).
            defaults.extend(live_states);
            let current = read_overrides(&overrides_path);
            let filtered: BTreeMap<String, bool> = current
                .iter()
                .filter(|(name, enabled)| {
                    defaults
                        .get(*name)
                        .map(|default_enabled| default_enabled != *enabled)
                        .unwrap_or(false)
                })
                .map(|(name, enabled)| (name.clone(), *enabled))
                .collect();
            if filtered != current {
                write_overrides(&overrides_path, &filtered);
            }
            if !filtered.is_empty() {
                rustxng.stop();
                write_rustxng_config(&base_config, &generated_config, &filtered);
                rustxng = Service::spawn("rustxng", rustxng_command(), rustxng_env.clone(), None);
                let _ = wait_port(rustxng_port, Duration::from_secs(8));
                let _ = wait_for_engines(rustxng_port, &overrides_path, Duration::from_secs(15));
            }
        }
    }

    let direct_rustxng_command = |port: u16| -> Vec<String> {
        vec![
            rustxng_bin.clone(),
            "--config".to_string(),
            generated_config.to_string_lossy().to_string(),
            "--bind".to_string(),
            "127.0.0.1".to_string(),
            "--port".to_string(),
            port.to_string(),
        ]
    };
    let fetch_ports: Vec<u16> = (0..rustxng_fetch_instances)
        .map(|index| rustxng_fetch_port_base.saturating_add(index as u16))
        .collect();
    let mut rustxng_fetch: Vec<(u16, Service)> = Vec::new();
    for port in &fetch_ports {
        let service = Service::spawn(
            &format!("rustxng-fetch-{}", port),
            direct_rustxng_command(*port),
            direct_rustxng_env.clone(),
            None,
        );
        rustxng_fetch.push((*port, service));
    }
    let mut rustxng_research = Service::spawn(
        "rustxng-research",
        direct_rustxng_command(rustxng_research_port),
        direct_rustxng_env.clone(),
        None,
    );
    for port in fetch_ports
        .iter()
        .copied()
        .chain(std::iter::once(rustxng_research_port))
    {
        let _ = wait_port(port, Duration::from_secs(8));
    }

    let proxies = if proxy_core_active {
        vec![outbound_proxy.clone()]
    } else {
        obscura_proxies()
    };
    let obscura_env = |extra_nav: Option<u64>| -> Vec<(String, String)> {
        let mut values: Vec<(String, String)> = Vec::new();
        let keys_to_remove = [
            "HTTP_PROXY",
            "HTTPS_PROXY",
            "ALL_PROXY",
            "http_proxy",
            "https_proxy",
            "all_proxy",
            "OBSCURA_PROXY",
            "OBSCURA_ALLOW_PRIVATE_NETWORK",
        ];
        for (key, value) in env::vars() {
            if keys_to_remove.contains(&key.as_str()) {
                continue;
            }
            values.push((key, value));
        }
        if let Some(nav) = extra_nav {
            values.push(("OBSCURA_NAV_TIMEOUT_MS".to_string(), nav.to_string()));
            values.push(("OBSCURA_SCRIPT_DEADLINE_MS".to_string(), nav.to_string()));
            values.push(("OBSCURA_FETCH_TIMEOUT_MS".to_string(), nav.to_string()));
        }
        values
    };
    let obscura_command = |port: u16, proxy: &str| -> Vec<String> {
        vec![
            obscura_bin.clone(),
            "--stealth".to_string(),
            "--proxy".to_string(),
            proxy.to_string(),
            "mcp".to_string(),
            "--http".to_string(),
            "--host".to_string(),
            "127.0.0.1".to_string(),
            "--port".to_string(),
            port.to_string(),
        ]
    };

    let mut browser = Service::spawn(
        "obscura-browser",
        obscura_command(obscura_port, &proxies[0]),
        obscura_env(None),
        None,
    );
    let mut renderers: Vec<(u16, String, Service)> = Vec::new();
    for index in 0..render_workers {
        let port = render_base + index as u16;
        let proxy = proxies[index % proxies.len()].clone();
        let service = Service::spawn(
            &format!("obscura-render-{}", index),
            obscura_command(port, &proxy),
            obscura_env(Some(render_nav_ms)),
            None,
        );
        renderers.push((port, proxy, service));
    }
    for port in [rustxng_port, obscura_port]
        .into_iter()
        .chain(renderers.iter().map(|(port, _, _)| *port))
    {
        let _ = wait_port(port, Duration::from_secs(8));
    }

    let render_urls: Vec<String> = renderers
        .iter()
        .map(|(port, _, _)| format!("http://127.0.0.1:{}/mcp", port))
        .collect();
    let render_proxies: Vec<String> = renderers
        .iter()
        .map(|(_, proxy, _)| proxy.clone())
        .collect();
    let mut mcp_env: Vec<(String, String)> = env::vars().collect();
    mcp_env.push((
        "RUSTXNG_URL".to_string(),
        format!("http://127.0.0.1:{}", rustxng_port),
    ));
    mcp_env.push((
        "RUSTXNG_FETCH_URLS".to_string(),
        fetch_ports
            .iter()
            .map(|port| format!("http://127.0.0.1:{}", port))
            .collect::<Vec<_>>()
            .join(","),
    ));
    mcp_env.push((
        "RUSTXNG_RESEARCH_URL".to_string(),
        format!("http://127.0.0.1:{}", rustxng_research_port),
    ));
    mcp_env.push((
        "OBSCURA_MCP_URL".to_string(),
        format!("http://127.0.0.1:{}/mcp", obscura_port),
    ));
    mcp_env.push(("OBSCURA_RENDER_URLS".to_string(), render_urls.join(",")));
    mcp_env.push((
        "OBSCURA_RENDER_PROXIES".to_string(),
        render_proxies.join(","),
    ));
    if env::var("SEARCH_CACHE_DB").is_err() {
        mcp_env.push((
            "SEARCH_CACHE_DB".to_string(),
            "/data/mcp/search.sqlite3".to_string(),
        ));
    }
    if proxy_core_active {
        for key in ["OUTBOUND_PROXY", "FETCH_PROXIES", "OBSCURA_PROXY"] {
            mcp_env.push((key.to_string(), outbound_proxy.clone()));
        }
    }
    let mut mcp = Service::spawn("websearch-mcp", vec![mcp_bin], mcp_env, None);
    set_engine_status(&engine_status, "applied", None);

    while !STOP_REQUESTED.load(Ordering::SeqCst) {
        if proxy_core_active
            && websearch_core::proxy::reload_request_path(&proxy_core_data_dir).exists()
        {
            let _ = fs::remove_file(websearch_core::proxy::reload_request_path(&proxy_core_data_dir));
            set_proxy_core_status(&proxy_core_status, "reloading", None);
            match websearch_core::proxy::write_proxy_core_config(
                &proxy_core_data_dir,
                proxy_core_port,
                proxy_core_api_port,
            ) {
                Ok(()) => {
                    if let Some(service) = proxy_core_service.as_mut() {
                        service.stop();
                    }
                    if let Some(command) = proxy_core_command.as_ref() {
                        let service = Service::spawn("proxy-core", command.clone(), Vec::new(), None);
                        if wait_port(proxy_core_port, Duration::from_secs(20)) {
                            set_proxy_core_status(&proxy_core_status, "applied", None);
                        } else {
                            set_proxy_core_status(
                                &proxy_core_status,
                                "error",
                                Some("proxy core did not restart in time"),
                            );
                        }
                        proxy_core_service = Some(service);
                    }
                }
                Err(error) => {
                    set_proxy_core_status(&proxy_core_status, "error", Some(&error));
                    eprintln!("[supervisor] proxy core reload failed: {}", error);
                }
            }
        }
        if let (Some(service), Some(command)) =
            (proxy_core_service.as_mut(), proxy_core_command.as_ref())
        {
            if service.exited() {
                eprintln!("[supervisor] proxy-core exited; restarting");
                *service = Service::spawn("proxy-core", command.clone(), Vec::new(), None);
                let _ = wait_port(proxy_core_port, Duration::from_secs(10));
            }
        }
        if rustxng.exited() {
            eprintln!("[supervisor] rustxng exited; restarting");
            rustxng = Service::spawn("rustxng", rustxng_command(), rustxng_env.clone(), None);
        }
        for (port, service) in rustxng_fetch.iter_mut() {
            if service.exited() {
                eprintln!(
                    "[supervisor] rustxng fetch instance on port {} exited; restarting",
                    port
                );
                *service = Service::spawn(
                    &format!("rustxng-fetch-{}", port),
                    direct_rustxng_command(*port),
                    direct_rustxng_env.clone(),
                    None,
                );
            }
        }
        if rustxng_research.exited() {
            eprintln!("[supervisor] rustxng research instance exited; restarting");
            rustxng_research = Service::spawn(
                "rustxng-research",
                direct_rustxng_command(rustxng_research_port),
                direct_rustxng_env.clone(),
                None,
            );
        }
        if browser.exited() {
            eprintln!("[supervisor] obscura browser exited; restarting");
            browser = Service::spawn(
                "obscura-browser",
                obscura_command(obscura_port, &proxies[0]),
                obscura_env(None),
                None,
            );
        }
        for (index, (port, proxy, service)) in renderers.iter_mut().enumerate() {
            if service.exited() {
                eprintln!(
                    "[supervisor] obscura renderer on port {} exited; restarting",
                    port
                );
                *service = Service::spawn(
                    &format!("obscura-render-{}", index),
                    obscura_command(*port, proxy),
                    obscura_env(Some(render_nav_ms)),
                    None,
                );
            }
        }
        if mcp.exited() {
            eprintln!("[supervisor] websearch-mcp exited; stopping");
            break;
        }
        if restart_request.exists() {
            let _ = fs::remove_file(&restart_request);
            set_engine_status(&engine_status, "restarting", None);
            rustxng.stop();
            for (_, service) in rustxng_fetch.iter_mut() {
                service.stop();
            }
            rustxng_research.stop();
            prepare_rustxng_config(&base_config, &generated_config, &overrides_path);
            rustxng = Service::spawn("rustxng", rustxng_command(), rustxng_env.clone(), None);
            if wait_for_engines(rustxng_port, &overrides_path, Duration::from_secs(45)) {
                set_engine_status(&engine_status, "applied", None);
            } else {
                set_engine_status(
                    &engine_status,
                    "error",
                    Some("RustXNG did not apply the engine configuration in time"),
                );
            }
            for (port, service) in rustxng_fetch.iter_mut() {
                *service = Service::spawn(
                    &format!("rustxng-fetch-{}", port),
                    direct_rustxng_command(*port),
                    direct_rustxng_env.clone(),
                    None,
                );
                let _ = wait_port(*port, Duration::from_secs(8));
            }
            rustxng_research = Service::spawn(
                "rustxng-research",
                direct_rustxng_command(rustxng_research_port),
                direct_rustxng_env.clone(),
                None,
            );
            let _ = wait_port(rustxng_research_port, Duration::from_secs(8));
        }
        thread::sleep(Duration::from_millis(500));
    }

    mcp.stop();
    rustxng.stop();
    for (_, service) in rustxng_fetch.iter_mut() {
        service.stop();
    }
    rustxng_research.stop();
    browser.stop();
    if let Some(mut service) = proxy_core_service.take() {
        service.stop();
    }
    for (_, _, service) in &mut renderers {
        service.stop();
    }
}

