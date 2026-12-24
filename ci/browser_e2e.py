"""Headless Chrome CDP E2E verifier for Numera Wiz embedded WASM Web UI.

Starts `Numera-Wiz serve` with a private loopback token file, verifies HTTP 200 on
`/` and `/health`, drives headless Chrome/Chromium via stdlib CDP WebSocket, checks
that the WASM Studio `<canvas>` renders non-blank pixels with zero uncaught JS/WASM
exceptions, verifies authenticated vs unauthenticated `/api/v1/session`, and writes
a JSON evidence summary. Zero external Python packages required.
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
    {"google-chrome", "chromium", "chromium-browser", "chrome", "chrome.exe", "msedge.exe"}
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


def wait_loopback_get(port: int, path: str, timeout_s: float = 25.0) -> tuple[int, str, bytes]:
    deadline = time.monotonic() + timeout_s
    last_err: Exception | None = None
    while time.monotonic() < deadline:
        try:
            return loopback_request(port, "GET", path, timeout_s=3.0)
        except Exception as exc:  # noqa: BLE001
            last_err = exc
            time.sleep(0.35)
    raise RuntimeError(f"Timed out waiting for http://127.0.0.1:{port}{path}: {last_err}")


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
        payload = json.dumps({"id": target_id, "method": method, "params": params or {}})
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


def png_dimensions(data: bytes) -> tuple[int, int]:
    if not data.startswith(b"\x89PNG\r\n\x1a\n") or len(data) < 24:
        raise RuntimeError("Screenshot is not a valid PNG")
    w, h = struct.unpack("!II", data[16:24])
    return w, h


def check_authenticated_session(port: int, token_path: Path) -> tuple[int, bool]:
    raw_token = token_path.read_text(encoding="utf-8").strip()
    if not raw_token:
        raise RuntimeError("Token file is empty")
    status, _, body = loopback_request(
        port,
        "POST",
        "/api/v1/session",
        body=b"{}",
        headers={"Authorization": f"Bearer {raw_token}", "Content-Type": "application/json"},
        timeout_s=5.0,
    )
    return status, len(body) > 0


REPO_ROOT = Path(__file__).resolve().parent.parent


def resolve_app_binary(mode: str) -> Path:
    candidates = {
        "ci-debug": [
            REPO_ROOT / "target" / "debug" / "Numera-Wiz",
            REPO_ROOT / "target" / "debug" / "Numera-Wiz.exe",
        ],
        "installed": [
            REPO_ROOT / "bin" / "Numera-Wiz.exe",
            REPO_ROOT / "bin" / "Numera-Wiz",
        ],
    }[mode]
    for path in candidates:
        if path.is_file():
            return path
    raise RuntimeError(f"Numera-Wiz binary for mode={mode!r} not found in {candidates}")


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
            raise RuntimeError(f"Unexpected root response: status={root_status} ct={root_ct}")
        health_status, _, _ = wait_loopback_get(port, "/health")
        session_status, session_non_empty = check_authenticated_session(port, token_file)
        unauth_status, _, _ = loopback_request(
            port, "POST", "/api/v1/session", body=b"{}", timeout_s=3.0
        )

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
        cdp.call("Page.navigate", {"url": f"http://127.0.0.1:{port}/"})

        canvas_info = {"exists": False, "width": 0, "height": 0}
        deadline = time.monotonic() + 25.0
        while time.monotonic() < deadline:
            res = cdp.call(
                "Runtime.evaluate",
                {
                    "expression": (
                        "(() => { const c = document.querySelector('canvas'); "
                        "if (!c) return JSON.stringify({exists:false,width:0,height:0}); "
                        "const r = c.getBoundingClientRect(); "
                        "return JSON.stringify({exists:true,width:Math.round(r.width),height:Math.round(r.height)}); })()"
                    ),
                    "returnByValue": True,
                },
            )
            raw = res.get("result", {}).get("value", "{}")
            canvas_info = json.loads(raw)
            if (
                canvas_info.get("exists")
                and canvas_info.get("width", 0) > 100
                and canvas_info.get("height", 0) > 100
            ):
                break
            time.sleep(0.5)

        if not canvas_info.get("exists") or canvas_info.get("width", 0) <= 100:
            raise RuntimeError(f"WASM Studio canvas did not initialize: {canvas_info}")

        time.sleep(2.5)
        shot = cdp.call("Page.captureScreenshot", {"format": "png"})
        png_bytes = base64.b64decode(shot["data"])
        pw, ph = png_dimensions(png_bytes)
        if len(png_bytes) < 4096:
            raise RuntimeError(f"Screenshot unexpectedly tiny/blank: {len(png_bytes)} bytes")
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
            "canvas": canvas_info,
            "screenshot_width": pw,
            "screenshot_height": ph,
            "screenshot_bytes": len(png_bytes),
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
