//! Copy original attached-picture packets from the admitted held Matroska.
use super::identities;
use crate::{Engine, admission, blocking};
use nw_domain::{
    DomainError, Result,
    cover_extract::{Export, ImageFormat, Input, MAX_INLINE_BYTES},
    records::Asset,
};
use nw_platform::{files::SourceStamp, process};
use std::{io::Cursor, path::Path, time::Duration};
use tokio_util::sync::CancellationToken;

impl Engine {
    pub async fn extract_cover(
        &self,
        asset: &Asset,
        source: SourceStamp,
        selection: Input,
        cancel: CancellationToken,
    ) -> Result<(Export, SourceStamp)> {
        let format = selection.format(asset)?;
        let admission::RegisteredInput {
            input,
            source,
            expected,
            length,
        } = admission::registered_asset(asset, source, cancel.clone()).await?;
        if input.demuxer != "matroska" {
            return Err(DomainError::new(
                "SOURCE_CHANGED",
                "The held source differs from the original Matroska container",
            ));
        }
        let mut args = [
            "-v",
            "error",
            "-nostdin",
            "-xerror",
            "-max_alloc",
            "67108864",
        ]
        .map(str::to_owned)
        .to_vec();
        args.extend(input.options());
        args.extend([
            "-i".into(),
            "fd:".into(),
            "-map".into(),
            format!("0:{}", selection.stream_index),
        ]);
        args.extend(["-c", "copy", "-f", "image2pipe", "pipe:1"].map(str::to_owned));
        let ticket = self.process_budget.acquire(&cancel).await?;
        if let Err(error) = identities(self, cancel.clone())
            .await
            .and_then(|()| source.revalidate())
        {
            return ticket.finish(Err(error));
        }
        let extracted = process::run_readonly(
            Path::new(&self.ffmpeg.path),
            &args,
            Duration::from_secs(30),
            MAX_INLINE_BYTES,
            input.file,
            cancel.clone(),
        )
        .await;
        let output = ticket.finish(extracted)?;
        if output.diagnostic_bytes != 0 || !format.matches_bytes(&output.stdout) {
            return Err(DomainError::new(
                "INVALID_COVER",
                "The selected attached picture did not return one complete original image",
            ));
        }
        let mut bytes = Cursor::new(&output.stdout);
        let emitted = output.stdout.len() as u64;
        match format {
            ImageFormat::Png => admission::png_chunks(&mut bytes, emitted, &cancel)?,
            ImageFormat::Jpeg => admission::jpeg_markers(&mut bytes, emitted, &cancel)?,
        }
        identities(self, cancel.clone()).await?;
        let source = blocking(move || {
            if source.identity_with_limit(&cancel, length)? != expected {
                return Err(DomainError::new(
                    "SOURCE_CHANGED",
                    "Registered source changed while extracting its cover",
                ));
            }
            Ok(source)
        })
        .await?;
        let report = Export::captured(
            selection,
            format,
            asset.identity.sha256.clone(),
            self.ffmpeg.sha256.clone(),
            &output.stdout,
        )?;
        Ok((report, source))
    }
}
