//! Celý vzhled na jednom místě, ať jde vyměnit bez zásahu do zbytku aplikace.

use std::sync::Arc;

use eframe::egui::{self, Color32, CornerRadius, FontData, FontDefinitions, FontFamily, FontId, TextStyle, Theme};

pub struct Palette {
    pub background: Color32,
    pub panel: Color32,
    pub ink: Color32,
    pub muted: Color32,
    pub line: Color32,
    /// Obrys tlačítek, výraznější než dělicí čáry.
    pub edge: Color32,
    pub road: Color32,
    pub mine: Color32,
    pub reference: Color32,
    pub loss: Color32,
    pub gain: Color32,
}

const LIGHT: Palette = Palette {
    background: Color32::from_rgb(0xff, 0xff, 0xff),
    panel: Color32::from_rgb(0xf4, 0xf5, 0xf6),
    ink: Color32::from_rgb(0x16, 0x18, 0x1b),
    muted: Color32::from_rgb(0x5b, 0x5f, 0x64),
    line: Color32::from_rgb(0xda, 0xdc, 0xdf),
    edge: Color32::from_rgb(0xb4, 0xb8, 0xbd),
    road: Color32::from_rgb(0xc4, 0xc7, 0xca),
    mine: Color32::from_rgb(0x1f, 0x6f, 0xd6),
    reference: Color32::from_rgb(0xd9, 0x74, 0x00),
    loss: Color32::from_rgb(0xd3, 0x2f, 0x2f),
    gain: Color32::from_rgb(0x0a, 0x8f, 0x78),
};

const DARK: Palette = Palette {
    background: Color32::from_rgb(0x15, 0x17, 0x1a),
    panel: Color32::from_rgb(0x1d, 0x20, 0x24),
    ink: Color32::from_rgb(0xf1, 0xf2, 0xf3),
    muted: Color32::from_rgb(0xa3, 0xa8, 0xae),
    line: Color32::from_rgb(0x34, 0x38, 0x3d),
    edge: Color32::from_rgb(0x55, 0x5a, 0x61),
    road: Color32::from_rgb(0x52, 0x57, 0x5d),
    mine: Color32::from_rgb(0x4b, 0x93, 0xee),
    reference: Color32::from_rgb(0xe0, 0x85, 0x1a),
    loss: Color32::from_rgb(0xf0, 0x58, 0x4c),
    gain: Color32::from_rgb(0x19, 0xa8, 0x8c),
};

impl Palette {
    /// Barva ztráty nebo zisku. Rozdíl menší než `least` je šedý.
    pub fn of_loss(&self, seconds: f32, least: f32) -> Color32 {
        if seconds > least {
            self.loss
        } else if seconds < -least {
            self.gain
        } else {
            self.muted
        }
    }
}

/// Laky aut jsou v obou režimech stejné, v tmavém by světlejší odstíny křivek na slunci vybledly.
pub const PAINTS: [Color32; 2] = [LIGHT.mine, LIGHT.reference];

pub fn palette(ui: &egui::Ui) -> &'static Palette {
    if ui.visuals().dark_mode { &DARK } else { &LIGHT }
}

const SEMIBOLD: &str = "semibold";
const CONDENSED: &str = "condensed";

pub fn body(size: f32) -> FontId {
    FontId::new(size, FontFamily::Proportional)
}

pub fn semibold(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name(SEMIBOLD.into()))
}

/// Úzké tučné písmo pro nadpisy a velká čísla.
pub fn condensed(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name(CONDENSED.into()))
}

pub fn install(ctx: &egui::Context) {
    let mut fonts = FontDefinitions::default();
    let fallback = fonts.families[&FontFamily::Proportional].clone();
    let bundled: [(FontFamily, &str, &'static [u8]); 3] = [
        (FontFamily::Proportional, "Barlow", include_bytes!("../assets/fonts/Barlow-Medium.ttf")),
        (FontFamily::Name(SEMIBOLD.into()), "Barlow SemiBold", include_bytes!("../assets/fonts/Barlow-SemiBold.ttf")),
        (
            FontFamily::Name(CONDENSED.into()),
            "Barlow Condensed",
            include_bytes!("../assets/fonts/BarlowCondensed-Bold.ttf"),
        ),
    ];
    for (family, name, bytes) in bundled {
        fonts.font_data.insert(name.into(), Arc::new(FontData::from_static(bytes)));
        let names = std::iter::once(name.to_owned()).chain(fallback.iter().cloned()).collect();
        fonts.families.insert(family, names);
    }
    ctx.set_fonts(fonts);

    for (theme, palette) in [(Theme::Light, &LIGHT), (Theme::Dark, &DARK)] {
        ctx.style_mut_of(theme, |style| {
            style.text_styles.insert(TextStyle::Body, body(15.0));
            style.text_styles.insert(TextStyle::Button, body(15.0));
            style.text_styles.insert(TextStyle::Small, body(13.0));
            style.text_styles.insert(TextStyle::Heading, condensed(20.0));
            style.spacing.item_spacing = egui::vec2(8.0, 6.0);
            style.spacing.button_padding = egui::vec2(10.0, 5.0);
            style.visuals.panel_fill = palette.background;
            style.visuals.window_fill = palette.panel;
            style.visuals.override_text_color = Some(palette.ink);
            style.visuals.weak_text_color = Some(palette.muted);
            style.visuals.widgets.noninteractive.bg_stroke.color = palette.line;
            // Okno má všude ostré rohy, jako grafika v přenosu.
            let widgets = &mut style.visuals.widgets;
            for widget in [
                &mut widgets.noninteractive,
                &mut widgets.inactive,
                &mut widgets.hovered,
                &mut widgets.active,
                &mut widgets.open,
            ] {
                widget.corner_radius = CornerRadius::ZERO;
            }
            style.visuals.menu_corner_radius = CornerRadius::ZERO;
            style.visuals.window_corner_radius = CornerRadius::ZERO;
            style.visuals.window_stroke.color = palette.edge;
        });
    }
}
