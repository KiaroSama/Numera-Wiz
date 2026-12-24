//! Mux only the private, reviewed SubRip document and verify its recovered cues.
use super::*;
use nw_domain::{
    media::MuxedCaptions,
    projects::{captions, hash},
    records::MediaProbe,
};

pub(in crate::media) fn stage(
    workspace: &DirectoryStamp,
    captions: &MuxedCaptions,
    args: &mut Vec<String>,
) -> Result<tempfile::NamedTempFile> {
    let mut file = tempfile::Builder::new()
        .prefix(".numera-owned-mixed-caption-")
        .tempfile_in(workspace.path())
        .map_err(files::io_error)?;
    file.write_all(captions.document.as_bytes())
        .map_err(files::io_error)?;
    file.as_file().sync_all().map_err(files::io_error)?;
    args.extend(
        [
            "-protocol_whitelist",
            "file",
            "-format_whitelist",
            "srt",
            "-threads",
            "1",
            "-f",
            "srt",
            "-i",
        ]
        .map(str::to_owned),
    );
    args.push(format!("file:{}", files::path_text(file.path())?));
    Ok(file)
}

pub(in crate::media) fn map(args: &mut Vec<String>, input: usize, captions: &MuxedCaptions) {
    args.extend([
        "-map".into(),
        format!("{input}:s:0"),
        "-c:s".into(),
        "copy".into(),
        "-metadata:s:s:0".into(),
        format!("language={}", captions.matroska_language),
        "-disposition:s:0".into(),
        "0".into(),
    ]);
}

pub(in crate::media) fn verify_declaration(
    probe: &MediaProbe,
    captions: &MuxedCaptions,
) -> Result<()> {
    let stream = probe
        .streams
        .get(2)
        .ok_or_else(|| invalid("Mixed output has no reviewed subtitle declaration"))?;
    let detail = probe
        .stream_details
        .get(&2)
        .ok_or_else(|| invalid("Mixed output subtitle clock is unavailable"))?;
    if detail["time_base"] != "1/1000"
        || stream
            .tags
            .get("language")
            .map(String::as_str)
            .unwrap_or("und")
            != captions.matroska_language
        || !stream.dispositions.is_empty()
    {
        return Err(invalid(
            "Muxed caption clock, language or disposition differs from the review",
        ));
    }
    Ok(())
}

impl Engine {
    pub async fn qualify_subrip_mux(
        &self,
        mut tools: MixedTools,
        cancel: CancellationToken,
    ) -> Result<MixedTools> {
        for (flag, kind, expected) in [
            ("-demuxers", Listing::Demuxers, "srt"),
            ("-muxers", Listing::Muxers, "srt"),
            ("-decoders", Listing::Codecs, "subrip"),
        ] {
            if !listing(self, flag, kind, cancel.clone())
                .await?
                .contains(expected)
            {
                return Err(DomainError::new(
                    "COMPONENT_UNAVAILABLE",
                    "Selected FFmpeg lacks the reviewed SubRip mux and verification route",
                ));
            }
        }
        identities(self, cancel).await?;
        tools.profile_sha256 =
            hash(format!("NumeraWiz.MixedSubripMatroska.v1\0{}", tools.profile_sha256).as_bytes());
        Ok(tools)
    }

    pub(in crate::media) async fn verify_muxed_captions(
        &self,
        source: &SourceStamp,
        captions: &MuxedCaptions,
        remaining: impl Fn() -> Result<Duration>,
        cancel: &CancellationToken,
    ) -> Result<String> {
        let input = admission::from_file(source.try_clone_file()?, cancel)?;
        let mut args = [
            "-hide_banner",
            "-nostdin",
            "-v",
            "error",
            "-xerror",
            "-max_alloc",
            "67108864",
        ]
        .map(str::to_owned)
        .to_vec();
        args.extend(input.options());
        args.extend(
            [
                "-i", "fd:", "-map", "0:s:0", "-c:s", "copy", "-f", "srt", "pipe:1",
            ]
            .map(str::to_owned),
        );
        let (ticket, deadline) = self
            .process_budget
            .acquire_with_time(cancel, remaining)
            .await?;
        let output = ticket.finish(
            process::run_readonly(
                Path::new(&self.ffmpeg.path),
                &args,
                deadline,
                captions::MAX_BYTES + 2,
                input.file,
                cancel.clone(),
            )
            .await,
        )?;
        source.revalidate()?;
        let recovered = std::str::from_utf8(&output.stdout)
            .map_err(|_| invalid("Recovered captions are not UTF-8"))?;
        let actual =
            captions::parse_srt(&captions.source_language, recovered.trim_end_matches('\n'))?;
        let document = actual.document()?;
        if actual.cues.len() != captions.cue_count || document != captions.document {
            return Err(invalid(
                "Muxed caption text or cue intervals differ from the review",
            ));
        }
        Ok(hash(document.as_bytes()))
    }
}
