//! Consume the current authorized program stream without initializing a viewer.
use super::{NativeClient, bounded_json, invalid};
use anyhow::Result;
use nw_domain::{
    artifacts::ARTIFACT_CHUNK_BYTES,
    download::SaveControl,
    preview::{
        MAX_PROGRAM_PLAYBACK_BYTES, PROGRAM_PLAYBACK_MAX_SECONDS, ProgramPlaybackRequest,
        program_delivery::{
            PROGRAM_MONITOR_HEADER, PROGRAM_MONITOR_REQUEST, PROGRAM_PATH, mp4_mime,
        },
    },
};
use nw_platform::download::ProgramPreviewCopy;
use reqwest::{StatusCode, header};
use std::{path::PathBuf, sync::Arc, time::Duration};

#[cfg(all(test, feature = "desktop"))]
pub(in crate::client) struct ProgramMonitorConnection {
    http: reqwest::Client,
    url: String,
    bearer: String,
}

#[cfg(all(test, feature = "desktop"))]
impl ProgramMonitorConnection {
    pub(in crate::client) async fn refresh(&self) -> Result<std::time::Instant> {
        use nw_domain::preview::program_delivery::PROGRAM_MONITOR_LEASE_SECONDS;
        let started = std::time::Instant::now();
        let response = self
            .http
            .head(&self.url)
            .bearer_auth(&self.bearer)
            .timeout(Duration::from_secs(2))
            .send()
            .await?;
        anyhow::ensure!(
            response.status() == StatusCode::NO_CONTENT,
            "Program playback authority ended"
        );
        Ok(started + Duration::from_secs(PROGRAM_MONITOR_LEASE_SECONDS))
    }

    pub(in crate::client) async fn close(self) {
        let _response = self
            .http
            .delete(&self.url)
            .bearer_auth(self.bearer)
            .timeout(Duration::from_secs(2))
            .send()
            .await;
    }
}

impl NativeClient {
    pub(super) async fn save_program_preview(
        &self,
        origin: &str,
        bearer: &str,
        input: ProgramPlaybackRequest,
        output: PathBuf,
        control: &Arc<SaveControl>,
    ) -> Result<()> {
        let body = self
            .open_program_response(origin, bearer, &input, false, control)
            .await?;
        let copy =
            tokio::task::spawn_blocking(move || ProgramPreviewCopy::create(&output)).await??;
        let copy = stage_program_copy(body, copy, control).await?;
        let finishing = Arc::clone(control);
        tokio::task::spawn_blocking(move || copy.finish(&finishing)).await??;
        Ok(())
    }

    async fn open_program_response(
        &self,
        origin: &str,
        bearer: &str,
        input: &ProgramPlaybackRequest,
        monitor: bool,
        control: &SaveControl,
    ) -> Result<reqwest::Response> {
        let mut request = self
            .http
            .post(format!("{origin}{PROGRAM_PATH}"))
            .bearer_auth(bearer)
            .header(header::ACCEPT_ENCODING, "identity")
            .timeout(Duration::from_secs(
                PROGRAM_PLAYBACK_MAX_SECONDS as u64 + 65,
            ))
            .json(input);
        if monitor {
            request = request.header(PROGRAM_MONITOR_HEADER, PROGRAM_MONITOR_REQUEST);
        }
        let body = control.interruptible(request.send()).await??;
        if body.status() != StatusCode::OK {
            control.interruptible(bounded_json(body)).await??;
            return Err(invalid("Program playback did not return a complete stream").into());
        }
        if !body
            .headers()
            .get(header::CONTENT_TYPE)
            .and_then(|value| value.to_str().ok())
            .is_some_and(|mime| mp4_mime(mime, true))
            || body.headers().contains_key(header::CONTENT_RANGE)
            || body
                .headers()
                .get(header::CONTENT_ENCODING)
                .is_some_and(|value| value != "identity")
            || body
                .content_length()
                .is_some_and(|length| !(1..=MAX_PROGRAM_PLAYBACK_BYTES).contains(&length))
        {
            return Err(
                invalid("Program playback response is outside the admitted profile").into(),
            );
        }
        Ok(body)
    }

    #[cfg(all(test, feature = "desktop"))]
    pub(in crate::client) async fn stage_monitor_program(
        &self,
        capture: &nw_domain::commands::Request,
        control: &SaveControl,
    ) -> Result<(ProgramPreviewCopy, ProgramMonitorConnection)> {
        use nw_domain::preview::program_delivery::from_manifest;
        let (origin, bearer, response) = self.prepare_preview(capture, control).await?;
        if !response.ok {
            return Err(response
                .error
                .unwrap_or_else(|| invalid("Program monitor preparation failed"))
                .into());
        }
        let result = response
            .result
            .as_ref()
            .ok_or_else(|| invalid("Program response has no manifest"))?;
        let program = from_manifest(capture, result)?;
        let body = self
            .open_program_response(&origin, &bearer, &program, true, control)
            .await?;
        let id = body
            .headers()
            .get(PROGRAM_MONITOR_HEADER)
            .and_then(|value| value.to_str().ok())
            .and_then(|value| uuid::Uuid::parse_str(value).ok())
            .ok_or_else(|| invalid("The owner did not bind a program monitor to the stream"))?;
        let monitor = ProgramMonitorConnection {
            http: self.http.clone(),
            url: format!("{origin}{PROGRAM_PATH}/{id}/monitor"),
            bearer,
        };
        let staged = async {
            let parent = self.root.join("runtime").join("program-monitor");
            let directory = tokio::task::spawn_blocking(move || {
                nw_platform::security::private_directory(&parent)
            })
            .await??;
            let copy = tokio::task::spawn_blocking(move || {
                ProgramPreviewCopy::create_playback(&directory)
            })
            .await??;
            stage_program_copy(body, copy, control).await
        }
        .await;
        match staged {
            Ok(copy) => Ok((copy, monitor)),
            Err(error) => {
                monitor.close().await;
                Err(error)
            }
        }
    }
}

async fn stage_program_copy(
    mut body: reqwest::Response,
    mut copy: ProgramPreviewCopy,
    control: &SaveControl,
) -> Result<ProgramPreviewCopy> {
    while let Some(chunk) = control.interruptible(body.chunk()).await?? {
        for bytes in chunk.chunks(ARTIFACT_CHUNK_BYTES) {
            control.check()?;
            let bytes = bytes.to_vec();
            // Drain each admitted write before considering the next network frame.
            copy = tokio::task::spawn_blocking(move || {
                copy.write(&bytes)?;
                Ok::<_, nw_domain::DomainError>(copy)
            })
            .await??;
        }
    }
    Ok(copy)
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;
    use nw_domain::{
        commands::{self, Request},
        preview::program_delivery::from_manifest,
    };
    use serde_json::json;

    pub(in crate::client::preview_delivery) fn verify_program_manifest() {
        use nw_domain::{
            preview::program_delivery::{
                PROGRAM_AUDIO_RATE, program_audio_boundary, validate_native_monitor_timing,
            },
            time::{Rational, TimeRange},
        };
        let project = "10000000-0000-4000-8000-000000000001";
        let selection = json!({"sequence_id":project,"revision":"19","range":{
            "start":{"num":"1","den":"4"},"end":{"num":"25","den":"4"}
        }});
        let mut request = Request::query(
            nw_domain::preview::PROGRAM_PLAYBACK_COMMAND,
            selection.clone(),
        );
        request.project = Some(commands::ProjectRef {
            id: project.into(),
            expected_revision: None,
        });
        let mut manifest = json!({"method":"POST","path":PROGRAM_PATH,
            "request":{"project_id":project,"selection":selection}});
        assert!(from_manifest(&request, &manifest).is_ok());
        manifest["path"] = json!("/api/v1/commands");
        assert!(from_manifest(&request, &manifest).is_err());
        manifest["path"] = json!(PROGRAM_PATH);
        manifest["request"]["selection"]["revision"] = json!("20");
        assert!(from_manifest(&request, &manifest).is_err());

        let t = |num, den| Rational::new(num, den).unwrap();
        let range = TimeRange {
            start: t(1, 7),
            end: t(2, 7),
        };
        assert!(validate_native_monitor_timing(range, t(7, 1)).is_ok());
        let full = TimeRange {
            start: t(0, 1),
            end: t(600, 1),
        };
        assert!(validate_native_monitor_timing(full, t(60, 1)).is_ok());
        assert!(validate_native_monitor_timing(full, t(61, 1)).is_err());
        assert_eq!(
            program_audio_boundary(full).unwrap().sample_frames,
            28_800_000
        );
        let ntsc = TimeRange {
            start: t(1001, 30000),
            end: t(38038, 30000),
        };
        assert!(validate_native_monitor_timing(ntsc, t(30000, 1001)).is_ok());
        let audio = program_audio_boundary(ntsc).unwrap();
        assert_eq!(audio.sample_frames, 59_259);
        assert_eq!(
            audio.end,
            ntsc.start
                .checked_add(t(59_259, PROGRAM_AUDIO_RATE))
                .unwrap()
        );
        assert_eq!(ntsc.end.checked_sub(audio.end).unwrap(), t(1, 240_000));
    }
}
