//! The look of the window: a painting behind the window, translucent paper-like
//! surfaces over it, and a display face for headings.
//!
//! Light mode shows a watercolor landscape, dark mode a starry night.

use crate::theme::{self, DARK, LIGHT, Palette, mix_color, with_alpha};
use iced::widget::image::Handle;
use iced::{Color, Element, Font, Length, color};
use std::sync::LazyLock;
use std::sync::atomic::{AtomicBool, Ordering};

/// Watercolor: indigo ink on warm paper. The red of the sun stays in the
/// picture; no accent role uses it, so red still only means danger.
pub const WATERCOLOR: Palette = Palette {
    primary: color!(0x35498A),
    on_primary: color!(0xFFFFFF),
    primary_container: color!(0xD8E0F4),
    on_primary_container: color!(0x101D45),
    secondary: color!(0x4A5F78),
    secondary_container: color!(0xCFDDEB),
    on_secondary_container: color!(0x0F2133),
    tertiary: color!(0x6B4E86),
    on_tertiary: color!(0xFFFFFF),
    background: color!(0xFCF8F0),
    surface: color!(0xFCF8F0),
    surface_bright: color!(0xFFFEFB),
    surface_container_lowest: color!(0xFFFFFF),
    surface_container_low: color!(0xF7F2E8),
    surface_container: color!(0xF4EEE3),
    surface_container_high: color!(0xECE5D8),
    surface_container_highest: color!(0xE4DCCD),
    on_surface: color!(0x252736),
    on_surface_variant: color!(0x474858),
    outline: color!(0x747482),
    outline_variant: color!(0xD6CDBE),
    scrim: color!(0x1B2340),
    ..LIGHT
};

/// Starry night: pale star yellow on deep blue. Warnings move to orange so
/// they stay apart from the yellow accent.
pub const STARRY_NIGHT: Palette = Palette {
    primary: color!(0xF6D978),
    on_primary: color!(0x2A2000),
    primary_container: color!(0x2F5596),
    on_primary_container: color!(0xE6EEFF),
    secondary: color!(0xB9C8EA),
    secondary_container: color!(0x2D467B),
    on_secondary_container: color!(0xE0E8FF),
    tertiary: color!(0x8FC7DA),
    on_tertiary: color!(0x06303D),
    warning: color!(0xFFB074),
    warning_container: color!(0x5E3410),
    on_warning_container: color!(0xFFDCC2),
    background: color!(0x0F1A36),
    surface: color!(0x0F1A36),
    surface_bright: color!(0x1A2A52),
    surface_container_lowest: color!(0x0A1228),
    surface_container_low: color!(0x14213F),
    surface_container: color!(0x182748),
    surface_container_high: color!(0x213359),
    surface_container_highest: color!(0x2B3F6B),
    on_surface: color!(0xF0F2F9),
    on_surface_variant: color!(0xCBD4E8),
    outline: color!(0x8A9ABD),
    outline_variant: color!(0x3C4F7B),
    scrim: color!(0x040817),
    ..DARK
};

/// The sun on a switch in the watercolor.
pub const SUN: Color = color!(0xFFC94D);

/// Colours on the paper of a popup besides its own.
pub struct Sheet {
    /// Its sun or star, and its hills. Faint enough that text over them keeps
    /// its contrast.
    pub sky: Color,
    pub hills: Color,
    pub tape: Color,
    /// How much whiter the paper is inside, where it tore.
    pub fibre: f32,
}

pub fn sheet(dark: bool) -> Sheet {
    if dark {
        Sheet {
            sky: with_alpha(STARRY_NIGHT.primary, 0.30),
            hills: color!(0x0A1228, 0.35),
            tape: with_alpha(STARRY_NIGHT.primary, 0.62),
            fibre: 0.42,
        }
    } else {
        Sheet {
            sky: color!(0xE8806A, 0.30),
            hills: color!(0x5F7390, 0.16),
            tape: color!(0x7F9CC4, 0.62),
            fibre: 0.75,
        }
    }
}

/// Opacity of the one sheet of paper between the painting and the window.
pub const PAGE: f32 = 0.72;
/// Opacity of cards. Dialogs are not cards here: they cover other text, so
/// they stay opaque.
pub const CARD: f32 = 0.78;

const CALLIGRAPHY: &str = "Charmonman";
const BRUSH: &str = "Grechen Fuemen";
/// Display faces, registered with iced at startup.
pub const FONTS: [&[u8]; 2] = [
    include_bytes!("../fonts/display/Charmonman-Bold.ttf"),
    include_bytes!("../fonts/display/GrechenFuemen-Regular.ttf"),
];

static WATERCOLOR_IMAGE: LazyLock<Handle> =
    LazyLock::new(|| Handle::from_bytes(include_bytes!("../assets/paintings/wash.jpg").as_slice()));
static NIGHT_IMAGE: LazyLock<Handle> = LazyLock::new(|| {
    Handle::from_bytes(include_bytes!("../assets/paintings/night.jpg").as_slice())
});

static DISPLAY_FACE: AtomicBool = AtomicBool::new(false);

/// Allow the display faces. They cover Latin and Vietnamese only, and the
/// system-font setting asks for no bundled face at all.
pub fn set_display_face(allowed: bool) {
    DISPLAY_FACE.store(allowed, Ordering::Relaxed);
}

/// `c` as paper over the painting.
pub fn paper(c: Color, alpha: f32) -> Color {
    with_alpha(c, alpha)
}

/// Two pigments running into each other, `k` of `b` at the far end.
pub fn wash(a: Color, b: Color, k: f32) -> iced::Background {
    iced::gradient::Linear::new(iced::Degrees(100.0))
        .add_stop(0.0, a)
        .add_stop(1.0, mix_color(a, b, k))
        .into()
}

fn display_face() -> bool {
    DISPLAY_FACE.load(Ordering::Relaxed)
}

pub fn heading_font() -> Font {
    if !display_face() {
        theme::emphasis::medium()
    } else if theme::runtime_dark() {
        Font::with_name(BRUSH)
    } else {
        Font {
            weight: iced::font::Weight::Bold,
            ..Font::with_name(CALLIGRAPHY)
        }
    }
}

/// The display faces draw small letters, so a heading grows to match. Only page
/// titles and the dashboard device name use them; smaller text is unreadable.
pub fn heading_size(size: f32) -> f32 {
    if display_face() { size * 1.25 } else { size }
}

/// Put the painting behind the window content.
pub fn backdrop<'a, M: 'a>(content: Element<'a, M>) -> Element<'a, M> {
    let handle = if theme::runtime_dark() {
        &NIGHT_IMAGE
    } else {
        &WATERCOLOR_IMAGE
    };
    iced::widget::stack![
        iced::widget::image(Handle::clone(handle))
            .content_fit(iced::ContentFit::Cover)
            .width(Length::Fill)
            .height(Length::Fill),
        iced::widget::container(content)
            .width(Length::Fill)
            .height(Length::Fill)
            .style(|t| iced::widget::container::Style {
                background: Some(with_alpha(theme::active_palette_for(t).background, PAGE).into()),
                ..Default::default()
            })
    ]
    .into()
}

#[cfg(test)]
mod tests {
    use super::*;
    use iced::advanced::graphics::text::cosmic_text::fontdb;

    #[test]
    fn display_faces_register_under_the_requested_names() {
        let mut db = fontdb::Database::new();
        for bytes in FONTS {
            db.load_font_data(bytes.to_vec());
        }
        for (name, weight) in [(CALLIGRAPHY, 700), (BRUSH, 400)] {
            assert!(
                db.faces()
                    .any(|f| f.families[0].0 == name && f.weight.0 == weight),
                "{name} {weight} is not bundled"
            );
        }
    }
}
