//! Download prepared preview bytes using the same owner and access profile.
mod program;
use super::{NativeClient, bounded_json};
use anyhow::Result;
use nw_domain::{
    DomainError,
    commands::{self, Request, Response},
    download::{SaveControl, SaveSession},
    preview::{
        MAX_SOURCE_SEGMENT_BYTES, MAX_SOURCE_SEGMENT_FRAGMENTS, PROGRAM_PLAYBACK_COMMAND,
        PROGRAM_SEGMENT_COMMAND, ProgramSegment, ProgramSegmentInput, SOURCE_SEGMENT_SECONDS,
        SegmentPlayback, SourceSegment, SourceSegmentInput,
        program_delivery::{from_manifest, mp4_mime},
    },
    projects::validate_id,
    time::{Rational, TimeRange},
};
#[cfg(feature = "desktop")]
pub(super) use program::ProgramMonitorConnection;
use reqwest::{StatusCode, header};
use serde_json::Value;
use std::{
    path::{Path, PathBuf},
    sync::Arc,
};

fn invalid(message: &str) -> DomainError {
    DomainError::new("INVALID_RESPONSE", message)
}

fn sha256(value: &str) -> bool {
    value.len() == 64
        && value
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
}

fn select_playback(request: &Request, result: &Value) -> nw_domain::Result<SegmentPlayback> {
    let (playback, audio) = match request.command.id.as_str() {
        "previews.source_segment" => {
            let selected: SourceSegmentInput = commands::parse(request.params.clone())?;
            let manifest: SourceSegment = commands::parse(result.clone())?;
            let range = TimeRange {
                start: Rational::ZERO,
                end: Rational::new(SOURCE_SEGMENT_SECONDS, 1)?,
            };
            if manifest.selection != selected
                || manifest.requested_range != range
                || !sha256(&manifest.source_sha256)
            {
                return Err(invalid(
                    "Source preview changed the selected asset, streams or range",
                ));
            }
            (manifest.into(), selected.audio_stream.is_some())
        }
        PROGRAM_SEGMENT_COMMAND => {
            let selected: ProgramSegmentInput = commands::parse(request.params.clone())?;
            let manifest: ProgramSegment = commands::parse(result.clone())?;
            if request.project.as_ref().map(|project| project.id.as_str())
                != Some(manifest.project_id.as_str())
                || manifest.selection != selected
                || !sha256(&manifest.capture_sha256)
            {
                return Err(invalid(
                    "Program preview changed the selected project, revision or range",
                ));
            }
            (manifest.playback, true)
        }
        _ => return Err(invalid("Command does not return a retained preview")),
    };
    if validate_id(&playback.segment_id).is_err()
        || !(1..=MAX_SOURCE_SEGMENT_BYTES).contains(&(playback.bytes as usize))
        || !sha256(&playback.sha256)
        || !mp4_mime(&playback.mime_type, audio)
        || !(1..=MAX_SOURCE_SEGMENT_FRAGMENTS).contains(&playback.fragments.len())
        || playback.expires_in_seconds == 0
    {
        return Err(invalid("Preview manifest is outside the admitted profile"));
    }
    let mut offset = 0u32;
    for part in std::iter::once(&playback.initialization).chain(&playback.fragments) {
        if part.offset != offset || part.length == 0 || part.length > playback.bytes - offset {
            return Err(invalid("Preview manifest has invalid fragment extents"));
        }
        offset += part.length;
    }
    if offset != playback.bytes {
        return Err(invalid(
            "Preview fragments do not cover the complete byte count",
        ));
    }
    Ok(playback)
}

impl NativeClient {
    pub(crate) async fn save_preview(
        &self,
        request: &Request,
        path: &Path,
        control: &Arc<SaveControl>,
    ) -> Result<Response> {
        let _session = SaveSession(Arc::clone(control));
        let output = std::path::absolute(path).map_err(nw_platform::files::io_error)?;
        // Reject an existing or unavailable destination before starting media work.
        let output =
            tokio::task::spawn_blocking(move || nw_platform::files::output_path(&output)).await??;
        let (origin, bearer, response) = self.prepare_preview(request, control).await?;
        if !response.ok {
            return Ok(response);
        }
        let result = response
            .result
            .as_ref()
            .ok_or_else(|| invalid("Preview response has no manifest"))?;
        if request.command.id == PROGRAM_PLAYBACK_COMMAND {
            let program = from_manifest(request, result)?;
            self.save_program_preview(&origin, &bearer, program, output, control)
                .await?;
        } else {
            let playback = select_playback(request, result)?;
            self.save_retained_preview(&origin, &bearer, playback, output, control)
                .await?;
        }
        Ok(response)
    }

    async fn prepare_preview(
        &self,
        request: &Request,
        control: &SaveControl,
    ) -> Result<(String, String, Response)> {
        // The prepared bytes live in this owner and are bound to the caller's profile.
        let record = control.interruptible(self.attach()).await??;
        // Drain credential issuance so one-shot cleanup retains every acknowledged token.
        let bearer = self.scoped_token(&record).await?;
        control.check()?;
        let origin = format!("http://127.0.0.1:{}", record.port);
        let prepared = self
            .http
            .post(format!("{origin}/api/v1/commands"))
            .bearer_auth(&bearer)
            .json(request);
        let prepared = control.interruptible(prepared.send()).await??;
        let response: Response =
            commands::parse(control.interruptible(bounded_json(prepared)).await??)?;
        if response.request_id != request.request_id || response.receipt_id.is_some() {
            return Err(invalid("Preview response does not match the selected request").into());
        }
        Ok((origin, bearer, response))
    }

    async fn save_retained_preview(
        &self,
        origin: &str,
        bearer: &str,
        playback: SegmentPlayback,
        output: PathBuf,
        control: &Arc<SaveControl>,
    ) -> Result<()> {
        let transfer = self
            .http
            .get(format!(
                "{origin}/api/v1/previews/{}/mp4",
                playback.segment_id
            ))
            .bearer_auth(bearer)
            .header(header::ACCEPT_ENCODING, "identity");
        let transfer = control.interruptible(transfer.send()).await??;
        let bytes = read_segment(transfer, playback.bytes, control).await?;
        let finishing = Arc::clone(control);
        tokio::task::spawn_blocking(move || {
            nw_platform::download::save_verified_preview(
                &output,
                &bytes,
                &playback.sha256,
                &finishing,
            )
        })
        .await??;
        Ok(())
    }
}

async fn read_segment(
    mut response: reqwest::Response,
    count: u32,
    control: &SaveControl,
) -> Result<Vec<u8>> {
    if response.status() != StatusCode::OK {
        control.interruptible(bounded_json(response)).await??;
        return Err(invalid("Preview did not return a complete response").into());
    }
    if response.content_length() != Some(u64::from(count))
        || response
            .headers()
            .get(header::CONTENT_TYPE)
            .and_then(|value| value.to_str().ok())
            != Some("video/mp4")
        || response.headers().contains_key(header::CONTENT_RANGE)
        || response
            .headers()
            .get(header::CONTENT_ENCODING)
            .is_some_and(|value| value != "identity")
    {
        return Err(invalid("Preview MIME or length differs from its manifest").into());
    }
    let length = count as usize;
    let mut bytes = Vec::with_capacity(length);
    while let Some(chunk) = control.interruptible(response.chunk()).await?? {
        if chunk.len() > length - bytes.len() {
            return Err(invalid("Preview bytes exceed their admitted count").into());
        }
        bytes.extend_from_slice(&chunk);
    }
    if bytes.len() != length {
        return Err(invalid("Preview bytes ended before their admitted count").into());
    }
    Ok(bytes)
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;
    use nw_domain::preview::SegmentBytes;
    use serde_json::json;

    const ID: &str = "10000000-0000-4000-8000-000000000001";

    fn segment(mime_type: &str) -> SegmentPlayback {
        SegmentPlayback {
            segment_id: ID.into(),
            sha256: "a".repeat(64),
            bytes: 16,
            mime_type: mime_type.into(),
            initialization: SegmentBytes {
                offset: 0,
                length: 8,
            },
            fragments: vec![SegmentBytes {
                offset: 8,
                length: 8,
            }],
            expires_in_seconds: 45,
        }
    }

    pub(in crate::client) fn verify_preview_contracts() {
        let source = json!({"asset_id":ID,"video_stream":0,"audio_stream":null});
        let request = Request::query("previews.source_segment", source.clone());
        let playback = segment("video/mp4; codecs=\"avc1.64000c\"");
        let mut manifest = serde_json::to_value(playback).unwrap();
        manifest["selection"] = source;
        manifest["source_sha256"] = json!("b".repeat(64));
        manifest["requested_range"] = json!({
            "start":{"num":"0","den":"1"},"end":{"num":"2","den":"1"}
        });
        assert_eq!(select_playback(&request, &manifest).unwrap().bytes, 16);
        manifest["selection"]["video_stream"] = json!(1);
        assert!(select_playback(&request, &manifest).is_err());
        manifest["selection"]["video_stream"] = json!(0);
        manifest["fragments"][0]["offset"] = json!(7);
        assert!(select_playback(&request, &manifest).is_err());

        let selection = json!({"sequence_id":ID,"revision":"8","range":{
            "start":{"num":"1","den":"4"},"end":{"num":"5","den":"4"}
        }});
        let mut request = Request::query(PROGRAM_SEGMENT_COMMAND, selection.clone());
        request.project = Some(commands::ProjectRef {
            id: ID.into(),
            expected_revision: None,
        });
        let mut manifest = json!({"project_id":ID,"selection":selection,"capture_sha256":"b".repeat(64),
            "playback":segment("video/mp4; codecs=\"avc1.64000c, mp4a.40.2\"")});
        assert_eq!(select_playback(&request, &manifest).unwrap().bytes, 16);
        manifest["selection"]["range"]["end"]["num"] = json!(7.to_string());
        assert!(select_playback(&request, &manifest).is_err());
        super::program::tests::verify_program_manifest();
    }
}
