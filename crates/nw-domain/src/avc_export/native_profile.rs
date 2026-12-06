//! Native NVIDIA encoder reservation identities.

use std::borrow::Cow;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum NativeNvencProfile {
    H264Cqp18,
    H264Cqp18CudaTranspose,
    H264Cqp18VerifiedMirror,
    HevcMainCqp18,
    HevcMain10Cqp18,
    Av1MainCqp { qindex: u8 },
    Av1Main10Cqp { qindex: u8 },
}

impl NativeNvencProfile {
    pub const CUDA_TRANSPOSE_FILTER: &str =
        "setsar=1/1:max=65535,format=nv12,hwupload,transpose_cuda=dir=clock:passthrough=none";

    pub const fn id(self) -> &'static str {
        match self {
            Self::H264Cqp18 => "h264-nvenc-cqp18-v1",
            Self::H264Cqp18CudaTranspose => "h264-nvenc-cqp18-cuda-transpose-v1",
            Self::H264Cqp18VerifiedMirror => "h264-nvenc-cqp18-verified-mirror-v1",
            Self::HevcMainCqp18 => "hevc-main-nvenc-cqp18-v1",
            Self::HevcMain10Cqp18 => "hevc-main10-nvenc-cqp18-v1",
            Self::Av1MainCqp { .. } => "av1-main-nvenc-cqp-v1",
            Self::Av1Main10Cqp { .. } => "av1-main10-nvenc-cqp-v1",
        }
    }

    pub fn invocation_id(self) -> Cow<'static, str> {
        match self {
            Self::Av1MainCqp { qindex } | Self::Av1Main10Cqp { qindex } => {
                Cow::Owned(format!("{}-qindex-{qindex}", self.id()))
            }
            _ => Cow::Borrowed(self.id()),
        }
    }
}
