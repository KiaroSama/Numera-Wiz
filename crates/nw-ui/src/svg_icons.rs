//! Compile-time embedded Phosphor SVG icon renderer using `resvg` + `tiny-skia`.
//!
//! Each `(UiIcon, px_size)` is rasterized once in pure Rust (zero fontconfig/system-font
//! dependencies, fully WASM-compatible) into a cached `egui::TextureHandle` and tinted
//! at draw time.

use super::icons_tools::ToolId;
use eframe::egui::{
    self, Color32, ColorImage, Painter, Rect, Shape, Stroke, TextureHandle, TextureOptions, Vec2,
    pos2,
};
use std::collections::HashMap;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) enum UiIcon {
    // Tools (17)
    SelectionArrow,
    TrackSelectForward,
    TrackSelectBackward,
    RippleEdit,
    RollingEdit,
    RateStretch,
    Remix,
    Razor,
    Slip,
    Slide,
    PenNib,
    Rectangle,
    Circle,
    Hand,
    MagnifyingGlassPlus,
    MagnifyingGlassMinus,
    TextT,
    // Header / Chrome (11)
    House,
    Layout,
    Moon,
    Sun,
    Export,
    Bell,
    MagnifyingGlass,
    SpeakerSimpleHigh,
    SpeakerSimpleSlash,
    ArrowsOutSimple,
    List,
    // Monitors / Transport (17)
    Marker,
    MarkInBrace,
    MarkOutBrace,
    GoToIn,
    GoToOut,
    PreviousEdit,
    NextEdit,
    SkipBack,
    SkipForward,
    Play,
    Pause,
    LiftClip,
    ExtractClip,
    Camera,
    Repeat,
    Wrench,
    Plus,
    // Bin / Timeline (16)
    Folder,
    FolderOpen,
    FolderUp,
    ListBullets,
    SquaresFour,
    GridFour,
    Trash,
    FilePlus,
    Lock,
    Eye,
    TrackMic,
    TrackSyncLock,
    TrackKeyframes,
    Magnet,
    Link,
    Nest,
}

impl UiIcon {
    #[cfg(test)]
    pub(super) const ALL: [Self; 61] = [
        Self::SelectionArrow,
        Self::TrackSelectForward,
        Self::TrackSelectBackward,
        Self::RippleEdit,
        Self::RollingEdit,
        Self::RateStretch,
        Self::Remix,
        Self::Razor,
        Self::Slip,
        Self::Slide,
        Self::PenNib,
        Self::Rectangle,
        Self::Circle,
        Self::Hand,
        Self::MagnifyingGlassPlus,
        Self::MagnifyingGlassMinus,
        Self::TextT,
        Self::House,
        Self::Layout,
        Self::Moon,
        Self::Sun,
        Self::Export,
        Self::Bell,
        Self::MagnifyingGlass,
        Self::SpeakerSimpleHigh,
        Self::SpeakerSimpleSlash,
        Self::ArrowsOutSimple,
        Self::List,
        Self::Marker,
        Self::MarkInBrace,
        Self::MarkOutBrace,
        Self::GoToIn,
        Self::GoToOut,
        Self::PreviousEdit,
        Self::NextEdit,
        Self::SkipBack,
        Self::SkipForward,
        Self::Play,
        Self::Pause,
        Self::LiftClip,
        Self::ExtractClip,
        Self::Camera,
        Self::Repeat,
        Self::Wrench,
        Self::Plus,
        Self::Folder,
        Self::FolderOpen,
        Self::FolderUp,
        Self::ListBullets,
        Self::SquaresFour,
        Self::GridFour,
        Self::Trash,
        Self::FilePlus,
        Self::Lock,
        Self::Eye,
        Self::TrackMic,
        Self::TrackSyncLock,
        Self::TrackKeyframes,
        Self::Magnet,
        Self::Link,
        Self::Nest,
    ];

    pub(super) const fn svg_source(self) -> &'static str {
        match self {
            Self::SelectionArrow => include_str!("../../../assets/icons/selection-arrow.svg"),
            Self::TrackSelectForward => {
                include_str!("../../../assets/icons/track-select-forward.svg")
            }
            Self::TrackSelectBackward => {
                include_str!("../../../assets/icons/track-select-backward.svg")
            }
            Self::RippleEdit => include_str!("../../../assets/icons/ripple-edit.svg"),
            Self::RollingEdit => include_str!("../../../assets/icons/rolling-edit.svg"),
            Self::RateStretch => include_str!("../../../assets/icons/rate-stretch.svg"),
            Self::Remix => include_str!("../../../assets/icons/remix.svg"),
            Self::Razor => include_str!("../../../assets/icons/razor.svg"),
            Self::Slip => include_str!("../../../assets/icons/slip.svg"),
            Self::Slide => include_str!("../../../assets/icons/slide.svg"),
            Self::PenNib => include_str!("../../../assets/icons/pen-nib.svg"),
            Self::Rectangle => include_str!("../../../assets/icons/rectangle.svg"),
            Self::Circle => include_str!("../../../assets/icons/circle.svg"),
            Self::Hand => include_str!("../../../assets/icons/hand.svg"),
            Self::MagnifyingGlassPlus => {
                include_str!("../../../assets/icons/magnifying-glass-plus.svg")
            }
            Self::MagnifyingGlassMinus => {
                include_str!("../../../assets/icons/magnifying-glass-minus.svg")
            }
            Self::TextT => include_str!("../../../assets/icons/text-t.svg"),
            Self::House => include_str!("../../../assets/icons/house.svg"),
            Self::Layout => include_str!("../../../assets/icons/layout.svg"),
            Self::Moon => include_str!("../../../assets/icons/moon.svg"),
            Self::Sun => include_str!("../../../assets/icons/sun.svg"),
            Self::Export => include_str!("../../../assets/icons/export.svg"),
            Self::Bell => include_str!("../../../assets/icons/bell.svg"),
            Self::MagnifyingGlass => include_str!("../../../assets/icons/magnifying-glass.svg"),
            Self::SpeakerSimpleHigh => {
                include_str!("../../../assets/icons/speaker-simple-high.svg")
            }
            Self::SpeakerSimpleSlash => {
                include_str!("../../../assets/icons/speaker-simple-slash.svg")
            }
            Self::ArrowsOutSimple => include_str!("../../../assets/icons/arrows-out-simple.svg"),
            Self::List => include_str!("../../../assets/icons/list.svg"),
            Self::Marker => include_str!("../../../assets/icons/marker.svg"),
            Self::MarkInBrace => include_str!("../../../assets/icons/mark-in-brace.svg"),
            Self::MarkOutBrace => include_str!("../../../assets/icons/mark-out-brace.svg"),
            Self::GoToIn => include_str!("../../../assets/icons/go-to-in.svg"),
            Self::GoToOut => include_str!("../../../assets/icons/go-to-out.svg"),
            Self::PreviousEdit => include_str!("../../../assets/icons/previous-edit.svg"),
            Self::NextEdit => include_str!("../../../assets/icons/next-edit.svg"),
            Self::SkipBack => include_str!("../../../assets/icons/skip-back.svg"),
            Self::SkipForward => include_str!("../../../assets/icons/skip-forward.svg"),
            Self::Play => include_str!("../../../assets/icons/play.svg"),
            Self::Pause => include_str!("../../../assets/icons/pause.svg"),
            Self::LiftClip => include_str!("../../../assets/icons/lift-clip.svg"),
            Self::ExtractClip => include_str!("../../../assets/icons/extract-clip.svg"),
            Self::Camera => include_str!("../../../assets/icons/camera.svg"),
            Self::Repeat => include_str!("../../../assets/icons/repeat.svg"),
            Self::Wrench => include_str!("../../../assets/icons/wrench.svg"),
            Self::Plus => include_str!("../../../assets/icons/plus.svg"),
            Self::Folder => include_str!("../../../assets/icons/folder.svg"),
            Self::FolderOpen => include_str!("../../../assets/icons/folder-open.svg"),
            Self::FolderUp => include_str!("../../../assets/icons/folder-up.svg"),
            Self::ListBullets => include_str!("../../../assets/icons/list-bullets.svg"),
            Self::SquaresFour => include_str!("../../../assets/icons/squares-four.svg"),
            Self::GridFour => include_str!("../../../assets/icons/grid-four.svg"),
            Self::Trash => include_str!("../../../assets/icons/trash.svg"),
            Self::FilePlus => include_str!("../../../assets/icons/file-plus.svg"),
            Self::Lock => include_str!("../../../assets/icons/lock.svg"),
            Self::Eye => include_str!("../../../assets/icons/eye.svg"),
            Self::TrackMic => include_str!("../../../assets/icons/track-mic.svg"),
            Self::TrackSyncLock => include_str!("../../../assets/icons/track-sync-lock.svg"),
            Self::TrackKeyframes => include_str!("../../../assets/icons/track-keyframes.svg"),
            Self::Magnet => include_str!("../../../assets/icons/magnet.svg"),
            Self::Link => include_str!("../../../assets/icons/link.svg"),
            Self::Nest => include_str!("../../../assets/icons/nest.svg"),
        }
    }

    pub(super) const fn cache_name(self) -> &'static str {
        match self {
            Self::SelectionArrow => "selection-arrow",
            Self::TrackSelectForward => "track-select-forward",
            Self::TrackSelectBackward => "track-select-backward",
            Self::RippleEdit => "ripple-edit",
            Self::RollingEdit => "rolling-edit",
            Self::RateStretch => "rate-stretch",
            Self::Remix => "remix",
            Self::Razor => "razor",
            Self::Slip => "slip",
            Self::Slide => "slide",
            Self::PenNib => "pen-nib",
            Self::Rectangle => "rectangle",
            Self::Circle => "circle",
            Self::Hand => "hand",
            Self::MagnifyingGlassPlus => "magnifying-glass-plus",
            Self::MagnifyingGlassMinus => "magnifying-glass-minus",
            Self::TextT => "text-t",
            Self::House => "house",
            Self::Layout => "layout",
            Self::Moon => "moon",
            Self::Sun => "sun",
            Self::Export => "export",
            Self::Bell => "bell",
            Self::MagnifyingGlass => "magnifying-glass",
            Self::SpeakerSimpleHigh => "speaker-simple-high",
            Self::SpeakerSimpleSlash => "speaker-simple-slash",
            Self::ArrowsOutSimple => "arrows-out-simple",
            Self::List => "list",
            Self::Marker => "marker",
            Self::MarkInBrace => "mark-in-brace",
            Self::MarkOutBrace => "mark-out-brace",
            Self::GoToIn => "go-to-in",
            Self::GoToOut => "go-to-out",
            Self::PreviousEdit => "previous-edit",
            Self::NextEdit => "next-edit",
            Self::SkipBack => "skip-back",
            Self::SkipForward => "skip-forward",
            Self::Play => "play",
            Self::Pause => "pause",
            Self::LiftClip => "lift-clip",
            Self::ExtractClip => "extract-clip",
            Self::Camera => "camera",
            Self::Repeat => "repeat",
            Self::Wrench => "wrench",
            Self::Plus => "plus",
            Self::Folder => "folder",
            Self::FolderOpen => "folder-open",
            Self::FolderUp => "folder-up",
            Self::ListBullets => "list-bullets",
            Self::SquaresFour => "squares-four",
            Self::GridFour => "grid-four",
            Self::Trash => "trash",
            Self::FilePlus => "file-plus",
            Self::Lock => "lock",
            Self::Eye => "eye",
            Self::TrackMic => "track-mic",
            Self::TrackSyncLock => "track-sync-lock",
            Self::TrackKeyframes => "track-keyframes",
            Self::Magnet => "magnet",
            Self::Link => "link",
            Self::Nest => "nest",
        }
    }
}

pub(super) const fn tool_svg(tool: ToolId, alt_held: bool) -> UiIcon {
    match tool {
        ToolId::Selection => UiIcon::SelectionArrow,
        ToolId::TrackSelectForward => UiIcon::TrackSelectForward,
        ToolId::TrackSelectBackward => UiIcon::TrackSelectBackward,
        ToolId::Ripple => UiIcon::RippleEdit,
        ToolId::Rolling => UiIcon::RollingEdit,
        ToolId::RateStretch => UiIcon::RateStretch,
        ToolId::Remix => UiIcon::Remix,
        ToolId::Razor => UiIcon::Razor,
        ToolId::Slip => UiIcon::Slip,
        ToolId::Slide => UiIcon::Slide,
        ToolId::Pen => UiIcon::PenNib,
        ToolId::Rectangle => UiIcon::Rectangle,
        ToolId::Ellipse => UiIcon::Circle,
        ToolId::Hand => UiIcon::Hand,
        ToolId::Zoom => {
            if alt_held {
                UiIcon::MagnifyingGlassMinus
            } else {
                UiIcon::MagnifyingGlassPlus
            }
        }
        ToolId::Type | ToolId::VerticalType => UiIcon::TextT,
    }
}

pub(super) fn rasterize_svg(icon: UiIcon, px: u32) -> Option<ColorImage> {
    let size = px.clamp(12, 128);
    let src = icon.svg_source().replace("currentColor", "#ffffff");
    let opts = resvg::usvg::Options::default();
    let resolvers = resvg::usvg::Resolvers::default();
    let tree = resvg::usvg::Tree::from_str(&src, &opts, &resolvers).ok()?;
    let tree_size = tree.size();
    let tw = tree_size.width().max(1.0);
    let th = tree_size.height().max(1.0);
    let scale = (size as f32 / tw).min(size as f32 / th);
    let tx = (size as f32 - tw * scale) * 0.5;
    let ty = (size as f32 - th * scale) * 0.5;
    let mut pixmap = tiny_skia::Pixmap::new(size, size)?;
    let transform = tiny_skia::Transform::from_scale(scale, scale).post_translate(tx, ty);
    resvg::render(&tree, transform, &mut pixmap.as_mut());
    Some(ColorImage::from_rgba_premultiplied(
        [size as usize, size as usize],
        pixmap.data(),
    ))
}

#[derive(Clone, Default)]
struct SvgCache {
    handles: HashMap<(UiIcon, u32), TextureHandle>,
}

/// Paint a crisp, anti-aliased Phosphor SVG icon centered inside `rect`, tinted with `tint`.
pub(super) fn paint_svg_icon(
    ctx: &egui::Context,
    painter: &Painter,
    rect: Rect,
    icon: UiIcon,
    tint: Color32,
) {
    let side = rect.width().min(rect.height()).max(1.0);
    let draw_rect = Rect::from_center_size(rect.center(), Vec2::splat(side));
    let px = (side * ctx.pixels_per_point() * 2.0)
        .round()
        .clamp(32.0, 128.0) as u32;
    let bucket = (px.div_ceil(16) * 16).clamp(32, 128);
    let cache_id = egui::Id::unique("nw-svg-icon-cache");

    let existing = ctx.data(|d| {
        d.get_temp::<SvgCache>(cache_id)
            .and_then(|c| c.handles.get(&(icon, bucket)).cloned())
    });
    let handle = match existing {
        Some(h) => h,
        None => {
            let Some(img) = rasterize_svg(icon, bucket) else {
                return;
            };
            let h = ctx.load_texture(
                format!("nw-svg-{}-{bucket}", icon.cache_name()),
                img,
                TextureOptions::LINEAR,
            );
            ctx.data_mut(|d| {
                let cache = d.get_temp_mut_or_default::<SvgCache>(cache_id);
                cache.handles.insert((icon, bucket), h.clone());
            });
            h
        }
    };
    painter.image(
        handle.id(),
        draw_rect,
        Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
        tint,
    );
}

/// Paint the tiny bottom-right triangle on grouped tool slots.
pub(super) fn paint_flyout_triangle(painter: &Painter, rect: Rect, color: Color32) {
    let br = rect.max - Vec2::new(2.5, 2.5);
    painter.add(Shape::convex_polygon(
        vec![br, pos2(br.x - 4.0, br.y), pos2(br.x, br.y - 4.0)],
        color,
        Stroke::NONE,
    ));
}
