//! Keep the exact registered stream and normalized carrier through clock observation.
use super::{
    Asset, BoundSource, Engine, PictureWindow, Result, SourceStamp, StagedMixedInput,
    WindowCadence, admission, blocking, invalid,
};
use nw_domain::{DomainError, mux::StreamKind};
use nw_platform::files;
use std::{collections::BTreeMap, path::Path, time::Duration};
use tokio_util::sync::CancellationToken;

impl Engine {
    pub(super) async fn picture_window_cadences(
        &self,
        (asset, stream): (&Asset, &BoundSource),
        (stage, ordinal): (&StagedMixedInput, usize),
        windows: &[(usize, PictureWindow)],
        remaining: &impl Fn() -> Result<Duration>,
        cancel: &CancellationToken,
    ) -> Result<BTreeMap<usize, WindowCadence>> {
        let original = SourceStamp::capture_open_resolved(
            Path::new(&asset.identity.path),
            stage.original.try_clone_file()?,
        )?;
        let admission::RegisteredInput {
            input,
            source,
            expected,
            length,
        } = admission::registered_stream(
            asset,
            original,
            stream.stream_index,
            StreamKind::Video,
            cancel.clone(),
        )
        .await?;
        let carrier = SourceStamp::capture_open_resolved(
            stage.path(),
            stage.stage.as_file().try_clone().map_err(files::io_error)?,
        )?;
        let ordinal =
            u32::try_from(ordinal).map_err(|_| invalid("Invalid staged video ordinal"))?;
        let shift = stage.clock.offset_seconds().unwrap_or(0);
        let mut result = BTreeMap::new();
        for &(span, window) in windows {
            let cadence = self
                .measure_video_window(
                    (
                        &source,
                        input.demuxer,
                        stream.stream_index,
                        stream.time_base,
                    ),
                    (&carrier, ordinal, shift),
                    window,
                    remaining()?,
                    cancel,
                )
                .await?;
            result.insert(span, cadence);
        }
        let check = cancel.clone();
        blocking(move || {
            if source.identity_with_limit(&check, length)? != expected {
                return Err(DomainError::new(
                    "SOURCE_CHANGED",
                    "Registered picture changed during the clock observation",
                ));
            }
            Ok(())
        })
        .await?;
        carrier.revalidate()?;
        remaining()?;
        Ok(result)
    }
}
