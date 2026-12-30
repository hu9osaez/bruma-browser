//! The look of Bruma, called Niebla: its colors by what they are for, and its few sizes.

use std::fmt::Write;

use crate::tabs::Color;

/// One color for a light window and one for a dark one, as `0xRRGGBBAA`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Ink {
    pub light: u32,
    pub dark: u32,
}

const fn ink(light: u32, dark: u32) -> Ink {
    Ink { light, dark }
}

/// Under the tabs, the bar and the column.
pub const FRAME: Ink = ink(0xe6e8eaff, 0x1d1f21ff);
/// Under the pages of Bruma, the fields and the panels.
pub const PAPER: Ink = ink(0xf7f8f8ff, 0x2a2d30ff);
/// The tab in front.
pub const FRONT: Ink = ink(0xf7f8f8ff, 0x383c40ff);
/// Cards and buttons over the paper.
pub const CARD: Ink = ink(0xeceeefff, 0x34383bff);
/// Under the mouse.
pub const VEIL: Ink = ink(0x1c1f220f, 0xeceeef0f);
pub const PRESSED: Ink = ink(0x1c1f221f, 0xeceeef19);
/// It only separates.
pub const LINE: Ink = ink(0xd3d7daff, 0x44494dff);
/// Around something that a person can write in or press.
pub const EDGE: Ink = ink(0x798087ff, 0x8a9197ff);
pub const TEXT: Ink = ink(0x1c1f22ff, 0xeceeefff);
/// What helps the text.
pub const SECOND: Ink = ink(0x50565cff, 0xb4babfff);
/// A tab that sleeps, and the hint of an empty field.
pub const THIRD: Ink = ink(0x5b6268ff, 0xa3aab0ff);
/// What cannot be pressed now.
pub const OFF: Ink = ink(0x9aa0a5ff, 0x6e757bff);
/// What is chosen, what has the keyboard, how far something is, and links.
pub const ACCENT: Ink = ink(0x4f6475ff, 0x9fb2c1ff);
pub const ACCENT_HOVER: Ink = ink(0x435665ff, 0xb0c1ceff);
pub const ACCENT_PRESSED: Ink = ink(0x374854ff, 0xc1cfdaff);
pub const ON_ACCENT: Ink = ink(0xf7f8f8ff, 0x1c1f22ff);
/// Not safe, broken, or about to delete.
pub const DANGER: Ink = ink(0x8f3a33ff, 0xe5b3acff);
/// A page waits for an answer.
pub const NOTICE: Ink = ink(0x765a1cff, 0xd6bc85ff);
pub const PRIVATE: Ink = ink(0x565273ff, 0xb4b0cfff);
pub const SHADOW: Ink = ink(0x1c1f2233, 0x00000080);

const SEPIA_PAPER: Ink = ink(0xf3ede1ff, 0xf3ede1ff);
const SEPIA_CARD: Ink = ink(0xe9e1d2ff, 0xe9e1d2ff);
const SEPIA_LINE: Ink = ink(0xd8cdbaff, 0xd8cdbaff);
const SEPIA_TEXT: Ink = ink(0x38322aff, 0x38322aff);
const SEPIA_SECOND: Ink = ink(0x625848ff, 0x625848ff);
const SEPIA_ACCENT: Ink = ink(0x6b4f2aff, 0x6b4f2aff);

/// Sizes of the letters, in points.
pub const NOTE: f64 = 11.0;
pub const BASE: f64 = 13.0;
pub const SECTION: f64 = 16.0;
pub const TITLE: f64 = 22.0;
pub const LARGE: f64 = 34.0;
pub const CLOCK: f64 = 72.0;

pub const SMALL_RADIUS: f64 = 4.0;
pub const RADIUS: f64 = 8.0;
pub const CARD_RADIUS: f64 = 12.0;

/// How thick the ring around what has the keyboard is.
pub const RING: f64 = 2.0;

/// What a person asks of macOS for the whole screen.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Sight {
    pub more_contrast: bool,
    pub less_transparency: bool,
    /// What a color says has to be said without it too.
    pub without_color: bool,
}

impl Ink {
    pub fn of(self, dark: bool) -> u32 {
        if dark { self.dark } else { self.light }
    }

    pub fn seen(self, sight: Sight) -> Self {
        match self {
            VEIL | PRESSED if sight.less_transparency => LINE,
            VEIL if sight.more_contrast => PRESSED,
            LINE if sight.more_contrast => EDGE,
            SECOND | THIRD if sight.more_contrast => TEXT,
            _ => self,
        }
    }
}

pub const fn group(color: Color) -> Ink {
    match color {
        Color::Grey => ink(0x5f666cff, 0xb3b8bcff),
        Color::Blue => ink(0x3f5f86ff, 0x94b1dcff),
        Color::Red => ink(0x8e4740ff, 0xd8a39bff),
        Color::Yellow => ink(0x75601fff, 0xcfbc84ff),
        Color::Green => ink(0x45694cff, 0xa0c2a5ff),
        Color::Pink => ink(0x8b4a6bff, 0xdb9cbdff),
        Color::Purple => ink(0x66568fff, 0xbbaeddff),
        Color::Cyan => ink(0x33686eff, 0x8fc0c6ff),
        Color::Orange => ink(0x8c5528ff, 0xdfa376ff),
    }
}

const IN_CSS: [(&str, Ink); 11] = [
    ("paper", PAPER),
    ("card", CARD),
    ("line", LINE),
    ("text", TEXT),
    ("second", SECOND),
    ("accent", ACCENT),
    ("accent-hover", ACCENT_HOVER),
    ("accent-pressed", ACCENT_PRESSED),
    ("on-accent", ON_ACCENT),
    ("veil", VEIL),
    ("pressed", PRESSED),
];

const SEPIA_IN_CSS: [(&str, Ink); 6] = [
    ("paper", SEPIA_PAPER),
    ("card", SEPIA_CARD),
    ("line", SEPIA_LINE),
    ("text", SEPIA_TEXT),
    ("second", SEPIA_SECOND),
    ("accent", SEPIA_ACCENT),
];

fn declarations(colors: &[(&str, Ink)], dark: bool, sight: Sight) -> String {
    let mut css = String::new();
    for (name, ink) in colors {
        let _ = write!(css, "--{name}: #{:08x}; ", ink.seen(sight).of(dark));
    }
    css
}

const MORE_CONTRAST: Sight = Sight {
    more_contrast: true,
    less_transparency: false,
    without_color: false,
};

/// Variables for a page that follows the look of the system.
pub fn css() -> String {
    let all = |dark, sight| declarations(&IN_CSS, dark, sight);
    let plain = Sight::default();
    format!(
        ":root {{ color-scheme: light dark; {} }}
@media (prefers-color-scheme: dark) {{ :root {{ {} }} }}
@media (prefers-contrast: more) {{ :root {{ {} }} }}
@media (prefers-contrast: more) and (prefers-color-scheme: dark) {{ :root {{ {} }} }}
",
        all(false, plain),
        all(true, plain),
        all(false, MORE_CONTRAST),
        all(true, MORE_CONTRAST),
    )
}

/// Variables for the page of the reader, whose look the person chooses.
pub fn reader_css() -> String {
    let all = |dark, sight| declarations(&IN_CSS, dark, sight);
    let mut css = format!(
        ":root[data-look=sepia] {{ {} }}\n",
        declarations(&SEPIA_IN_CSS, false, Sight::default())
    );
    for (sight, start, end) in [
        (Sight::default(), "", ""),
        (MORE_CONTRAST, "@media (prefers-contrast: more) {\n", "}\n"),
    ] {
        let (light, dark) = (all(false, sight), all(true, sight));
        let _ = write!(
            css,
            "{start}:root:is([data-look=light], [data-look=system]) {{ color-scheme: light; {light} }}
:root[data-look=dark] {{ color-scheme: dark; {dark} }}
@media (prefers-color-scheme: dark) {{ :root[data-look=system] {{ color-scheme: dark; {dark} }} }}
{end}"
        );
    }
    css
}

/// How light a color is, as the accessibility guidelines of the web define it. It does not look at how clear it is.
pub fn luminance(rgba: u32) -> f64 {
    let part = |shift: u32| {
        let part = f64::from(rgba >> shift & 0xff) / 255.0;
        if part <= 0.04045 {
            part / 12.92
        } else {
            ((part + 0.055) / 1.055).powf(2.4)
        }
    };
    0.2126 * part(24) + 0.7152 * part(16) + 0.0722 * part(8)
}

/// From 1 to 21.
pub fn contrast(one: u32, other: u32) -> f64 {
    let (one, other) = (luminance(one) + 0.05, luminance(other) + 0.05);
    one.max(other) / one.min(other)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::newtab::background::Background;

    /// What the guidelines ask of a small text, and of a shape.
    const TEXTS: f64 = 4.5;
    const SHAPES: f64 = 3.0;

    /// `top` as it is seen over `below`, which nothing shows through.
    fn over(top: u32, below: u32) -> u32 {
        let clear = f64::from(top & 0xff) / 255.0;
        let part = |shift: u32| {
            let of = |color: u32| f64::from(color >> shift & 0xff);
            ((of(top) * clear + of(below) * (1.0 - clear)).round() as u32) << shift
        };
        part(24) | part(16) | part(8) | 0xff
    }

    #[test]
    fn everything_can_be_read() {
        let grounds = [
            ("the frame", FRAME),
            ("the paper", PAPER),
            ("the tab in front", FRONT),
            ("a card", CARD),
        ];
        let readable = [
            ("text", TEXT, TEXTS),
            ("second", SECOND, TEXTS),
            ("danger", DANGER, TEXTS),
            ("accent", ACCENT, SHAPES),
            ("edge", EDGE, SHAPES),
        ];
        let sights = [false, true].into_iter().flat_map(|more_contrast| {
            [false, true].map(|less_transparency| Sight {
                more_contrast,
                less_transparency,
                without_color: false,
            })
        });
        for sight in sights {
            for dark in [false, true] {
                let of = |ink: Ink| ink.seen(sight).of(dark);
                let check = |name: &str, ink: u32, at: &str, ground: u32, least: f64| {
                    let got = contrast(ink, ground);
                    assert!(
                        got >= least,
                        "{name} over {at}, dark: {dark}, {sight:?}: {got:.2}"
                    );
                };
                for (at, ground) in grounds {
                    for (name, ink, least) in readable {
                        check(name, of(ink), at, of(ground), least);
                    }
                }
                for (at, ground) in [grounds[0], grounds[1], grounds[3]] {
                    for veil in [VEIL, PRESSED] {
                        let ground = over(of(veil), of(ground));
                        check("text under the mouse", of(TEXT), at, ground, TEXTS);
                        check("second under the mouse", of(SECOND), at, ground, TEXTS);
                    }
                }
                for (at, ground) in &grounds[..2] {
                    check("third", of(THIRD), at, of(*ground), TEXTS);
                    check("a link", of(ACCENT), at, of(*ground), TEXTS);
                    check("a notice", of(NOTICE), at, of(*ground), TEXTS);
                    check("private", of(PRIVATE), at, of(*ground), TEXTS);
                }
                for accent in [ACCENT, ACCENT_HOVER, ACCENT_PRESSED] {
                    check("a chosen row", of(ON_ACCENT), "", of(accent), TEXTS);
                }
                for (color, name) in Color::ALL {
                    let fill = of(group(color));
                    check("the name of a group", of(ON_ACCENT), name, fill, TEXTS);
                    check("the line of a group", fill, name, of(FRAME), SHAPES);
                }
                for background in Background::DRAWN {
                    let colors = background.colors(dark);
                    assert_eq!(colors.is_none(), background == Background::None);
                    for ground in colors.into_iter().flatten() {
                        let ground = ground << 8 | 0xff;
                        check("text", of(TEXT), background.name(), ground, TEXTS);
                        check("second", of(SECOND), background.name(), ground, TEXTS);
                    }
                }
            }
        }
    }

    #[test]
    fn the_sepia_article_can_be_read() {
        for ground in [SEPIA_PAPER, SEPIA_CARD] {
            for ink in [SEPIA_TEXT, SEPIA_SECOND, SEPIA_ACCENT] {
                assert!(contrast(ink.light, ground.light) >= TEXTS);
            }
        }
    }

    #[test]
    fn no_two_groups_look_the_same() {
        for (index, (one, name)) in Color::ALL.iter().enumerate() {
            for (other, _) in &Color::ALL[index + 1..] {
                let (one, other) = (group(*one), group(*other));
                assert!(one.light != other.light && one.dark != other.dark, "{name}");
            }
        }
    }

    /// macOS reads the accent of an app from its catalog, before the app runs.
    #[test]
    fn the_catalog_has_the_same_accent() {
        let catalog = include_str!("../../../Colors.xcassets/AccentColor.colorset/Contents.json");
        let catalog: serde_json::Value = serde_json::from_str(catalog).unwrap();
        let of = |dark: bool| {
            let mut colors = catalog["colors"].as_array().unwrap().iter();
            let own = colors.find(|one| (one["appearances"][0]["value"] == "dark") == dark);
            let parts = &own.unwrap()["color"]["components"];
            assert_eq!(parts["alpha"], "1.000");
            ["red", "green", "blue"].iter().fold(0, |all, name| {
                let part = parts[name].as_str().unwrap().trim_start_matches("0x");
                all << 8 | u32::from_str_radix(part, 16).unwrap()
            }) << 8
                | 0xff
        };
        assert_eq!(ink(of(false), of(true)), ACCENT);
    }
}
