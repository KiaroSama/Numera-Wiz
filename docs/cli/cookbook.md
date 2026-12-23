# CLI cookbook

Copy-pasteable recipes for `Numera-Wiz-cli` (`Numera-Wiz-cli.exe` on Windows). Every command works identically when run via `Numera-Wiz`.

Set variables once per shell session.

Windows PowerShell 7:

```powershell
$cli  = 'C:\Apps\Numera-Wiz\bin\Numera-Wiz-cli.exe'
$data = 'C:\Media\NumeraData'
```

Linux / POSIX:

```sh
CLI="$HOME/.local/opt/numera-wiz/bin/Numera-Wiz-cli"
DATA="$HOME/.local/share/numera-wiz"
```

## 1. Inspect media and run `doctor`

Check bundled FFmpeg/ffprobe `9.1` readiness without touching a GPU or display:

```sh
"$CLI" --data-dir "$DATA" doctor
"$CLI" --data-dir "$DATA" logs status
```

Probe one file (read-only, bounded timeout):

```sh
"$CLI" --data-dir "$DATA" media probe /media/input.mkv --probe-timeout-seconds 30
```

Register a file before planning edits or cleanups:

```sh
"$CLI" --data-dir "$DATA" access replay-scope create
"$CLI" --data-dir "$DATA" assets register /media/input.mkv \
  --probe-timeout-seconds 30 \
  --replay-scope "<scope>" \
  --idempotency-key "reg-input-1"
```

## 2. Probe and benchmark GPU acceleration

Verify every advertised backend with live FFmpeg checks (`CUDA`/`NVENC`, `Vulkan Video`, `AMD AMF`, `Intel QSV`, `VAAPI`, `D3D11VA`):

```sh
"$CLI" --data-dir "$DATA" gpu status --probe
```

Configure zero-copy throughput mode with automatic CPU fallback:

```sh
"$CLI" --data-dir "$DATA" gpu configure \
  --mode max-throughput \
  --backend auto \
  --zero-copy true \
  --playback true \
  --decode true \
  --filters true \
  --encode true \
  --allow-cpu-fallback true
```

Benchmark the active GPU encoder against CPU baseline:

```sh
"$CLI" --data-dir "$DATA" gpu benchmark --codec h264 --frames 60
"$CLI" --data-dir "$DATA" gpu benchmark --codec hevc --frames 60 --width 1920 --height 1080
```

Reset GPU policy to defaults:

```sh
"$CLI" --data-dir "$DATA" gpu configure --reset
```

## 3. Browse, plan, and apply the 481 effects

List GPU-capable runnable video effects matching a search term:

```sh
"$CLI" --data-dir "$DATA" effects list \
  --domain video \
  --search blur \
  --gpu-only \
  --runnable-only \
  --limit 25
```

Inspect one effect's metadata, FFmpeg filter lowering, and alternatives:

```sh
"$CLI" --data-dir "$DATA" effects inspect "<capability-id>"
```

Plan an effect route (read-only, no project mutation):

```sh
"$CLI" --data-dir "$DATA" effects plan "<capability-id>" \
  --param strength=0.6 \
  --prefer-gpu \
  --width 1920 \
  --height 1080
```

Apply an effect to a project clip:

```sh
"$CLI" --data-dir "$DATA" effects apply "<capability-id>" \
  --project "<project-id>" \
  --clip "<clip-id>" \
  --param strength=0.6 \
  --prefer-gpu
```

## 4. Lossless stream cleanup (MuxCls)

Keep wanted video/audio/subtitle tracks and clean tags/dispositions without re-encoding. Put the cleanup intent in a JSON file and run `streams clean`, then submit the reviewed plan:

```sh
"$CLI" --data-dir "$DATA" streams report --asset "<asset-id>"
"$CLI" --data-dir "$DATA" streams clean --file clean.json > review.json
"$CLI" --data-dir "$DATA" jobs submit-media \
  --plan-file review.json \
  --replay-scope "<scope>" \
  --idempotency-key "clean-1" \
  --request-id "clean-1"
"$CLI" --data-dir "$DATA" jobs wait "<job-id>" --timeout-seconds 300
```

Check `review.json` before submitting to verify kept streams, dropped streams, and container changes.

## 5. Extract and append tracks

Extract one or more tracks from a registered file:

```sh
"$CLI" --data-dir "$DATA" streams extract --file extract.json
"$CLI" --data-dir "$DATA" streams extract-batch --file extract-batch.json
"$CLI" --data-dir "$DATA" streams extract-folder --file extract-folder.json
```

Append external audio or subtitle tracks losslessly:

```sh
"$CLI" --data-dir "$DATA" streams add --file append.json
```

Replace an existing track with a new source stream:

```sh
"$CLI" --data-dir "$DATA" streams replace --file replace.json
```

## 6. Burn Persian / RTL subtitles

Prepare a JSON spec pointing to a registered video asset and UTF-8 `.srt` or `.ass` subtitle file (using `Vazirmatn` font so Persian shaping, ZWNJ, and RTL marks render accurately):

```sh
"$CLI" --data-dir "$DATA" media burn-subtitles --file caption-fa.json > caption-plan.json
"$CLI" --data-dir "$DATA" jobs submit-media \
  --plan-file caption-plan.json \
  --replay-scope "<scope>" \
  --idempotency-key "burn-fa-1" \
  --request-id "burn-fa-1"
"$CLI" --data-dir "$DATA" jobs wait "<job-id>" --timeout-seconds 600
```

## 7. Measure and normalize audio loudness

Measure loudness first without modifying the file:

```sh
"$CLI" --data-dir "$DATA" media analyze-loudness --asset "<asset-id>" --stream 1
"$CLI" --data-dir "$DATA" media analyze-volume --asset "<asset-id>" --stream 1
```

Review a normalization plan, then submit:

```sh
"$CLI" --data-dir "$DATA" media normalize --file normalize.json > norm-plan.json
"$CLI" --data-dir "$DATA" jobs submit-media \
  --plan-file norm-plan.json \
  --replay-scope "<scope>" \
  --idempotency-key "norm-1" \
  --request-id "norm-1"
"$CLI" --data-dir "$DATA" jobs wait "<job-id>" --timeout-seconds 300
```

## 8. Cut, join, and retime

Cut by original packet boundaries (lossless copy) and drop chapters:

```sh
"$CLI" --data-dir "$DATA" media cut \
  --asset "<asset-id>" \
  --start 1/2 \
  --end 3/2 \
  --out /media/out/cut.mkv \
  --drop-chapters
```

Join 2 to 8 compatible registered clips:

```sh
"$CLI" --data-dir "$DATA" media join --file join.json > join-plan.json
```

Retime one clip and review frame timing before encoding:

```sh
"$CLI" --data-dir "$DATA" media retime --file retime.json > retime-plan.json
```

Submit any returned plan using `jobs submit-media` as shown above.

## 9. Batch-encode a folder

Plan and execute a bounded folder batch so every file gets tracked progress and safe partial-failure reporting (exit code `9` if some files fail):

```sh
"$CLI" --data-dir "$DATA" batches plan-folder --file folder-encode.json > batch-plan.json
"$CLI" --data-dir "$DATA" batches plan-inspect --file batch-plan.json
"$CLI" --data-dir "$DATA" batches encode-folder --file folder-encode.json
"$CLI" --data-dir "$DATA" batches wait "<batch-id>" --timeout-seconds 1800
```

Inspect or cancel an active batch:

```sh
"$CLI" --data-dir "$DATA" batches inspect --id "<batch-id>"
"$CLI" --data-dir "$DATA" batches cancel --id "<batch-id>"
```

## 10. Invoke mandate operations directly with `op`

Any command ID in `CD01` to `CD34` runs directly through `op`.

Update application settings (`CD01`):

```powershell
& $cli --data-dir $data op settings.update --params '{"cache_limit_mb":4096}'
```

Export captions (`CD05`):

```powershell
& $cli --data-dir $data op captions.export --params '{"project_id":"<proj-id>","track_id":"<track-id>","format":"srt","output_path":"D:\\Media\\Out\\fa.srt"}'
```

Create a multicam group (`CD15`):

```powershell
& $cli --data-dir $data op multicam.create --file 'D:\Media\Jobs\multicam.json'
```

Inspect parameter schemas first whenever you need exact fields for a command ID:

```powershell
& $cli --data-dir $data commands schema --id captions.export
```

## Next steps

- [CLI reference](reference.md) for all command groups and `CD01` to `CD34`
- [Agent setup](../agents/setup.md) for scoped profiles and MCP configs
- [GUI guide](../gui/guide.md) for matching desktop and browser panels
