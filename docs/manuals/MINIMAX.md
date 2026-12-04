# Clip Minimax

Minimax is available in development builds. The hosted Linux CPU test covers a
horizontal maximum on the red channel, source-clock holds, and matching
decoded pixels in the sequence still and render. Packaged qualification for
desktop, browser, CLI, and MCP is pending. [Hosted Linux media test](https://github.com/KiaroSama/Numera-Wiz/actions/runs/47402505488/job/145287006455)

Select a video clip, open **Picture effects**, and choose **Add Minimax**.
Select the effect to set the operation, direction, color channels, and
radius. Set the radius from zero to four pixels. At zero, the picture is
unchanged. The filter repeats the edge pixels to fill its neighborhood.
The radius is measured on the working raster. A sequence still uses the
same raster as the full render.

Minimum selects the darkest code in each selected channel and maximum
selects the brightest. Opening runs minimum first, then maximum. Closing
runs maximum first. The other channels, alpha, sound, and frame timing
are preserved.

Run `numera-wiz --data-dir DATA request --file minimax.json`, or submit the
same `effects.add` request from the desktop or browser **Commands** window
or the owner's MCP connection. Use your project's revision, clip, and
replay scope.

```json
{
  "api_version": 1,
  "request_id": "minimax-1",
  "command": {"id": "effects.add", "version": 1},
  "project": {"id": "<project-uuid>", "expected_revision": "5"},
  "replay_scope": "<retained-scope>",
  "idempotency_key": "minimax-1",
  "params": {
    "clip_id": "<clip-uuid>",
    "effect": {
      "capability_id": "nw.video.morphology.min_max",
      "signal_domain": "rgb8",
      "settings": {
        "operation": "maximum",
        "direction": "horizontal",
        "channels": "red",
        "radius_pixels": 1
      },
      "bypass": false
    }
  }
}
```

Allowed operations are `minimum`, `maximum`, `opening`, and `closing`.
Directions are `both`, `horizontal`, and `vertical`. Color selections
are `rgb`, `red`, `green`, and `blue`. Use `effects.update` with the
created effect ID to edit the settings or set source-clock hold keys.

[Pinned EffectCraft Minimax behavior](https://github.com/storytold/effectcraft/blob/9db7f3b21700fd821f215782ed1c82afe077880f/crates/effects/src/channel.rs#L205-L251)
