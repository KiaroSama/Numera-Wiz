use super::*;

impl Encode {
    pub fn verified_quality(&self) -> bool {
        matches!(
            self.compute,
            Some(ComputePolicy::CpuVerified { .. } | ComputePolicy::GpuVerified { .. })
        )
    }

    pub fn gpu_verified_quality(&self) -> bool {
        matches!(self.compute, Some(ComputePolicy::GpuVerified { .. }))
    }

    pub(super) fn validate_verified_mirror(&self) -> Result<()> {
        if let Some(ComputePolicy::GpuVerified { device, .. }) = &self.compute {
            device.validate()?;
        }
        let mirror_only = self.picture.is_some_and(|picture| {
            picture.flip_horizontal
                && !picture.flip_vertical
                && picture.rotation == Rotation::None
                && picture.crop.is_none()
                && picture.resize.is_none()
                && picture.look.is_none()
        });
        if self.codec == VideoCodec::H264
            && self.container == Container::Matroska
            && self.preset == Preset::Balanced
            && matches!(self.audio, Audio::Drop {})
            && mirror_only
            && self.crf.is_none()
            && self.quantizer.is_none()
            && self.bitrate.is_none()
        {
            return Ok(());
        }
        let message = if self.gpu_verified_quality() {
            "Verified NVIDIA mirror requires H.264 Matroska, the balanced preset, horizontal mirror only, no audio and no manual rate settings"
        } else {
            "Verified CPU mirror requires H.264 Matroska, the balanced preset, horizontal mirror only, no audio and no manual rate settings"
        };
        Err(DomainError::new("VALIDATION_ERROR", message).field("settings.compute.objective"))
    }
}
