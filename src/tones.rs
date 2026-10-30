//! The tones of the sides of a node with a volume, worked out from the colours of its type: a colour of the styles
//! read as numbers, mixed with white, laid over the mask, moved in OKLCH and written back as a hex value.

/// The tones of one type in one theme: the rim, the right side and the bottom of a tile, the near and the far card
/// of a stack.
pub type Tones = [String; 5];

/// A colour of the styles as sRGB channels, 0 to 255, and its opacity: `#rgb`, `#rrggbb`, `rgb(…)` or `rgba(…)`.
fn parse(color: &str) -> Option<([f64; 3], f64)> {
    let color = color.trim();
    if let Some(digits) = color.strip_prefix('#') {
        let channel = |index: usize, width: usize| u8::from_str_radix(&digits[index * width..(index + 1) * width], 16).ok().map(f64::from);
        return match digits.len() {
            3 => Some(([channel(0, 1)? * 17.0, channel(1, 1)? * 17.0, channel(2, 1)? * 17.0], 1.0)),
            6 => Some(([channel(0, 2)?, channel(1, 2)?, channel(2, 2)?], 1.0)),
            _ => None,
        };
    }
    let inside = color.strip_prefix("rgba(").or_else(|| color.strip_prefix("rgb("))?.strip_suffix(')')?;
    let values: Vec<f64> = inside.split(',').map(|value| value.trim().parse().ok()).collect::<Option<_>>()?;
    match values.as_slice() {
        [r, g, b] => Some(([*r, *g, *b], 1.0)),
        [r, g, b, alpha] => Some(([*r, *g, *b], *alpha)),
        _ => None,
    }
}

/// `top` at opacity `alpha` over the opaque `under`.
fn over(under: [f64; 3], top: [f64; 3], alpha: f64) -> [f64; 3] {
    [0, 1, 2].map(|index| under[index] * (1.0 - alpha) + top[index] * alpha)
}

fn hex(rgb: [f64; 3]) -> String {
    rgb.iter().fold("#".to_string(), |hex, channel| format!("{hex}{:02x}", channel.round().clamp(0.0, 255.0) as u8))
}

/// sRGB, 0 to 255, → OKLCH: lightness, chroma, hue in radians.
fn to_oklch(rgb: [f64; 3]) -> [f64; 3] {
    let [r, g, b] = rgb.map(|channel| {
        let channel = channel / 255.0;
        if channel <= 0.04045 { channel / 12.92 } else { ((channel + 0.055) / 1.055).powf(2.4) }
    });
    let l = (0.412_221_470_8 * r + 0.536_332_536_3 * g + 0.051_445_992_9 * b).cbrt();
    let m = (0.211_903_498_2 * r + 0.680_699_545_1 * g + 0.107_396_956_6 * b).cbrt();
    let s = (0.088_302_461_9 * r + 0.281_718_837_6 * g + 0.629_978_700_5 * b).cbrt();
    let a = 1.977_998_495_1 * l - 2.428_592_205 * m + 0.450_593_709_9 * s;
    let b = 0.025_904_037_1 * l + 0.782_771_766_2 * m - 0.808_675_766 * s;
    [0.210_454_255_3 * l + 0.793_617_785 * m - 0.004_072_046_8 * s, a.hypot(b), b.atan2(a)]
}

/// OKLCH → sRGB, 0 to 255: the chroma lowered until the colour fits sRGB.
fn from_oklch([lightness, chroma, hue]: [f64; 3]) -> [f64; 3] {
    let mut chroma = chroma;
    loop {
        let (a, b) = (chroma * hue.cos(), chroma * hue.sin());
        let l = (lightness + 0.396_337_777_4 * a + 0.215_803_757_3 * b).powi(3);
        let m = (lightness - 0.105_561_345_8 * a - 0.063_854_172_8 * b).powi(3);
        let s = (lightness - 0.089_484_177_5 * a - 1.291_485_548 * b).powi(3);
        let linear = [
            4.076_741_662_1 * l - 3.307_711_591_3 * m + 0.230_969_929_2 * s,
            -1.268_438_004_6 * l + 2.609_757_401_1 * m - 0.341_319_396_5 * s,
            -0.004_196_086_3 * l - 0.703_418_614_7 * m + 1.707_614_701 * s,
        ];
        if linear.iter().all(|channel| (-1e-4..=1.0 + 1e-4).contains(channel)) || chroma < 1e-3 {
            return linear.map(|channel| {
                let channel = channel.clamp(0.0, 1.0);
                255.0 * if channel <= 0.003_130_8 { channel * 12.92 } else { 1.055 * channel.powf(1.0 / 2.4) - 0.055 }
            });
        }
        chroma *= 0.97;
    }
}

/// The tones of the light theme: the sides are the type `stroke` mixed with white, `shares` of the stroke for the
/// rim, the right side and the bottom; a card is the face — the type `fill` over the `mask` — under black at
/// `shades` for the near and the far card. None for a colour that is not read.
pub fn light(fill: &str, stroke: &str, mask: &str, shares: [f64; 3], shades: [f64; 2]) -> Option<Tones> {
    let ((fill, alpha), (stroke, _), (mask, _)) = (parse(fill)?, parse(stroke)?, parse(mask)?);
    let side = |share: f64| hex(over([255.0; 3], stroke, share));
    let face = over(mask, fill, alpha);
    let card = |shade: f64| hex(over(face, [0.0; 3], shade));
    Some([side(shares[0]), side(shares[1]), side(shares[2]), card(shades[0]), card(shades[1])])
}

/// The tones of the dark theme: a side has `lightness` of the lightness of the face — the type `fill` over the
/// `mask` — for the rim, the right side and the bottom, and the hue and `chroma` of the chroma of the type
/// `stroke`; the near card takes the tone of the right side, the far one that of the bottom.
pub fn dark(fill: &str, stroke: &str, mask: &str, lightness: [f64; 3], chroma: f64) -> Option<Tones> {
    let ((fill, alpha), (stroke, _), (mask, _)) = (parse(fill)?, parse(stroke)?, parse(mask)?);
    let face = to_oklch(over(mask, fill, alpha))[0];
    let [_, stroke_chroma, hue] = to_oklch(stroke);
    let side = |share: f64| hex(from_oklch([face * share, stroke_chroma * chroma, hue]));
    let [rim, right, bottom] = lightness.map(side);
    Some([rim, right.clone(), bottom.clone(), right, bottom])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_colours_of_the_styles() {
        assert_eq!(parse("#059669"), Some(([5.0, 150.0, 105.0], 1.0)));
        assert_eq!(parse("#fff"), Some(([255.0; 3], 1.0)));
        assert_eq!(parse("rgba(52, 211, 153, 0.18)"), Some(([52.0, 211.0, 153.0], 0.18)));
        assert_eq!(parse("rgb(1,2,3)"), Some(([1.0, 2.0, 3.0], 1.0)));
        assert_eq!(parse("teal"), None);
        assert_eq!(parse("#12"), None);
    }

    /// The tones of a service — the samples the look was chosen on: the stroke mixed with white in the light theme,
    /// the face in the hue of the stroke in the dark one, the near and the far card of a stack.
    #[test]
    fn the_tones_of_a_service_are_those_of_the_samples() {
        let light = light("rgba(52, 211, 153, 0.18)", "#059669", "#ffffff", [0.2, 0.36, 0.55], [0.04, 0.08]).unwrap();
        assert_eq!(light, ["#cdeae1", "#a5d9c9", "#75c5ad", "#d2ede3", "#c9e3da"].map(String::from));
        let dark = dark("rgba(6, 78, 59, 0.4)", "#34d399", "#0f172a", [1.0, 0.94, 0.87], 0.8).unwrap();
        assert_eq!(dark, ["#00301f", "#002c1c", "#012618", "#002c1c", "#012618"].map(String::from));
    }
}
