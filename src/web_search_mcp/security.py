import asyncio
import ipaddress
import socket
from urllib.parse import urlsplit

from .runtime_settings import get_runtime_settings


def _domain_matches(host: str, rule: str) -> bool:
    domain = rule.lower().strip().lstrip(".").rstrip(".")
    return bool(domain) and (host == domain or host.endswith("." + domain))


def _validate_public_url(url: str) -> None:
    parsed = urlsplit(url)
    # 如果 URL 不是绝对的 http:// 或 https://，或者没有主机名，则抛出 ValueError
    # 如果 URL 中包含嵌入的凭据（用户名或密码），则抛出 ValueError
    # 如果主机名是 localhost 或以 .localhost、.local 或 .internal 结尾，则抛出 ValueError
    if parsed.scheme not in {"http", "https"} or not parsed.hostname:
        raise ValueError("Only absolute http:// and https:// URLs are allowed")
    if parsed.username or parsed.password:
        raise ValueError("URLs with embedded credentials are not allowed")
    host = parsed.hostname.lower().rstrip(".")
    policy = get_runtime_settings()
    denied = policy.get("deny_domains", [])
    allowed = policy.get("allow_domains", [])
    if any(_domain_matches(host, rule) for rule in denied):
        raise ValueError("Target domain is blocked")
    if allowed and not any(_domain_matches(host, rule) for rule in allowed):
        raise ValueError("Target domain is not allowlisted")
    if host == "localhost" or host.endswith((".localhost", ".local", ".internal")):
        raise ValueError("Local and internal hosts are not allowed")

    # 验证主机名是否解析为公共 IP 地址，如果解析失败或解析为私有、环回或保留 IP 地址，则抛出 ValueError
    try:
        addresses = {ipaddress.ip_address(host)}
    except ValueError:
        try:
            addresses = {
                ipaddress.ip_address(item[4][0])
                for item in socket.getaddrinfo(host, parsed.port or 443, type=socket.SOCK_STREAM)
            }
        except OSError as exc:
            raise ValueError("Could not resolve the target host") from exc
    if not addresses or any(not address.is_global for address in addresses):
        raise ValueError("Private, loopback, and reserved IP addresses are not allowed")

# 异步验证公共 URL
async def validate_public_url(url: str) -> None:
    await asyncio.to_thread(_validate_public_url, url)
