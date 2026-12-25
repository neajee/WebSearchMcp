//! Build-time downloader for verified upstream runtime binaries (Obscura, RustXNG, meow).

use futures::StreamExt;
use sha2::{Digest, Sha256};
use std::env;
use std::fs;
use std::io::Write;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

#[derive(Clone, Debug)]
struct Options {
    tool: String,
    version: String,
    arch: String,
    output: PathBuf,
    proxy: String,
    base_url: String,
    sha256: String,
    connections: usize,
}

fn parse_args() -> Result<Options, String> {
    let mut args = env::args().skip(1);
    let mut options = Options {
        tool: String::new(),
        version: String::new(),
        arch: String::new(),
        output: PathBuf::new(),
        proxy: env::var("BINARY_DOWNLOAD_PROXY").unwrap_or_default(),
        base_url: String::new(),
        sha256: String::new(),
        connections: 16,
    };
    while let Some(arg) = args.next() {
        let mut value = || {
            args.next()
                .ok_or_else(|| format!("missing value for {arg}"))
        };
        match arg.as_str() {
            "--tool" => options.tool = value()?,
            "--version" => options.version = value()?,
            "--arch" => options.arch = value()?,
            "--output" => options.output = PathBuf::from(value()?),
            "--proxy" => options.proxy = value()?,
            "--base-url" => options.base_url = value()?,
            "--sha256" => options.sha256 = value()?,
            "--connections" => {
                options.connections = value()?
                    .parse()
                    .map_err(|_| "invalid --connections".to_string())?
            }
            other => return Err(format!("unknown argument: {other}")),
        }
    }
    if options.tool.is_empty()
        || options.version.is_empty()
        || options.output.as_os_str().is_empty()
    {
        return Err("usage: websearch-fetch-binary --tool <obscura|rustxng> --version <v> --arch <arch> --output <path> [--proxy <url>] [--base-url <url>] [--sha256 <hash>]".to_string());
    }
    if options.arch.is_empty() {
        options.arch = env::consts::ARCH.to_string();
    }
    Ok(options)
}

fn normalize_arch(raw: &str) -> Result<&'static str, String> {
    match raw.trim().to_lowercase().as_str() {
        "amd64" | "x86_64" => Ok("x86_64"),
        "arm64" | "aarch64" => Ok("aarch64"),
        other => Err(format!("unsupported architecture: {other}")),
    }
}

fn expected_checksum(
    tool: &str,
    version: &str,
    arch: &str,
    explicit: &str,
) -> Result<String, String> {
    if !explicit.trim().is_empty() {
        return Ok(explicit.trim().to_string());
    }
    let value = match (tool, version, arch) {
        ("obscura", "0.2.9", "x86_64") => {
            "4404ed0ca6f96152a1f57aae2dc3dd41e138da16ac5182d03cdec97a2de28d2f"
        }
        ("obscura", "0.2.9", "aarch64") => {
            "9095f97a6d6c6dfed88a95bc8ee2eb91d2a7d002dbe9f25d64d511a7cc7657ea"
        }
        ("rustxng", "0.70.1", "x86_64") => {
            "7dce2d4b8e29e49da8700a86bd9cbde2df958de442534febc6086e2cbf0ecf60"
        }
        ("rustxng", "0.70.1", "aarch64") => {
            "cc3fb2d86bd77e1ae4a9418ef15cd94c75ff073556ed6eff2bc2bf032560da6e"
        }
        ("rustxng", "1.4.1", "x86_64") => {
            "81ad699eb10ce5c18e48fd22e035b67cc822e42cbfc6d2797d7d1af271d7f13e"
        }
        ("rustxng", "1.4.1", "aarch64") => {
            "02b0ff2d680d6be9ebf836608f79a6531fddf2353d9d8f8c30d2e5f9547afeff"
        }
        ("meow", "0.33.0", "x86_64") => {
            "53dc10d4e31eec3e1e3fe47c12c4c8e251e182d7b8d2addc809cc9506c961639"
        }
        ("meow", "0.33.3", "x86_64") => {
            "bbe45f351c6bef15d1c6314c45f811fbeaeb0c78864e706072dac9bbf3e65351"
        }
        ("meow", "0.33.3", "aarch64") => {
            "7f995d22d2c938ed85a719851d4a8b8416851bd405902fe5c6af535191edc10a"
        }
        _ => {
            return Err(format!(
                "no checksum configured for {tool} {version} on {arch}; pass --sha256"
            ))
        }
    };
    Ok(value.to_string())
}

fn download_url(options: &Options, arch: &str) -> String {
    match options.tool.as_str() {
        "obscura" => {
            let base = if options.base_url.is_empty() {
                "https://github.com/h4ckf0r0day/obscura/releases/download"
            } else {
                options.base_url.trim_end_matches('/')
            };
            format!(
                "{base}/v{}/obscura-{arch}-linux-stealth.tar.gz",
                options.version
            )
        }
        "rustxng" => {
            let base = if options.base_url.is_empty() {
                "https://github.com/RustXNG/RustXNG/releases/download"
            } else {
                options.base_url.trim_end_matches('/')
            };
            format!(
                "{base}/v{}/rustxng-v{}-{arch}-unknown-linux-gnu",
                options.version, options.version
            )
        }
        "meow" => {
            let base = if options.base_url.is_empty() {
                "https://github.com/meow-rs/meow-rs/releases/download"
            } else {
                options.base_url.trim_end_matches('/')
            };
            format!(
                "{base}/v{}/meow-v{}-{arch}-unknown-linux-gnu.tar.gz",
                options.version, options.version
            )
        }
        other => format!("unsupported tool: {other}"),
    }
}

fn build_client(proxy: &str, timeout_secs: u64) -> Result<reqwest::Client, String> {
    let mut builder = reqwest::Client::builder().timeout(Duration::from_secs(timeout_secs));
    if !proxy.is_empty() {
        builder = builder.proxy(reqwest::Proxy::all(proxy).map_err(|e| e.to_string())?);
    }
    builder.build().map_err(|e| e.to_string())
}

async fn probe_range(client: &reqwest::Client, url: &str) -> (bool, Option<u64>) {
    let Ok(response) = client
        .get(url)
        .header(reqwest::header::RANGE, "bytes=0-0")
        .timeout(Duration::from_secs(30))
        .send()
        .await
    else {
        return (false, None);
    };
    if response.status().as_u16() == 206 {
        if let Some(range) = response.headers().get(reqwest::header::CONTENT_RANGE) {
            if let Some(total) = range
                .to_str()
                .ok()
                .and_then(|value| value.rsplit('/').next())
                .and_then(|value| value.parse::<u64>().ok())
            {
                return (true, Some(total));
            }
        }
    }
    let total = response
        .headers()
        .get(reqwest::header::CONTENT_LENGTH)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.parse::<u64>().ok());
    (false, total)
}

async fn download_single(client: &reqwest::Client, url: &str, target: &Path) -> Result<(), String> {
    let response = client.get(url).send().await.map_err(|e| e.to_string())?;
    if !response.status().is_success() {
        return Err(format!("HTTP {}", response.status()));
    }
    let mut file = fs::File::create(target).map_err(|e| e.to_string())?;
    let mut stream = response.bytes_stream();
    let mut total = 0_u64;
    let mut next_report = 10 * 1024 * 1024;
    while let Some(chunk) = stream.next().await {
        let chunk = chunk.map_err(|e| e.to_string())?;
        file.write_all(&chunk).map_err(|e| e.to_string())?;
        total += chunk.len() as u64;
        if total >= next_report {
            println!("  downloaded {} MiB", total / (1024 * 1024));
            next_report += 10 * 1024 * 1024;
        }
    }
    Ok(())
}

async fn download_part(
    client: reqwest::Client,
    url: String,
    start: u64,
    end: u64,
    target: PathBuf,
) -> Result<(), String> {
    let expected = end - start + 1;
    let mut last_error = String::new();
    for attempt in 0..5 {
        let result: Result<(), String> = async {
            let response = client
                .get(&url)
                .header(reqwest::header::RANGE, format!("bytes={start}-{end}"))
                .send()
                .await
                .map_err(|e| e.to_string())?;
            if response.status().as_u16() != 206 {
                return Err(format!("unexpected HTTP {}", response.status()));
            }
            let mut file = fs::File::create(&target).map_err(|e| e.to_string())?;
            let mut received = 0_u64;
            let mut stream = response.bytes_stream();
            while let Some(chunk) = stream.next().await {
                let chunk = chunk.map_err(|e| e.to_string())?;
                received += chunk.len() as u64;
                if received > expected {
                    return Err("part exceeded expected size".to_string());
                }
                file.write_all(&chunk).map_err(|e| e.to_string())?;
            }
            if received != expected {
                return Err(format!("part size mismatch ({received} != {expected})"));
            }
            Ok(())
        }
        .await;
        match result {
            Ok(()) => return Ok(()),
            Err(error) => {
                last_error = error;
                println!("  retrying bytes {start}-{end} ({last_error})");
                tokio::time::sleep(Duration::from_secs(1 + attempt)).await;
            }
        }
    }
    Err(format!(
        "failed to download bytes {start}-{end}: {last_error}"
    ))
}

async fn download_parallel(
    client: &reqwest::Client,
    url: &str,
    size: u64,
    target: &Path,
    parts: usize,
) -> Result<(), String> {
    let parts = parts.max(1) as u64;
    let chunk = (size + parts - 1) / parts;
    let temp_dir = env::temp_dir().join(format!("websearch-download-{}", std::process::id()));
    let _ = fs::remove_dir_all(&temp_dir);
    fs::create_dir_all(&temp_dir).map_err(|e| e.to_string())?;
    let mut part_paths = Vec::new();
    let mut handles = Vec::new();
    for index in 0..parts {
        let start = index * chunk;
        if start >= size {
            break;
        }
        let end = (start + chunk - 1).min(size - 1);
        let path = temp_dir.join(format!("part-{index:03}"));
        part_paths.push(path.clone());
        handles.push(tokio::spawn(download_part(
            client.clone(),
            url.to_string(),
            start,
            end,
            path,
        )));
    }
    let mut completed = 0;
    for handle in handles {
        match handle.await {
            Ok(Ok(())) => {
                completed += 1;
                if completed % 4 == 0 || completed as u64 == parts {
                    println!("  downloaded {completed}/{parts} parts");
                }
            }
            Ok(Err(error)) => return Err(error),
            Err(error) => return Err(error.to_string()),
        }
    }
    let mut output = fs::File::create(target).map_err(|e| e.to_string())?;
    for path in &part_paths {
        let data = fs::read(path).map_err(|e| e.to_string())?;
        output.write_all(&data).map_err(|e| e.to_string())?;
    }
    let _ = fs::remove_dir_all(&temp_dir);
    Ok(())
}

fn sha256_file(path: &Path) -> Result<String, String> {
    let bytes = fs::read(path).map_err(|e| e.to_string())?;
    Ok(hex::encode(Sha256::digest(&bytes)))
}

fn install_binary(tool: &str, downloaded: &Path, output: &Path) -> Result<(), String> {
    if let Some(parent) = output.parent() {
        fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    if tool == "obscura" || tool == "meow" {
        let temp_dir = env::temp_dir().join(format!("websearch-extract-{}", std::process::id()));
        let _ = fs::remove_dir_all(&temp_dir);
        fs::create_dir_all(&temp_dir).map_err(|e| e.to_string())?;
        if tool == "obscura" {
            let status = Command::new("tar")
                .args(["-xzf"])
                .arg(downloaded)
                .arg("-C")
                .arg(&temp_dir)
                .arg("obscura")
                .status()
                .map_err(|e| e.to_string())?;
            if !status.success() {
                return Err("failed to extract obscura archive".to_string());
            }
            fs::copy(temp_dir.join("obscura"), output).map_err(|e| e.to_string())?;
        } else {
            let status = Command::new("tar")
                .args(["-xzf"])
                .arg(downloaded)
                .arg("-C")
                .arg(&temp_dir)
                .status()
                .map_err(|e| e.to_string())?;
            if !status.success() {
                return Err("failed to extract meow archive".to_string());
            }
            let mut found: Option<PathBuf> = None;
            let mut stack = vec![temp_dir.clone()];
            while let Some(dir) = stack.pop() {
                let Ok(entries) = fs::read_dir(&dir) else { continue };
                for entry in entries.flatten() {
                    let path = entry.path();
                    if path.is_dir() {
                        stack.push(path);
                    } else if path.file_name().and_then(|name| name.to_str()) == Some("meow") {
                        found = Some(path);
                        break;
                    }
                }
                if found.is_some() {
                    break;
                }
            }
            let found = found.ok_or_else(|| "meow binary not found in archive".to_string())?;
            fs::copy(found, output).map_err(|e| e.to_string())?;
        }
        let _ = fs::remove_dir_all(&temp_dir);
    } else {
        fs::copy(downloaded, output).map_err(|e| e.to_string())?;
    }
    fs::set_permissions(output, fs::Permissions::from_mode(0o755)).map_err(|e| e.to_string())
}

#[tokio::main]
async fn main() {
    if let Err(error) = run().await {
        eprintln!("error: {error}");
        std::process::exit(1);
    }
}

async fn run() -> Result<(), String> {
    let options = parse_args()?;
    let arch = normalize_arch(&options.arch)?;
    let expected = expected_checksum(&options.tool, &options.version, arch, &options.sha256)?;
    let url = download_url(&options, arch);
    if !url.starts_with("http") {
        return Err(url);
    }
    println!("Downloading {url}");
    let client = build_client(&options.proxy, 900)?;
    let temp_dir = env::temp_dir().join(format!("websearch-binary-{}", std::process::id()));
    let _ = fs::remove_dir_all(&temp_dir);
    fs::create_dir_all(&temp_dir).map_err(|e| e.to_string())?;
    let downloaded = temp_dir.join("download");
    let (supports_ranges, size) = probe_range(&client, &url).await;
    let mut last_error = String::new();
    let mut success = false;
    for attempt in 1..=3 {
        let result: Result<(), String> =
            if supports_ranges && options.connections > 1 && size.is_some() {
                println!(
                    "  using {} parallel connections ({})",
                    options.connections,
                    size.unwrap_or(0)
                );
                download_parallel(
                    &client,
                    &url,
                    size.unwrap_or(0),
                    &downloaded,
                    options.connections,
                )
                .await
            } else {
                download_single(&client, &url, &downloaded).await
            };
        match result {
            Ok(()) => {
                success = true;
                break;
            }
            Err(error) => {
                last_error = error;
                if attempt < 3 {
                    println!("Download attempt {attempt} failed ({last_error}); retrying");
                    let _ = fs::remove_file(&downloaded);
                    tokio::time::sleep(Duration::from_secs(2)).await;
                }
            }
        }
    }
    if !success {
        return Err(format!("download failed: {last_error}"));
    }
    let actual = sha256_file(&downloaded)?;
    if actual != expected {
        return Err(format!(
            "checksum mismatch for {}: expected {expected}, got {actual}",
            options.tool
        ));
    }
    install_binary(&options.tool, &downloaded, &options.output)?;
    let _ = fs::remove_dir_all(&temp_dir);
    println!(
        "Installed {} {} ({arch}) to {}",
        options.tool,
        options.version,
        options.output.display()
    );
    Ok(())
}
