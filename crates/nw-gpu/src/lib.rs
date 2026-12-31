//! Native `wgpu 31` (`DX12` + `Vulkan`) GPU presentation, live 6-section WGSL color grading,
//! BT.709 scopes, and demo scene generation for Numera Wiz v2.0.0.

pub mod color_grade;
pub mod demo_scene;
pub mod mailbox;
pub mod renderer;
pub mod scopes;

#[cfg(test)]
mod tests;

pub use color_grade::{ColorGrade, DisplayMode, GradeUniform};
pub use demo_scene::{DemoScene, render_demo_rgba, render_demo_rgba_into};
pub use mailbox::{NativePictureFrame, NativePictureMailbox, RepaintContext};
#[cfg(feature = "surface")]
pub use renderer::WgpuProgramSurface;
pub use renderer::{
    AdapterSummary, GpuSurfaceStatus, SurfaceBackend, ViewportRect, enumerate_adapters,
};
pub use scopes::{ScopeMode, ScopesSnapshot};
