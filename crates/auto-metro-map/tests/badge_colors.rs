use auto_metro_map::{
    model::{MapLine, MapStation, Track},
    svg::{render, render_with, RenderOptions, Theme},
    Map, Style,
};

fn map(color: &str) -> Map {
    Map {
        style: Style::Classic,
        name: "Contrast".into(),
        lines: vec![MapLine { id: "line".into(), short: "1".into(), color: color.into(), ..MapLine::default() }],
        stations: vec![
            MapStation { id: "west".into(), at: [0., 0.], lines: vec![0] },
            MapStation { id: "east".into(), at: [12., 0.], lines: vec![0] },
        ],
        tracks: vec![Track { points: vec![[0., 0.], [12., 0.]], lines: vec![0] }],
        ..Map::default()
    }
}

fn badge_colors(svg: &str) -> Vec<(&str, &str)> {
    svg.split("<rect")
        .skip(1)
        .filter(|part| part.split_once('>').is_some_and(|(tag, _)| tag.contains(" rx=\"")))
        .filter_map(|part| {
            let (rect, rest) = part.split_once('>')?;
            let rect_fill = rect.split_once("fill=\"")?.1.split_once('"')?.0;
            let text = rest.split_once("<text ")?.1;
            let text_fill = text.split_once("fill=\"")?.1.split_once('"')?.0;
            Some((rect_fill, text_fill))
        })
        .collect()
}

// Keep the reference calculation independent from the renderer's math wrapper.
#[allow(clippy::disallowed_methods)]
fn relative_luminance(color: &str) -> f64 {
    let digits = color.strip_prefix('#').unwrap();
    let values = match digits.len() {
        3 => digits.bytes().map(|byte| u8::from_str_radix(&(byte as char).to_string(), 16).unwrap() * 17).collect::<Vec<_>>(),
        6 => (0..3).map(|index| u8::from_str_radix(&digits[index * 2..index * 2 + 2], 16).unwrap()).collect::<Vec<_>>(),
        _ => panic!("unexpected color {color}"),
    };
    values
        .into_iter()
        .map(|value| {
            let channel = f64::from(value) / 255.;
            if channel <= 0.04045 {
                channel / 12.92
            } else {
                ((channel + 0.055) / 1.055).powf(2.4)
            }
        })
        .zip([0.2126, 0.7152, 0.0722])
        .map(|(channel, weight)| channel * weight)
        .sum()
}

fn expected_text_color(background: &str) -> (&'static str, f64) {
    let luminance = relative_luminance(background);
    let black = (luminance + 0.05) / 0.05;
    let white = 1.05 / (luminance + 0.05);
    if black >= white {
        ("#000", black)
    } else {
        ("#fff", white)
    }
}

fn without_badge_text_fills(svg: &str) -> String {
    svg.replace("fill=\"#fff\">1</text>", "fill=\"badge-text\">1</text>")
        .replace("fill=\"#000\">1</text>", "fill=\"badge-text\">1</text>")
}

#[test]
fn optional_badge_contrast_uses_the_better_black_or_white_text() {
    let map = map("#808080");
    let theme = Theme::light();
    let plain = render(&map, &theme);
    let high = render_with(&map, &theme, &RenderOptions::default().with_high_contrast_badges());

    assert!(badge_colors(&plain).iter().all(|&(_, fill)| fill == "#fff"));
    assert!(badge_colors(&high).iter().all(|&(_, fill)| fill == "#000"));
    assert_eq!(without_badge_text_fills(&plain), without_badge_text_fills(&high));
}

#[test]
fn high_contrast_badges_cover_grays_saturated_colors_and_both_themes() {
    let colors = [
        "#000000", "#202020", "#404040", "#606060", "#808080", "#a0a0a0", "#c0c0c0", "#e0e0e0", "#ffffff", "#ff0000", "#00ff00",
        "#0000ff", "#ffff00", "#00ffff", "#ff00ff",
    ];
    for theme in [Theme::light(), Theme::dark()] {
        for color in colors {
            let svg = render_with(&map(color), &theme, &RenderOptions::default().with_high_contrast_badges());
            let badges = badge_colors(&svg);
            assert!(badges.len() >= 2, "{color} produced too few badges");
            for (background, text) in badges {
                let (expected, ratio) = expected_text_color(background);
                assert_eq!(text, expected, "{color} on {}", theme.background);
                assert!(ratio >= 4.5, "{background} with {text} has contrast {ratio}");
            }
        }
    }
}
