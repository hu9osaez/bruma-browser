use std::borrow::Cow;

use rust_i18n::t;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Background {
    /// The color of the window.
    #[default]
    None,
    Mist,
    Dawn,
    Forest,
    Dusk,
    Picture,
}

/// From one corner to the opposite one, as `0xRRGGBB`.
pub type Colors = [u32; 2];

impl Background {
    pub const DRAWN: [Self; 5] = [Self::None, Self::Mist, Self::Dawn, Self::Forest, Self::Dusk];

    pub fn name(self) -> &'static str {
        match self {
            Self::None => "none",
            Self::Mist => "mist",
            Self::Dawn => "dawn",
            Self::Forest => "forest",
            Self::Dusk => "dusk",
            Self::Picture => "picture",
        }
    }

    pub fn named(name: &str) -> Option<Self> {
        let all = Self::DRAWN.into_iter().chain([Self::Picture]);
        all.into_iter().find(|background| background.name() == name)
    }

    pub fn title(self) -> Cow<'static, str> {
        match self {
            Self::None => t!("newtab.background.none"),
            Self::Mist => t!("newtab.background.mist"),
            Self::Dawn => t!("newtab.background.dawn"),
            Self::Forest => t!("newtab.background.forest"),
            Self::Dusk => t!("newtab.background.dusk"),
            Self::Picture => t!("newtab.background.picture"),
        }
    }

    /// Soft enough for the text of Bruma over them.
    pub fn colors(self, dark: bool) -> Option<Colors> {
        Some(match (self, dark) {
            (Self::None | Self::Picture, _) => return None,
            (Self::Mist, false) => [0xedf0f2, 0xdce2e7],
            (Self::Mist, true) => [0x1f2326, 0x2a3036],
            (Self::Dawn, false) => [0xf4efeb, 0xe9deda],
            (Self::Dawn, true) => [0x262120, 0x352d2b],
            (Self::Forest, false) => [0xeef1ed, 0xdbe3dc],
            (Self::Forest, true) => [0x1e2320, 0x2a322d],
            (Self::Dusk, false) => [0xf0eef3, 0xe0dce8],
            (Self::Dusk, true) => [0x222027, 0x312d39],
        })
    }
}

/// How much black goes over a picture whose lightest part has this relative luminance, from 0 to 1, so that white text has
/// a contrast of 4.5 with it, as the guides ask for.
pub fn shade(lightest: f64) -> f64 {
    /// The lightest gray of a screen with that contrast against white.
    const LIGHTEST: f64 = 118.0 / 255.0;
    // The black goes over the values of the screen, which are not linear.
    let gray = if lightest <= 0.0031308 {
        lightest * 12.92
    } else {
        1.055 * lightest.powf(1.0 / 2.4) - 0.055
    };
    let enough = 1.0 - LIGHTEST / gray.max(LIGHTEST);
    // The text has thin lines, so a dark picture gets a little too.
    enough.max(0.15)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::theme::contrast;

    #[test]
    fn every_background_has_a_name() {
        for background in Background::DRAWN {
            assert_eq!(Background::named(background.name()), Some(background));
        }
    }

    #[test]
    fn a_light_picture_gets_dark_enough_for_white_text() {
        for color in [
            0xffffffff_u32,
            0xccccccff,
            0x00ff00ff,
            0x00ffffff,
            0xffff00ff,
            0x7fff00ff,
            0xff0000ff,
        ] {
            let lightest = crate::theme::luminance(color);
            let keep = 1.0 - shade(lightest);
            let part =
                |shift: u32| ((f64::from(color >> shift & 0xff) * keep).round() as u32) << shift;
            let under = part(24) | part(16) | part(8) | 0xff;
            let contrast = contrast(under, 0xffffffff);
            assert!(contrast >= 4.5, "{color:08x}: {contrast}");
            // No darker than it has to be, except for the little that every picture gets.
            assert!(contrast < 4.7 || keep == 0.85, "{color:08x}: {contrast}");
        }
    }
}
