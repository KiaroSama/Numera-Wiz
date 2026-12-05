//! Check the decoded sample clock before composition uses sample indices.
use super::*;

impl Engine {
    pub(super) async fn verify_staged_pcm_clock(
        &self,
        source: &SourceStamp,
        extent: &AudioExtent,
        shift: i64,
        remaining: impl Fn() -> Result<Duration>,
        cancel: &CancellationToken,
    ) -> Result<()> {
        let origin = extent.stream_start.checked_add(Rational::new(shift, 1)?)?;
        let rate = u128::from(extent.sample_rate);
        let scaled = i128::from(origin.numerator()) * i128::from(extent.sample_rate);
        let denominator = i128::from(origin.denominator());
        // The staged sample clock rescales the original start once.
        let start = u64::try_from((scaled + denominator / 2) / denominator)
            .map_err(|_| unsupported_clock())?;
        let duration_us =
            i64::try_from(((u128::from(extent.samples) + 1) * 1_000_000).div_ceil(rate))
                .map_err(|_| unsupported_clock())?;
        let mut input = source.try_clone_file()?;
        input.rewind().map_err(files::io_error)?;
        let mut args = [
            "-v",
            "error",
            "-max_alloc",
            "67108864",
            "-threads",
            "1",
            "-select_streams",
        ]
        .map(String::from)
        .to_vec();
        args.push(extent.index.to_string());
        args.extend(
            [
                "-show_frames",
                "-show_streams",
                "-show_entries",
                "frame=stream_index,pts,nb_samples:frame_tags=:frame_side_data_list=:frame_side_data=:stream=index,codec_name,sample_rate,channels,time_base:stream_disposition=:stream_tags=:stream_side_data_list=:stream_side_data=",
                "-of",
                "compact=p=1:nk=0",
                "-read_intervals",
            ]
            .map(String::from),
        );
        // Begin without seeking. One extra sample covers microsecond rounding
        // at the exclusive interval end.
        args.push(format!("%+{duration_us}us"));
        args.extend(admission::options("nut"));
        args.extend(["-i", "fd:"].map(String::from));
        let observed = Arc::new(Mutex::new(PcmClock {
            record: Vec::new(),
            start,
            samples: 0,
            needed: extent.samples,
            index: extent.index as u64,
            rate: extent.sample_rate,
            channels: extent.channels,
            found_stream: false,
        }));
        let sink = Arc::clone(&observed);
        let consume = Box::new(move |chunk: &[u8]| {
            sink.lock()
                .map_err(|_| invalid("PCM clock verifier lock failed"))?
                .feed(chunk)
        });
        let (ticket, deadline) = self
            .process_budget
            .acquire_with_time(cancel, remaining)
            .await?;
        let result = process::stream_verified_readonly(
            Path::new(&self.ffprobe.path),
            &args,
            deadline,
            input,
            process::StreamLimits {
                stdout_bytes: 16 * 1024 * 1024,
                stderr_bytes: 4096,
            },
            consume,
            cancel.clone(),
        )
        .await;
        ticket.finish(result)?;
        source.revalidate()?;
        let clock = observed
            .lock()
            .map_err(|_| invalid("PCM clock verifier lock failed"))?;
        if !clock.found_stream || !clock.record.is_empty() || clock.samples < clock.needed {
            return Err(unsupported_clock());
        }
        Ok(())
    }
}

struct PcmClock {
    record: Vec<u8>,
    start: u64,
    samples: u64,
    needed: u64,
    index: u64,
    rate: u32,
    channels: u64,
    found_stream: bool,
}

impl PcmClock {
    fn feed(&mut self, mut bytes: &[u8]) -> Result<()> {
        while !bytes.is_empty() {
            let end = bytes.iter().position(|byte| *byte == b'\n');
            let count = end.unwrap_or(bytes.len());
            if self.record.len() + count > 160 {
                return Err(unsupported_clock());
            }
            self.record.extend_from_slice(&bytes[..count]);
            let Some(end) = end else {
                break;
            };
            let text = std::str::from_utf8(&self.record).map_err(|_| unsupported_clock())?;
            let mut fields = text.trim_end_matches('\r').split('|');
            match fields.next() {
                Some("frame") if !self.found_stream => {
                    let index = number(&mut fields, "stream_index=")?;
                    let pts = number(&mut fields, "pts=")?;
                    let count = number(&mut fields, "nb_samples=")?;
                    if index != self.index || count == 0 {
                        return Err(unsupported_clock());
                    }
                    if self.samples < self.needed {
                        if self.start.checked_add(self.samples) != Some(pts) {
                            return Err(unsupported_clock());
                        }
                        self.samples = self
                            .samples
                            .checked_add(count)
                            .ok_or_else(unsupported_clock)?;
                    }
                }
                Some("stream") if !self.found_stream => {
                    if number(&mut fields, "index=")? != self.index
                        || field(&mut fields, "codec_name=")? != "pcm_s16le"
                        || number(&mut fields, "sample_rate=")? != u64::from(self.rate)
                        || number(&mut fields, "channels=")? != self.channels
                        || field(&mut fields, "time_base=")? != format!("1/{}", self.rate)
                    {
                        return Err(unsupported_clock());
                    }
                    self.found_stream = true;
                }
                _ => return Err(unsupported_clock()),
            }
            if fields.next().is_some() {
                return Err(unsupported_clock());
            }
            self.record.clear();
            bytes = &bytes[end + 1..];
        }
        Ok(())
    }
}

fn field<'a>(fields: &mut std::str::Split<'a, char>, prefix: &str) -> Result<&'a str> {
    fields
        .next()
        .and_then(|text| text.strip_prefix(prefix))
        .ok_or_else(unsupported_clock)
}

fn number(fields: &mut std::str::Split<'_, char>, prefix: &str) -> Result<u64> {
    field(fields, prefix)?
        .parse()
        .map_err(|_| unsupported_clock())
}

fn unsupported_clock() -> DomainError {
    DomainError::new(
        "UNSUPPORTED_SOURCE_CLOCK",
        "Normalized PCM lacks a continuous sample clock through the reviewed source range",
    )
}
