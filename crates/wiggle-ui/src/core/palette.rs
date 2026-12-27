//! Matte shell colour tokens
//! (`--shell-base`, `--workspace-surface`, `--surface`, `--surface-2`, `--raised`, `--border`).

use super::settings::Settings;

/// Straight RGBA, 0-255.
pub type Rgba = (u8, u8, u8, u8);

/// Palette preview descriptor for Appearance settings cards.
#[derive(Debug, Clone)]
pub struct PalettePreset {
    pub id: &'static str,
    pub label: &'static str,
    pub description: &'static str,
    pub is_light: bool,
    pub swatch_bg: Rgba,
    pub swatch_panel: Rgba,
    pub swatch_accent: Rgba,
}

pub fn presets() -> &'static [PalettePreset] {
    &[
        PalettePreset {
            id: "wiggle",
            label: "Wiggle Matte Dark",
            description: "Matte charcoal & sage green",
            is_light: false,
            swatch_bg: (0x1a, 0x1b, 0x1b, 255),
            swatch_panel: (0x12, 0x13, 0x12, 255),
            swatch_accent: (0x6d, 0xa3, 0x4d, 255),
        },
        PalettePreset {
            id: "wiggle-light",
            label: "Wiggle Porcelain",
            description: "Crisp matte porcelain",
            is_light: true,
            swatch_bg: (0xed, 0xee, 0xed, 255),
            swatch_panel: (0xf9, 0xfa, 0xf9, 255),
            swatch_accent: (0x50, 0x7e, 0x35, 255),
        },
    ]
}

/// The colour tokens that mirror the CSS custom properties in the workbench shell.
#[allow(dead_code)]
#[derive(Debug, Clone)]
pub struct Palette {
    pub bg: Rgba,
    pub panel: Rgba,
    pub surface: Rgba,
    pub surface_2: Rgba,
    pub raised: Rgba,
    pub track: Rgba,
    pub tab_active: Rgba,
    pub selected_row: Rgba,
    pub ledge: Rgba,
    pub float: Rgba,
    pub text: Rgba,
    pub text_2: Rgba,
    pub text_3: Rgba,
    pub text_4: Rgba,
    pub accent: Rgba,
    pub on_accent: Rgba,
    pub brand_soft: Rgba,
    pub selection: Rgba,
    pub line: Rgba,
    pub line_strong: Rgba,
    pub matte_edge: Rgba,
    pub focus: Rgba,
    pub add: Rgba,
    pub del: Rgba,
    pub warn: Rgba,
    pub on_warn: Rgba,
    pub on_danger: Rgba,
    pub danger: Rgba,
}

const fn rgb(r: u8, g: u8, b: u8) -> Rgba {
    (r, g, b, 255)
}

const fn rgba(r: u8, g: u8, b: u8, a: u8) -> Rgba {
    (r, g, b, a)
}

/// Matte dark workbench theme:
///   --shell-base: #1a1b1b, --workspace-surface: #121312,
///   --surface: #131514, --surface-2: #191b1a, --raised: #202320,
///   --border: #1f221f, --tab-track: #222622, --tab-active-surface: #2a2d2a,
///   --selected: #262a25, --popover: #161816, --text: #dcdcdc,
///   --muted: #acafab, --faint: #919590, --brand-2: #6da34d, --brand-dim: #578c32.
fn modern_dark() -> Palette {
    Palette {
        bg: rgb(0x1a, 0x1b, 0x1b),
        panel: rgb(0x12, 0x13, 0x12),
        surface: rgb(0x13, 0x15, 0x14),
        surface_2: rgb(0x19, 0x1b, 0x1a),
        raised: rgb(0x20, 0x23, 0x20),
        track: rgb(0x22, 0x26, 0x22),
        tab_active: rgb(0x2a, 0x2d, 0x2a),
        selected_row: rgb(0x26, 0x2a, 0x25),
        ledge: rgb(0x2f, 0x32, 0x2f),
        float: rgb(0x16, 0x18, 0x16),
        text: rgb(0xeb, 0xec, 0xea),
        text_2: rgb(0xac, 0xaf, 0xab),
        text_3: rgb(0x91, 0x95, 0x90),
        text_4: rgb(0x71, 0x77, 0x6e),
        accent: rgb(0x6d, 0xa3, 0x4d),
        on_accent: rgb(0xff, 0xff, 0xff),
        brand_soft: rgb(0x57, 0x8c, 0x32),
        selection: rgba(0xeb, 0xec, 0xea, 28),
        line: rgb(0x1f, 0x22, 0x1f),
        line_strong: rgba(0xff, 0xff, 0xff, 31), // rgb(255 255 255 / 12%)
        matte_edge: rgba(0xff, 0xff, 0xff, 18),  // rgb(255 255 255 / 7%)
        focus: rgb(0x6d, 0xa3, 0x4d),
        add: rgba(0x6d, 0xa3, 0x4d, 36),
        del: rgba(0xcf, 0x2f, 0x2f, 40),
        warn: rgb(0xf5, 0x9e, 0x0b),
        on_warn: rgb(0x11, 0x11, 0x11),
        on_danger: rgb(0xff, 0xff, 0xff),
        danger: rgb(0xcf, 0x2f, 0x2f),
    }
}

/// Matte light workbench theme:
///   --shell-base: #edeeed, --workspace-surface: #f9faf9,
///   --surface: #ffffff, --surface-2: #f3f4f3, --raised: #eaecea,
///   --border: #e3e5e3, --tab-track: #e4e7e4, --tab-active-surface: #ffffff,
///   --selected: #e7eae7, --text: #181a19, --muted: #515452, --faint: #595c59.
fn modern_light() -> Palette {
    Palette {
        bg: rgb(0xed, 0xee, 0xed),
        panel: rgb(0xf9, 0xfa, 0xf9),
        surface: rgb(0xff, 0xff, 0xff),
        surface_2: rgb(0xf3, 0xf4, 0xf3),
        raised: rgb(0xea, 0xec, 0xea),
        track: rgb(0xe4, 0xe7, 0xe4),
        tab_active: rgb(0xff, 0xff, 0xff),
        selected_row: rgb(0xe7, 0xea, 0xe7),
        ledge: rgb(0xd0, 0xd4, 0xd0),
        float: rgb(0xff, 0xff, 0xff),
        text: rgb(0x18, 0x1a, 0x19),
        text_2: rgb(0x51, 0x54, 0x52),
        text_3: rgb(0x59, 0x5c, 0x59),
        text_4: rgb(0x6e, 0x72, 0x6f),
        accent: rgb(0x50, 0x7e, 0x35),
        on_accent: rgb(0xff, 0xff, 0xff),
        brand_soft: rgb(0x6d, 0xa3, 0x4d),
        selection: rgba(0x18, 0x1a, 0x19, 26),
        line: rgb(0xe3, 0xe5, 0xe3),
        line_strong: rgba(20, 35, 28, 36), // rgb(20 35 28 / 14%)
        matte_edge: rgba(20, 35, 28, 20),  // rgb(20 35 28 / 8%)
        focus: rgb(0x50, 0x7e, 0x35),
        add: rgba(0x50, 0x7e, 0x35, 34),
        del: rgba(0xcf, 0x46, 0x46, 40),
        warn: rgb(0xd9, 0x8b, 0x0a),
        on_warn: rgb(0x11, 0x11, 0x11),
        on_danger: rgb(0xff, 0xff, 0xff),
        danger: rgb(0xcf, 0x46, 0x46),
    }
}

pub fn resolve(settings: &Settings) -> Palette {
    let mut palette = match settings.theme.as_str() {
        "light" | "porcelain" => modern_light(),
        _ if settings.ui_palette.ends_with("-light") => modern_light(),
        _ => modern_dark(),
    };
    if settings.contrast == "strong" {
        palette.line = palette.line_strong;
        palette.text_2 = palette.text;
    }
    palette
}

#[allow(dead_code)]
fn tint(rgba: Rgba, alpha: u8) -> Rgba {
    (rgba.0, rgba.1, rgba.2, alpha)
}

/// Push the resolved palette and shell geometry CSS helper colors.
#[allow(dead_code)]
pub fn brush_css(rgba: Rgba) -> String {
    if rgba.3 == 255 {
        format!("#{:02x}{:02x}{:02x}", rgba.0, rgba.1, rgba.2)
    } else {
        format!(
            "rgba({}, {}, {}, {:.3})",
            rgba.0,
            rgba.1,
            rgba.2,
            rgba.3 as f32 / 255.0
        )
    }
}

impl Settings {
    #[allow(dead_code)]
    pub fn reduce_motion(&self) -> bool {
        false
    }
}


pub fn apply(ui: &crate::AppWindow, settings: &super::settings::Settings) {
    let is_light = matches!(settings.theme.as_str(), "light" | "porcelain")
        || matches!(
            settings.ui_palette.as_str(),
            "catppuccin-latte" | "solarized-light" | "wiggle-light"
        )
        || settings.ui_palette.ends_with("-light");
    ui.set_is_light(is_light);
    ui.set_active_palette(settings.ui_palette.clone().into());
    ui.set_is_compact(settings.density == "compact");
    ui.set_is_high_contrast(settings.contrast == "strong");
}
