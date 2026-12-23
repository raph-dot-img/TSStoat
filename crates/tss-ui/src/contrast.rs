//! Contrast of the texts on the glass, on the worst background (WCAG 2.2 AA).
//! `axe` cannot tell it: it does not know what is behind a translucent colour.
use std::collections::HashMap;

type Colour = [f64; 3];

const CSS: &str = include_str!("../static/app.css");
/// Texts that a screen puts on glass.
const TEXTS: [&str; 6] = ["text", "muted", "accent-text", "good", "warn", "bad"];

fn variables(start: &str) -> HashMap<&'static str, &'static str> {
    let of_the_logo = CSS.split_once(":root {").expect("root").1;
    let of_the_logo = of_the_logo.split_once('}').expect("end").0;
    let block = CSS.split_once(start).expect("theme").1;
    let block = block.split_once('}').expect("end of the theme").0;
    block
        .lines()
        .filter_map(|line| line.trim().strip_prefix("--")?.split_once(':'))
        .map(|(name, value)| {
            let value = value.trim().trim_end_matches(';');
            let Some(other) = value.strip_prefix("var(").and_then(|v| v.strip_suffix(')')) else {
                return (name, value);
            };
            let found = of_the_logo.split_once(&format!("  {other}: "));
            let value = found.and_then(|(_, rest)| rest.split_once(';'));
            (name, value.expect("colour of the logo").0)
        })
        .collect()
}

/// `#rrggbb`, or `rgb(r g b / a%)` with its opacity.
fn colour(text: &str) -> (Colour, f64) {
    if let Some(hex) = text.strip_prefix('#') {
        let part = |at| f64::from(u8::from_str_radix(&hex[at..at + 2], 16).expect("hex"));
        return ([part(0), part(2), part(4)], 1.0);
    }
    let inside = text.trim_start_matches("rgb(").trim_end_matches("%)");
    let numbers: Vec<f64> = inside
        .split([' ', '/'])
        .filter(|part| !part.is_empty())
        .map(|part| part.parse().expect("number"))
        .collect();
    ([numbers[0], numbers[1], numbers[2]], numbers[3] / 100.0)
}

fn luminance(colour: Colour) -> f64 {
    let [r, g, b] = colour.map(|value| {
        let value = value / 255.0;
        if value <= 0.04045 {
            value / 12.92
        } else {
            ((value + 0.055) / 1.055).powf(2.4)
        }
    });
    0.2126 * r + 0.7152 * g + 0.0722 * b
}

fn contrast(a: Colour, b: Colour) -> f64 {
    let (a, b) = (luminance(a), luminance(b));
    (a.max(b) + 0.05) / (a.min(b) + 0.05)
}

/// The filter `saturate(1.5)` of `--blur`.
fn saturate([r, g, b]: Colour) -> Colour {
    let grey = 0.213 * r + 0.715 * g + 0.072 * b;
    [r, g, b].map(|value| (grey + (value - grey) * 1.5).clamp(0.0, 255.0))
}

fn through((glass, opacity): (Colour, f64), behind: Colour) -> Colour {
    std::array::from_fn(|i| glass[i] * opacity + behind[i] * (1.0 - opacity))
}

#[test]
fn texts_on_glass_keep_their_contrast() {
    assert!(CSS.contains("--blur: blur(1.4rem) saturate(1.5);"));
    let light = include_str!("../static/river-light-soft.svg");
    let dark = include_str!("../static/river-dark-soft.svg");
    for (theme, river) in [(":root {", light), (":root[data-theme=\"dark\"] {", dark)] {
        let all = variables(theme);
        let drawing: Vec<_> = river
            .split("fill=\"")
            .skip(1)
            .map(|rest| saturate(colour(&rest[..7]).0))
            .collect();
        assert_eq!(drawing.len(), 6);
        // A message or a picture of any colour can pass behind these bars.
        let anything = [[0.0; 3], [255.0; 3]];
        for (glass, behind) in [("glass", &drawing[..]), ("glass-over", &anything[..])] {
            for text in TEXTS {
                for back in behind {
                    let seen = through(colour(all[glass]), *back);
                    let found = contrast(colour(all[text]).0, seen);
                    assert!(found >= 4.5, "{theme} {text} on {glass}: {found:.2}");
                }
            }
        }
    }
}

/// The dark colours are written twice: chosen by the user, or by the system.
#[test]
fn both_dark_themes_are_the_same() {
    assert_eq!(
        variables(":root[data-theme=\"dark\"] {"),
        variables(":root:not([data-theme=\"light\"]) {")
    );
}
