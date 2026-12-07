use crate::{config::ColorTheme, i18n::Text};
use egui::{self, Color32, Stroke};

pub(super) const CHOICES: [ColorTheme; 6] = [
    ColorTheme::System,
    ColorTheme::White,
    ColorTheme::Black,
    ColorTheme::Blue,
    ColorTheme::Green,
    ColorTheme::Pink,
];

pub(super) fn label(theme: ColorTheme) -> Text {
    match theme {
        ColorTheme::System => Text::System,
        ColorTheme::White => Text::White,
        ColorTheme::Black => Text::Black,
        ColorTheme::Blue => Text::Blue,
        ColorTheme::Green => Text::Green,
        ColorTheme::Pink => Text::Pink,
    }
}

#[derive(Clone, Copy)]
pub(super) struct Tint {
    pub ink: Color32,
    pub tile: (Color32, Color32),
    pub button: (Color32, Color32),
}

impl Tint {
    const fn new(ink: u32, tile: (u32, u32), button: (u32, u32)) -> Self {
        Self {
            ink: rgb(ink),
            tile: (rgb(tile.0), rgb(tile.1)),
            button: (rgb(button.0), rgb(button.1)),
        }
    }
}

#[derive(Clone, Copy)]
pub(super) struct PulsePalette {
    pub surface: Color32,
    pub border: Color32,
    pub halo: Color32,
    pub axis: Color32,
    pub ecg: Color32,
}

#[derive(Clone, Copy)]
pub(super) struct Palette {
    pub mode: egui::Theme,
    pub background: Color32,
    pub surface: Color32,
    pub control: Color32,
    pub border: Color32,
    pub text: Color32,
    pub muted: Color32,
    pub accent: Color32,
    pub on_accent: Color32,
    pub success: Color32,
    pub warning: Color32,
    pub button_border: Color32,
    pub bluetooth: Tint,
    pub osc: Tint,
    pub pulse: PulsePalette,
    selection: Color32,
}

pub(super) fn resolve(preference: ColorTheme, system: Option<egui::Theme>) -> ColorTheme {
    match (preference, system) {
        (ColorTheme::System, Some(egui::Theme::Light)) => ColorTheme::White,
        (ColorTheme::System, _) => ColorTheme::Black,
        (fixed, _) => fixed,
    }
}

pub(super) fn palette(appearance: ColorTheme) -> &'static Palette {
    match appearance {
        ColorTheme::White => &WHITE,
        ColorTheme::Black | ColorTheme::System => &BLACK,
        ColorTheme::Blue => &BLUE,
        ColorTheme::Green => &GREEN,
        ColorTheme::Pink => &PINK,
    }
}

impl Palette {
    pub(super) fn visuals(&self) -> egui::Visuals {
        let mut visuals = match self.mode {
            egui::Theme::Dark => egui::Visuals::dark(),
            egui::Theme::Light => egui::Visuals::light(),
        };
        visuals.override_text_color = Some(self.text);
        visuals.weak_text_color = Some(self.muted);
        visuals.hyperlink_color = self.accent;
        visuals.panel_fill = self.background;
        visuals.window_fill = self.surface;
        visuals.extreme_bg_color = self.background;
        visuals.faint_bg_color = self.control;
        for widgets in [
            &mut visuals.widgets.inactive,
            &mut visuals.widgets.noninteractive,
        ] {
            widgets.bg_fill = self.control;
            widgets.weak_bg_fill = self.control;
            widgets.bg_stroke.color = self.border;
        }
        visuals.widgets.hovered.bg_fill = self.border;
        visuals.widgets.hovered.weak_bg_fill = self.border;
        visuals.widgets.hovered.bg_stroke.color = self.muted;
        visuals.widgets.active.bg_stroke.color = self.accent;
        visuals.selection.bg_fill = self.selection;
        visuals.selection.stroke = Stroke::new(1.0_f32, self.accent);
        visuals
    }
}

const fn rgb(hex: u32) -> Color32 {
    Color32::from_rgb((hex >> 16) as u8, (hex >> 8) as u8, hex as u8)
}

const fn halo(hex: u32, alpha: u8) -> Color32 {
    Color32::from_rgba_unmultiplied_const((hex >> 16) as u8, (hex >> 8) as u8, hex as u8, alpha)
}

const BLACK: Palette = Palette {
    mode: egui::Theme::Dark,
    background: rgb(0x10111d),
    surface: rgb(0x171926),
    control: rgb(0x202232),
    border: rgb(0x303247),
    text: rgb(0xf6f3ff),
    muted: rgb(0xa9aac0),
    accent: rgb(0xff98bc),
    on_accent: rgb(0x10111d),
    success: rgb(0x91ebc3),
    warning: rgb(0xf9c37e),
    button_border: rgb(0x43465c),
    bluetooth: Tint::new(0xd0c8ff, (0x292644, 0x414069), (0x332b51, 0x554b82)),
    osc: Tint::new(0xa0e9df, (0x203737, 0x305552), (0x233638, 0x3a585b)),
    pulse: PulsePalette {
        surface: rgb(0x181728),
        border: rgb(0x55364d),
        halo: halo(0x89375d, 155),
        axis: rgb(0xd0b8cf),
        ecg: rgb(0xffd0e1),
    },
    selection: rgb(0x5a2d43),
};

pub(super) const WHITE: Palette = Palette {
    mode: egui::Theme::Light,
    background: rgb(0xf4f6fa),
    surface: rgb(0xffffff),
    control: rgb(0xeef1f7),
    border: rgb(0xd0d7e6),
    text: rgb(0x172239),
    muted: rgb(0x4e5c74),
    accent: rgb(0xa62959),
    on_accent: rgb(0xffffff),
    success: rgb(0x176348),
    warning: rgb(0x82480d),
    button_border: rgb(0xc8d2e4),
    bluetooth: Tint::new(0x40379a, (0xedeafe, 0xd1caef), (0xefecfb, 0xcbc3eb)),
    osc: Tint::new(0x145e60, (0xe2f5f3, 0xb9e0dc), (0xebfaf8, 0xb8ddda)),
    pulse: PulsePalette {
        surface: rgb(0xfff8fc),
        border: rgb(0xe3b7cd),
        halo: halo(0xedb4cd, 100),
        axis: rgb(0x6c4760),
        ecg: rgb(0x9e2758),
    },
    selection: rgb(0xedd6e3),
};

const BLUE: Palette = Palette {
    background: rgb(0x0d182a),
    surface: rgb(0x13243d),
    control: rgb(0x1b304e),
    border: rgb(0x354d6d),
    text: rgb(0xedf6ff),
    muted: rgb(0xabc1db),
    accent: rgb(0x83cbff),
    on_accent: rgb(0x0d182a),
    button_border: rgb(0x47688c),
    bluetooth: Tint::new(0xb9d9ff, (0x1c3558, 0x395a84), (0x223e62, 0x46658b)),
    osc: Tint::new(0xa8e8ee, (0x1b374a, 0x385a70), (0x1d3b50, 0x435f75)),
    pulse: PulsePalette {
        surface: rgb(0x14243b),
        border: rgb(0x355882),
        halo: halo(0x286cba, 142),
        axis: rgb(0xb5ceed),
        ecg: rgb(0xc4eaff),
    },
    selection: rgb(0x283f62),
    ..BLACK
};

const GREEN: Palette = Palette {
    background: rgb(0x0c1c18),
    surface: rgb(0x132822),
    control: rgb(0x1b352c),
    border: rgb(0x35584b),
    text: rgb(0xeaf8f1),
    muted: rgb(0xacc6ba),
    accent: rgb(0x88dfaf),
    on_accent: rgb(0x0c1c18),
    button_border: rgb(0x446a5a),
    bluetooth: Tint::new(0xb6ead5, (0x23463a, 0x3b6455), (0x26463c, 0x4b7061)),
    osc: Tint::new(0xd3eaa9, (0x30432e, 0x4e6447), (0x324734, 0x536c4b)),
    pulse: PulsePalette {
        surface: rgb(0x162c23),
        border: rgb(0x3d6551),
        halo: halo(0x387453, 140),
        axis: rgb(0xbfdbc9),
        ecg: rgb(0xcef7df),
    },
    selection: rgb(0x254b3d),
    ..BLACK
};

const PINK: Palette = Palette {
    background: rgb(0xf9eaf2),
    surface: rgb(0xfff5fa),
    control: rgb(0xf6e3ee),
    border: rgb(0xdcbbd1),
    text: rgb(0x421c38),
    muted: rgb(0x704a69),
    accent: rgb(0xa62868),
    on_accent: rgb(0xfff7fc),
    button_border: rgb(0xd2a7c2),
    bluetooth: Tint::new(0x66328b, (0xf0def9, 0xdabbe9), (0xf2e2fb, 0xd8b8e6)),
    osc: Tint::new(0x854361, (0xf4dce9, 0xe3b6cf), (0xf7e2ed, 0xe5b9d0)),
    pulse: PulsePalette {
        surface: rgb(0xffeff8),
        border: rgb(0xe3abc9),
        halo: halo(0xeaa7cf, 102),
        axis: rgb(0x704261),
        ecg: rgb(0xa12365),
    },
    selection: rgb(0xf1cfe4),
    ..WHITE
};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_default_theme_follows_the_system() {
        assert_eq!(
            resolve(ColorTheme::System, Some(egui::Theme::Light)),
            ColorTheme::White
        );
        assert_eq!(
            resolve(ColorTheme::System, Some(egui::Theme::Dark)),
            ColorTheme::Black
        );
        assert_eq!(resolve(ColorTheme::System, None), ColorTheme::Black);
        for choice in CHOICES.into_iter().skip(1) {
            assert_eq!(resolve(choice, Some(egui::Theme::Light)), choice);
            assert_eq!(resolve(choice, Some(egui::Theme::Dark)), choice);
        }
    }

    #[test]
    fn theme_text_keeps_readable_contrast() {
        fn luminance(color: Color32) -> f32 {
            let [r, g, b, _] = color.to_array().map(|value| {
                let srgb = f32::from(value) / 255.0;
                if srgb <= 0.04045 {
                    srgb / 12.92
                } else {
                    ((srgb + 0.055) / 1.055).powf(2.4)
                }
            });
            0.2126 * r + 0.7152 * g + 0.0722 * b
        }

        for choice in CHOICES.into_iter().skip(1) {
            let p = palette(choice);
            for (ink, fill) in [
                (p.text, p.background),
                (p.text, p.surface),
                (p.text, p.control),
                (p.muted, p.surface),
                (p.success, p.surface),
                (p.warning, p.surface),
                (p.on_accent, p.accent),
                (p.accent, p.surface),
                (p.accent, p.pulse.surface),
                (p.text, p.selection),
                (p.bluetooth.ink, p.bluetooth.button.0),
                (p.osc.ink, p.osc.button.0),
                (p.pulse.axis, p.pulse.surface),
                (p.pulse.ecg, p.pulse.surface),
            ] {
                let (a, b) = (luminance(ink), luminance(fill));
                let ratio = (a.max(b) + 0.05) / (a.min(b) + 0.05);
                assert!(
                    ratio >= 4.5,
                    "{choice:?} {ink:?} on {fill:?} has contrast {ratio:.2}"
                );
            }
        }
    }
}
