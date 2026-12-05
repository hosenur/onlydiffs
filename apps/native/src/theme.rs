//! Vesper colours and the fonts chosen in settings.
//! Palette values follow https://github.com/raunofreiberg/vesper.

use gpui::{App, Hsla, WindowAppearance};

use crate::settings::{MONO_FONTS, Settings, UI_FONTS};

pub fn hex(color: u32) -> Hsla {
    gpui::rgb(color).into()
}

pub fn hex_alpha(color: u32, alpha: f32) -> Hsla {
    Hsla {
        a: alpha,
        ..hex(color)
    }
}

/// File icons are bundled in Catppuccin's dark asset set. This does not
/// change the application's Vesper palette.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IconFlavour {
    Mocha,
}

impl IconFlavour {
    pub fn dir(self) -> &'static str {
        "mocha"
    }
}

/// The colours a window uses, and its two fonts.
#[derive(Clone, Copy)]
pub struct Palette {
    pub background: Hsla,
    pub sidebar: Hsla,
    pub border: Hsla,
    pub text: Hsla,
    pub muted: Hsla,
    pub selected: Hsla,
    pub hover: Hsla,
    pub added_bg: Hsla,
    pub added_text: Hsla,
    pub removed_bg: Hsla,
    pub removed_text: Hsla,
    pub fold_bg: Hsla,
    pub danger: Hsla,
    pub warning: Hsla,
    pub modified: Hsla,
    pub guide: Hsla,
    pub accent: Hsla,
    pub on_accent: Hsla,
    pub menu_border: Hsla,
    pub selection: Hsla,
    pub ui_font: &'static str,
    pub mono_font: &'static str,
    pub icons: IconFlavour,
}

impl Palette {
    pub fn current(_appearance: WindowAppearance, cx: &App) -> Self {
        let settings = cx.global::<Settings>();
        let ui_font = Settings::resolve(UI_FONTS, &settings.ui_font, cx);
        let mono_font = Settings::resolve(MONO_FONTS, &settings.mono_font, cx);
        Self {
            background: hex(0x101010),
            sidebar: hex(0x101010),
            border: hex(0x282828),
            text: hex(0xffffff),
            muted: hex(0xa0a0a0),
            selected: hex(0x232323),
            hover: hex(0x282828),
            added_bg: hex_alpha(0x99ffe4, 0.08),
            added_text: hex(0x99ffe4),
            removed_bg: hex_alpha(0xff8080, 0.08),
            removed_text: hex(0xff8080),
            fold_bg: hex(0x161616),
            danger: hex(0xff8080),
            warning: hex(0xffc799),
            modified: hex(0xffc799),
            guide: hex_alpha(0x505050, 0.5),
            accent: hex(0xffc799),
            on_accent: hex(0x000000),
            menu_border: hex(0x343434),
            selection: hex_alpha(0xffffff, 0.14),
            ui_font,
            mono_font,
            icons: IconFlavour::Mocha,
        }
    }
}
