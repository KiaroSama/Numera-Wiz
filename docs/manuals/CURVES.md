# RGB curves

Curves remap 8-bit RGB codes on a video clip. Red, Green and Blue map their
channels first. Master then maps each of those three results. Each color map
starts as identity and uses PCHIP interpolation between points. A finite solid
in a straight-alpha sequence can also use an independent Alpha map.

## Edit a clip

1. Select an enabled video clip and open **Picture effects** in **Selected
   detail**. Choose **Add RGB curves**, then select the **Curves (RGB)** row.
2. Expand Master, Red, Green or Blue. Choose **Add Master point** or the
   equivalent button in another channel. Edit the input and output codes
   or remove an interior point. Each curve has 2–16 points, with strictly
   increasing input codes. The first and last inputs are fixed at 0 and 255.
   All output codes can range from 0 to 255, including descending values.
3. Choose **Apply effect settings** to commit the draft. Use **Bypass** to skip
   the effect. To switch it at an exact source time, use **Add hold key** and
   set **Enabled from this key**. The curve points stay fixed on either side
   of that key. Use the program monitor to inspect the committed result.

## Remap a generated solid's alpha

1. In **New sequence**, select **Straight-alpha solids (RGB8)**. Place an
   enabled **Finite solid** on a video track in that sequence. Choose **Add
   RGB curves** and select its **Curves (RGB)** row. Keep it as the clip's only
   picture effect.
2. Expand **Alpha**, select **Remap alpha**, and edit its points. Alpha uses
   the same 2–16 point limits and fixed input endpoints. Output 0 is
   transparent and output 255 is opaque. Clear **Remap alpha** to use the
   solid's original alpha again.
3. Choose **Apply effect settings**. **Bypass** and the source-time hold keys
   apply to the color and Alpha maps together. Use the Program monitor,
   **Save frame PNG**, or **Mixed picture and sound** to inspect the result.

Alpha edits require a current capture of the enabled generated source. The
Inspector shows committed Alpha points read-only while that capture is stale.
The composited foreground can use one Curves effect over a plain opaque
finite solid or black. Master and the color curves preserve the solid's
coverage until you enable **Remap alpha**. The combined frame is opaque.

## Use the CLI

Each channel flag takes comma-separated `input:output` pairs. Supply the
current project revision and the existing project mutation identity fields.

```text
numera-wiz clips add-curves --project PROJECT --expected-revision REVISION --clip CLIP --master 0:0,128:150,255:255 --red 0:0,128:165,255:255 --replay-scope SCOPE --idempotency-key curves-add
numera-wiz clips update-curves --project PROJECT --expected-revision NEXT --clip CLIP --effect EFFECT --master 0:0,128:150,255:255 --red 0:0,128:192,255:255 --index 0 --replay-scope SCOPE --idempotency-key curves-update
```

Replace `EFFECT` with the add receipt's `created.effect_id`. An update
replaces the entire effect. Omitted RGB channels use identity. On an eligible
finite solid, pass `--alpha` with the same `input:output` form. An update that
omits `--alpha` clears the previous Alpha map and restores the source alpha.
Use `--bypass` and one `--enable-key` per canonical hold-key JSON
object when those settings belong in the new effect. Omit `--index` to keep
the current stack position. In PowerShell, pipe `.\Numera-Wiz-cli.exe` output
through `ConvertFrom-Json` when waiting for the CLI response.

For a finite solid in a sequence created with `--straight-alpha`, this adds
one Curves effect that makes a fully opaque source pixel partially transparent.

```text
numera-wiz clips add-curves --project PROJECT --expected-revision REVISION --clip CLIP --alpha '0:0,128:96,255:192' --replay-scope SCOPE --idempotency-key solid-alpha
```

## Use Commands or MCP

Inspect `effects.add` and `effects.update` with `commands.schema`. After
selecting the authorized project context and expected revision, send
`clip_id` and the following `effect` object. An update also needs `effect_id`
and accepts `index`. Retain the same replay scope, key and request parameters
when resolving a lost response.

```json
{
  "capability_id": "nw.video.color.curves",
  "signal_domain": "rgb8",
  "bypass": false,
  "settings": {
    "interpolation": "pchip",
    "master": [{"input_code": 0, "output_code": 0}, {"input_code": 128, "output_code": 150}, {"input_code": 255, "output_code": 255}],
    "red": [{"input_code": 0, "output_code": 0}, {"input_code": 128, "output_code": 165}, {"input_code": 255, "output_code": 255}],
    "green": [{"input_code": 0, "output_code": 0}, {"input_code": 255, "output_code": 255}],
    "blue": [{"input_code": 0, "output_code": 0}, {"input_code": 255, "output_code": 255}]
  }
}
```

For an eligible finite solid, add this optional array to `effect.settings`.
An update uses the existing effect ID, current project revision and a fresh
mutation identity. Reuse that identity and payload when retrying the same
update. Omit the array to restore the source alpha.

```json
{
  "alpha": [
    {"input_code": 0, "output_code": 0},
    {"input_code": 128, "output_code": 96},
    {"input_code": 255, "output_code": 192}
  ]
}
```
