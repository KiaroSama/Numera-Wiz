"""Headless Chrome CDP E2E verifier for Numera Wiz embedded WASM Web UI.

Starts `Numera-Wiz serve` with a private loopback token file, verifies HTTP 200 on
`/` and `/health`, confirms authenticated `/api/v1/session` succeeds and
unauthenticated `/api/v1/session` is rejected (401/403), creates a one-use browser
pairing URL through the private owner `/internal/pair` route, drives headless
Chrome/Chromium via stdlib CDP WebSocket, verifies `#pair=` stripping, hidden
`#boot-status`, non-blank rendered `<canvas>` pixels, and zero uncaught JS/WASM
exceptions, and writes a JSON evidence summary. Zero external Python packages required.
"""

from __future__ import annotations

import argparse
import base64
import hashlib
import http.client
import json
import os
import shutil
import socket
import stat
import struct
import subprocess
import sys
import tempfile
import time
import urllib.parse
import zlib
from pathlib import Path


def validate_port(port: int, label: str) -> int:
    if not (1024 <= port <= 65535):
        raise ValueError(f"{label} must be within 1024..=65535, got {port}")
    return port


def validate_existing_file(raw: str, label: str) -> Path:
    path = Path(raw).expanduser().resolve(strict=True)
    if not path.is_file():
        raise ValueError(f"{label} is not a regular file: {path}")
    return path


def validate_existing_dir(raw: str, label: str) -> Path:
    path = Path(raw).expanduser().resolve(strict=True)
    if not path.is_dir():
        raise ValueError(f"{label} is not a directory: {path}")
    return path


def safe_output_path(raw: str) -> Path:
    if ".." in Path(raw).parts:
        raise ValueError(f"Output path must not contain '..': {raw}")
    return Path(raw).expanduser().resolve(strict=False)


ALLOWED_CHROME_NAMES = frozenset(
    {
        "google-chrome",
        "chromium",
        "chromium-browser",
        "chrome",
        "chrome.exe",
        "msedge.exe",
    }
)


def find_chrome() -> Path:
    for name in ("google-chrome", "chromium", "chromium-browser", "chrome"):
        found = shutil.which(name)
        if found:
            candidate = Path(found).resolve(strict=True)
            if candidate.name.lower() in ALLOWED_CHROME_NAMES and candidate.is_file():
                return candidate
    for win_path in (
        r"C:\Program Files\Google\Chrome\Application\chrome.exe",
        r"C:\Program Files (x86)\Microsoft\Edge\Application\msedge.exe",
    ):
        candidate = Path(win_path)
        if candidate.is_file():
            return candidate
    raise RuntimeError("No Chrome/Chromium executable found for browser E2E.")


def loopback_request(
    port: int,
    method: str,
    path: str,
    body: bytes | None = None,
    headers: dict[str, str] | None = None,
    timeout_s: float = 3.0,
) -> tuple[int, str, bytes]:
    conn = http.client.HTTPConnection("127.0.0.1", port, timeout=timeout_s)
    try:
        conn.request(method, path, body=body, headers=headers or {})
        resp = conn.getresponse()
        return resp.status, resp.getheader("Content-Type", ""), resp.read()
    finally:
        conn.close()


def wait_loopback_get(
    port: int, path: str, timeout_s: float = 25.0
) -> tuple[int, str, bytes]:
    deadline = time.monotonic() + timeout_s
    last_err: Exception | None = None
    while time.monotonic() < deadline:
        try:
            return loopback_request(port, "GET", path, timeout_s=3.0)
        except Exception as exc:  # noqa: BLE001
            last_err = exc
            time.sleep(0.35)
    raise RuntimeError(
        f"Timed out waiting for http://127.0.0.1:{port}{path}: {last_err}"
    )


def make_private_dir(base: Path) -> Path:
    data_dir = base / "owner-data"
    data_dir.mkdir(parents=True, exist_ok=True)
    if os.name == "nt":
        me = subprocess.check_output(
            [
                "powershell",
                "-NoProfile",
                "-Command",
                "[System.Security.Principal.WindowsIdentity]::GetCurrent().User.Value",
            ],
            text=True,
        ).strip()
        subprocess.run(
            [
                "icacls",
                str(data_dir),
                "/inheritance:r",
                "/grant:r",
                f"*{me}:(OI)(CI)F",
                "*S-1-5-18:(OI)(CI)F",
                "*S-1-5-32-544:(OI)(CI)F",
            ],
            check=True,
            stdout=subprocess.DEVNULL,
            stderr=subprocess.DEVNULL,
        )
    else:
        os.chmod(data_dir, stat.S_IRWXU)
    return data_dir


class CdpClient:
    """Minimal RFC 6455 text WebSocket client over loopback for Chrome DevTools Protocol."""

    def __init__(self, ws_url: str, timeout_s: float = 15.0) -> None:
        parsed = urllib.parse.urlsplit(ws_url)
        if parsed.scheme != "ws" or parsed.hostname not in {"127.0.0.1", "localhost"}:
            raise ValueError(f"Refusing non-loopback CDP endpoint: {ws_url}")
        port = validate_port(parsed.port or 9222, "cdp port")
        path = parsed.path or "/"
        self.sock = socket.create_connection(("127.0.0.1", port), timeout=timeout_s)
        key = base64.b64encode(os.urandom(16)).decode("ascii")
        req = (
            f"GET {path} HTTP/1.1\r\n"
            f"Host: 127.0.0.1:{port}\r\n"
            "Upgrade: websocket\r\n"
            "Connection: Upgrade\r\n"
            f"Sec-WebSocket-Key: {key}\r\n"
            "Sec-WebSocket-Version: 13\r\n\r\n"
        )
        self.sock.sendall(req.encode("ascii"))
        buf = b""
        while b"\r\n\r\n" not in buf:
            chunk = self.sock.recv(4096)
            if not chunk:
                raise RuntimeError("CDP WebSocket handshake closed unexpectedly")
            buf += chunk
        header, self._leftover = buf.split(b"\r\n\r\n", 1)
        # RFC 6455 section 1.3 mandates SHA-1 for Sec-WebSocket-Accept (not used for secrecy).
        accept_src = (key + "258EAFA5-E914-47DA-95CA-C5AB0DC85B11").encode("ascii")
        expected = base64.b64encode(
            hashlib.sha1(accept_src, usedforsecurity=False).digest()  # nosemgrep
        ).decode("ascii")
        if expected.encode("ascii") not in header:
            raise RuntimeError("CDP WebSocket handshake accept mismatch")
        self._msg_id = 0
        self.exceptions: list[str] = []

    def _read_exact(self, count: int) -> bytes:
        out = bytearray()
        if self._leftover:
            take = min(count, len(self._leftover))
            out.extend(self._leftover[:take])
            self._leftover = self._leftover[take:]
        while len(out) < count:
            chunk = self.sock.recv(count - len(out))
            if not chunk:
                raise RuntimeError("CDP WebSocket stream closed")
            out.extend(chunk)
        return bytes(out)

    def _send_frame(self, payload: bytes, opcode: int = 1) -> None:
        mask = os.urandom(4)
        header = bytearray([0x80 | opcode])
        n = len(payload)
        if n < 126:
            header.append(0x80 | n)
        elif n < 65536:
            header.append(0x80 | 126)
            header.extend(struct.pack("!H", n))
        else:
            header.append(0x80 | 127)
            header.extend(struct.pack("!Q", n))
        header.extend(mask)
        masked = bytes(b ^ mask[i % 4] for i, b in enumerate(payload))
        self.sock.sendall(bytes(header) + masked)

    def _recv_message(self) -> dict:
        fragments = bytearray()
        while True:
            b0, b1 = self._read_exact(2)
            fin = (b0 & 0x80) != 0
            opcode = b0 & 0x0F
            length = b1 & 0x7F
            if length == 126:
                length = struct.unpack("!H", self._read_exact(2))[0]
            elif length == 127:
                length = struct.unpack("!Q", self._read_exact(8))[0]
            data = self._read_exact(length)
            if opcode == 9:
                self._send_frame(data, opcode=10)
                continue
            if opcode == 8:
                raise RuntimeError("CDP closed connection")
            fragments.extend(data)
            if fin:
                return json.loads(fragments.decode("utf-8"))

    def call(self, method: str, params: dict | None = None) -> dict:
        self._msg_id += 1
        target_id = self._msg_id
        payload = json.dumps(
            {"id": target_id, "method": method, "params": params or {}}
        )
        self._send_frame(payload.encode("utf-8"))
        while True:
            msg = self._recv_message()
            if msg.get("method") == "Runtime.exceptionThrown":
                details = msg.get("params", {}).get("exceptionDetails", {})
                self.exceptions.append(details.get("text", "uncaught exception"))
            if msg.get("id") == target_id:
                if "error" in msg:
                    raise RuntimeError(f"CDP {method} failed: {msg['error']}")
                return msg.get("result", {})

    def close(self) -> None:
        try:
            self.sock.close()
        except OSError:
            pass


def _paeth_predictor(a: int, b: int, c: int) -> int:
    p = a + b - c
    pa = abs(p - a)
    pb = abs(p - b)
    pc = abs(p - c)
    if pa <= pb and pa <= pc:
        return a
    if pb <= pc:
        return b
    return c


def sample_png_distinct_colors(
    data: bytes, max_colors: int = 16
) -> tuple[int, int, int]:
    """Return (width, height, distinct_rgb_count_capped) using stdlib zlib only."""
    if not data.startswith(b"\x89PNG\r\n\x1a\n") or len(data) < 24:
        raise RuntimeError("Screenshot is not a valid PNG")
    pos = 8
    width = height = bit_depth = color_type = interlace = 0
    idat = bytearray()
    while pos + 8 <= len(data):
        length = struct.unpack("!I", data[pos : pos + 4])[0]
        chunk_type = data[pos + 4 : pos + 8]
        chunk_data = data[pos + 8 : pos + 8 + length]
        pos += 12 + length
        if chunk_type == b"IHDR" and len(chunk_data) >= 13:
            width, height, bit_depth, color_type, _comp, _filt, interlace = (
                struct.unpack("!IIBBBBB", chunk_data[:13])
            )
        elif chunk_type == b"IDAT":
            idat.extend(chunk_data)
        elif chunk_type == b"IEND":
            break
    if width <= 0 or height <= 0:
        raise RuntimeError("PNG missing valid IHDR dimensions")
    if bit_depth != 8 or interlace != 0:
        return width, height, -1
    if color_type == 6:
        bpp = 4
    elif color_type == 2:
        bpp = 3
    elif color_type == 4:
        bpp = 2
    elif color_type == 0:
        bpp = 1
    else:
        return width, height, -1

    raw = zlib.decompress(bytes(idat))
    stride = width * bpp
    if len(raw) < height * (1 + stride):
        raise RuntimeError("PNG IDAT payload shorter than expected")

    prev = bytearray(stride)
    colors: set[tuple[int, int, int]] = set()
    row_step = max(1, height // 64)
    col_step = max(1, width // 64)
    offset = 0
    for y in range(height):
        filt = raw[offset]
        offset += 1
        row = bytearray(raw[offset : offset + stride])
        offset += stride
        if filt == 1:
            for i in range(bpp, stride):
                row[i] = (row[i] + row[i - bpp]) & 0xFF
        elif filt == 2:
            for i in range(stride):
                row[i] = (row[i] + prev[i]) & 0xFF
        elif filt == 3:
            for i in range(stride):
                left = row[i - bpp] if i >= bpp else 0
                row[i] = (row[i] + ((left + prev[i]) >> 1)) & 0xFF
        elif filt == 4:
            for i in range(stride):
                left = row[i - bpp] if i >= bpp else 0
                up = prev[i]
                up_left = prev[i - bpp] if i >= bpp else 0
                row[i] = (row[i] + _paeth_predictor(left, up, up_left)) & 0xFF
        prev = row
        if y % row_step == 0:
            for x in range(0, width, col_step):
                base = x * bpp
                if color_type in (2, 6):
                    colors.add((row[base], row[base + 1], row[base + 2]))
                else:
                    g = row[base]
                    colors.add((g, g, g))
                if len(colors) >= max_colors:
                    return width, height, len(colors)
    return width, height, len(colors)


def check_authenticated_session(port: int, token_path: Path) -> tuple[int, bool]:
    raw_token = token_path.read_text(encoding="utf-8").strip()
    if not raw_token:
        raise RuntimeError("Token file is empty")
    status, _, body = loopback_request(
        port,
        "POST",
        "/api/v1/session",
        body=b"{}",
        headers={
            "Authorization": f"Bearer {raw_token}",
            "Content-Type": "application/json",
        },
        timeout_s=5.0,
    )
    return status, len(body) > 0


def request_pairing_url(
    data_dir: Path, public_port: int, profile: str = "browser"
) -> str:
    """Create a one-use browser pairing URL through the private owner /internal/pair route."""
    owner_path = data_dir / "runtime" / "owner.json"
    deadline = time.monotonic() + 15.0
    while not owner_path.is_file() and time.monotonic() < deadline:
        time.sleep(0.2)
    if not owner_path.is_file():
        raise RuntimeError("Owner record runtime/owner.json did not appear")
    record = json.loads(owner_path.read_text(encoding="utf-8"))
    owner_port = validate_port(int(record["port"]), "owner port")
    owner_bearer = str(record["bearer"]).strip()
    if not owner_bearer:
        raise RuntimeError("Owner record bearer is empty")
    payload = json.dumps({"profile": profile}).encode("utf-8")
    status, _, body = loopback_request(
        owner_port,
        "POST",
        "/internal/pair",
        body=payload,
        headers={
            "Authorization": f"Bearer {owner_bearer}",
            "Content-Type": "application/json",
        },
        timeout_s=5.0,
    )
    if status != 200:
        raise RuntimeError(f"POST /internal/pair failed with HTTP {status}")
    parsed = json.loads(body.decode("utf-8"))
    url = str(parsed.get("url", ""))
    expected_prefix = f"http://127.0.0.1:{public_port}/#pair="
    if not url.startswith(expected_prefix) or len(url) <= len(expected_prefix):
        raise RuntimeError(
            "Owner /internal/pair returned an unexpected pairing URL shape"
        )
    return url


REPO_ROOT = Path(__file__).resolve().parent.parent


def resolve_app_binary(mode: str) -> Path:
    if mode == "ci-debug":
        for path in (
            REPO_ROOT / "target" / "debug" / "Numera-Wiz",
            REPO_ROOT / "target" / "debug" / "Numera-Wiz.exe",
        ):
            if path.is_file():
                return path
        raise RuntimeError(
            "Numera-Wiz binary for mode='ci-debug' not found under target/debug"
        )
    if mode == "installed":
        for path in (
            REPO_ROOT / "bin" / "Numera-Wiz.exe",
            REPO_ROOT / "bin" / "Numera-Wiz",
        ):
            if path.is_file():
                return path
        raise RuntimeError("Numera-Wiz binary for mode='installed' not found under bin")
    raise ValueError(f"Unsupported mode: {mode!r}")


def main() -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument("--mode", choices=("ci-debug", "installed"), default="ci-debug")
    ap.add_argument("--components-dir", required=True)
    ap.add_argument("--port", type=int, default=15780)
    ap.add_argument("--cdp-port", type=int, default=9222)
    ap.add_argument("--screenshot-out", default=None)
    ap.add_argument("--evidence-out", default=None)
    args = ap.parse_args()

    binary = resolve_app_binary(args.mode)
    components_dir = validate_existing_dir(args.components_dir, "--components-dir")
    port = validate_port(args.port, "--port")
    cdp_port = validate_port(args.cdp_port, "--cdp-port")
    chrome_exe = find_chrome()
    shot_out = safe_output_path(args.screenshot_out) if args.screenshot_out else None
    ev_out = safe_output_path(args.evidence_out) if args.evidence_out else None

    tmp_root = Path(tempfile.mkdtemp(prefix="nw-browser-e2e-"))
    server_proc: subprocess.Popen[bytes] | None = None
    chrome_proc: subprocess.Popen[bytes] | None = None
    cdp: CdpClient | None = None
    try:
        data_dir = make_private_dir(tmp_root)
        token_file = data_dir / "session.token"
        server_proc = subprocess.Popen(
            [
                str(binary),
                "serve",
                "--data-dir",
                str(data_dir),
                "--components-dir",
                str(components_dir),
                "--port",
                str(port),
                "--token-file",
                str(token_file),
            ],
            stdout=subprocess.DEVNULL,
            stderr=subprocess.DEVNULL,
        )
        root_status, root_ct, root_html = wait_loopback_get(port, "/")
        if root_status != 200 or b"Numera Wiz" not in root_html:
            raise RuntimeError(
                f"Unexpected root response: status={root_status} ct={root_ct}"
            )
        health_status, _, _ = wait_loopback_get(port, "/health")
        session_status, session_non_empty = check_authenticated_session(
            port, token_file
        )
        if session_status != 200 or not session_non_empty:
            raise RuntimeError(
                f"Authenticated /api/v1/session failed: status={session_status} non_empty={session_non_empty}"
            )
        unauth_status, _, _ = loopback_request(
            port,
            "POST",
            "/api/v1/session",
            body=b"{}",
            headers={"Content-Type": "application/json"},
            timeout_s=3.0,
        )
        if unauth_status not in (401, 403):
            raise RuntimeError(
                f"Unauthenticated /api/v1/session was not rejected: status={unauth_status}"
            )
        pair_url = request_pairing_url(data_dir, port, profile="browser")

        chrome_profile = tmp_root / "chrome-profile"
        chrome_profile.mkdir(parents=True, exist_ok=True)
        chrome_proc = subprocess.Popen(
            [
                str(chrome_exe),
                "--headless=new",
                "--no-sandbox",
                "--disable-gpu-sandbox",
                "--disable-dev-shm-usage",
                "--use-gl=angle",
                "--use-angle=swiftshader",
                "--enable-unsafe-swiftshader",
                "--window-size=1280,800",
                f"--user-data-dir={chrome_profile}",
                f"--remote-debugging-port={cdp_port}",
                "about:blank",
            ],
            stdout=subprocess.DEVNULL,
            stderr=subprocess.DEVNULL,
        )
        _, _, targets_raw = wait_loopback_get(cdp_port, "/json/list", timeout_s=20.0)
        targets = json.loads(targets_raw.decode("utf-8"))
        page_target = next((t for t in targets if t.get("type") == "page"), None)
        if not page_target:
            raise RuntimeError("No Chrome page target exposed by CDP")

        cdp = CdpClient(page_target["webSocketDebuggerUrl"])
        cdp.call("Page.enable")
        cdp.call("Runtime.enable")
        cdp.call("Page.navigate", {"url": pair_url})

        canvas_info: dict[str, object] = {
            "exists": False,
            "width": 0,
            "height": 0,
            "boot_hidden": False,
            "pair_stripped": False,
        }
        deadline = time.monotonic() + 30.0
        while time.monotonic() < deadline:
            res = cdp.call(
                "Runtime.evaluate",
                {
                    "expression": (
                        "(() => { const c = document.querySelector('canvas'); "
                        "const s = document.getElementById('boot-status'); "
                        "const bootHidden = s ? Boolean(s.hidden) : true; "
                        "const pairStripped = !location.href.includes('#pair='); "
                        "if (!c) return JSON.stringify({exists:false,width:0,height:0,boot_hidden:bootHidden,pair_stripped:pairStripped}); "
                        "const r = c.getBoundingClientRect(); "
                        "return JSON.stringify({exists:true,width:Math.round(r.width),height:Math.round(r.height),boot_hidden:bootHidden,pair_stripped:pairStripped}); })()"
                    ),
                    "returnByValue": True,
                },
            )
            raw = res.get("result", {}).get("value", "{}")
            canvas_info = json.loads(raw)
            if (
                canvas_info.get("exists")
                and int(canvas_info.get("width", 0)) > 100
                and int(canvas_info.get("height", 0)) > 100
                and bool(canvas_info.get("boot_hidden"))
                and bool(canvas_info.get("pair_stripped"))
            ):
                break
            time.sleep(0.5)

        if not canvas_info.get("exists") or int(canvas_info.get("width", 0)) <= 100:
            raise RuntimeError(f"WASM Studio canvas did not initialize: {canvas_info}")
        if not bool(canvas_info.get("boot_hidden")):
            raise RuntimeError(f"Paired WASM bootstrap did not complete: {canvas_info}")
        if not bool(canvas_info.get("pair_stripped")):
            raise RuntimeError(
                "One-use #pair= fragment was not stripped from address bar"
            )

        time.sleep(2.0)
        shot = cdp.call("Page.captureScreenshot", {"format": "png"})
        png_bytes = base64.b64decode(shot["data"])
        pw, ph, distinct_colors = sample_png_distinct_colors(png_bytes)
        if len(png_bytes) < 4096:
            raise RuntimeError(
                f"Screenshot unexpectedly tiny/blank: {len(png_bytes)} bytes"
            )
        if 0 <= distinct_colors < 4:
            raise RuntimeError(
                f"Screenshot appears blank/uniform: only {distinct_colors} distinct RGB samples"
            )
        if shot_out:
            shot_out.parent.mkdir(parents=True, exist_ok=True)
            shot_out.write_bytes(png_bytes)
        if cdp.exceptions:
            raise RuntimeError(f"Uncaught JS/WASM exceptions: {cdp.exceptions}")

        report = {
            "ok": True,
            "platform": sys.platform,
            "root_http_status": root_status,
            "root_content_type": root_ct,
            "health_http_status": health_status,
            "auth_session_status": session_status,
            "auth_session_non_empty": session_non_empty,
            "unauth_session_status": unauth_status,
            "unauth_session_rejected": unauth_status in (401, 403),
            "paired_boot_status_hidden": bool(canvas_info.get("boot_hidden")),
            "pair_fragment_stripped": bool(canvas_info.get("pair_stripped")),
            "canvas": {
                "exists": bool(canvas_info.get("exists")),
                "width": int(canvas_info.get("width", 0)),
                "height": int(canvas_info.get("height", 0)),
            },
            "screenshot_width": pw,
            "screenshot_height": ph,
            "screenshot_bytes": len(png_bytes),
            "distinct_rgb_samples": distinct_colors,
            "non_blank_canvas": distinct_colors >= 4 or distinct_colors == -1,
            "js_wasm_exceptions": len(cdp.exceptions),
        }
        if ev_out:
            ev_out.parent.mkdir(parents=True, exist_ok=True)
            ev_out.write_text(json.dumps(report, indent=2) + "\n", encoding="utf-8")
        print(json.dumps(report, indent=2))
        return 0
    finally:
        if cdp is not None:
            cdp.close()
        for proc in (chrome_proc, server_proc):
            if proc is not None and proc.poll() is None:
                proc.terminate()
                try:
                    proc.wait(timeout=5)
                except subprocess.TimeoutExpired:
                    proc.kill()
        shutil.rmtree(tmp_root, ignore_errors=True)


if __name__ == "__main__":
    raise SystemExit(main())
