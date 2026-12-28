//! Palette base quads and color-derivation helpers for Numera Wiz Studio themes.
use super::theme::ThemeKind;
use eframe::egui::Color32;
use nw_domain::preferences::StudioPalette;

pub(super) type CustomPaletteQuad = ([u8; 3], [u8; 3], [u8; 3], [u8; 3]);

pub(super) struct PaletteColors {
    pub app_bg: Color32,
    pub header_bg: Color32,
    pub panel_bg: Color32,
    pub card_bg: Color32,
    pub elevated_bg: Color32,
    pub field_bg: Color32,
    pub border: Color32,
    pub border_subtle: Color32,
    pub control_edge: Color32,
    pub text: Color32,
    pub text_dim: Color32,
    pub text_faint: Color32,
    pub row_alt: Color32,
    pub row_selected: Color32,
}

pub(super) fn mix(a: Color32, b: Color32, t: f32) -> Color32 {
    let f = |x: u8, y: u8| {
        ((x as f32) * (1.0 - t) + (y as f32) * t)
            .round()
            .clamp(0.0, 255.0) as u8
    };
    Color32::from_rgb(f(a.r(), b.r()), f(a.g(), b.g()), f(a.b(), b.b()))
}

pub(super) fn shift_brightness(c: Color32, delta: f32) -> Color32 {
    if delta.abs() < 0.001 {
        return c;
    }
    let d = delta.clamp(-0.20, 0.20);
    if d > 0.0 {
        mix(c, Color32::WHITE, d)
    } else {
        mix(c, Color32::BLACK, -d)
    }
}

pub(super) fn derive_palette(
    palette: StudioPalette,
    kind: ThemeKind,
    accent: Color32,
    brightness: f32,
    custom_palette: Option<CustomPaletteQuad>,
) -> PaletteColors {
    let from_quad = |bg: u32, panel: u32, text: u32, border: u32, dark: bool| {
        let rgb = |v: u32| Color32::from_rgb((v >> 16) as u8, (v >> 8) as u8, v as u8);
        let app_bg = rgb(bg);
        let panel_bg = rgb(panel);
        let text_c = rgb(text);
        let border_c = rgb(border);
        let header_bg = mix(app_bg, panel_bg, 0.55);
        let card_bg = if dark {
            mix(panel_bg, Color32::WHITE, 0.045)
        } else {
            mix(panel_bg, Color32::WHITE, 0.55)
        };
        let elevated_bg = if dark {
            mix(panel_bg, Color32::WHITE, 0.09)
        } else {
            mix(panel_bg, Color32::BLACK, 0.07)
        };
        let field_bg = if dark {
            mix(app_bg, Color32::BLACK, 0.16)
        } else {
            Color32::WHITE
        };
        PaletteColors {
            app_bg,
            header_bg,
            panel_bg,
            card_bg,
            elevated_bg,
            field_bg,
            border: border_c,
            border_subtle: mix(panel_bg, border_c, 0.65),
            control_edge: mix(border_c, text_c, 0.22),
            text: text_c,
            text_dim: mix(panel_bg, text_c, 0.78),
            text_faint: mix(panel_bg, text_c, 0.60),
            row_alt: mix(panel_bg, app_bg, 0.35),
            row_selected: mix(panel_bg, accent, if dark { 0.28 } else { 0.20 }),
        }
    };

    let mut c = match palette {
        StudioPalette::Obsidian => from_quad(0x0B0C0E, 0x16171B, 0xE8EAEF, 0x2E3037, true),
        StudioPalette::Midnight => from_quad(0x070A12, 0x111726, 0xE7EEFC, 0x26324A, true),
        StudioPalette::Graphite => from_quad(0x000000, 0x1d1d1d, 0xd1d1d1, 0x303030, true),
        StudioPalette::Charcoal => from_quad(0x1e1e1e, 0x2c2c2c, 0xd8d8d8, 0x454545, true),
        StudioPalette::Slate => from_quad(0x10151E, 0x202A3B, 0xE6EEFA, 0x384761, true),
        StudioPalette::Nord => from_quad(0x242933, 0x2E3440, 0xECEFF4, 0x4C566A, true),
        StudioPalette::TokyoNight => from_quad(0x16161E, 0x1F2335, 0xC0CAF5, 0x3B4261, true),
        StudioPalette::Catppuccin => from_quad(0x11111B, 0x1E1E2E, 0xCDD6F4, 0x45475A, true),
        StudioPalette::Dracula => from_quad(0x1E1F29, 0x282A36, 0xF8F8F2, 0x44475A, true),
        StudioPalette::RosePine => from_quad(0x191724, 0x26233A, 0xE0DEF4, 0x403D52, true),
        StudioPalette::WarmAsh => from_quad(0xC8C4BC, 0xE8E5DF, 0x1E1D1B, 0xB4AFA6, false),
        StudioPalette::HighContrast => from_quad(0x000000, 0x0A0A0D, 0xFFFFFF, 0x8A93A6, true),
        StudioPalette::Daylight => from_quad(0xb4b4b4, 0xe8e8e8, 0x222222, 0xaaaaaa, false),
        StudioPalette::Custom => {
            let (bg, panel, txt, brd) = custom_palette.unwrap_or((
                [0x1A, 0x1B, 0x1E],
                [0x23, 0x25, 0x29],
                [0xEC, 0xEF, 0xF4],
                [0x3A, 0x3D, 0x45],
            ));
            let hex = |x: [u8; 3]| ((x[0] as u32) << 16) | ((x[1] as u32) << 8) | (x[2] as u32);
            from_quad(
                hex(bg),
                hex(panel),
                hex(txt),
                hex(brd),
                !matches!(kind, ThemeKind::Light),
            )
        }
    };

    if brightness.abs() >= 0.001 {
        c.app_bg = shift_brightness(c.app_bg, brightness);
        c.header_bg = shift_brightness(c.header_bg, brightness);
        c.panel_bg = shift_brightness(c.panel_bg, brightness);
        c.card_bg = shift_brightness(c.card_bg, brightness);
        c.elevated_bg = shift_brightness(c.elevated_bg, brightness);
        c.field_bg = shift_brightness(c.field_bg, brightness);
        c.border = shift_brightness(c.border, brightness);
        c.border_subtle = shift_brightness(c.border_subtle, brightness);
        c.control_edge = shift_brightness(c.control_edge, brightness);
        c.row_alt = shift_brightness(c.row_alt, brightness);
        c.row_selected = shift_brightness(c.row_selected, brightness);
    }
    c
}
