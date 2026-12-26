//! What is behind the new tab.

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

    /// Soft enough for the text of the system over them.
    pub fn colors(self, dark: bool) -> Option<Colors> {
        Some(match (self, dark) {
            (Self::None | Self::Picture, _) => return None,
            (Self::Mist, false) => [0xe9eff5, 0xcfdce8],
            (Self::Mist, true) => [0x1b232c, 0x2a3744],
            (Self::Dawn, false) => [0xfff1e4, 0xf9d9d3],
            (Self::Dawn, true) => [0x2b2021, 0x43302e],
            (Self::Forest, false) => [0xedf4ea, 0xcfe3d3],
            (Self::Forest, true) => [0x18231d, 0x25382d],
            (Self::Dusk, false) => [0xf0ecfa, 0xdcd3f0],
            (Self::Dusk, true) => [0x201c2e, 0x342c4a],
        })
    }
}

/// How much black goes over a picture whose lightest part has this lightness, from 0 to 1, so that white text has a contrast
/// of 4.5 with it, as the guides ask for.
pub fn shade(lightest: f64) -> f64 {
    /// The lightest gray with that contrast.
    const LIGHTEST: f64 = 0.466;
    let enough = 1.0 - LIGHTEST / lightest.max(LIGHTEST);
    // The text has thin lines, so a dark picture gets a little too.
    enough.max(0.15)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn relative_luminance(color: u32) -> f64 {
        let part = |shift: u32| {
            let part = f64::from(color >> shift & 0xff) / 255.0;
            if part <= 0.04045 {
                part / 12.92
            } else {
                ((part + 0.055) / 1.055).powf(2.4)
            }
        };
        0.2126 * part(16) + 0.7152 * part(8) + 0.0722 * part(0)
    }

    #[test]
    fn text_can_be_read_over_every_gradient() {
        for background in Background::DRAWN {
            assert_eq!(Background::named(background.name()), Some(background));
            for color in background.colors(false).into_iter().flatten() {
                assert!(
                    (relative_luminance(color) + 0.05) / 0.05 > 12.0,
                    "{color:x}"
                );
            }
            for color in background.colors(true).into_iter().flatten() {
                assert!(
                    1.05 / (relative_luminance(color) + 0.05) > 10.0,
                    "{color:x}"
                );
            }
        }
    }

    #[test]
    fn a_light_picture_gets_dark_enough_for_white_text() {
        for lightest in [0.0, 0.3, 0.6, 1.0] {
            let gray = (lightest * (1.0 - shade(lightest)) * 255.0) as u32;
            let color = gray << 16 | gray << 8 | gray;
            assert!(
                1.05 / (relative_luminance(color) + 0.05) >= 4.5,
                "{lightest}"
            );
        }
    }
}
