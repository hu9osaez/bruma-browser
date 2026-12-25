//! The colors of the groups, and the text that can be read on each.

use crate::tabs::Color;

/// Red, green and blue, from 0 to 1.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rgb(pub [f64; 3]);

const BLACK: Rgb = Rgb([0.0; 3]);
const WHITE: Rgb = Rgb([1.0; 3]);

/// Stronger in a light window and softer in a dark one.
pub fn color(color: Color, dark: bool) -> Rgb {
    let (light_one, dark_one) = match color {
        Color::Grey => (0x5f6368, 0xbdc1c6),
        Color::Blue => (0x1a73e8, 0x8ab4f8),
        Color::Red => (0xd93025, 0xf28b82),
        Color::Yellow => (0xf2a600, 0xfdd663),
        Color::Green => (0x188038, 0x81c995),
        Color::Pink => (0xd01884, 0xff8bcb),
        Color::Purple => (0x9334e6, 0xc58af9),
        Color::Cyan => (0x007b83, 0x78d9ec),
        Color::Orange => (0xe8710a, 0xfcad70),
    };
    let hex: u32 = if dark { dark_one } else { light_one };
    let part = |shift: u32| f64::from((hex >> shift) & 0xff) / 255.0;
    Rgb([part(16), part(8), part(0)])
}

/// What the accessibility guidelines ask of a small text.
const READABLE: f64 = 4.5;

/// White when it can be read, and black when not.
pub fn ink(on: Rgb) -> Rgb {
    if contrast(on, WHITE) >= READABLE {
        WHITE
    } else {
        BLACK
    }
}

/// As the accessibility guidelines of the web define it, from 1 to 21.
fn contrast(one: Rgb, other: Rgb) -> f64 {
    let light = |Rgb(parts): Rgb| {
        let [r, g, b] = parts.map(|part| {
            if part <= 0.04045 {
                part / 12.92
            } else {
                ((part + 0.055) / 1.055).powf(2.4)
            }
        });
        0.2126 * r + 0.7152 * g + 0.0722 * b + 0.05
    };
    let (one, other) = (light(one), light(other));
    one.max(other) / one.min(other)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_text_of_every_chip_can_be_read() {
        assert!((contrast(BLACK, WHITE) - 21.0).abs() < 0.001);
        for (one, name) in Color::ALL {
            for dark in [false, true] {
                let fill = color(one, dark);
                let contrast = contrast(fill, ink(fill));
                assert!(contrast >= READABLE, "{name}, dark: {dark}, {contrast:.2}");
            }
        }
    }

    #[test]
    fn no_two_groups_look_the_same() {
        for dark in [false, true] {
            for (index, (one, name)) in Color::ALL.iter().enumerate() {
                for (other, _) in &Color::ALL[index + 1..] {
                    assert_ne!(color(*one, dark), color(*other, dark), "{name}");
                }
            }
        }
    }
}
