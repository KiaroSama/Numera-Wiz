//! Full packet reads use bounded record framing and per-stream incremental digests.
mod codec;

pub(super) use codec::verify_codec;
use codec::{CodecChange, verify_codec_fields};

mod temporal_observations;
use temporal_observations::validate_cut;
pub(super) use temporal_observations::{
    AudioPacketFact, audio_packet_facts, check_cut, check_cuts, check_join_clock, pcm_frames,
    verify_avc_timing, verify_join,
};

use crate::{Engine, ExecutionEvent, Observer, admission};
use nw_domain::{
    DomainError, Result,
    records::{MediaProbe, Plan},
    time::{Rational, TimeRange},
};
use nw_platform::files::SourceStamp;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    io::Seek,
    path::Path,
    sync::{Arc, Mutex},
};
use tokio_util::sync::CancellationToken;

pub const SCOPE: &str = "Full byte digest for unchanged copy. Remux requires full per-stream packet payload, exact original-clock timestamps, flags, codec/extradata, exposed side data and all authored tags. Matroska omits its explicit undefined stream language (und) from probe tags; this omission is the only admitted language normalization. Matroska duration tags are regenerated from the verified packet clock; a generated container encoder tag is allowed where no authored value is retained. Canonical decoded reframing and unexposed raw side-data qualification remain pending.";

fn invalid(message: &str) -> DomainError {
    DomainError::new("VERIFICATION_FAILED", message)
}

#[derive(Default)]
struct StreamDigest {
    hash: Sha256,
    presentation: Sha256,
    packets: u64,
    bytes: u64,
    first_payload_sha256: Option<String>,
    first: Option<(Rational, bool)>,
    last_pts: Option<Rational>,
    last_end: Option<Rational>,
    irregular_clock: bool,
}

/// Frame one bounded ffprobe JSON object at a time, including nested side data.
pub(super) struct ProbeRecords {
    root: &'static [u8],
    phase: u8,
    prefix: Vec<u8>,
    record: Vec<u8>,
    depth: usize,
    quoted: bool,
    escaped: bool,
}

struct Ledger {
    records: ProbeRecords,
    clocks: BTreeMap<u32, Rational>,
    streams: BTreeMap<u32, StreamDigest>,
    window: Option<TimeRange>,
    shift: Rational,
}

impl Ledger {
    fn new(probe: &MediaProbe, window: Option<TimeRange>) -> Result<Self> {
        let clocks = probe
            .streams
            .iter()
            .map(|stream| stream_clock(probe, stream.index).map(|clock| (stream.index, clock)))
            .collect::<Result<BTreeMap<_, _>>>()?;
        Ok(Self::with_clocks(clocks, window))
    }

    fn with_clocks(clocks: BTreeMap<u32, Rational>, window: Option<TimeRange>) -> Self {
        Self {
            records: ProbeRecords::new(b"{\"packets\":["),
            clocks,
            streams: BTreeMap::new(),
            window,
            shift: Rational::ZERO,
        }
    }

    fn feed(&mut self, bytes: &[u8]) -> Result<()> {
        let Self {
            records,
            clocks,
            streams,
            window,
            shift,
        } = self;
        records.feed(bytes, |value| {
            Self::packet(clocks, streams, *window, *shift, &value)
        })
    }

    fn packet(
        clocks: &BTreeMap<u32, Rational>,
        streams: &mut BTreeMap<u32, StreamDigest>,
        window: Option<TimeRange>,
        shift: Rational,
        value: &Value,
    ) -> Result<()> {
        let index = value["stream_index"]
            .as_u64()
            .and_then(|n| u32::try_from(n).ok())
            .ok_or_else(|| invalid("Invalid packet stream index"))?;
        let clock = *clocks
            .get(&index)
            .ok_or_else(|| invalid("Packet references an unobserved stream"))?;
        let pts = timestamp(&value["pts"], clock)?;
        let dts = timestamp(&value["dts"], clock)?;
        if let Some(window) = window {
            let pts = pts
                .ok_or_else(|| invalid("Packet cuts require an original presentation timestamp"))?;
            if !window.contains(pts) {
                return Ok(());
            }
            if dts != Some(pts) {
                return Err(DomainError::new(
                    "COPY_BOUNDARY_UNQUALIFIED",
                    "This packet cut needs identical presentation and decode times",
                ));
            }
        }
        let hash = packet_sha256(&value["data_hash"])?;
        let size = integer(&value["size"])?.ok_or_else(|| invalid("Missing packet size"))?;
        let size = u64::try_from(size).map_err(|_| invalid("Negative packet size"))?;
        let duration = timestamp(&value["duration"], clock)?;
        let flags = value["flags"]
            .as_str()
            .ok_or_else(|| invalid("Missing packet flags"))?;
        let shift_timestamp =
            |time: Option<Rational>| time.map(|time| time.checked_add(shift)).transpose();
        let pts = shift_timestamp(pts)?;
        let dts = shift_timestamp(dts)?;
        let record = canonical(json!([
            hash,
            size.to_string(),
            flags,
            pts,
            dts,
            duration,
            value.get("side_data_list")
        ]));
        let bytes =
            serde_json::to_vec(&record).map_err(|_| invalid("Packet digest encoding failed"))?;
        let stream = streams.entry(index).or_default();
        if stream.packets == 0 {
            stream.first = pts.map(|pts| (pts, flags.starts_with('K')));
            stream.first_payload_sha256 = Some(hash[7..].to_owned());
        }
        if let Some((pts, end)) = pts
            .zip(duration)
            .filter(|(_, duration)| *duration > Rational::ZERO)
            .and_then(|(pts, duration)| pts.checked_add(duration).ok().map(|end| (pts, end)))
        {
            stream.irregular_clock |=
                dts != Some(pts) || stream.last_pts.is_some_and(|last| pts <= last);
            stream.last_pts = Some(pts);
            stream.last_end = Some(stream.last_end.map_or(end, |previous| previous.max(end)));
        } else {
            stream.irregular_clock = true;
        }
        stream.packets = stream
            .packets
            .checked_add(1)
            .ok_or_else(|| invalid("Packet count overflow"))?;
        stream.bytes = stream
            .bytes
            .checked_add(size)
            .ok_or_else(|| invalid("Packet byte count overflow"))?;
        if let Some(pts) = pts {
            stream.presentation.update(pts.numerator().to_be_bytes());
            stream.presentation.update(pts.denominator().to_be_bytes());
        }
        stream.hash.update((bytes.len() as u64).to_be_bytes());
        stream.hash.update(bytes);
        Ok(())
    }

    fn finish(&self) -> Result<()> {
        self.records.finish()
    }
}

pub(super) fn stream_clock(probe: &MediaProbe, index: u32) -> Result<Rational> {
    let (num, den) = probe
        .stream_details
        .get(&index)
        .and_then(|row| row["time_base"].as_str())
        .and_then(|clock| clock.split_once('/'))
        .ok_or_else(|| invalid("A frozen stream time base is required"))?;
    let clock = Rational::new(
        num.parse()
            .map_err(|_| invalid("Invalid clock numerator"))?,
        den.parse()
            .map_err(|_| invalid("Invalid clock denominator"))?,
    )?;
    if clock <= Rational::ZERO {
        return Err(invalid("A positive stream time base is required"));
    }
    Ok(clock)
}

impl ProbeRecords {
    pub(super) fn new(root: &'static [u8]) -> Self {
        Self {
            root,
            phase: 0,
            prefix: Vec::new(),
            record: Vec::new(),
            depth: 0,
            quoted: false,
            escaped: false,
        }
    }

    pub(super) fn feed(
        &mut self,
        bytes: &[u8],
        mut accept: impl FnMut(Value) -> Result<()>,
    ) -> Result<()> {
        for &byte in bytes {
            match self.phase {
                0 => {
                    if byte.is_ascii_whitespace() {
                        continue;
                    }
                    self.prefix.push(byte);
                    if self.prefix.len() > 32 {
                        return Err(invalid("Unexpected ffprobe JSON header"));
                    }
                    if byte == b'[' {
                        if self.prefix != self.root {
                            return Err(invalid("Unexpected ffprobe JSON root"));
                        }
                        self.phase = 1;
                    }
                }
                1 | 5 => {
                    if byte.is_ascii_whitespace() {
                        continue;
                    }
                    if byte == b']' && self.phase == 1 {
                        self.phase = 4;
                    } else if byte == b'{' {
                        self.record.push(byte);
                        self.depth = 1;
                        self.phase = 2;
                    } else {
                        return Err(invalid("Expected a ffprobe JSON object"));
                    }
                }
                2 => {
                    if self.record.len() >= 64 * 1024 {
                        return Err(DomainError::new(
                            "RESOURCE_LIMIT",
                            "One ffprobe record exceeded 64 KiB",
                        ));
                    }
                    self.record.push(byte);
                    if self.quoted {
                        if self.escaped {
                            self.escaped = false;
                        } else if byte == b'\\' {
                            self.escaped = true;
                        } else if byte == b'"' {
                            self.quoted = false;
                        }
                    } else {
                        match byte {
                            b'"' => self.quoted = true,
                            b'{' | b'[' => {
                                self.depth += 1;
                                if self.depth > 64 {
                                    return Err(invalid("ffprobe JSON nesting exceeded 64"));
                                }
                            }
                            b'}' | b']' => {
                                self.depth = self
                                    .depth
                                    .checked_sub(1)
                                    .ok_or_else(|| invalid("Unbalanced ffprobe JSON"))?;
                                if self.depth == 0 {
                                    let value = serde_json::from_slice(&self.record)
                                        .map_err(|_| invalid("Invalid ffprobe JSON record"))?;
                                    accept(value)?;
                                    self.record.clear();
                                    self.phase = 3;
                                }
                            }
                            _ => {}
                        }
                    }
                }
                3 => {
                    if byte.is_ascii_whitespace() {
                        continue;
                    }
                    match byte {
                        b',' => self.phase = 5,
                        b']' => self.phase = 4,
                        _ => return Err(invalid("Unexpected bytes after an ffprobe record")),
                    }
                }
                4 => {
                    if byte.is_ascii_whitespace() {
                        continue;
                    }
                    if byte != b'}' {
                        return Err(invalid("Unexpected ffprobe JSON suffix"));
                    }
                    self.phase = 6;
                }
                6 if byte.is_ascii_whitespace() => {}
                _ => return Err(invalid("Trailing ffprobe output bytes")),
            }
        }
        Ok(())
    }

    pub(super) fn finish(&self) -> Result<()> {
        if self.phase != 6 {
            return Err(invalid("Truncated ffprobe JSON"));
        }
        Ok(())
    }
}

pub(crate) fn packet_sha256(value: &Value) -> Result<&str> {
    let hash = value
        .as_str()
        .ok_or_else(|| invalid("Missing packet SHA-256"))?;
    if !hash.starts_with("SHA256:")
        || hash.len() != 71
        || !hash[7..].bytes().all(|byte| byte.is_ascii_hexdigit())
    {
        return Err(invalid("Invalid packet SHA-256"));
    }
    Ok(hash)
}

pub(crate) fn integer(value: &Value) -> Result<Option<i64>> {
    if value.is_null() || value.as_str() == Some("N/A") {
        return Ok(None);
    }
    if let Some(number) = value.as_i64() {
        return Ok(Some(number));
    }
    value
        .as_str()
        .ok_or_else(|| invalid("Expected an integer packet field"))?
        .parse()
        .map(Some)
        .map_err(|_| invalid("Invalid integer packet field"))
}

pub(crate) fn timestamp(value: &Value, clock: Rational) -> Result<Option<Rational>> {
    integer(value)?
        .map(|ticks| Rational::new(ticks, 1)?.checked_mul(clock))
        .transpose()
}

fn canonical(value: Value) -> Value {
    match value {
        Value::Object(map) => Value::Object(
            map.into_iter()
                .collect::<BTreeMap<_, _>>()
                .into_iter()
                .map(|(key, value)| (key, canonical(value)))
                .collect(),
        ),
        Value::Array(values) => Value::Array(values.into_iter().map(canonical).collect()),
        other => other,
    }
}

async fn scan(
    engine: &Engine,
    path: &Path,
    probe: &MediaProbe,
    cancel: CancellationToken,
    observer: &Observer,
    deadline: nw_domain::execution::DeadlinePolicy,
    window: Option<TimeRange>,
) -> Result<Ledger> {
    scan_into(
        engine,
        path,
        Ledger::new(probe, window)?,
        cancel,
        observer,
        deadline,
    )
    .await
}

async fn scan_into(
    engine: &Engine,
    path: &Path,
    ledger: Ledger,
    cancel: CancellationToken,
    observer: &Observer,
    deadline: nw_domain::execution::DeadlinePolicy,
) -> Result<Ledger> {
    let input = open_packet_input(path, &cancel).await?;
    scan_admitted(engine, input, ledger, cancel, observer, deadline).await
}

async fn scan_admitted(
    engine: &Engine,
    input: admission::Input,
    ledger: Ledger,
    cancel: CancellationToken,
    observer: &Observer,
    deadline: nw_domain::execution::DeadlinePolicy,
) -> Result<Ledger> {
    let ledger = Arc::new(Mutex::new(ledger));
    let consumer = ledger.clone();
    consume_admitted_packets(
        engine,
        input,
        None,
        cancel,
        observer,
        deadline,
        move |bytes| {
            consumer
                .lock()
                .map_err(|_| invalid("Packet parser lock poisoned"))?
                .feed(bytes)
        },
    )
    .await?;
    let ledger = take_observation(ledger)?;
    ledger.finish()?;
    Ok(ledger)
}

fn take_observation<T>(value: Arc<Mutex<T>>) -> Result<T> {
    Arc::try_unwrap(value)
        .map_err(|_| invalid("Packet consumer did not finish"))?
        .into_inner()
        .map_err(|_| invalid("Packet parser lock poisoned"))
}

async fn consume_packets(
    engine: &Engine,
    path: &Path,
    cancel: CancellationToken,
    observer: &Observer,
    deadline: nw_domain::execution::DeadlinePolicy,
    consume: impl FnMut(&[u8]) -> Result<()> + Send + 'static,
) -> Result<()> {
    let input = open_packet_input(path, &cancel).await?;
    consume_admitted_packets(engine, input, None, cancel, observer, deadline, consume)
        .await
        .map(|_| ())
}

async fn open_packet_input(path: &Path, cancel: &CancellationToken) -> Result<admission::Input> {
    let source = path.to_owned();
    let admission_cancel = cancel.clone();
    crate::blocking(move || admission::open(&source, &admission_cancel)).await
}

async fn consume_admitted_packets(
    engine: &Engine,
    input: admission::Input,
    selection: Option<&str>,
    cancel: CancellationToken,
    observer: &Observer,
    deadline: nw_domain::execution::DeadlinePolicy,
    consume: impl FnMut(&[u8]) -> Result<()> + Send + 'static,
) -> Result<nw_platform::process::RunOutput> {
    let mut args = [
        "-v",
        "error",
        "-max_alloc",
        "67108864",
        "-show_packets",
        "-show_data_hash",
        "sha256",
        "-show_entries",
        "packet=stream_index,pts,dts,duration,size,flags,data_hash:packet_side_data",
        "-of",
        "json=string_validation=fail",
    ]
    .map(str::to_owned)
    .to_vec();
    if let Some(selection) = selection {
        args.extend(["-select_streams".into(), selection.into()]);
    }
    args.extend(input.options());
    args.extend(["-i".into(), "fd:".into()]);
    let mut prepared = vec![engine.ffprobe.path.clone()];
    prepared.extend(args.clone());
    observer(ExecutionEvent::Prepared(prepared)).await?;
    let ticket = engine.process_budget.acquire(&cancel).await?;
    let process = nw_platform::process::stream_readonly_with_policy(
        Path::new(&engine.ffprobe.path),
        &args,
        deadline,
        input.file,
        Box::new(consume),
        cancel,
    )
    .await;
    ticket.finish(process)
}

#[derive(Clone, Copy)]
pub(super) enum PacketFiles<'a> {
    Paths(&'a Path),
    HeldMp4 {
        source: &'a SourceStamp,
        output: &'a SourceStamp,
    },
}

fn mp4_packet_input(stamp: &SourceStamp) -> Result<admission::Input> {
    let mut file = stamp.try_clone_file()?;
    file.rewind().map_err(crate::io_error)?;
    Ok(admission::Input {
        file,
        demuxer: "mov",
    })
}

pub(super) async fn verify(
    engine: &Engine,
    plan: &Plan,
    files: PacketFiles<'_>,
    observed: &MediaProbe,
    additional_paths: &[&Path],
    cancel: CancellationToken,
    observer: &Observer,
) -> Result<String> {
    if additional_paths.len() != plan.added_tracks.len() {
        return Err(invalid(
            "Staged input count differs from the frozen stream map",
        ));
    }
    let layout = nw_domain::track_append::output_layout(&plan.resolution, &plan.added_tracks);
    let attachment = plan.cover_to_attach();
    if layout.clone().count() + usize::from(attachment.is_some()) != observed.streams.len() {
        return Err(invalid(
            "Output stream count differs from the frozen stream map",
        ));
    }
    let operation = plan.execution_limits.clone().unwrap_or_default().operation;
    let primary = (Path::new(&plan.source.identity.path), &plan.source.probe);
    let additional = additional_paths
        .iter()
        .zip(&plan.added_tracks)
        .map(|(path, input)| (*path, &input.source.probe));
    let mut inputs = Vec::with_capacity(1 + additional_paths.len());
    for (index, (source_path, probe)) in std::iter::once(primary).chain(additional).enumerate() {
        let ledger = Ledger::new(probe, plan.packet_cut)?;
        let input = if let (0, PacketFiles::HeldMp4 { source, .. }) = (index, files) {
            mp4_packet_input(source)?
        } else {
            open_packet_input(source_path, &cancel).await?
        };
        let ledger =
            scan_admitted(engine, input, ledger, cancel.clone(), observer, operation).await?;
        if let Some(range) = plan.packet_cut {
            validate_cut(&ledger, probe, range)?;
        }
        inputs.push((ledger, probe));
    }
    let ledger = Ledger::new(observed, None)?;
    let input = match files {
        PacketFiles::Paths(output) => open_packet_input(output, &cancel).await?,
        PacketFiles::HeldMp4 { output, .. } => mp4_packet_input(output)?,
    };
    let output = scan_admitted(engine, input, ledger, cancel.clone(), observer, operation).await?;
    let mut packets = 0u64;
    let mut bytes = 0u64;
    for ((slot, stream), actual) in layout.zip(&observed.streams) {
        let (source, probe) = &inputs[slot];
        let output_index = actual.index;
        let name = format!("Input {slot} stream {}", stream.index);
        let left = source.streams.get(&stream.index);
        let right = output.streams.get(&output_index);
        if slot == 0
            && plan
                .subtitle_burn
                .as_ref()
                .is_some_and(|burn| burn.video_stream == stream.index)
        {
            let same_clock = left.zip(right).is_some_and(|(left, right)| {
                left.first.is_some()
                    && left.packets == right.packets
                    && left.presentation.clone().finalize() == right.presentation.clone().finalize()
            });
            if !same_clock {
                return Err(invalid(
                    "Rendered caption video does not preserve the original frame presentation sequence",
                ));
            }
            crate::subtitle_burn::verify_picture(plan, observed, output_index)?;
            continue;
        }
        if slot == 0
            && plan
                .audio_normalization
                .iter()
                .any(|track| track.request.stream_index == stream.index)
        {
            let samples_match = left.zip(right).is_some_and(|(left, right)| {
                left.bytes > 0
                    && left.bytes == right.bytes
                    && left.first.map(|v| v.0) == right.first.map(|v| v.0)
            });
            if !samples_match {
                return Err(invalid(
                    "Normalized PCM sample count or start differs from the original",
                ));
            }
            verify_codec(probe, stream.index, observed, output_index, &name)?;
            continue;
        }
        match (left, right) {
            (Some(left), Some(right))
                if left.packets == right.packets
                    && left.bytes == right.bytes
                    && left.hash.clone().finalize() == right.hash.clone().finalize() =>
            {
                packets = packets
                    .checked_add(left.packets)
                    .ok_or_else(|| invalid("Packet count overflow"))?;
                bytes = bytes
                    .checked_add(left.bytes)
                    .ok_or_else(|| invalid("Packet byte count overflow"))?;
            }
            (None, None) => {}
            _ => {
                return Err(invalid(&format!(
                    "{name} packet payload, timing, flags or exposed side data changed"
                )));
            }
        }
        let codec_change = if slot == 0
            && plan
                .video_signaling
                .is_some_and(|patch| patch.target().0 == stream.index)
        {
            CodecChange::Range
        } else if slot == 0
            && plan
                .video_sample_aspect_ratio
                .is_some_and(|patch| patch.target().0 == stream.index)
        {
            CodecChange::SampleAspectRatio
        } else {
            CodecChange::Unchanged
        };
        verify_codec_fields(
            probe,
            stream.index,
            observed,
            output_index,
            &name,
            codec_change,
        )?;
    }
    if let Some(cover) = attachment {
        let expected_bytes = cover.payload_bytes()?;
        let image = observed
            .streams
            .last()
            .and_then(|stream| output.streams.get(&stream.index));
        if !image.is_some_and(|image| {
            image.packets == 1
                && image.bytes == expected_bytes
                && image.first_payload_sha256.as_deref()
                    == Some(cover.source.identity.sha256.as_str())
        }) {
            return Err(invalid(
                "The attached cover does not match the exact registered image payload",
            ));
        }
        return Ok(format!(
            "Verified {packets} retained original packets and their clocks, original codec parameters and metadata, and the exact {expected_bytes}-byte registered cover attachment."
        ));
    }
    if plan.video_signaling.is_some() || plan.video_sample_aspect_ratio.is_some() {
        return Ok(format!(
            "Full packet read: {packets} retained packets and {bytes} payload bytes; SHA-256 payloads, exact original-clock timing, flags and ffprobe-exposed side data matched. All unselected codec parameters and extradata matched."
        ));
    }
    Ok(format!(
        "Full packet read: {packets} retained packets and {bytes} payload bytes; SHA-256 payloads, exact original-clock PTS/DTS/duration, flags, codec parameters/extradata and ffprobe-exposed side data matched. No decoded fallback or unexposed raw side-data identity claim."
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    fn ledger() -> Ledger {
        Ledger {
            records: ProbeRecords::new(b"{\"packets\":["),
            clocks: [(0, Rational::new(1, 1000).unwrap())].into(),
            streams: BTreeMap::new(),
            window: None,
            shift: Rational::ZERO,
        }
    }
    #[test]
    fn packet_json_is_incremental_bounded_and_complete() {
        let text = format!(
            r#"{{"packets":[{{"stream_index":0,"pts":-1,"dts":-2,"duration":10,"size":"12","flags":"K__","data_hash":"SHA256:{}","side_data_list":[{{"side_data_type":"a}}b\\\"c"}}]}}]}}"#,
            "a".repeat(64)
        );
        for width in [1, 2, 7, 8192] {
            let mut parser = ledger();
            for chunk in text.as_bytes().chunks(width) {
                parser.feed(chunk).unwrap();
            }
            parser.finish().unwrap();
            assert_eq!(parser.streams[&0].packets, 1);
        }
        let mut parser = ledger();
        parser.feed(b"{\"packets\":[{").unwrap();
        assert!(parser.finish().is_err());
        assert_eq!(
            parser.feed(&vec![b' '; 65536]).unwrap_err().code,
            "RESOURCE_LIMIT"
        );
        let mut parser = ledger();
        assert!(parser.feed(b"{\"packets\":[{},]}").is_err());
        let mut parser = ProbeRecords::new(b"{\"frames\":[");
        let recording = br#"{"frames":[{"stream_index":0,"pts":503,"side_data_list":[{"timecodes":[{"value":"01:02:03:04"}]}]}]}"#;
        let mut frames = Vec::new();
        for chunk in recording.chunks(3) {
            parser
                .feed(chunk, |frame| {
                    frames.push(frame);
                    Ok(())
                })
                .unwrap();
        }
        parser.finish().unwrap();
        assert_eq!(frames[0]["pts"], 503);

        let reviewed = json!({
            "width":1920, "height":1080, "sample_aspect_ratio":"1:1",
            "pix_fmt":"yuv420p", "interlaced_frame":0, "color_range":"tv",
            "color_space":"bt709", "color_primaries":"bt709", "color_transfer":"bt709"
        });
        let layout = crate::avc_export::NvencFrameLayout::from_reviewed(&reviewed).unwrap();
        assert!(layout.matches(&reviewed));
        crate::avc_export::exercise_h264_nvenc_readback();
        for (field, changed) in [
            ("width", json!(1280)),
            ("height", json!(720)),
            ("sample_aspect_ratio", json!("2:1")),
            ("pix_fmt", json!("yuv420p10le")),
            ("interlaced_frame", json!(1)),
            ("color_range", json!("pc")),
            ("color_space", json!("bt2020nc")),
            ("color_primaries", json!("bt2020")),
            ("color_transfer", json!("smpte2084")),
            ("color_transfer", Value::Null),
        ] {
            let mut altered = reviewed.clone();
            altered[field] = changed;
            assert!(
                !layout.matches(&altered),
                "Changed NVENC frame field {field}"
            );
        }
    }
    #[test]
    fn packet_clock_comparison_uses_exact_rationals() {
        assert_eq!(
            timestamp(&json!(9000), Rational::new(1, 90000).unwrap()).unwrap(),
            timestamp(&json!(100), Rational::new(1, 1000).unwrap()).unwrap()
        );
        assert_ne!(
            timestamp(&json!(9001), Rational::new(1, 90000).unwrap()).unwrap(),
            timestamp(&json!(100), Rational::new(1, 1000).unwrap()).unwrap()
        );
    }
}
