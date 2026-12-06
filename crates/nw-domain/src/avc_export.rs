//! Reviewable CPU video export without untyped encoder options.
use crate::{DomainError, Result, time::Rational};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// Read H.264 profiles from both full and size-optimized FFprobe builds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum H264Profile {
    Baseline,
    ConstrainedBaseline,
    Main,
    High,
}

impl H264Profile {
    pub fn from_probe(value: &Value) -> Option<Self> {
        // FFmpeg omits profile names with --enable-small and prints AV_PROFILE_H264_*.
        match (value.as_str(), value.as_u64()) {
            (Some("Baseline" | "66"), _) | (_, Some(66)) => Some(Self::Baseline),
            (Some("Constrained Baseline" | "578"), _) | (_, Some(578)) => {
                Some(Self::ConstrainedBaseline)
            }
            (Some("Main" | "77"), _) | (_, Some(77)) => Some(Self::Main),
            (Some("High" | "100"), _) | (_, Some(100)) => Some(Self::High),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HevcProfile {
    Main,
    Main10,
}

impl HevcProfile {
    pub fn from_probe(value: &Value) -> Option<Self> {
        match (value.as_str(), value.as_u64()) {
            (Some("Main" | "1"), _) | (_, Some(1)) => Some(Self::Main),
            (Some("Main 10" | "2"), _) | (_, Some(2)) => Some(Self::Main10),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct EncodeInput {
    pub asset_id: String,
    pub output: String,
    pub settings: Encode,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Encode {
    pub video_stream: u32,
    pub container: Container,
    #[serde(default, skip_serializing_if = "VideoCodec::is_h264")]
    pub codec: VideoCodec,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(range(min = 1, max = 51))]
    pub crf: Option<u8>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(range(min = 1, max = 31))]
    pub quantizer: Option<u8>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bitrate: Option<Bitrate>,
    pub preset: Preset,
    pub audio: Audio,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub picture: Option<PictureTransform>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub compute: Option<ComputePolicy>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "mode", rename_all = "snake_case", deny_unknown_fields)]
pub enum ComputePolicy {
    Auto {},
    CpuOnly {},
    CpuVerified {
        objective: VerifiedQualityObjective,
    },
    GpuRequired {
        device: NvidiaDeviceId,
        stages: GpuStages,
        profile: NvencProfile,
    },
}

/// An explicit decoded-picture requirement with its own fixed CPU encoder settings.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub enum VerifiedQualityObjective {
    #[serde(rename = "h264_sdr_mirror_v1")]
    H264SdrMirrorV1,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum GpuStage {
    Filter,
    Encode,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(untagged)]
pub enum GpuStages {
    Encode([GpuStage; 1]),
    FilterEncode([GpuStage; 2]),
}

impl GpuStages {
    pub fn for_profile(profile: NvencProfile) -> Self {
        if profile == NvencProfile::H264NvencCqp18CudaTranspose {
            Self::FilterEncode([GpuStage::Filter, GpuStage::Encode])
        } else {
            Self::Encode([GpuStage::Encode])
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum NvencProfile {
    H264NvencCqp18,
    H264NvencCqp18CudaTranspose,
    HevcMainNvencCqp18,
    HevcMain10NvencCqp18,
    Av1MainNvencCqp {
        #[schemars(range(min = 0, max = 255))]
        qindex: u8,
    },
    Av1Main10NvencCqp {
        #[schemars(range(min = 0, max = 255))]
        qindex: u8,
    },
}

impl NvencProfile {
    pub fn codec(self) -> VideoCodec {
        match self {
            Self::H264NvencCqp18 | Self::H264NvencCqp18CudaTranspose => VideoCodec::H264,
            Self::HevcMainNvencCqp18 | Self::HevcMain10NvencCqp18 => VideoCodec::Hevc,
            Self::Av1MainNvencCqp { .. } | Self::Av1Main10NvencCqp { .. } => VideoCodec::Av1,
        }
    }

    pub fn source_codec(self) -> &'static str {
        match self {
            Self::H264NvencCqp18 | Self::H264NvencCqp18CudaTranspose | Self::HevcMainNvencCqp18 => {
                "h264"
            }
            Self::HevcMain10NvencCqp18 => "hevc",
            Self::Av1MainNvencCqp { .. } | Self::Av1Main10NvencCqp { .. } => "av1",
        }
    }

    pub fn source_pixel_format(self) -> &'static str {
        match self {
            Self::H264NvencCqp18
            | Self::H264NvencCqp18CudaTranspose
            | Self::HevcMainNvencCqp18
            | Self::Av1MainNvencCqp { .. } => "yuv420p",
            Self::HevcMain10NvencCqp18 | Self::Av1Main10NvencCqp { .. } => "yuv420p10le",
        }
    }

    pub fn native_profile(self) -> Option<NativeNvencProfile> {
        match self {
            Self::H264NvencCqp18 => Some(NativeNvencProfile::H264Cqp18),
            Self::H264NvencCqp18CudaTranspose => Some(NativeNvencProfile::H264Cqp18CudaTranspose),
            Self::HevcMainNvencCqp18 => Some(NativeNvencProfile::HevcMainCqp18),
            Self::HevcMain10NvencCqp18 => Some(NativeNvencProfile::HevcMain10Cqp18),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum NativeNvencProfile {
    H264Cqp18,
    H264Cqp18CudaTranspose,
    HevcMainCqp18,
    HevcMain10Cqp18,
}

impl NativeNvencProfile {
    pub const CUDA_TRANSPOSE_FILTER: &str =
        "setsar=1/1:max=65535,format=nv12,hwupload,transpose_cuda=dir=clock:passthrough=none";

    pub const fn id(self) -> &'static str {
        match self {
            Self::H264Cqp18 => "h264-nvenc-cqp18-v1",
            Self::H264Cqp18CudaTranspose => "h264-nvenc-cqp18-cuda-transpose-v1",
            Self::HevcMainCqp18 => "hevc-main-nvenc-cqp18-v1",
            Self::HevcMain10Cqp18 => "hevc-main10-nvenc-cqp18-v1",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(transparent)]
pub struct NvidiaDeviceId(
    #[schemars(extend("pattern" = "^GPU-[0-9a-f]{8}(-[0-9a-f]{4}){3}-[0-9a-f]{12}$"))] String,
);

impl NvidiaDeviceId {
    pub fn parse(text: &str) -> Result<Self> {
        let value = Self(text.to_owned());
        value.validate()?;
        Ok(value)
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }

    fn validate(&self) -> Result<()> {
        if self.as_str().strip_prefix("GPU-").is_some_and(|uuid| {
            uuid != "00000000-0000-0000-0000-000000000000"
                && crate::projects::validate_id(uuid).is_ok()
        }) {
            return Ok(());
        }
        Err(DomainError::new(
            "VALIDATION_ERROR",
            "Enter the full NVIDIA GPU UUID in canonical form",
        )
        .field("settings.compute.device"))
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct NvidiaBinding {
    pub device: NvidiaDeviceId,
    pub driver: String,
    pub memory_mib: u64,
}

impl NvidiaBinding {
    pub fn validate_for(&self, requested: &NvidiaDeviceId) -> Result<()> {
        self.device.validate()?;
        let valid_driver = self.driver.split_once('.').is_some_and(|(major, minor)| {
            let decimal = |part: &str| {
                (1..=4).contains(&part.len()) && part.bytes().all(|byte| byte.is_ascii_digit())
            };
            decimal(major)
                && decimal(minor)
                && major.parse::<u16>().is_ok_and(|version| version >= 570)
        });
        if self.device != *requested || !valid_driver || !(1..=1_048_576).contains(&self.memory_mib)
        {
            return Err(DomainError::new(
                "GPU_ROUTE_UNAVAILABLE",
                "The selected GPU needs a matching observation and NVIDIA driver version 570.0 or later",
            )
            .field("settings.compute.device"));
        }
        Ok(())
    }
}

pub fn unavailable_gpu_route() -> DomainError {
    let message = if cfg!(all(target_os = "windows", target_arch = "x86_64")) {
        "The required NVIDIA device has no approved execution route"
    } else {
        "This NVIDIA export profile requires a Windows x64 owner"
    };
    DomainError::new("GPU_ROUTE_UNAVAILABLE", message).field("settings.compute.device")
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum VideoCodec {
    #[default]
    H264,
    Hevc,
    Av1,
    Vp9,
    Mpeg4,
}

impl VideoCodec {
    fn is_h264(&self) -> bool {
        *self == Self::H264
    }

    pub fn encoder(self) -> &'static str {
        match self {
            Self::H264 => "libx264",
            Self::Hevc => "libx265",
            Self::Av1 => "libsvtav1",
            Self::Vp9 => "libvpx-vp9",
            Self::Mpeg4 => "mpeg4",
        }
    }

    pub fn probe_name(self) -> &'static str {
        match self {
            Self::H264 => "h264",
            Self::Hevc => "hevc",
            Self::Av1 => "av1",
            Self::Vp9 => "vp9",
            Self::Mpeg4 => "mpeg4",
        }
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Bitrate {
    #[schemars(range(min = 64, max = 100000))]
    pub average_kbps: u32,
    pub mode: RateMode,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum RateMode {
    #[default]
    QualityVbr,
    StrictSize,
}

impl Bitrate {
    pub fn limits(self) -> (u32, u32) {
        let scale = match self.mode {
            RateMode::QualityVbr => 2,
            RateMode::StrictSize => 1,
        };
        let peak = self.average_kbps.saturating_mul(scale);
        (peak, peak.saturating_mul(2))
    }
}

#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PictureTransform {
    #[serde(default)]
    pub crop: Option<Crop>,
    #[serde(default)]
    pub rotation: Rotation,
    #[serde(default)]
    pub flip_horizontal: bool,
    #[serde(default)]
    pub flip_vertical: bool,
    #[serde(default)]
    pub resize: Option<Resize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub look: Option<PictureLook>,
}

#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PictureLook {
    #[serde(default)]
    pub grayscale: bool,
    #[serde(default)]
    pub brightness: Option<Rational>,
    #[serde(default)]
    pub contrast: Option<Rational>,
    #[serde(default)]
    pub saturation: Option<Rational>,
    #[serde(default)]
    pub gamma: Option<Rational>,
    #[serde(default)]
    pub denoise: Option<Strength>,
    #[serde(default)]
    pub detail: Option<Detail>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PictureAdjustment {
    Brightness,
    Contrast,
    Saturation,
    Gamma,
}

impl PictureAdjustment {
    pub fn bounds(self) -> std::ops::RangeInclusive<Rational> {
        let ((low_num, low_den), high) = match self {
            Self::Brightness => ((-1, 1), 1),
            Self::Contrast | Self::Saturation => ((0, 1), 3),
            Self::Gamma => ((1, 10), 10),
        };
        Rational::new(low_num, low_den).expect("Fixed color adjustment lower bound")
            ..=Rational::new(high, 1).expect("Fixed color adjustment upper bound")
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Strength {
    Light,
    Medium,
    Heavy,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Detail {
    Sharpen { strength: Strength },
    Blur { strength: Strength },
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Rotation {
    #[default]
    None,
    Clockwise,
    HalfTurn,
    Counterclockwise,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Crop {
    #[schemars(range(min = 2, max = 4096), extend("multipleOf" = 2))]
    pub width: u32,
    #[schemars(range(min = 2, max = 2160), extend("multipleOf" = 2))]
    pub height: u32,
    #[schemars(range(max = 4094), extend("multipleOf" = 2))]
    pub x: u32,
    #[schemars(range(max = 2158), extend("multipleOf" = 2))]
    pub y: u32,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Resize {
    #[schemars(range(min = 2, max = 4096), extend("multipleOf" = 2))]
    pub width: u32,
    #[schemars(range(min = 2, max = 2160), extend("multipleOf" = 2))]
    pub height: u32,
    pub aspect: ResizeAspect,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ResizeAspect {
    PreserveDisplay,
    SquarePixels,
    Fit,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, JsonSchema, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Container {
    Matroska,
    Mp4,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, JsonSchema, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Preset {
    Fast,
    Balanced,
    Slow,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Audio {
    Drop {},
    Aac {
        stream_index: u32,
        #[schemars(range(min = 48, max = 320))]
        bitrate_kbps: u16,
    },
}

impl Encode {
    pub fn required_gpu(&self) -> Option<&NvidiaDeviceId> {
        match &self.compute {
            Some(ComputePolicy::GpuRequired { device, .. }) => Some(device),
            _ => None,
        }
    }

    pub fn nvenc_profile(&self) -> Option<NvencProfile> {
        match &self.compute {
            Some(ComputePolicy::GpuRequired { profile, .. }) => Some(*profile),
            _ => None,
        }
    }

    fn validate_nvenc(
        &self,
        device: &NvidiaDeviceId,
        stages: GpuStages,
        profile: NvencProfile,
    ) -> Result<()> {
        device.validate()?;
        if stages != GpuStages::for_profile(profile) {
            return Err(DomainError::new(
                "GPU_PROFILE_UNSUPPORTED",
                "The selected NVIDIA profile requires its exact ordered compute stages",
            )
            .field("settings.compute.stages"));
        }
        let transpose = profile == NvencProfile::H264NvencCqp18CudaTranspose;
        let unsupported_picture = self.picture.is_some_and(|picture| {
            picture.crop.is_some()
                || picture.rotation
                    != if transpose {
                        Rotation::Clockwise
                    } else {
                        Rotation::None
                    }
                || (transpose && picture.flip_horizontal)
                || picture.flip_vertical
                || picture.resize.is_some()
                || picture.look.is_some()
        }) || (transpose
            && (self.picture.is_none() || self.video_stream != 0));
        if self.codec != profile.codec()
            || self.container != Container::Matroska
            || self.preset != Preset::Balanced
            || !matches!(self.audio, Audio::Drop {})
            || self.crf.is_some()
            || self.quantizer.is_some()
            || self.bitrate.is_some()
            || unsupported_picture
        {
            return Err(DomainError::new(
                "GPU_PROFILE_UNSUPPORTED",
                match profile {
                    NvencProfile::H264NvencCqp18 => "The NVIDIA profile requires H.264 Matroska, the balanced preset, no audio, and at most horizontal mirroring. Its quality is fixed at CQP 18.",
                    NvencProfile::H264NvencCqp18CudaTranspose => "CUDA transpose requires H.264 Matroska, balanced CQP 18, picture stream 0, no audio, and only clockwise rotation.",
                    NvencProfile::HevcMainNvencCqp18 => "The NVIDIA profile requires HEVC Main 8-bit Matroska, the balanced preset, no audio, and at most horizontal mirroring. Its quality is fixed at CQP 18.",
                    NvencProfile::HevcMain10NvencCqp18 => "The NVIDIA profile requires HEVC Main 10 Matroska, the balanced preset, no audio, and at most horizontal mirroring. Its quality is fixed at CQP 18.",
                    NvencProfile::Av1MainNvencCqp { .. } => "The NVIDIA profile requires AV1 Main 8-bit Matroska, the balanced preset, no audio, at most horizontal mirroring, and an explicit AV1 qindex.",
                    NvencProfile::Av1Main10NvencCqp { .. } => "The NVIDIA profile requires AV1 Main 10-bit Matroska, the balanced preset, no audio, at most horizontal mirroring, and an explicit AV1 qindex.",
                },
            )
            .field("settings.compute.profile"));
        }
        Ok(())
    }

    pub fn verified_quality(&self) -> bool {
        matches!(
            &self.compute,
            Some(ComputePolicy::CpuVerified {
                objective: VerifiedQualityObjective::H264SdrMirrorV1,
            })
        )
    }

    pub fn validate(&self) -> Result<()> {
        if self.verified_quality() {
            let mirror_only = self.picture.is_some_and(|picture| {
                picture.flip_horizontal
                    && !picture.flip_vertical
                    && picture.rotation == Rotation::None
                    && picture.crop.is_none()
                    && picture.resize.is_none()
                    && picture.look.is_none()
            });
            return if self.codec == VideoCodec::H264
                && self.container == Container::Matroska
                && self.preset == Preset::Balanced
                && matches!(self.audio, Audio::Drop {})
                && mirror_only
                && self.crf.is_none()
                && self.quantizer.is_none()
                && self.bitrate.is_none()
            {
                Ok(())
            } else {
                Err(DomainError::new(
                    "VALIDATION_ERROR",
                    "Verified CPU mirror requires H.264 Matroska, the balanced preset, horizontal mirror only, no audio and no manual rate settings",
                ).field("settings.compute.objective"))
            };
        }
        if let Some(ComputePolicy::GpuRequired {
            device,
            stages,
            profile,
        }) = &self.compute
        {
            return self.validate_nvenc(device, *stages, *profile);
        }
        let mpeg4 = self.codec == VideoCodec::Mpeg4;
        match (self.crf, self.quantizer, self.bitrate) {
            (Some(crf), None, None) if !mpeg4 && (1..=51).contains(&crf) => {}
            (None, Some(value), None) if mpeg4 && (1..=31).contains(&value) => {}
            (None, None, Some(bitrate)) if (64..=100000).contains(&bitrate.average_kbps) => {}
            _ => {
                return Err(DomainError::new(
                    "VALIDATION_ERROR",
                    "Choose a CRF from 1 to 51, an MPEG-4 quantizer from 1 to 31, or a bitrate from 64 to 100000 kbps",
                ));
            }
        }
        if let Audio::Aac { bitrate_kbps, .. } = self.audio
            && !(48..=320).contains(&bitrate_kbps)
        {
            return Err(DomainError::new(
                "VALIDATION_ERROR",
                "Choose an AAC bitrate from 48 to 320 kbps",
            ));
        }
        if let Some(picture) = self.picture {
            let even = |value: u32, minimum, maximum| {
                (minimum..=maximum).contains(&value) && value.is_multiple_of(2)
            };
            if picture.crop.is_some_and(|crop| {
                !even(crop.width, 2, 4096)
                    || !even(crop.height, 2, 2160)
                    || !even(crop.x, 0, 4094)
                    || !even(crop.y, 0, 2158)
            }) || picture
                .resize
                .is_some_and(|resize| !even(resize.width, 2, 4096) || !even(resize.height, 2, 2160))
            {
                return Err(DomainError::new(
                    "VALIDATION_ERROR",
                    "Picture coordinates and dimensions require even 4:2:0 alignment",
                ));
            }
            if let Some(look) = picture.look {
                for (field, adjustment, value) in [
                    ("brightness", PictureAdjustment::Brightness, look.brightness),
                    ("contrast", PictureAdjustment::Contrast, look.contrast),
                    ("saturation", PictureAdjustment::Saturation, look.saturation),
                    ("gamma", PictureAdjustment::Gamma, look.gamma),
                ] {
                    if value.is_some_and(|value| !adjustment.bounds().contains(&value)) {
                        return Err(DomainError::new(
                            "VALIDATION_ERROR",
                            "Color adjustment is outside its admitted range",
                        )
                        .field(&format!("settings.picture.look.{field}")));
                    }
                }
            }
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct FolderEncodeInput {
    pub snapshot_id: String,
    pub snapshot_hash: String,
    pub output_root: String,
    pub container: FolderContainer,
    #[serde(default, skip_serializing_if = "VideoCodec::is_h264")]
    pub codec: VideoCodec,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(range(min = 1, max = 51))]
    pub crf: Option<u8>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(range(min = 1, max = 31))]
    pub quantizer: Option<u8>,
    pub preset: Preset,
    pub audio: FolderAudio,
    pub failure_policy: crate::batches::FailurePolicy,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum FolderAudio {
    Drop {},
    Aac {
        #[schemars(range(min = 1, max = 32))]
        ordinal: u32,
        #[schemars(range(min = 48, max = 320))]
        bitrate_kbps: u16,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum FolderContainer {
    Matroska,
    Mp4,
    Source,
}

impl FolderContainer {
    pub fn fixed_extension(self) -> Option<&'static str> {
        match self {
            Self::Matroska => Some("mkv"),
            Self::Mp4 => Some("mp4"),
            Self::Source => None,
        }
    }

    fn resolve(self, source: &crate::records::Asset) -> Result<Container> {
        match self {
            Self::Matroska => Ok(Container::Matroska),
            Self::Mp4 => Ok(Container::Mp4),
            Self::Source => {
                let format = source.probe.format.as_str();
                let extension = std::path::Path::new(&source.identity.path)
                    .extension()
                    .and_then(std::ffi::OsStr::to_str)
                    .unwrap_or_default();
                if extension.eq_ignore_ascii_case("mkv")
                    && matches!(format, "matroska" | "matroska,webm")
                {
                    return Ok(Container::Matroska);
                }
                if extension.eq_ignore_ascii_case("mp4")
                    && format == "mov,mp4,m4a,3gp,3g2,mj2"
                    && source
                        .probe
                        .global_tags
                        .get("major_brand")
                        .is_none_or(|brand| brand.trim() != "qt")
                {
                    return Ok(Container::Mp4);
                }
                Err(DomainError::new(
                    "UNSUPPORTED_SOURCE_CONTAINER",
                    "A source-matched output requires a matching MP4 or Matroska filename and probed container family",
                ))
            }
        }
    }
}

impl FolderEncodeInput {
    pub fn settings_for(&self, source: &crate::records::Asset) -> Result<Encode> {
        use crate::mux::StreamKind;
        let streams = &source.probe.streams;
        let picture = streams
            .iter()
            .find(|stream| stream.kind == StreamKind::Video && !stream.attached_picture())
            .ok_or_else(|| {
                DomainError::new(
                    "STREAM_NOT_FOUND",
                    "The folder member has no original picture",
                )
            })?;
        let audio = match self.audio {
            FolderAudio::Drop {} => Audio::Drop {},
            FolderAudio::Aac {
                ordinal,
                bitrate_kbps,
            } => {
                let index = (1..=32)
                    .contains(&ordinal)
                    .then_some(ordinal.saturating_sub(1) as usize)
                    .ok_or_else(|| {
                        DomainError::new(
                            "VALIDATION_ERROR",
                            "Choose an audio track ordinal from 1 to 32",
                        )
                    })?;
                let mut audio: Vec<_> = streams
                    .iter()
                    .filter(|stream| stream.kind == StreamKind::Audio)
                    .collect();
                audio.sort_unstable_by_key(|stream| stream.index);
                let track = audio.get(index).ok_or_else(|| {
                    DomainError::new(
                        "STREAM_NOT_FOUND",
                        "This folder member has no audio at the selected ordinal",
                    )
                })?;
                Audio::Aac {
                    stream_index: track.index,
                    bitrate_kbps,
                }
            }
        };
        let settings = Encode {
            video_stream: picture.index,
            container: self.container.resolve(source)?,
            codec: self.codec,
            crf: self.crf,
            quantizer: self.quantizer,
            bitrate: None,
            preset: self.preset,
            audio,
            picture: None,
            compute: None,
        };
        settings.validate()?;
        Ok(settings)
    }
}
