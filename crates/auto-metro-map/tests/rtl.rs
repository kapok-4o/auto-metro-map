use auto_metro_map::{
    label::text_width,
    model::{Anchor, Label, MapStation},
    svg::{render, render_with, LegendPosition, RenderOptions, RenderOptionsWithLegend, Theme},
    Map,
};
use serde_json::json;

#[test]
fn select_by_station_id() {
    let map = Map {
        stations: vec![MapStation { id: "a&1".into(), ..MapStation::default() }],
        labels: vec![Label {
            station: "a&1".into(),
            text: vec!["محطة 12 & A".into()],
            at: [1., 0.],
            anchor: Anchor::Start,
            ..Label::default()
        }],
        ..Map::default()
    };
    let options: RenderOptionsWithLegend = serde_json::from_str(r#"{"rtl":["a&1"]}"#).unwrap();
    let theme = Theme::light();
    let plain = render(&map, &theme);
    // Capture the pre-RTL output even for a name containing Arabic text.
    assert_eq!(
        plain,
        concat!(
            r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="-24.37 -34.56 154.13 61.92" width="154.13" height="61.92" "#,
            r##"font-family="Inter, &apos;PingFang SC&apos;, &apos;Noto Sans CJK SC&apos;, sans-serif" font-size="12" fill="#1c1c1e">"##,
            r##"<rect x="-24.37" y="-34.56" width="154.13" height="61.92" fill="#ffffff"/>"##,
            r#"<g id="tracks" fill="none" stroke-linejoin="round" stroke-linecap="round"></g>"#,
            r##"<g id="stations" fill="#fff" stroke="#192230"><g class="stop" data-station="a&amp;1">"##,
            r#"<circle cx="0" cy="0" r="3.33" stroke-width="1.27"/></g></g>"#,
            r##"<g id="labels" xml:space="preserve" stroke="#ffffff" stroke-width="3" stroke-linejoin="round" "##,
            r#"paint-order="stroke fill"><text x="40" y="0" text-anchor="start" textLength="67.2" "#,
            r#"lengthAdjust="spacingAndGlyphs">محطة 12 &amp; A</text></g><g id="termini"></g></svg>"#
        )
    );
    let empty = RenderOptions::default().with_rtl(Vec::<String>::new());
    assert!(serde_json::to_value(&empty).unwrap().get("rtl").is_none());
    assert_eq!(render_with(&map, &theme, &empty), plain);
    assert_eq!(render_with(&map, &theme, &empty.with_rtl(["A&1", "a", "محطة 12 & A"])), plain);
    let svg = render_with(&map, &theme, &options);
    assert_eq!(svg, plain.replace(r#"text-anchor="start""#, r#"text-anchor="end" direction="rtl" unicode-bidi="isolate""#));
}

#[test]
fn rtl_composes_with_existing_options() {
    let options = RenderOptions { title: Some("Metro".into()), description: None };
    let a = options.clone().with_rtl(["b", "a", "a"]).with_legend(LegendPosition::Left).with_construction(["L"]);
    let b = options.with_construction(["L"]).with_legend(LegendPosition::Left).with_rtl(["x"]).with_rtl(["a", "b"]);
    let expected = json!({"title":"Metro","description":null,"legend":"left","construction":["L"],"rtl":["a","b"]});
    assert_eq!(serde_json::to_value(a).unwrap(), expected);
    assert_eq!(serde_json::to_value(b).unwrap(), expected);
}

#[test]
fn mixed_rows() {
    let mut map = Map::default();
    for (id, at, anchor, angle, rows) in [
        ("a&1", [1., 0.], Anchor::Start, 0., vec!["محطة 12 & A"]),
        ("a&10", [3.5, 0.], Anchor::Start, 0., vec!["West 90"]),
        ("b", [4., 2.], Anchor::End, -30., vec!["תחנה 34", "Central 78"]),
        ("c", [1., 4.], Anchor::Middle, 45., vec!["56 القدس", "שער <B> 89"]),
    ] {
        map.stations.push(MapStation { id: id.into(), at: [at[0] - 1., at[1]], ..Default::default() });
        map.labels.push(Label {
            station: id.into(),
            text: rows.into_iter().map(String::from).collect(),
            at,
            anchor,
            angle,
            font_scale: (id == "b").then_some(1.25),
            bilingual: id == "b",
        });
    }
    let theme = Theme::light();
    let options = RenderOptions::default().with_rtl(["a&1", "b", "c"]);
    let plain = render(&map, &theme);
    let svg = render_with(&map, &theme, &options);
    assert_eq!(svg.matches(r#"unicode-bidi="isolate""#).count(), 7);
    assert!(svg.contains(r#"text-anchor="start" direction="rtl" unicode-bidi="isolate" font-size="15""#));
    assert!(svg.contains(r#"text-anchor="middle" direction="rtl""#));
    assert!(svg.contains(r#"transform="rotate(-30 160 80)""#));
    assert!(svg.contains(r#"transform="rotate(45 40 160)""#));

    let mut moved = map.clone();
    for point in moved.stations.iter_mut().map(|s| &mut s.at).chain(moved.labels.iter_mut().map(|l| &mut l.at)) {
        point[0] += 400_000.;
        point[1] -= 900_000.;
    }
    let far = render_with(&moved, &theme, &options);
    assert_eq!(far.replace(r#" data-origin="400000 -900000""#, ""), svg);
    assert_ne!(far, svg);

    // Supply the actual rendered documents and layout widths to web/tests/rtl.py.
    let widths: Vec<_> = map
        .labels
        .iter()
        .map(|label| {
            let size = theme.scale * theme.text_size * label.font_scale.unwrap_or(1.);
            label
                .text
                .iter()
                .enumerate()
                .map(|(i, row)| text_width(row, if label.bilingual && i == 1 { size * 0.67 } else { size }))
                .collect::<Vec<_>>()
        })
        .collect();
    let cases = json!({"plain":plain, "svg":svg, "far":far, "labels":map.labels, "rtl":options.rtl, "widths":widths});
    println!("RTL_INPUT={cases}");
}
