//! File delivery for a prepared source or program preview.
use super::{Command, Media, Timeline, query};
use crate::client::NativeClient;
use anyhow::Result;
use clap::Args;
use nw_domain::{
    DomainError,
    commands::{Request, Response},
    download::SaveControl,
    preview::SourceSegmentInput,
};
use serde_json::json;
use std::{
    path::{Path, PathBuf},
    sync::Arc,
};

#[derive(Args)]
pub struct SourcePreview {
    #[arg(long)]
    asset: String,
    #[arg(long)]
    video_stream: u32,
    #[arg(long)]
    audio_stream: Option<u32>,
    /// Save the verified preview to a new client file.
    #[arg(long, value_name = "MP4")]
    out: Option<PathBuf>,
}

impl SourcePreview {
    pub(super) fn prepare(self) -> Request {
        query(
            "previews.source_segment",
            json!(SourceSegmentInput {
                asset_id: self.asset,
                video_stream: self.video_stream,
                audio_stream: self.audio_stream,
            }),
        )
    }
}

pub(super) fn destination(command: &Command) -> Option<&Path> {
    match command {
        Command::Media(Media::PreviewSegment(SourcePreview { out, .. }))
        | Command::Timeline(Timeline::PreviewSegment { out, .. }) => out.as_deref(),
        _ => None,
    }
}

pub(super) async fn save_response(
    client: &NativeClient,
    request: Request,
    path: &Path,
) -> Result<()> {
    let control = Arc::new(SaveControl::default());
    let mut transfer = std::pin::pin!(client.save_preview(&request, path, None, &control));
    let outcome = tokio::select! {
        biased;
        result = &mut transfer => result,
        signal = tokio::signal::ctrl_c() => {
            if signal.is_ok() {
                control.cancel();
            }
            transfer.await
        }
    };
    let response = match outcome {
        Ok(response) => response,
        Err(error) => {
            let public = error.downcast::<DomainError>().unwrap_or_else(|_| {
                DomainError::new(
                    "TRANSPORT_ERROR",
                    "The selected preview transfer did not complete",
                )
            });
            Response::error(&request.request_id, public)
        }
    };
    crate::print_response_value(response)
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;
    use clap::Parser;

    pub(in crate::human) fn verify_preview_destinations() {
        let id = "10000000-0000-4000-8000-000000000001";
        let source = [
            "test",
            "media",
            "preview-segment",
            "--asset",
            id,
            "--video-stream",
            "0",
        ];
        let program = [
            "test",
            "timeline",
            "preview-segment",
            "--project",
            id,
            "--sequence",
            id,
            "--revision",
            "7",
            "--start",
            "1/4",
            "--end",
            "5/4",
        ];
        let command = |args: &[&str]| match crate::Args::try_parse_from(args.iter().copied())
            .unwrap()
            .command
        {
            Some(crate::Mode::Media { command }) => Command::Media(command),
            Some(crate::Mode::Timeline { command }) => Command::Timeline(command),
            _ => panic!("Expected a typed preview command"),
        };
        let continuous = [&program[..], &["--continuous"]].concat();
        for (args, id) in [
            (&source[..], "previews.source_segment"),
            (&program[..], nw_domain::preview::PROGRAM_SEGMENT_COMMAND),
            (
                &continuous[..],
                nw_domain::preview::PROGRAM_PLAYBACK_COMMAND,
            ),
        ] {
            let prepare_only = command(args);
            assert!(destination(&prepare_only).is_none());
            let save = command(&[args, &["--out", "preview.mp4"]].concat());
            assert_eq!(destination(&save), Some(Path::new("preview.mp4")));
            let prepare_only = super::super::prepare(prepare_only).unwrap();
            let save = super::super::prepare(save).unwrap();
            assert_eq!(save.command.id, id);
            assert_eq!(save.structural_digest(), prepare_only.structural_digest());
        }
    }
}
