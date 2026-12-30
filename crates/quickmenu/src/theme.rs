// Colours after Windows 11 (light and dark theme, the user's accent colour).
use crate::canvas::Color;

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Theme {
    pub dark: bool,
    pub ground: Color,
    pub card: Color,
    pub border: Color,
    pub text: Color,
    pub text2: Color,
    pub disabled: Color,
    pub hover: Color,
    pub pressed: Color,
    pub accent: Color,
    pub on_accent: Color,
    pub failed: Color,
}

impl Theme {
    pub fn new_item(dark: bool, accent: Option<Color>) -> Theme {
        let mut t = if dark {
            Theme {
                dark,
                ground: Color::rgb(0x20_2020),
                card: Color::rgb(0x2C_2C2C),
                border: Color(0x26FF_FFFF),
                text: Color::rgb(0xFF_FFFF),
                text2: Color::rgb(0xC8_C8C8),
                disabled: Color::rgb(0x7A_7A7A),
                hover: Color(0x18FF_FFFF),
                pressed: Color(0x0EFF_FFFF),
                accent: Color::rgb(0x4C_C2FF),
                on_accent: Color::rgb(0),
                failed: Color::rgb(0xFF_99A4),
            }
        } else {
            Theme {
                dark,
                ground: Color::rgb(0xF3_F3F3),
                card: Color::rgb(0xFB_FBFB),
                border: Color(0x1F00_0000),
                text: Color::rgb(0x1A_1A1A),
                text2: Color::rgb(0x5C_5C5C),
                disabled: Color::rgb(0x9A_9A9A),
                hover: Color(0x1200_0000),
                pressed: Color(0x0A00_0000),
                accent: Color::rgb(0x00_5FB8),
                on_accent: Color::rgb(0xFF_FFFF),
                failed: Color::rgb(0xC4_2B1C),
            }
        };
        if let Some(a) = accent {
            t.accent = legible(a, t.card);
            t.on_accent = if contrast(t.accent, Color::rgb(0)) > contrast(t.accent, Color::rgb(0xFF_FFFF)) { Color::rgb(0) } else { Color::rgb(0xFF_FFFF) };
        }
        t
    }
}

pub fn contrast(a: Color, b: Color) -> f32 {
    let (x, y) = (a.luminance(), b.luminance());
    (x.max(y) + 0.05) / (x.min(y) + 0.05)
}

pub fn mix(a: Color, b: Color, k: f32) -> Color {
    let c = |s: u32| {
        let (x, y) = ((a.0 >> s & 255) as f32, (b.0 >> s & 255) as f32);
        ((x + (y - x) * k).round() as u32) << s
    };
    Color(c(24) | c(16) | c(8) | c(0))
}

/// The user's colour is moved towards white or black on the ground until it has a contrast of 3 : 1 for controls.
fn legible(a: Color, ground: Color) -> Color {
    let target = if ground.luminance() < 0.2 { Color::rgb(0xFF_FFFF) } else { Color::rgb(0) };
    (0..=10).map(|i| mix(a, target, i as f32 / 10.0)).find(|f| contrast(*f, ground) >= 4.5).unwrap_or(target)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn contrasts() {
        for dark in [false, true] {
            for a in [None, Some(0xFF_FF00), Some(0x00_0000), Some(0xFF_FFFF), Some(0x00_78D4), Some(0x7F_7F7F)] {
                let t = Theme::new_item(dark, a.map(Color::rgb));
                for (n, f, min) in [("text", t.text, 7.0), ("text2", t.text2, 4.5), ("akcent", t.accent, 4.5), ("zle", t.failed, 4.5)] {
                    for p in [t.ground, t.card] {
                        let k = contrast(f, p);
                        assert!(k >= min - 0.35, "{n} tmavá {dark} {k}");
                    }
                }
                assert!(contrast(t.accent, t.on_accent) >= 4.5);
            }
        }
    }
}
