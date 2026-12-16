import json
import os
import pwd
import secrets
import shutil
import signal
import subprocess
import sys
import tempfile
import time
from datetime import datetime, timezone
from pathlib import Path
from urllib.request import ProxyHandler, build_opener

DATA = Path("/data")
OVERRIDES = DATA / "mcp/searxng-engine-overrides.json"
RESTART_REQUEST = DATA / "mcp/searxng-restart.request"
ADMIN_STATUS = DATA / "mcp/searxng-engine-status.json"
SEARX_CONFIG = Path("/etc/searxng/settings.yml")
SEARX_BASE_CONFIG = Path("/opt/searxng-settings.yml")
SEARX_URL = os.getenv("SEARXNG_URL", "http://127.0.0.1:8080").rstrip("/")
user = pwd.getpwnam("searxng")


def _atomic_json(path, value, mode=0o644):
    path.parent.mkdir(parents=True, exist_ok=True)
    fd, temporary = tempfile.mkstemp(dir=path.parent, prefix=f".{path.name}.")
    try:
        with os.fdopen(fd, "w", encoding="utf-8") as file:
            json.dump(value, file, ensure_ascii=False, indent=2)
            file.flush()
            os.fsync(file.fileno())
        os.chmod(temporary, mode)
        os.replace(temporary, path)
    finally:
        if os.path.exists(temporary):
            os.unlink(temporary)


def _overrides():
    try:
        value = json.loads(OVERRIDES.read_text(encoding="utf-8")).get("engines", {})
        return {name: enabled for name, enabled in value.items()
                if isinstance(name, str) and isinstance(enabled, bool)}
    except (OSError, ValueError, AttributeError):
        return {}


def _prepare_searxng_config():
    content = SEARX_BASE_CONFIG.read_text(encoding="utf-8").rstrip()
    overrides = _overrides()
    if overrides:
        rows = ["", "engines:"]
        for name, enabled in sorted(overrides.items()):
            rows.extend([f"  - name: {json.dumps(name, ensure_ascii=False)}",
                         f"    disabled: {'false' if enabled else 'true'}"])
        content += "\n" + "\n".join(rows)
    SEARX_CONFIG.write_text(content + "\n", encoding="utf-8")
    os.chown(SEARX_CONFIG, user.pw_uid, user.pw_gid)


def _set_status(status, error=None):
    _atomic_json(ADMIN_STATUS, {
        "status": status,
        "updated_at": datetime.now(timezone.utc).isoformat(),
        "error": error,
    })


def _searx_env(env):
    result = env.copy()
    result["SEARXNG_CONTACT_URL"] = result.get("SEARXNG_CONTACT_URL", "http://localhost")
    proxy = result.get("SEARXNG_OUTBOUND_PROXY", result.get("OUTBOUND_PROXY", ""))
    if proxy:
        for name in ("HTTP_PROXY", "HTTPS_PROXY", "http_proxy", "https_proxy"):
            result[name] = proxy
    return result


def _start_searxng(env):
    return subprocess.Popen(
        ["/usr/local/searxng/entrypoint.sh"], env=_searx_env(env), start_new_session=True
    )


def _stop_process(process, process_group=False):
    if process_group:
        try:
            os.killpg(process.pid, signal.SIGTERM)
        except ProcessLookupError:
            pass
    elif process.poll() is None:
        process.terminate()
    try:
        process.wait(timeout=12)
    except subprocess.TimeoutExpired:
        if process_group:
            try:
                os.killpg(process.pid, signal.SIGKILL)
            except ProcessLookupError:
                pass
        else:
            process.kill()
        process.wait()


def _wait_for_config(process, timeout=45):
    opener = build_opener(ProxyHandler({}))
    deadline = time.monotonic() + timeout
    while time.monotonic() < deadline and process.poll() is None:
        try:
            with opener.open(f"{SEARX_URL}/config", timeout=2) as response:
                data = json.load(response)
            live = {item.get("name"): bool(item.get("enabled"))
                    for item in data.get("engines", []) if isinstance(item, dict)}
            if all(live.get(name) == enabled for name, enabled in _overrides().items()):
                return True
        except Exception:
            pass
        time.sleep(0.5)
    return False


for path in ("/data/valkey", "/data/mcp", "/data/logs"):
    os.makedirs(path, exist_ok=True)
    for directory, subdirs, files in os.walk(path):
        os.chown(directory, user.pw_uid, user.pw_gid)
        for name in subdirs + files:
            os.chown(os.path.join(directory, name), user.pw_uid, user.pw_gid)

secret_file = DATA / "searxng-secret"
if not secret_file.exists():
    secret_file.write_text(secrets.token_hex(32), encoding="utf-8")
    secret_file.chmod(0o600)
with secret_file.open(encoding="utf-8") as file:
    env = os.environ.copy()
    env.setdefault("SEARXNG_SECRET", file.read().strip())
_prepare_searxng_config()

proxy = env.get("OUTBOUND_PROXY", "")
if proxy:
    for name in ("HTTP_PROXY", "HTTPS_PROXY", "http_proxy", "https_proxy"):
        env[name] = proxy

valkey = subprocess.Popen([
    "/usr/sbin/chpst", "-u", "searxng", "/opt/valkey/ld-musl.so.1",
    "--library-path", "/opt/valkey/lib", "/opt/valkey/valkey-server",
    "--bind", "127.0.0.1", "--dir", "/data/valkey", "--save", "300", "1",
    "--save", "60", "1000", "--loglevel", "warning",
], env=env)
searxng = _start_searxng(env)
mcp = subprocess.Popen([
    "/usr/sbin/chpst", "-u", "searxng", sys.executable, "-m", "web_search_mcp"
], env=env)
stopping = False


def stop(*_args):
    global stopping
    stopping = True
    _stop_process(mcp)
    _stop_process(searxng, process_group=True)
    _stop_process(valkey)


signal.signal(signal.SIGTERM, stop)
signal.signal(signal.SIGINT, stop)
try:
    _set_status("applied")
    while not stopping:
        if valkey.poll() is not None or mcp.poll() is not None or searxng.poll() is not None:
            break
        if RESTART_REQUEST.exists():
            RESTART_REQUEST.unlink(missing_ok=True)
            _set_status("restarting")
            _stop_process(searxng, process_group=True)
            _prepare_searxng_config()
            searxng = _start_searxng(env)
            if _wait_for_config(searxng):
                _set_status("applied")
            else:
                _set_status("error", "SearXNG did not apply the engine configuration in time")
        time.sleep(0.5)
finally:
    if not stopping:
        stop()
sys.exit(1)
