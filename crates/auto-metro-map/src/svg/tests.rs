use super::*;
use super::{
    legend::{legend_box, natural_order},
    signs::sign_position,
    stations::visible_walks,
    tracks::courses,
};

#[test]
fn label_fill_uses_typeset_station_boxes_and_the_svg_viewbox() {
    let net: crate::Network = serde_json::from_str(include_str!("../../../../examples/tiny.json")).unwrap();
    let mut map = crate::lay_out(&net, &Default::default()).unwrap();
    map.labels = vec![Label {
        station: map.stations[0].id.clone(),
        at: [5., 6.],
        angle: -45.,
        text: vec!["WW".into(), "i".into()],
        font_scale: Some(1.5),
        ..Default::default()
    }];
    let theme = Theme { text_size: 0.4, ..Theme::light() };
    let graph = crate::graph::build(&net).unwrap();
    for target in [None, Some(0.72)] {
        map.aspect = target.map(|target| crate::AspectFit::new(target, target));
        let svg = render(&map, &theme);
        let view = svg.split_once("viewBox=\"").unwrap().1.split('"').next().unwrap();
        let dimensions: Vec<f64> = view.split_whitespace().map(|s| s.parse().unwrap()).collect();
        let size = 0.4 * 1.5 * 40.;
        let expected = (2. * 0.94 * size) * ((1.1 + 1.15) * size) / (dimensions[2] * dimensions[3]);
        let report = crate::quality::measure_with_text_size(&net, &graph, &map, theme.text_size);
        assert!((report.label_fill - expected).abs() < 1e-12);
    }
}

// Keep the crate dependency-free beyond serde. Where libxml is installed,
// also check the complete document with an independent XML parser.
fn parse_xml(svg: &str) {
    use std::{
        io::Write as _,
        process::{Command, Stdio},
    };
    paired(svg);
    let mut parser = match Command::new("xmllint").args(["--nonet", "--noout", "-"]).stdin(Stdio::piped()).spawn() {
        Ok(parser) => parser,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return,
        Err(e) => panic!("cannot run XML parser: {e}"),
    };
    parser.stdin.take().unwrap().write_all(svg.as_bytes()).unwrap();
    assert!(parser.wait().unwrap().success());
}

#[test]
fn render_city_networks() {
    use crate::{graph, lay_out, quality, Error, Network, Options};
    for city in ["berlin", "chengdu", "guangzhou", "london", "paris", "tokyo", "vienna"] {
        let data = match std::fs::read(format!("../../examples/{city}.json")) {
            Ok(data) => data,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
            Err(e) => panic!("{city}: {e}"),
        };
        let network: Network = serde_json::from_slice(&data).unwrap();
        let graph = graph::build(&network).unwrap();
        let options = Options::classic();
        let map = match lay_out(&network, &options) {
            Ok(map) => map,
            Err(Error::NoLayout) => {
                // Exercise local networks that need a different grid embedding.
                eprintln!("{city}: NoLayout at default spread, retrying with 0.5");
                lay_out(&network, &Options { spread: 0.5, ..options }).unwrap()
            }
            Err(e) => panic!("{city}: {e}"),
        };
        let report = quality::measure_network(&network, &graph, &map);
        assert_eq!(report.hard_violations, 0, "{city}");
        assert_eq!(report.missing_stations, 0, "{city}");
        assert_eq!(report.labelled, map.labels.len(), "{city}");
        let original = map.links.clone();
        let light = render(&map, &Theme::light());
        assert!(light == render(&map, &Theme::light()), "{city} changed between draws");
        let links = visible_walks(&map);
        assert_eq!(map.links, original);
        if city == "london" {
            assert!(links.len() < original.len());
        }
        check_legend(&light, &map);
        let colors = vec![LinePaint::default(); map.lines.len()];
        let mut scene = Drawing::default();
        let width = 6.4 * map.ink_scale.unwrap_or(1.);
        super::network(
            &map,
            &colors,
            Ink { scale: 40., width, size: 12., ink: Color([0; 3]), bg: Color([255; 3]) },
            &mut scene,
            false,
        );
        let bounds = scene.bounds();
        legend(&mut scene, &map, &colors, 12., bounds, None, LegendPosition::Auto);
        let panel = scene.occupied.pop().unwrap();
        assert!(scene.clear(panel.grow(12.)), "{city}: legend overlaps the drawing");
        assert_eq!(bounds.min, scene.bounds().min, "{city}: the legend moved the track drawing");
        assert_eq!(bounds.max, scene.bounds().max, "{city}: the legend moved the track drawing");
        let mut drawing = Drawing::default();
        let ends = tracks(&mut drawing, &map, &vec![LinePaint::default(); map.lines.len()], 40.0, width);
        let mut painted = map.clone();
        painted.labels.clone_from(&scene.painted);
        let report = quality::measure_network(&network, &graph, &painted);
        println!("painted {city} {} hard {} labelled", report.hard_violations, report.labelled);
        assert_eq!(report.hard_violations, 0, "{city}");
        assert_eq!(report.labelled, map.stations.len(), "{city}");
        check_walk_clearance(&scene, city);
        for (old, new) in map.labels.iter().zip(&painted.labels) {
            let letters = |l: &Label| l.text.concat().chars().filter(|c| !c.is_whitespace()).collect::<String>();
            assert_eq!(old.station, new.station);
            assert_eq!(letters(old), letters(new));
        }
        let passing = check_through_lanes(&map, &light, &ends);
        check_termini(&map, &light, &ends, &scene);
        let dark = render(&map, &Theme::dark());
        check_track_ink(&map, &dark);
        for svg in [&light, &dark] {
            parse_xml(svg);
            let ids: Vec<_> = svg.split(r#" data-station=""#).skip(1).map(|s| s.split('"').next().unwrap()).collect();
            assert_eq!(ids, map.stations.iter().map(|s| escape(&s.id)).collect::<Vec<_>>(), "{city}");
            for line in &map.lines {
                assert!(svg.contains(&format!(r#"data-line="{}""#, escape(&line.id))), "{city}");
            }
            let labels = svg.split_once(r#"id="labels""#).unwrap().1.split_once("</g>").unwrap().0;
            assert_eq!(labels.matches("<text ").count(), map.labels.len(), "{city}");
            let mut rows = labels;
            for row in painted.labels.iter().flat_map(|l| &l.text) {
                rows = rows.split_once(&format!(">{}<", escape(row))).unwrap().1;
            }
            let (legend, header) = svg.split_once(r#"id="legend""#).unwrap().1.split_once(r#"id="map-header""#).unwrap();
            let title = if map.legend.local.is_empty() { &map.name } else { &map.legend.local };
            assert!(header.contains(&format!(">{}</text>", escape(title))), "{city}");
            assert_eq!(legend.matches("<rect ").count(), map.lines.len(), "{city}");
            let strokes =
                svg.split_once(r#"id="walks""#).map_or(0, |(_, tail)| tail.split_once("</g>").unwrap().0.matches('M').count());
            assert_eq!(strokes, 2 * links.len(), "{city}");
            for line in &map.lines {
                assert!(legend.contains(&format!(">{}</text>", escape(&line.name))), "{city}");
                assert!(legend.contains(&format!(">{}</text>", escape(short(line)))), "{city}");
            }
        }
        let tracks = light.split_once(r#"id="tracks""#).unwrap().1.split_once("</g>").unwrap().0;
        let stops = light.split_once(r#"id="termini""#).unwrap().1.split_once("</g>").unwrap().0;
        let arcs: usize = tracks
            .split("<path data-line=")
            .skip(1)
            .map(|path| path.split_once(r#" d=""#).unwrap().1.split('"').next().unwrap().matches('A').count())
            .sum();
        println!(
            "{city}: {} lines, {} arcs, {} of {} walks, {} signs, {passing} local stops, {} bytes, {}",
            map.lines.len(),
            arcs,
            links.len(),
            original.len(),
            stops.matches("<rect ").count(),
            light.len(),
            serde_json::to_string(&report).unwrap()
        );
    }
}

#[test]
fn distant_drawings_use_one_local_frame_for_all_layers() {
    use crate::{
        water::{Geometry, Water},
        Continuation,
    };
    let input: crate::Network = serde_json::from_str(include_str!("../../../../examples/tiny.json")).unwrap();
    let mut map = crate::lay_out(&input, &crate::Options::classic()).unwrap();
    let a = map.stations[0].at;
    let b = [a[0] - 2., a[1]];
    map.links.push([0, 1]);
    map.continuations.push(Continuation {
        station: map.stations[0].id.clone(),
        line: 0,
        toward: "terminal".into(),
        text: "Toward the terminal".into(),
        shaft: [[b[0], b[1]], [b[0] - 0.5, b[1]]],
        at: [b[0], b[1] - 0.75],
    });
    map.water.push(Water {
        name: "River".into(),
        names: BTreeMap::new(),
        geometry: Geometry::River { points: vec![[a[0] - 5., a[1] - 1.], a, [a[0] + 5., a[1] + 2.]], width_m: None },
    });
    let origin = a.map(f64::round);
    let shift = [400_000., -900_000.];
    let moved = |[x, y]: Point| [x + shift[0], y + shift[1]];
    for station in &mut map.stations {
        station.at = moved(station.at);
    }
    for label in &mut map.labels {
        label.at = moved(label.at);
    }
    for point in map.tracks.iter_mut().flat_map(|t| &mut t.points) {
        *point = moved(*point);
    }
    let sign = &mut map.continuations[0];
    sign.at = moved(sign.at);
    sign.shaft = sign.shaft.map(moved);
    let Geometry::River { points, .. } = &mut map.water[0].geometry else { unreachable!() };
    points.iter_mut().for_each(|point| *point = moved(*point));
    let (local, offset) = local_map(&map, DEFAULT_SCALE);
    assert_eq!(offset, [shift[0] + origin[0], shift[1] + origin[1]]);
    check_measured_page(&map, None);
    check_measured_page(&map, Some(0.72));
    let local_svg = render(&local, &Theme::light());
    let svg = render(&map, &Theme::light());
    let attr = format!(" data-origin=\"{} {}\"", offset[0], offset[1]);
    assert!(svg.contains(&attr));
    assert_eq!(local_svg, svg.replace(&attr, ""));
    for layer in ["tracks", "labels", "walks", "water", "continuations", "termini", "legend"] {
        assert!(svg.contains(&format!("id=\"{layer}\"")), "{layer}");
    }
}

// Project the painted connector onto each text row's local axes. This
// also checks bent walks and links to a shifted platform in a bundle.
fn check_walk_clearance(scene: &Drawing, city: &str) {
    for l in &scene.painted {
        let (sin, cos) = crate::math::sin_cos(l.angle.to_radians());
        let along = [cos, sin];
        let across = [-sin, cos];
        for (line, text) in l.text.iter().enumerate() {
            let size = l.size(0.3);
            let w = crate::text::text_width(text, size);
            let x = match l.anchor {
                Anchor::Start => 0.,
                Anchor::Middle => -w / 2.,
                Anchor::End => -w,
            };
            let y = (line as f64 * LEADING - 0.85) * size;
            let area = Rect::between([x, y], [x + w, y + 1.1 * size]);
            for rail in scene.rails.iter().filter(|s| s.line == usize::MAX) {
                let point = |at: Point| {
                    let p = delta(at.map(|v| v / 40.), l.at);
                    [dot(p, along), dot(p, across)]
                };
                let walk = Rail { a: point(rail.a), b: point(rail.b), radius: rail.radius / 40., line: usize::MAX };
                assert!(!walk.hits(area), "clash {city} {:?}", l.text);
            }
        }
    }
}

fn attr(element: &str, name: &str) -> f64 {
    element.split_once(&format!(r#"{name}=""#)).unwrap().1.split('"').next().unwrap().parse().unwrap()
}

fn check_legend(svg: &str, map: &Map) {
    fn content(text: &str) -> &str {
        text.split_once('>').unwrap().1.split('<').next().unwrap()
    }

    let legend = svg.split_once(r#"id="legend""#).unwrap().1.split_once("</g>").unwrap().0;
    let mut lines: Vec<_> = map.lines.iter().collect();
    lines.sort_by(|a, b| natural_order(short(a), short(b)));
    let rows: Vec<_> = legend.split("<rect ").skip(1).collect();
    assert_eq!(rows.len(), lines.len(), "{}", map.name);
    let mut columns: Vec<(f64, usize, Option<f64>, Option<f64>)> = Vec::new();
    let mut right = f64::NEG_INFINITY;
    let mut bottom = f64::NEG_INFINITY;
    let mut source = Vec::new();
    for (i, (row, line)) in rows.into_iter().zip(lines).enumerate() {
        let left = attr(row, "x");
        if let Some((_, count, ..)) = columns.last_mut().filter(|(x, ..)| *x == left) {
            *count += 1;
        } else {
            assert!(left > right, "{}", map.name);
            columns.push((left, 1, None, None));
        }
        bottom = bottom.max(attr(row, "y") + attr(row, "height"));
        let mut end = left + attr(row, "width");
        let mut texts = row.split("<text ").skip(1);
        let badge = texts.next().unwrap();
        assert_eq!(content(badge), escape(short(line)), "{}", map.name);
        let size = attr(badge, "font-size");
        let (_, _, shared_name_x, shared_end_x) = columns.last_mut().unwrap();
        if !line.name.trim().is_empty() && !line.name.trim().eq_ignore_ascii_case(short(line).trim()) {
            let name = texts.next().unwrap();
            let x = attr(name, "x");
            assert_eq!(attr(name, "font-size"), size, "{}", map.name);
            assert_eq!(content(name), escape(line.name.trim()), "{}", map.name);
            assert!(x > end, "{}", map.name);
            assert_eq!(x, *shared_name_x.get_or_insert(x), "{}", map.name);
            end = x + attr(name, "textLength");
        }
        let mut terminal_right = end;
        for [from, to] in map.legend.termini.get(&line.id).into_iter().flatten() {
            let terminal = texts.next().unwrap();
            let x = attr(terminal, "x");
            assert!(attr(terminal, "font-size") < size, "{}", map.name);
            assert_eq!(content(terminal), escape(&format!("{from} → {to}")), "{}", map.name);
            assert!(x > end, "{}", map.name);
            assert_eq!(x, *shared_end_x.get_or_insert(x), "{}", map.name);
            bottom = bottom.max(attr(terminal, "y") + 0.2 * attr(terminal, "font-size"));
            terminal_right = terminal_right.max(x + attr(terminal, "textLength"));
        }
        right = right.max(terminal_right);
        if i + 1 == map.lines.len() {
            source.extend(texts);
        } else {
            assert!(texts.next().is_none(), "{}", map.name);
        }
    }
    let numbered = map.legend.termini.is_empty()
        && map.lines.iter().all(|line| line.name.trim().is_empty() || line.name.trim().eq_ignore_ascii_case(short(line).trim()));
    assert_eq!(
        columns.len(),
        if numbered { map.lines.len().div_ceil(12).clamp(1, 5) } else { map.lines.len().div_ceil(10).clamp(1, 3) }
    );
    let (left, n, ..) = columns[0];
    assert!(columns.iter().all(|(_, count, ..)| n.abs_diff(*count) <= 1));

    for row in &source {
        let size = attr(row, "font-size");
        let limit = right.max(left + 26.0 * size);
        assert_eq!(attr(row, "x"), left, "{}", map.name);
        assert!(attr(row, "y") - 0.85 * size > bottom, "{}", map.name);
        assert!(attr(row, "x") + attr(row, "textLength") <= limit + 0.03, "{}", map.name);
    }
    let compact = |s: &str| s.split_whitespace().collect::<String>();
    let found = source.into_iter().map(content).collect::<String>();
    assert_eq!(compact(&found), compact(&escape(&map.attribution)));
}

#[test]
fn walk_tree_is_minimal_stable_and_only_uses_declared_links() {
    let mut map = Map::default();
    for at in [[0., 0.], [3., 0.], [0., 2.], [3., 2.], [0.1, 0.]] {
        map.stations.push(MapStation { at, ..MapStation::default() });
    }
    map.links = vec![[3, 1], [2, 3], [1, 0], [2, 0], [0, 3], [0, 2], [0, 0], [0, usize::MAX], [4, 3]];
    let tree = visible_walks(&map);
    assert_eq!(tree, [[0, 2], [1, 3], [0, 1], [3, 4]]);
    map.links.reverse();
    for pair in &mut map.links {
        pair.reverse();
    }
    assert_eq!(visible_walks(&map), tree);
}

#[test]
fn only_long_walks_with_a_change_elsewhere_can_disappear() {
    let mut map = example();
    map.links = vec![[0, 1]];
    map.stations[0].lines = vec![0];
    map.stations[1].lines = vec![1];
    map.stations.push(MapStation { at: [0., 3.], lines: vec![0, 2], ..MapStation::default() });
    assert_eq!(visible_walks(&map), map.links);
    map.stations[2].lines.push(1);
    assert!(visible_walks(&map).is_empty());
    let svg = render(&map, &Theme::light());
    assert!(!svg.contains("id=\"walks\""));
    assert_eq!(map.links, [[0, 1]]);
    map.stations[1].at = [4., 0.];
    assert_eq!(visible_walks(&map), map.links);
}

fn walk_map(stops: &[(Point, &[usize])]) -> Map {
    let stations =
        stops.iter().enumerate().map(|(i, &(at, lines))| MapStation { id: i.to_string(), at, lines: lines.to_vec() }).collect();
    Map { stations, lines: vec![MapLine::default(); 2], ..Map::default() }
}

fn assert_walks(map: &Map, expected: &[[usize; 2]]) {
    let original = serde_json::to_vec(map).unwrap();
    assert_eq!(visible_walks(map), expected, "stations {:?}, links {:?}", map.stations, map.links);
    assert_eq!(serde_json::to_vec(map).unwrap(), original);
}

#[test]
fn walk_requires_valid_lines_on_both_sides_of_an_alternative_change() {
    let mut map = walk_map(&[([0., 0.], &[]), ([4.001, 0.], &[]), ([2., 1.], &[])]);
    map.links = vec![[1, 0]];
    let invalid = map.lines.len();
    for (left, right) in [(invalid, 1), (0, invalid), (0, 0)] {
        map.stations[0].lines = vec![left];
        map.stations[1].lines = vec![right];
        map.stations[2].lines = vec![left, right];
        assert_walks(&map, &[[0, 1]]);
    }
}

#[test]
fn walk_cutoff_requires_a_change_at_a_third_station() {
    let mut map = walk_map(&[([0., 0.], &[0]), ([4., 0.], &[1]), ([2., 1.], &[1, 0])]);
    map.links = vec![[0, 1]];
    assert_walks(&map, &[[0, 1]]);
    map.stations[1].at = [4.001, 0.];
    assert_walks(&map, &[]);

    // The third station serves both lines, but the endpoints share only line 0.
    map.stations[1].lines = vec![0];
    assert_walks(&map, &[[0, 1]]);

    // A transfer at either endpoint cannot replace the walk.
    map.stations.pop();
    for endpoint in 0..2 {
        map.stations[endpoint].lines.push(1);
        assert_walks(&map, &[[0, 1]]);
        map.stations[endpoint].lines.pop();
    }
}

#[test]
fn walk_ties_use_station_order_after_protected_pairs() {
    // All three squared distances round to exactly 9.
    let height = 1.5 * 3_f64.sqrt();
    let mut map = walk_map(&[([0., 0.], &[]), ([3., 0.], &[]), ([1.5, height], &[])]);
    for links in [[[2, 1], [2, 0], [1, 0]], [[0, 2], [1, 0], [1, 2]], [[0, 1], [1, 2], [2, 0]]] {
        map.links = links.to_vec();
        map.protected_walks.clear();
        assert_walks(&map, &[[0, 1], [0, 2]]);
        map.protected_walks = vec![[2, 1], [1, 2], [2, 1]];
        assert_walks(&map, &[[1, 2], [0, 1]]);
    }
    // Even the closing edge survives when the whole cycle is protected.
    map.protected_walks = vec![[1, 2], [2, 0], [1, 0]];
    assert_walks(&map, &[[0, 1], [0, 2], [1, 2]]);
}

#[test]
fn walk_protection_keeps_long_links_but_skips_invalid_pairs() {
    let mut map = walk_map(&[
        ([0., 0.], &[0]),
        ([2., 0.], &[0]),
        ([5., 0.], &[1]),
        ([6., 0.], &[1]),
        ([0., 6.], &[1]),
        ([3., 2.], &[0, 1]), // Alternative change with no walking links.
        ([0., 1.], &[]),
    ]);
    let invalid = map.stations.len();
    map.links = vec![[4, 0], [2, 0], [2, 1], [1, 0], [3, 2], [3, 3], [invalid, 1], [0, usize::MAX]];
    assert_walks(&map, &[[2, 3], [0, 1], [1, 2]]);

    map.protected_walks = vec![[4, 0], [1, 1], [2, 0], [0, 4], [1, invalid], [usize::MAX, 2]];
    assert_walks(&map, &[[0, 2], [0, 4], [2, 3], [0, 1]]);
}

#[test]
fn hidden_legend_keeps_the_title_credits_and_terminal_badges() {
    let mut map = example();
    let options = RenderOptions::default().with_legend(LegendPosition::Hidden);
    let svg = render_with(&map, &Theme::light(), &options);
    let (network, panel) = svg.split_once(r#"<g id="legend">"#).unwrap();
    assert!(network.contains(">L0</text>"));
    let (panel, header) = panel.split_once(r#"<g id="map-header""#).unwrap();
    assert!(header.contains(">River &amp; Bay</text>"));
    assert!(panel.contains(">&lt;Source&gt;</text>"));
    assert!(!panel.contains("<rect ") && !panel.contains("Line 0") && !panel.contains(">L0</text>"));

    map.name.clear();
    map.attribution = "  ".into();
    let svg = render_with(&map, &Theme::light(), &options);
    assert!(!svg.contains(r#"id="legend""#));
}

#[test]
fn hidden_legend_can_print_just_the_credit_on_fitted_paper() {
    let mut map = example();
    map.name.clear();
    map.attribution = format!("https://example.org/{}", "data/".repeat(80));
    let theme = Theme::light();
    let options: RenderOptionsWithLegend = serde_json::from_str(r#"{"title":"Map","legend":"hidden"}"#).unwrap();
    let measured = page(&map, &theme, Some(1.), false, LegendPosition::Hidden);
    let [w, h] = delta(measured.bounds.max, measured.bounds.min);
    // Request a small adjustment that can be met by adding margins alone.
    let target = w / h * 1.01;
    map.aspect = Some(crate::AspectFit::new(target, target));
    let svg = render_with(&map, &theme, &options);
    assert!(svg.contains("<title>Map</title>"));
    let panel = svg.split_once(r#"<g id="legend">"#).unwrap().1.split_once("</g>").unwrap().0;
    let rows: Vec<_> = panel.split("<text ").skip(1).map(|s| s.split_once('>').unwrap().1.split('<').next().unwrap()).collect();
    assert!(rows.len() > 1);
    assert_eq!(rows.concat(), map.attribution);
    assert_eq!([attr(&svg, "width"), attr(&svg, "height")], page_size([w, h], Some(target)));
}

#[test]
fn manual_legends_clear_the_foreground_and_fit_the_final_sheet() {
    use LegendPosition::{Auto, Bottom, Left, Right, Top};
    fn network_layers(svg: &str) -> &str {
        svg.split_once(r#"<g id="tracks""#).unwrap().1.split_once(r#"<g id="legend">"#).unwrap().0
    }
    let mut map = example();
    map.style = crate::Style::Transit;
    map.attribution = format!("© 地铁 & contributors https://example.org/{}", "线路/data/".repeat(40));
    let theme = Theme::dark();
    let options = RenderOptions::default();
    for target in [None, Some(0.72)] {
        map.aspect = target.map(|ratio| crate::AspectFit::new(ratio, ratio));
        let original = render(&map, &theme);
        assert_eq!(render_with(&map, &theme, &options), original);
        assert_eq!(render_with(&map, &theme, &options.clone().with_legend(Auto)), original);

        // Measure without the repeated wayfinding badges drawn after the legend.
        let mut scene = page(&map, &theme, target, false, Auto).drawing;
        scene.occupied.pop().unwrap(); // heading
        scene.occupied.pop().unwrap(); // legend
        let foreground = scene.bounds();
        for side in [Top, Right, Bottom, Left] {
            let svg = render_with(&map, &theme, &options.clone().with_legend(side));
            assert_eq!(network_layers(&svg), network_layers(&original));
            let panel = svg.split_once(r#"<g id="legend">"#).unwrap().1.split_once("</g>").unwrap().0;
            assert_eq!(panel.matches("data-badge=").count(), map.lines.len());
            let origin = [attr(panel, "x"), attr(panel, "y")];
            let size = [attr(panel, "width"), attr(panel, "height")];
            let rect = Rect::between(origin, along(origin, size, 1.));
            assert!(!foreground.overlaps(rect));
            assert!(match side {
                Top => rect.max[1] < foreground.min[1],
                Right => rect.min[0] > foreground.max[0],
                Bottom => rect.min[1] > foreground.max[1],
                Left => rect.max[0] < foreground.min[0],
                _ => unreachable!(),
            });
            let view = svg.split_once(r#"viewBox=""#).unwrap().1.split('"').next().unwrap();
            let values: Vec<f64> = view.split_whitespace().map(|s| s.parse().unwrap()).collect();
            let [x, y, w, h]: [f64; 4] = values.try_into().unwrap();
            assert_eq!([w, h], [attr(&svg, "width"), attr(&svg, "height")]);
            let canvas = Rect::between([x, y], [x + w, y + h]);
            let measured = page(&map, &theme, target, false, side);
            let heading = *measured.drawing.occupied.last().unwrap();
            let extent = foreground.union(rect).union(heading);
            assert_eq!(canvas.nearest(extent.min), extent.min);
            assert_eq!(canvas.nearest(extent.max), extent.max);
            let margin = 1.25 * theme.text_size * theme.scale;
            let expected = page_size(delta(extent.max, extent.min).map(|v| v + 2. * margin), target);
            assert!((w - expected[0]).abs() < 0.02 && (h - expected[1]).abs() < 0.02);

            let mut credit = String::new();
            for row in panel.split("<text ").skip(1).filter(|row| attr(row, "font-size") < 12.) {
                assert!(attr(row, "x") + attr(row, "textLength") <= rect.max[0] + 0.02);
                assert!(attr(row, "y") + 0.25 * attr(row, "font-size") <= rect.max[1] + 0.02);
                credit.push_str(row.split_once('>').unwrap().1.split('<').next().unwrap());
            }
            let compact = |s: &str| s.split_whitespace().collect::<String>();
            assert_eq!(compact(&credit), compact(&escape(&map.attribution)));
        }
    }
}

#[test]
fn legend_balances_three_columns_and_wraps_a_long_credit() {
    let mut map = Map { name: "City".into(), attribution: "Source & contributors 线路资料".repeat(12), ..Map::default() };
    for i in 1..=28 {
        let name = if i == 2 { "A long name".to_owned() } else { i.to_string() };
        map.lines.push(MapLine { short: i.to_string(), name, ..MapLine::default() });
    }
    map.lines[0].short = "1 airport express".into();
    map.lines[0].name = map.lines[0].short.clone();
    let svg = render(&map, &Theme::light());
    check_legend(&svg, &map);
    assert!(svg.matches("font-size=\"9.6\"").count() > 1);
    assert_eq!(svg.matches(">1 airport express</text>").count(), 1);
}

#[test]
fn paper_legends_keep_full_words_and_clear_tracks_and_names() {
    let files = match std::fs::read_dir("../../examples") {
        Ok(files) => files,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return,
        Err(e) => panic!("{e}"),
    };
    for file in files {
        let path = file.unwrap().path();
        if path.extension().and_then(|ext| ext.to_str()) != Some("json") {
            continue;
        }
        let network: crate::Network = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        let credit = escape(&network.attribution);
        for target in [0.62, 0.72, 1.0, 1.4, 1.78] {
            let case = format!("{} at {target}", network.name);
            let options = crate::Options { target_aspect_ratio: Some(target), ..crate::Options::classic() };
            let layout = crate::lay_out_detailed(&network, &options).unwrap_or_else(|err| panic!("{case}: {err}"));
            assert_eq!(layout.report.hard_violations, 0, "{case}");
            assert_eq!(layout.report.labelled, layout.report.stations, "{case}");
            let theme = Theme::default();
            let svg = render(&layout.map, &theme);
            let legend = svg.split_once(r#"id="legend""#).unwrap().1.split_once("</g>").unwrap().0;
            let rows = legend
                .split("<text ")
                .skip(1)
                .filter(|row| row.contains(r#"font-size="9.6""#))
                .map(|row| row.split_once('>').unwrap().1.split_once("</text>").unwrap().0);
            let mut words = Vec::new();
            for row in rows {
                assert_ne!(row.split_whitespace().last(), Some("©"), "{case}: {row}");
                words.extend(row.split_whitespace());
            }
            assert!(words.iter().copied().eq(credit.split_whitespace()), "{case}: {words:?}");

            let (local, _) = local_map(&layout.map, theme.scale);
            let mut page = super::page(&local, &theme, Some(target), false, LegendPosition::Auto);
            let heading = page.drawing.occupied.pop().unwrap();
            assert!(page.drawing.clear(heading.grow(page.ink.size)), "{case}: title overlaps the drawing");
            let panel = page.drawing.occupied.pop().unwrap();
            assert!(page.drawing.clear(panel.grow(page.ink.size)), "{case}: legend overlaps the drawing");

            let head = svg.split_once('>').unwrap().0;
            let actual = attr(head, "width") / attr(head, "height");
            assert!((actual - layout.map.aspect.unwrap().actual).abs() < 1e-9, "{case}: {actual}");
            assert!((actual / target - 1.0).abs() <= 0.03, "{case}: {actual}");
        }
    }
}

#[test]
fn legend_prefers_clearance_then_looks_inside_four_busy_corners() {
    let mut drawing = Drawing::default();
    for p in [[0., 0.], [490., 100.], [500., 500.]] {
        drawing.occupied.push(Rect::centered(p, [20.; 2]));
    }
    let best = legend_box(&drawing, [80.; 2], 5.);
    assert_eq!([best.min[0], best.max[1]], [-10., 510.]);
    drawing.occupied.push(best);
    drawing.occupied.push(Rect::centered([500., 0.], [20.; 2]));
    let inner = legend_box(&drawing, [80.; 2], 5.);
    assert!(drawing.clear(inner.grow(5.)));
    assert_eq!(drawing.bounds().union(inner).min, drawing.bounds().min);
    assert_eq!(drawing.bounds().union(inner).max, drawing.bounds().max);
}

fn check_track_ink(map: &Map, svg: &str) {
    let bg = Color::parse(&Theme::dark().background).unwrap();
    let layer = svg.split_once(r#"id="tracks""#).unwrap().1.split_once("</g>").unwrap().0;
    let mut paths = layer.split("<path ").skip(1).peekable();
    for track in courses(map, 40.0) {
        let mut backs = Vec::new();
        while paths.peek().is_some_and(|path| !path.starts_with("data-line=")) {
            backs.push(paths.next().unwrap());
        }
        assert_eq!(backs.is_empty(), track.lines.len() == 1);
        for base in backs {
            assert!(base.contains(r#"stroke-linecap="butt""#));
            let under = attr(base, "stroke-width");
            let width = 6.4 * map.pen_scale();
            assert!(under > 0. && under < width * track.lines.len() as f64);
        }
        for &line in &track.lines {
            let path = paths.next().unwrap();
            assert!((attr(path, "stroke-width") - 6.4 * map.pen_scale()).abs() < 0.01);
            let color = path.split_once(r#"stroke=""#).unwrap().1.split('"').next().unwrap();
            let ratio = (Color::parse(color).unwrap().light() + 0.05) / (bg.light() + 0.05);
            let black = Color::parse(&map.lines[line].color).is_some_and(|c| c.0 == [0; 3]);
            assert!(ratio >= if black { 5.0 } else { 3.0 });
        }
    }
    assert!(paths.next().is_none());
}

fn check_termini(map: &Map, svg: &str, ends: &Junctions, drawing: &Drawing) {
    let owners: BTreeMap<_, _> = map.stations.iter().map(|s| (key(pixels(s.at, 40.0)), s.id.as_str())).collect();
    let mut ends_by_line = Vec::new();
    for (k, arms) in ends {
        for arm in arms {
            for (i, &line) in arm.lines.iter().enumerate() {
                if terminal(arms, line) {
                    ends_by_line.push((escape(short(&map.lines[line])), arm.lane(i), arm.dir, owners.get(k).copied()));
                }
            }
        }
    }
    let layer = svg.split_once(r#"id="termini""#).unwrap().1.split_once("</g>").unwrap().0;
    let total = ends_by_line.len();
    let clearance = 6.4 * map.ink_scale.unwrap_or(1.) + 4.2;
    let mut forward = 0;
    let mut far: f64 = 0.;
    for row in layer.split("<rect ").skip(1) {
        let name = row.split_once("<text ").unwrap().1.split_once('>').unwrap().1.split('<').next().unwrap();
        let origin = [attr(row, "x"), attr(row, "y")];
        let dims = [attr(row, "width"), attr(row, "height")];
        let rect = Rect::between(origin, along(origin, dims, 1.0));
        let center = rect.center();
        let index = ends_by_line
            .iter()
            .enumerate()
            .filter(|(_, e)| e.0 == name)
            .min_by(|(_, a), (_, b)| distance(a.1, center).total_cmp(&distance(b.1, center)))
            .unwrap()
            .0;
        let (_, at, incoming, owner) = ends_by_line.remove(index);
        let nearest = [at[0].clamp(rect.min[0], rect.max[0]), at[1].clamp(rect.min[1], rect.max[1])];
        assert!(distance(at, nearest) <= clearance + dims[1] + 0.02, "{} {name}", map.name);
        let along_track = dot(delta(at, center), incoming);
        assert!(owner.is_none() || along_track > 0.02);
        forward += usize::from(along_track > 0.02);
        let mut gap = f64::INFINITY;
        for label in &drawing.names {
            assert!(!label.hits(rect));
            if Some(label.station.as_str()) == owner {
                gap = gap.min(label.separation(rect));
            } else {
                assert!(label.separation(rect) + 0.02 >= 0.20 * dims[1]);
            }
        }
        if distance(at, nearest) > clearance + 0.55 * dims[1] + 0.02 {
            assert!(gap <= 0.5 * dims[1] + 0.02);
        }
        if owner.is_some() {
            far = far.max(gap / dims[1]);
        }
    }
    println!("{}: {total} ends, {forward} forward, max name gap {far:.2} badge heights", map.name);
    assert!(far <= 1.5);
}

fn check_through_lanes(map: &Map, svg: &str, ends: &Junctions) -> usize {
    let mut local = 0;
    let mut measured = 0;
    let markers = svg.split(r#" data-station=""#).skip(1);
    for (station, marker) in map.stations.iter().zip(markers) {
        let arms = &ends[&key(pixels(station.at, 40.0))];
        let mut passing = BTreeMap::<_, Vec<_>>::new();
        for arm in arms {
            for (i, &line) in arm.lines.iter().enumerate() {
                if !station.lines.contains(&line) {
                    passing.entry(line).or_default().push(arm.lane(i));
                }
            }
        }
        local += usize::from(!passing.is_empty());
        // Check the capsule on uninterrupted bundles.
        if let Some(arm) = arms.first().filter(|a| {
            a.lines.len() >= 2
                && passing.is_empty()
                && arms.iter().all(|b| a.lines.len() == b.lines.len() && dot(a.dir, b.dir).abs() > 0.99999)
        }) {
            let marker = marker.split_once("</g>").unwrap().0;
            let width = attr(marker, "width") + attr(marker, "stroke-width");
            let angle: f64 = marker.split_once("rotate(").unwrap().1.split(')').next().unwrap().parse().unwrap();
            assert_eq!(angle % 45.0, 0.0);
            let (y, x) = crate::math::sin_cos(angle.to_radians());
            assert!(arms.iter().any(|arm| dot(arm.heading, [x, y]).abs() < 0.001));
            assert!((attr(marker, "height") - 2.0 * attr(marker, "rx")).abs() < 0.02);
            let span = arm.width * (arm.lines.len() - 1) as f64;
            assert!(
                (width - attr(marker, "height") - attr(marker, "stroke-width") - span).abs() < 0.03,
                "{} {}",
                map.name,
                station.id
            );
            measured += 1;
        }
        for (line, lanes) in passing {
            if let &[a, b] = lanes.as_slice() {
                assert!(distance(a, b) < 0.01, "{} line {line} changes sides at {}", map.name, station.id);
            }
        }
    }
    if map.name == "London" {
        assert!(measured > 0);
    }
    local
}

#[test]
fn legend_uses_natural_order_and_only_prints_distinct_names() {
    let mut map = Map { name: "City & Bay".into(), ..Map::default() };
    for name in ["U10", "10", "2", "U2", "11", "1", "U1", "3", "Bakerloo", "3bis", "Z", "A", "4"] {
        map.lines.push(MapLine { name: name.into(), short: name.into(), ..MapLine::default() });
    }
    let legend_text = |map: &Map| {
        let svg = render(map, &Theme::light());
        svg.split_once(r#"id="legend""#).unwrap().1.split_once("</g>").unwrap().0.to_owned()
    };
    let two = legend_text(&map);
    let texts: Vec<_> = two.split("<text ").skip(1).map(|s| s.split_once('>').unwrap().1.split('<').next().unwrap()).collect();
    assert_eq!(texts, ["1", "2", "3", "3bis", "4", "10", "11", "A", "Bakerloo", "U1", "U2", "U10", "Z"]);
    let columns = |s: &str| {
        let mut x: Vec<_> = s.split("<rect x=\"").skip(1).map(|s| s.split('"').next().unwrap()).collect();
        x.dedup();
        x.len()
    };
    assert_eq!(columns(&two), 2);
    map.lines.pop();
    assert_eq!(columns(&legend_text(&map)), 1);
    map.lines[0].name = "Airport".into();
    assert_eq!(legend_text(&map).matches(">Airport</text>").count(), 1);
    assert!(natural_order("U99", "U123456789012345678901").is_lt());
}

#[test]
fn legend_uses_free_corners_before_extending_the_canvas() {
    let mut drawing = Drawing::default();
    drawing.rails.push(Rail { a: [0.0; 2], b: [500.0; 2], radius: 3.0, line: 0 });
    let bounds = drawing.bounds();
    let place = |d: &Drawing| legend_box(d, [100.0, 80.0], 10.0);
    let first = place(&drawing);
    assert_eq!([first.max[0], first.min[1]], [bounds.max[0], bounds.min[1]]);
    assert!(drawing.clear(first.grow(10.0)));
    drawing.occupied.push(first);
    let second = place(&drawing);
    assert_eq!([second.min[0], second.max[1]], [bounds.min[0], bounds.max[1]]);
    drawing.occupied.push(bounds);
    let outside = place(&drawing);
    assert!(drawing.clear(outside.grow(10.0)));
    // Adding the shorter dimension should cost less than a new column.
    assert_eq!(outside.max[0], bounds.max[0]);
    assert_eq!(outside.max[1], bounds.min[1] - 10.0);
}

#[test]
fn view_box_has_equal_margins_around_the_painted_content() {
    let map = Map { stations: vec![MapStation { at: [2.0, 3.0], ..MapStation::default() }], ..Map::default() };
    let svg = render(&map, &Theme::default());
    let view = svg.split_once(r#"viewBox=""#).unwrap().1.split('"').next().unwrap();
    let values: Vec<f64> = view.split_whitespace().map(|n| n.parse().unwrap()).collect();
    let [x, y, w, h]: [f64; 4] = values.try_into().unwrap();
    let marker = svg.split_once("<circle ").unwrap().1;
    let radius = attr(marker, "r") + attr(marker, "stroke-width") / 2.0;
    for gap in [80.0 - x, 120.0 - y, x + w - 80.0, y + h - 120.0] {
        assert!((gap - radius - 1.7 * 12.0).abs() < 0.02);
    }
}

#[test]
fn walks_are_hollow_and_under_the_tracks_in_both_themes() {
    let mut map = example();
    map.links = vec![[0, 1], [0, 0], [1, usize::MAX]];
    for theme in [Theme::light(), Theme::dark()] {
        let svg = render(&map, &theme);
        let (under, over) = svg.split_once(r#"id="tracks""#).unwrap();
        assert!(over.contains(r#"id="stations""#));
        let walks = under.split_once(r#"id="walks""#).unwrap().1;
        assert_eq!(walks.matches(r#"d="M0 -3.2L153.6 160""#).count(), 2);
        assert!(walks.contains(&format!(r#"stroke="{}" stroke-width="3.84""#, theme.ink)));
        assert!(walks.contains(&format!(r#"stroke="{}" stroke-width="2.05""#, theme.background)));
    }
}

#[test]
fn terminal_badges_stay_local_or_are_omitted() {
    let mut drawing = Drawing::default();
    let find = |d: &Drawing| sign_position(d, [0.0; 2], [1.0, 0.0], [20.0, 10.0], 5.0, None);
    assert_eq!(find(&drawing), Some(([15.0, 0.0], 1.0)));
    drawing.occupied.push(Rect::between([4.0, -20.0], [50.0, 20.0]));
    assert!(find(&drawing).unwrap().0[1].abs() >= 10.0);
    drawing.occupied = vec![Rect::between([-50.0, 5.0], [50.0, 50.0]), Rect::between([-50.0, -50.0], [50.0, -5.0])];
    assert_eq!(find(&drawing).unwrap().1, 0.82);
    drawing.occupied.push(Rect::between([-50.0; 2], [50.0; 2]));
    assert!(find(&drawing).is_none());
    let svg = render(&example(), &Theme::light());
    assert!(!svg.split_once(r#"id="tracks""#).unwrap().0.contains("<path"));
}

#[test]
fn a_blocked_terminus_prefers_the_side_next_to_its_own_name() {
    let mut drawing = Drawing::default();
    drawing.occupied.push(Rect::centered([20., 0.], [5., 2.]));
    for (id, y) in [("north", -26.), ("south", 26.)] {
        let name = Label { station: id.into(), at: [10., y + 3.5], text: vec!["Bay".into()], ..Label::default() };
        label(&mut drawing, &name, 1., 10., false);
    }
    for (id, sign) in [("north", -1.), ("south", 1.)] {
        let (p, scale) = sign_position(&drawing, [0.; 2], [1., 0.], [20., 12.], 10., Some(id)).unwrap();
        assert!(p[0] > 0. && p[1] * sign > 0.);
        let rect = Rect::centered(p, [20. * scale, 12. * scale]);
        assert!(drawing.clear(rect));
        for name in &drawing.names {
            assert_eq!(name.separation(rect) < 6., name.station == id);
        }
    }
}

#[test]
fn branched_services_keep_their_badges_at_the_matching_ends() {
    let mut map = Map { lines: vec![MapLine { short: "A".into(), ..MapLine::default() }], ..Map::default() };
    for (id, at) in [("north", [0., -4.]), ("east", [4., 0.]), ("southwest", [-4., 4.])] {
        map.stations.push(MapStation { id: id.into(), at, lines: vec![0] });
        map.tracks.push(Track { lines: vec![0], points: vec![[0.; 2], at] });
        map.labels.push(Label { station: id.into(), text: vec![id.into()], at: along(at, [0., 1.], 0.65), ..Label::default() });
    }
    let svg = render(&map, &Theme::light());
    let ends = tracks(&mut Drawing::default(), &map, &[LinePaint::default()], 40., 6.4);
    let mut drawing = Drawing::default();
    let ink = Ink { scale: 40., width: 6.4, size: 12., ink: Color([0; 3]), bg: Color([255; 3]) };
    network(&map, &[LinePaint::default()], ink, &mut drawing, false);
    check_termini(&map, &svg, &ends, &drawing);
    assert_eq!(svg.matches(">A</text>").count(), 4);
}

#[test]
fn two_thin_lanes_have_a_continuous_backing_and_a_visible_black_route() {
    let mut map = example();
    map.tracks[0].lines = vec![0, 1];
    map.lines[0].color = "#000000".into();
    let theme = Theme { scale: 10., line_width: 0.04, ..Theme::dark() };
    let svg = render(&map, &theme);
    let paths = svg.split_once("id=\"tracks\"").unwrap().1.split_once("</g>").unwrap().0;
    let mut strokes = paths.split("<path ").skip(1);
    let backing = strokes.next().unwrap();
    assert_eq!(attr(backing, "stroke-width"), 0.6);
    assert!(backing.contains("M0 0L39.1 0A0.9 0.9 0 0 1 40 0.9L40 40"));
    for lane in strokes {
        assert_eq!(attr(lane, "stroke-width"), 0.4);
    }
    let bg = Color::parse(&theme.background).unwrap();
    let grey = Color([0; 3]).on(bg);
    assert_eq!(grey.0, [grey.0[0]; 3]);
    assert!((grey.light() + 0.05) / (bg.light() + 0.05) >= 5.);
    assert!(paths.contains(&format!("data-line=\"0\" stroke=\"{grey}\"")));
    assert!(render(&map, &Theme::light()).contains("data-line=\"0\" stroke=\"#000000\""));
}

#[test]
fn a_tight_turn_keeps_the_normal_pen_and_platform_at_its_approach() {
    let mut map = example();
    map.stations = vec![MapStation { at: [0.; 2], lines: vec![0, 1], ..MapStation::default() }];
    map.tracks = vec![Track { points: vec![[0.; 2], [0.1, 0.], [0.1, 1.]], lines: vec![0, 1] }];
    let svg = render(&map, &Theme { scale: 10., line_width: 0.2, ..Theme::default() });
    let mut lanes = svg.split("<path data-line=").skip(1);
    let left = lanes.next().unwrap();
    let right = lanes.next().unwrap();
    assert_eq!(attr(left, "stroke-width"), 2.);
    assert_eq!(attr(right, "stroke-width"), 2.);
    assert!(left.contains(r#" d="M0 -1"#));
    assert!(right.contains(r#" d="M0 1"#));
    let platform = svg.split_once("<rect transform=").unwrap().1;
    assert!((attr(platform, "width") + attr(platform, "stroke-width") - 5.52).abs() < 0.02);
}

#[test]
fn joining_preserves_lane_order_at_reversed_edges() {
    let mut map = example();
    let [a, b, c] = [[0.0, 0.0], [1.0, 0.0], [2.0, -1.0]];
    map.tracks = vec![Track { points: vec![a, b], lines: vec![2, 1] }, Track { points: vec![c, b], lines: vec![1, 2] }];
    let joined = courses(&map, 1.0);
    assert_eq!(joined.len(), 1);
    assert_eq!(joined[0].points, [a, b, c]);
    assert_eq!(joined[0].lines, [2, 1]);
    map.tracks[1].lines.reverse();
    assert_eq!(courses(&map, 1.0).len(), 2);
}

#[test]
fn rings_and_branches_have_different_signs() {
    let mut map = example();
    let [a, b, c, d] = [[0.0, 0.0], [2.0, 0.0], [1.0, 3.0], [1.0, 1.0]];
    let edge = |from, to| Track { points: vec![from, to], lines: vec![1] };
    map.tracks = vec![edge(a, b), edge(c, b), edge(c, a)];
    let ring = render(&map, &Theme::default());
    assert!(ring.contains(r#"Z"/>"#));
    assert!(ring.contains(r#"<g id="termini"></g>"#));
    assert_eq!(ring.split_once(r#"<g id="stations""#).unwrap().0.matches('A').count(), 3);
    map.tracks = vec![edge(a, d), edge(d, b), edge(c, d)];
    assert_eq!(render(&map, &Theme::default()).matches(">L1</text>").count(), 4);
}

#[test]
fn platforms_leave_room_for_through_lines() {
    let mut map = example();
    map.stations = vec![MapStation { id: "centre".into(), at: [0.0, 0.0], lines: vec![0, 2] }];
    map.tracks = vec![Track { points: vec![[-4.0, 0.0], [4.0, 0.0]], lines: vec![0, 1, 2] }];
    let theme = Theme { scale: 10.0, line_width: 0.2, ..Theme::default() };
    let svg = render(&map, &theme);
    let stops = svg.split_once(r#"id="stations""#).unwrap().1.split_once(r#"id="labels""#).unwrap().0;
    assert_eq!(stops.matches("<circle ").count(), 2);
    assert!(stops.contains(r#"cx="0" cy="-2""#));
    assert!(stops.contains(r#"cx="0" cy="2""#));
    assert!(svg.contains(r#"d="M-40 0L40 0""#));

    // A different track can pass through the same location without
    // contributing any lanes to the station's bundle.
    let mut drawing = Drawing::default();
    drawing.rails.push(Rail { line: 1, a: [0.0, -10.0], b: [0.0, 10.0], radius: 1.0 });
    let ([x, y], radius) = drawing.platform(&map.stations[0], [0.0, 0.0], [0.0, 1.0], 2.0, 1.5);
    assert!(x.abs() > 1.0 + radius);
    assert_eq!(y, 0.0);
    assert_eq!(segment_distance([-3.0, 0.0], [3.0, 0.0], [0.0, -2.0], [0.0, 2.0]), 0.0);
}

#[test]
fn express_lane_continues_across_reversed_edges_and_a_branch() {
    let mut map = example();
    let at = [0.0, 0.0];
    map.stations = vec![MapStation { at, lines: vec![0, 2], ..MapStation::default() }];
    map.tracks = vec![
        Track { points: vec![[-4.0, 0.0], at], lines: vec![0, 1] },
        Track { points: vec![[4.0, 0.0], at], lines: vec![0, 1] },
        Track { points: vec![[0.0, -4.0], at], lines: vec![2] },
    ];
    let svg = render(&map, &Theme { scale: 10.0, line_width: 0.2, ..Theme::default() });
    let ends = tracks(&mut Drawing::default(), &map, &vec![LinePaint::default(); 3], 40.0, 6.4);
    assert_eq!(check_through_lanes(&map, &svg, &ends), 1);
    assert_eq!(svg.matches(r#"data-line="1""#).count(), 1);
    assert!(svg.contains(r#"d="M-40 1L40 1""#));
    assert!(svg.contains(r#"cx="0" cy="-1""#));
}

#[test]
fn transfer_spans_the_outer_lane_centres_normal_to_a_diagonal() {
    let mut map = example();
    map.stations = vec![MapStation { at: [0.0; 2], lines: vec![0, 1, 2], ..MapStation::default() }];
    map.tracks = vec![Track { points: vec![[-4.0; 2], [4.0; 2]], lines: vec![0, 1, 2] }];
    let svg = render(&map, &Theme { scale: 10.0, line_width: 0.2, ..Theme::default() });
    let station = svg.split_once(r#"id="stations""#).unwrap().1.split_once("</g>").unwrap().0;
    assert!(station.contains("translate(0 0) rotate(-45)"));
    // Three two-pixel lanes plus the rounded ends over the outer centres.
    assert!((attr(station, "width") + attr(station, "stroke-width") - 7.52).abs() < 0.02);
}

#[test]
fn a_junction_without_parallel_tracks_uses_a_round_transfer_marker() {
    let mut map = example();
    map.tracks = vec![
        Track { points: vec![[0.0; 2], [4.0, 0.0]], lines: vec![0] },
        Track { points: vec![[0.0; 2], [0.0, 4.0]], lines: vec![2] },
    ];
    let svg = render(&map, &Theme::default());
    let stations = svg.split_once(r#"id="stations""#).unwrap().1.split_once(r#"id="labels""#).unwrap().0;
    let transfer = stations.split_once(r#"data-station="a""#).unwrap().1.split_once("</g>").unwrap().0;
    assert!(transfer.contains("<circle "));
    assert!(!transfer.contains("rotate("));
}

#[test]
fn tilted_names_leave_their_empty_corners_free() {
    let mut drawing = Drawing::default();
    let name = Label { angle: 45.0, text: vec!["Long station name".into()], ..Label::default() };
    label(&mut drawing, &name, 1.0, 12.0, false);
    let corner = Rect::centered([10.0, 75.0], [20.0, 14.0]);
    assert!(drawing.bounds().overlaps(corner));
    assert!(drawing.clear(corner));
    assert!(!drawing.clear(Rect::centered([40.0, 40.0], [20.0, 14.0])));
}

#[test]
fn signs_keep_clear_of_tracks_and_names() {
    let mut drawing = Drawing::default();
    drawing.rails.push(Rail { line: 0, a: [0.0, 0.0], b: [80.0, 90.0], radius: 3.0 });
    drawing.occupied.push(Rect::between([-90.0, -30.0], [-10.0, 10.0]));
    let dims = [28.0, 16.0];
    let (p, scale) = sign_position(&drawing, [0.0, 0.0], [-1.0, 0.0], dims, 10.0, None).unwrap();
    let rect = Rect::centered(p, dims.map(|v| v * scale));
    assert!(!drawing.rails[0].hits(rect) && !rect.overlaps(drawing.occupied[0]));
}

#[test]
fn compact_numbers() {
    for (v, expected) in [(3.0, "3"), (-0.001, "0"), (2.1, "2.1"), (-90.125, "-90.13"), (2.999, "3")] {
        assert_eq!(Num(v).to_string(), expected);
    }
}

fn example() -> Map {
    Map {
        name: "River & Bay".into(),
        attribution: "<Source>".into(),
        lines: (0..3)
            .map(|i| MapLine {
                id: i.to_string(),
                short: format!("L{i}"),
                name: format!("Line {i}"),
                color: ["#003366", "#ffcc00", "#348243"][i].into(),
                ..MapLine::default()
            })
            .collect(),
        tracks: vec![Track { points: vec![[0.0, 0.0], [4.0, 0.0], [4.0, 4.0]], lines: vec![2, 0, 1] }],
        stations: vec![
            MapStation { id: "a".into(), at: [0.0, 0.0], lines: vec![2, 0] },
            MapStation { id: "b".into(), at: [4.0, 4.0], lines: vec![1] },
        ],
        labels: vec![
            Label {
                station: "a".into(),
                at: [1.0, -1.0],
                text: vec!["A & B".into(), "C < D".into()],
                angle: -42.25,
                anchor: Anchor::End,
                font_scale: None,
                bilingual: false,
            },
            Label { station: "b".into(), at: [5.0, 4.0], text: vec!["Last".into()], anchor: Anchor::Middle, ..Label::default() },
        ],
        ..Map::default()
    }
}

fn paired(svg: &str) {
    let mut stack = Vec::new();
    assert!(svg.starts_with("<svg ") && svg.ends_with("</svg>"));
    for entity in svg.split('&').skip(1) {
        assert!(["amp;", "lt;", "gt;", "quot;", "apos;"].iter().any(|e| entity.starts_with(e)));
    }
    for chunk in svg.split('<').skip(1) {
        let (tag, _) = chunk.split_once('>').expect("unclosed tag");
        assert_eq!(tag.matches('"').count() % 2, 0);
        if let Some(end) = tag.strip_prefix('/') {
            assert_eq!(stack.pop(), Some(end));
        } else if !tag.ends_with('/') {
            stack.push(tag.split_ascii_whitespace().next().unwrap());
        }
    }
    assert!(stack.is_empty());
}

#[test]
fn a_single_row_gets_the_width_reserved_for_its_glyphs() {
    let mut drawing = Drawing::default();
    let name = Label { text: vec!["WWWW".into()], ..Label::default() };
    label(&mut drawing, &name, 40., 12., false);
    assert!(drawing.body.0.as_ref().unwrap().contains(r#"textLength="45.12" lengthAdjust="spacingAndGlyphs">WWWW</text>"#));
    assert_eq!(drawing.names.len(), 1);
    assert!((drawing.names[0].half[0] - 0.18 * 12. - 45.12 / 2.).abs() < 1e-10);
}

#[test]
fn layers_and_text() {
    let map = example();
    let svg = render(&map, &Theme::default());
    paired(&svg);
    assert_eq!(svg.matches("<g class=").count(), map.stations.len());
    for line in &map.lines {
        assert!(svg.contains(&format!(r#"stroke="{}""#, line.color)));
        assert_eq!(svg.matches(&format!(">{}</text>", line.short)).count(), 3, "{}", line.short);
        assert!(svg.contains(&line.name));
    }
    for s in [
        "River &amp; Bay",
        "&lt;Source&gt;",
        "A &amp; B",
        "C &lt; D",
        "Last",
        r#"text-anchor="end" font-weight="700" transform="rotate(-42.25 40 -40)""#,
        r#"<tspan x="40" y="-26.2" textLength="30.24" lengthAdjust="spacingAndGlyphs">"#,
        r#"text-anchor="middle""#,
        r#"paint-order="stroke fill""#,
    ] {
        assert!(svg.contains(s), "{s}");
    }
    assert_eq!(render(&map, &Theme::light()), svg);
}

#[test]
fn lanes_follow_the_track_and_share_a_center() {
    let svg = render(&example(), &Theme { scale: 10.0, line_width: 0.2, ..Theme::default() });
    // East then south. All three arcs have centre (34.5, 5.5).
    for (color, path) in [
        ("#348243", "M0 -2L34.5 -2A7.5 7.5 0 0 1 42 5.5L42 40"),
        ("#003366", "M0 0L34.5 0A5.5 5.5 0 0 1 40 5.5L40 40"),
        ("#ffcc00", "M0 2L34.5 2A3.5 3.5 0 0 1 38 5.5L38 40"),
    ] {
        assert!(svg.contains(&format!(r#"stroke="{color}" stroke-width="2" d="{path}""#)), "{path}");
    }
    // The passing lane at y=2 is outside the capsule. The last stop
    // serves only the rightmost lane of the southbound track.
    assert!(svg.contains("translate(0 -1) rotate(90)"));
    assert!(svg.contains(r#"<circle cx="38" cy="40""#));
}

#[test]
fn colors_and_defaults() {
    let t: Theme = serde_json::from_str(r#"{"scale":50}"#).unwrap();
    assert_eq!(t.scale, 50.0);
    assert_eq!(t.line_width, Theme::light().line_width);
    assert_eq!(Color([0; 3]).lettering(), "#fff");
    assert_eq!(Color([255; 3]).lettering(), "#000");
    for color in ["#A862A4", "#319F49", "#EF7C00", "#7DAD4C"] {
        assert_eq!(Color::parse(color).unwrap().lettering(), "#fff", "{color}");
    }
    for color in ["#F0D722", "#87E0AA", "#82C8E6", "#F589A6"] {
        assert_eq!(Color::parse(color).unwrap().lettering(), "#000", "{color}");
    }
    let bg = Color::parse(&Theme::dark().background).unwrap();
    let blue = Color::parse("#036").unwrap();
    assert!((blue.on(bg).light() + 0.05) / (bg.light() + 0.05) >= 3.0);
    assert_eq!(blue.on(Color([255; 3])).0, blue.0);
    paired(&render(&example(), &Theme::dark()));
}

#[test]
fn malformed_input_is_inert() {
    let mut map = example();
    map.tracks[0].lines.push(usize::MAX);
    map.tracks[0].points.extend([[4.0, 4.0], [0.0, f64::NAN], [f64::MAX, 0.0]]);
    map.tracks.push(Track::default());
    map.tracks.push(Track { points: vec![[1.0, 0.0]; 3], lines: vec![0] });
    map.stations[0].id = "<stop>&'\"".into();
    map.labels[0].angle = f64::NEG_INFINITY;
    map.lines[0].color = "url(bad)".into();
    map.name = "\0\u{ffff}<script>&\"'".into();
    let theme = Theme { scale: f64::INFINITY, font: "a\" onload=\"bad".into(), ..Theme::default() };
    let modern = Map { style: crate::Style::Transit, ..map.clone() };
    for m in [&map, &modern, &Map::default()] {
        let svg = render(m, &theme);
        paired(&svg);
        for bad in ["\0", "<script>", "url(", "NaN", "inf", r#" onload=""#] {
            assert!(!svg.contains(bad));
        }
    }
}

#[test]
fn paper_can_move_the_legend_to_spend_space_on_one_axis() {
    let mut drawing = Drawing::default();
    drawing.occupied.push(Rect::between([0., 0.], [300., 100.]));
    let legend = |target| super::legend::paper_box(&drawing, [40., 30.], 10., target)[1];
    let extent = |legend| drawing.bounds().union(legend);
    let original = extent(legend(None));
    let repositioned = extent(legend(Some((300. / 140., 0.))));
    assert_eq!(repositioned.max[0] - repositioned.min[0], 300.);
    assert_eq!(repositioned.max[1] - repositioned.min[1], 140.);
    assert_ne!(original.max[0] - original.min[0], repositioned.max[0] - repositioned.min[0]);
}

#[test]
fn measuring_names_and_legend_skips_xml_escaping() {
    let mut map = example();
    // Isolate displayed text from the station and track IDs in other layers.
    map.stations.clear();
    map.tracks.clear();
    let theme = Theme::light();
    ESCAPE_CALLS.set(0);
    let measured = page(&map, &theme, Some(0.72), false, LegendPosition::Auto);
    let measured_calls = ESCAPE_CALLS.replace(0);
    let painted = page(&map, &theme, Some(0.72), true, LegendPosition::Auto);
    assert_eq!(painted.drawing.names.len(), 3);
    assert!(ESCAPE_CALLS.get() >= painted.drawing.names.len());
    assert_eq!(measured.drawing.names.len(), painted.drawing.names.len());
    assert_eq!(measured_calls, 0);
}

#[test]
fn measuring_a_paper_candidate_uses_the_same_bounds_without_markup() {
    let mut map = example();
    map.labels[0].text = vec!["A &amp; <北>".into(), "\"West\" 'End'\t\0\u{1f}".into()];
    map.labels[0].bilingual = true;
    map.labels[1].text = vec!["Last &\u{fffe}".into()];
    check_measured_page(&map, Some(0.72));
    let svg = render(&map, &Theme::light());
    assert!(svg.contains(">A &amp;amp; &lt;北&gt;</tspan>"));
    assert!(svg.contains(">&quot;West&quot; &apos;End&apos;\t\u{fffd}\u{fffd}</tspan>"));
    assert!(svg.contains(">Last &amp;\u{fffd}</text>"));
    check_legend(&svg, &map);
}

fn check_measured_page(map: &Map, target: Option<f64>) -> PageDetails {
    let theme = Theme::default();
    let (local, _) = local_map(map, theme.scale);
    let painted = page(&local, &theme, target, true, LegendPosition::Auto);
    let measured = measure_page(map, theme.text_size, target);
    assert!(measured.drawing.body.0.is_none() && measured.walks.is_empty());
    assert_eq!(painted.bounds.min, measured.bounds.min);
    assert_eq!(painted.bounds.max, measured.bounds.max);
    // The heading is the last occupied rectangle in both passes.
    let panel = |p: &Page| {
        let rect = p.drawing.occupied.last().unwrap();
        [rect.min, rect.max]
    };
    assert_eq!(panel(&painted), panel(&measured));
    let painted = painted.details();
    let measured = measured.details();
    assert_eq!(painted.nominal_size, measured.nominal_size);
    assert_eq!(painted.name_area, measured.name_area);
    assert_eq!(painted.badges, measured.badges);
    let omissions = |p: &PageDetails| p.omissions(map).map(|o| (o.termini, o.walks));
    assert_eq!(omissions(&painted), omissions(&measured));
    assert_eq!(painted.walks, measured.walks);
    measured
}

#[test]
fn protected_walks_win_over_the_shortest_tree_and_missing_ink_is_reported() {
    let stops = [[0., 0.], [0., 2.], [0., 4.]]
        .into_iter()
        .enumerate()
        .map(|(i, at)| MapStation { at, id: i.to_string(), ..Default::default() })
        .collect();
    let mut map = Map { stations: stops, links: vec![[0, 1], [1, 2], [0, 2]], ..Default::default() };
    assert!(!visible_walks(&map).contains(&[0, 2]));
    map.protected_walks.push([0, 2]);
    assert!(visible_walks(&map).contains(&[0, 2]));
    let page = super::page_details(&map, 0.3, Some(0.72));
    assert!(page.walks.contains(&[0, 2]));
    assert!(page.omissions(&map).is_none());
    map.stations[2].at = map.stations[0].at;
    let page = super::page_details(&map, 0.3, Some(0.72));
    assert_eq!(page.omissions(&map).unwrap().walks, [["0".to_owned(), "2".to_owned()]]);
}

#[test]
fn paper_reports_badges_that_cannot_clear_a_terminal_name() {
    let mut map = example();
    let free = super::page_details(&map, 0.3, Some(0.72));
    assert!(free.badges.contains(&[0, 0]));
    map.labels[0] = Label {
        station: "a".into(),
        at: [0., -3.],
        anchor: Anchor::Middle,
        text: vec!["Wide terminal name ".repeat(4); 19],
        ..Label::default()
    };
    let crowded = check_measured_page(&map, Some(0.72));
    assert!(!crowded.badges.contains(&[0, 0]));
    assert!(crowded.omissions(&map).unwrap().termini.contains(&["a".into(), "0".into()]));
}

// Test the final typeset rows against painted chords, including the arc
// allowance and any shifted walking connection. A row's empty corners
// outside a rotation are available to the adjacent track.
fn check_transit_ink(map: &Map, case: &str) {
    let d = page(map, &Theme::light(), map.aspect.map(|a| a.target), true, LegendPosition::Auto).drawing;
    assert!(names_clear(&d.names, 0.), "{case}");
    assert!(d.missing_badges.is_empty(), "{case} {:?}", d.missing_badges);
    for name in &d.names {
        for rail in &d.rails {
            if !name.bounds.overlaps(rail.bounds()) {
                continue;
            }
            let local = |p| {
                let v = delta(p, name.bounds.center());
                [dot(v, name.axis), dot(v, right(name.axis))]
            };
            let line = Rail { a: local(rail.a), b: local(rail.b), ..*rail };
            let rect = Rect::centered([0.; 2], name.ink_half.map(|x| x * 2.));
            if !line.hits(rect) {
                continue;
            }
            let [a, b] = [rect.min, rect.max];
            let edges = [a, [b[0], a[1]], b, [a[0], b[1]], a];
            let gap = edges.array_windows().map(|&[p, q]| segment_distance(line.a, line.b, p, q)).fold(f64::INFINITY, f64::min);
            assert!(
                gap + 1e-6 >= line.radius && rect.nearest(line.a) != line.a,
                "{case} {} touches line {}",
                name.station,
                rail.line
            );
        }
    }
}

#[test]
fn transit_names_fit_both_sides_of_a_transfer() {
    use crate::{lay_out, Network, Options};
    for (city, data) in [
        ("london", include_str!("../../../../examples/london.json")),
        ("vienna", include_str!("../../../../examples/vienna.json")),
    ] {
        let net: Network = serde_json::from_str(data).unwrap();
        let map = lay_out(&net, &Options::transit()).unwrap();
        check_transit_ink(&map, city);
        for theme in [Theme::light(), Theme::dark()] {
            let drawing = render(&map, &theme);
            assert!(drawing.contains("data-route=") && drawing.contains("font-weight=\"700\""));
            assert!(drawing.contains("id=\"water\""));
            check_route_colors(&net, &drawing);
        }
    }
}

// Check the emitted SVG by service ID. A palette comparison alone misses
// swapped routes, shared colours and a badge filled with the outline ink.
fn check_route_colors(net: &crate::Network, svg: &str) {
    use std::collections::BTreeSet;
    let expected: BTreeMap<_, _> = net.lines.iter().map(|l| (escape(&l.id), l.color.as_str())).collect();
    let attr = |name: &str| format!(r#"{name}=""#);
    let mut tracks = BTreeSet::new();
    let mut legend = BTreeSet::new();
    let mut in_key = false;
    for item in svg.split('<') {
        if item.starts_with(r#"g id="legend""#) {
            in_key = true;
        } else if item.starts_with("/g") {
            in_key = false;
        }
        let read = |name| item.split_once(&attr(name)).unwrap().1.split('"').next().unwrap();
        if item.starts_with("path data-line=") {
            let id = read("data-line");
            assert_eq!(read("stroke"), expected[id], "{} track {id}", net.name);
            tracks.insert(id);
        } else if item.starts_with("rect data-badge=") {
            let id = read("data-badge");
            assert_eq!(read("fill"), expected[id], "{} badge {id}", net.name);
            if in_key {
                assert!(legend.insert(id));
            }
        }
    }
    assert_eq!(tracks.len(), expected.len(), "{} tracks", net.name);
    assert_eq!(legend, tracks, "{} legend", net.name);
}

#[test]
#[ignore = "requires the 163 extended city fixtures"]
fn route_colors_match_extended_inputs() {
    use std::{fs, path::Path};
    let examples = Path::new("../../examples");
    let mut inputs: Vec<_> = ["chengdu", "london", "tiny", "vienna"].map(|city| examples.join(format!("{city}.json"))).into();
    let world = std::env::var("METRO_FIXTURES").unwrap();
    for entry in fs::read_dir(world).unwrap() {
        let path = entry.unwrap().path();
        if path.extension().is_some_and(|s| s == "json") {
            inputs.push(path);
        }
    }
    inputs.sort();
    assert_eq!(inputs.len(), 4 + 163);
    let mut services = 0;
    for path in &inputs {
        let net: crate::Network = serde_json::from_slice(&fs::read(path).unwrap()).unwrap();
        let map = crate::lay_out(&net, &crate::Options::transit()).unwrap();
        for theme in [Theme::light(), Theme::dark()] {
            check_route_colors(&net, &render(&map, &theme));
        }
        services += net.lines.len();
    }
    println!("{} networks, {services} services in each theme", inputs.len());
}

#[test]
fn low_contrast_lanes_keep_their_width_and_fill() {
    let mut map = example();
    map.style = crate::Style::Transit;
    map.tracks[0].lines = vec![0, 1];
    map.lines[0].color = "#FfE000".into();
    map.lines[1].color = "#000000".into();
    for (theme, i, letters) in [(Theme::light(), 0, "#000"), (Theme::dark(), 1, "#fff")] {
        let svg = render(&map, &theme);
        let track = svg.split_once(r#"id="tracks""#).unwrap().1.split_once("</g>").unwrap().0;
        let line = &map.lines[i];
        let (before, lane) = track.split_once(&format!(r#"<path data-line="{}""#, line.id)).unwrap();
        let edge = before.rsplit_once("<path ").unwrap().1;
        let outer = attr(edge, "stroke-width");
        let inner = attr(lane, "stroke-width");
        assert_eq!(outer, 8.0);
        assert!(inner < outer && (outer - inner) / 2. <= outer / 8.);
        let shade = edge.split_once(r#"stroke=""#).unwrap().1.split('"').next().unwrap();
        let y = Color::parse(shade).unwrap().light();
        let bg = Color::parse(&theme.background).unwrap().light();
        assert!(y.max(bg) + 0.05 >= 3. * (y.min(bg) + 0.05));
        assert!(lane.starts_with(&format!(r#" stroke="{}""#, line.color)));
        let badge = svg.split_once(&format!(r#"data-badge="{}""#, line.id)).unwrap().1;
        assert!(badge.split_once("</text>").unwrap().0.contains(&format!(r#"fill="{letters}">"#)));
    }
}

#[test]
fn central_chengdu_interchanges_read_horizontally() {
    let net: crate::Network = serde_json::from_str(include_str!("../../../../examples/chengdu.json")).unwrap();
    let map = crate::lay_out(&net, &crate::Options::transit()).unwrap();
    assert_eq!(map.name, "成都");
    let drawing = page(&map, &Theme::light(), None, true, LegendPosition::Auto).drawing;
    for name in ["天府广场", "人民公园", "华西坝"] {
        let label = drawing.painted.iter().find(|l| l.text.concat() == name).unwrap();
        assert_eq!(label.angle, 0., "{name}");
        assert!(label.text.len() <= 2);
        assert_eq!(label.font_scale, map.labels[0].font_scale);
    }
}

#[test]
fn bilingual_station_names_keep_the_full_translation() {
    use crate::{lay_out_detailed, Network, Options};
    let data = include_str!("../../../../examples/chengdu.json");
    let net: Network = serde_json::from_str(data).unwrap();
    let options = Options { bilingual: true, ..Options::transit() };
    let layout = lay_out_detailed(&net, &options).unwrap();
    assert_eq!(layout.report.hard_violations, 0);
    assert_eq!(layout.map.labels.len(), layout.map.stations.len());
    check_transit_ink(&layout.map, &net.name);
    assert_eq!(layout.map.name, net.names["local"]);
    for label in &layout.map.labels {
        let station = net.stations.iter().find(|s| s.id == label.station).unwrap();
        let Some(en) = station.names.get("en") else { continue };
        assert!(label.bilingual, "{}", station.name);
        assert_eq!(label.text, [station.name.trim(), en.trim()]);
        assert!(label.row_size(1, 1.) < 1.);
    }
}

#[test]
#[ignore = "set METRO_MAPS to a directory of computed map JSON files"]
fn audit_transit() {
    let dir = std::env::var("METRO_MAPS").unwrap();
    let mut checked = 0;
    for file in std::fs::read_dir(dir).unwrap() {
        let path = file.unwrap().path();
        if path.extension().is_none_or(|s| s != "json") {
            continue;
        }
        let map: Map = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        check_transit_ink(&map, path.file_name().unwrap().to_str().unwrap());
        checked += 1;
    }
    assert!(checked > 0);
    println!("Checked {checked} maps");
}
