# Browser edition (embedded Web UI)

Numera Wiz compiles the shared `apps/studio-web` crate into a static WebAssembly bundle served directly by the local `Numera-Wiz` executable.

**No `ffmpeg.wasm` runs in the browser.** All probing, GPU acceleration, timeline rendering, stream cleanup, and encoding execute on the local Rust + FFmpeg `9.1` engine on your machine. The browser is strictly a paired UI client talking over loopback HTTP (`127.0.0.1`).

## Launch the browser UI

Start the embedded server and open a paired tab automatically:

Windows PowerShell 7:

```powershell
& 'C:\Apps\Numera-Wiz\bin\Numera Wiz.exe' `
  --data-dir 'C:\Media\NumeraData' `
  serve --port 1578 --open-browser
```

Linux:

```sh
"$HOME/.local/opt/numera-wiz/bin/Numera Wiz" \
  --data-dir "$HOME/.local/share/numera-wiz" \
  serve --port 1578 --open-browser
```

A busy port returns `PORT_IN_USE` instead of switching ports silently. Pass `--port <PORT>` to pick another loopback port.

## Standalone web bundle

`Numera-Wiz-v2.0.0-web.zip` packages the same static WASM assets compiled from `apps/studio-web`. In normal local use, `Numera-Wiz serve` serves the matching assets embedded right inside the binary (`apps/numera-wiz/src/web_assets.rs`) so UI version and backend `registry_fingerprint()` always match.

## Pairing and authentication

The browser tab never embeds a long-lived secret on disk or in query strings:

1. `Numera-Wiz serve` generates a one-use 64-character hex pairing proof bound to `http://127.0.0.1:<port>` and the selected `--access-profile`.
2. The browser opens `http://127.0.0.1:<port>/#pair=<proof>` (fragment stays client-side, never sent in HTTP GET requests).
3. The WASM app posts `{ "proof": "<64-hex>" }` to `POST /api/v1/pairing/exchange`.
4. The owner deletes the proof atomically and returns a scoped Bearer token valid for `28,800` seconds (8 hours), plus `principal`, `root_id`, and owner `epoch`.

Pairing proofs expire after `60` seconds and cannot be reused. Maximum pending proofs: `32`.

## File grants and uploads

Because browsers cannot pass raw local filesystem paths to a server arbitrarily, Numera Wiz uses two authorized paths:

- **Granted local roots**: browse and register media files that sit inside the active profile's configured `--read-root` directories.
- **Scoped uploads**: drag or choose a file in the browser UI to allocate an upload slot (`POST /api/v1/uploads`) and stream bytes (`PUT /api/v1/uploads/{id}`) directly into the owner on `127.0.0.1`.

Verified outputs stream back through `GET /api/v1/artifacts/{id}/bytes` using the Bearer header (no query-string tokens). Source and program previews stream as bounded MP4 segments via `/api/v1/previews/{id}/mp4` and `/api/v1/previews/program`.

## Security headers, CSP, and MIME rules

Every response from `Numera-Wiz serve` enforces strict loopback hardening (`apps/numera-wiz/src/server/browser.rs` and `web_assets.rs`):

- Exact `Host: 127.0.0.1:<port>` and `Origin: http://127.0.0.1:<port>` checks.
- `X-Content-Type-Options: nosniff`.
- Strict Content Security Policy:
  ```text
  default-src 'none'; script-src 'self' 'wasm-unsafe-eval'; script-src-attr 'none'; style-src 'self'; style-src-attr 'unsafe-inline'; img-src 'self' blob:; media-src 'self' blob:; connect-src 'self'; font-src 'self'; worker-src 'none'; object-src 'none'; base-uri 'none'; frame-ancestors 'none'; form-action 'none'
  ```
- `Cache-Control: no-store` on `index.html`, pairing, previews, artifacts, and API responses.
- `Cache-Control: public, max-age=31536000, immutable` on fingerprinted `/assets/{name}` files with exact MIME types (`application/wasm`, JS, CSS, font).

## Reconnect safety

- If the local server restarts or the owner `epoch` changes, the browser detects the mismatch and prompts you to re-pair instead of silently posting against stale state.
- Durable mutations carry `replay_scope` and `idempotency_key`, so retrying a request interrupted by a tab refresh or brief socket drop recovers the original job receipt rather than creating duplicate encodes.
- Closing the browser tab does not corrupt active `redb` jobs; reopen the paired UI or inspect progress with `Numera-Wiz-cli jobs list`.

## Keyboard shortcuts in the browser

Some desktop chords (`Ctrl+K`, `Ctrl+Shift+M`, `Ctrl+Left/Right`, `Ctrl+Alt+Left/Right`) collide with browser tab/address-bar shortcuts. Numera Wiz provides dedicated browser alternatives for each of those actions. See [Keyboard shortcuts](gui/shortcuts.md).

## Supported browsers

Modern Chromium-based browsers (Chrome, Edge, Brave), Firefox, and WebKit/Safari builds that support:

- WebAssembly (`wasm-unsafe-eval` under CSP)
- Modern Canvas 2D / WebGL support
- `fetch`, `Blob` URLs, and HTML5 MP4 video playback for source/program monitor segments

## Related docs

- [Loopback HTTP API](http-api.md)
- [Desktop Studio GUI guide](gui/guide.md)
- [Keyboard shortcuts](gui/shortcuts.md)
