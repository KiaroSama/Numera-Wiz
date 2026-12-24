//! Record one native renderer readback when the owned qualification requests it.
use eframe::egui::ColorImage;
use nw_platform::process::NativeFrameProbe;
use sha2::{Digest, Sha256};
use std::{path::Path, sync::Arc};
use tokio::runtime::Handle;

pub(super) struct FrameObserver {
    probe: NativeFrameProbe,
    runtime: Handle,
}

impl FrameObserver {
    pub(super) fn open(root: &Path) -> Option<Self> {
        match NativeFrameProbe::open(root) {
            Ok(probe) => probe.map(|probe| Self {
                probe,
                runtime: Handle::current(),
            }),
            Err(error) => {
                tracing::warn!(code = %error.code, "Native frame observation could not start");
                None
            }
        }
    }

    pub(super) fn record(self, image: Arc<ColorImage>) {
        let Self { probe, runtime } = self;
        drop(runtime.spawn_blocking(move || {
            let Some((width, height, rgba_sha256)) = frame_summary(&image) else {
                return;
            };
            drop(image);
            if let Err(error) = probe.record(width, height, rgba_sha256) {
                tracing::warn!(code = %error.code, "Native frame observation could not be saved");
            }
        }));
    }
}

fn frame_summary(image: &ColorImage) -> Option<(u32, u32, [u8; 32])> {
    let [width, height] = image.resolution();
    let pixels = image.pixels();
    if width.checked_mul(height)? != pixels.len() {
        return None;
    }
    let width = u32::try_from(width).ok()?;
    let height = u32::try_from(height).ok()?;
    if !NativeFrameProbe::valid_dimensions(width, height) {
        return None;
    }
    let first = pixels.first()?.to_array();
    let mut varied = false;
    let mut digest = Sha256::new();
    for pixel in pixels {
        let rgba = pixel.to_array();
        varied |= rgba[..3] != first[..3];
        digest.update(rgba);
    }
    varied.then(|| (width, height, digest.finalize().into()))
}
