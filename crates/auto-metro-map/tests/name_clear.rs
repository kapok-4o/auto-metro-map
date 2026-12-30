use auto_metro_map::{
    graph, label,
    model::{Anchor, Label, Line, Point, Station},
    order,
    route::Routed,
    Network, Options,
};
use std::{collections::BTreeMap, f64::consts::FRAC_1_SQRT_2};

#[derive(Debug, PartialEq)]
struct Crossing<'a> {
    station: &'a str,
    row: usize,
    track: usize,
}

// Intersect the ranges of t for which a + t(b - a) is inside each
// coordinate interval. Leave boundary contacts out, even after rotation.
fn enters(a: Point, b: Point, min: Point, max: Point) -> bool {
    const EPS: f64 = 1e-9;
    let (mut start, mut end) = (0_f64, 1_f64);
    for axis in 0..2 {
        let low = min[axis] + EPS;
        let high = max[axis] - EPS;
        let delta = b[axis] - a[axis];
        if delta == 0. {
            if a[axis] <= low || a[axis] >= high {
                return false;
            }
        } else {
            let t = (low - a[axis]) / delta;
            let u = (high - a[axis]) / delta;
            start = start.max(t.min(u));
            end = end.min(t.max(u));
        }
    }
    start < end
}

fn crossing<'a>(labels: &'a [Label], paths: &[Vec<Point>], text_size: f64) -> Option<Crossing<'a>> {
    for label in labels {
        let size = text_size * label.font_scale.unwrap_or(1.);
        assert!(size.is_finite() && size > 0. && label.at.into_iter().all(f64::is_finite), "{}", label.station);
        // Use the exact directions supported by the placer, without its
        // rotation helpers or platform trigonometric functions.
        let (sin, cos) = match label.angle {
            0. => (0., 1.),
            -45. => (-FRAC_1_SQRT_2, FRAC_1_SQRT_2),
            45. => (FRAC_1_SQRT_2, FRAC_1_SQRT_2),
            -90. => (-1., 0.),
            angle => panic!("{}: unexpected angle {angle}", label.station),
        };
        let local = |[x, y]: Point| {
            let (dx, dy) = (x - label.at[0], y - label.at[1]);
            [dx * cos + dy * sin, dy * cos - dx * sin]
        };
        for (i, row) in label.text.iter().enumerate() {
            let width = label::text_width(row, size);
            assert!(width.is_finite() && width > 0., "{} row {}", label.station, i + 1);
            let left = match label.anchor {
                Anchor::Start => 0.,
                Anchor::Middle => -width / 2.,
                Anchor::End => -width,
            };
            // The first baseline is the origin. Each row's ink extends
            // 0.8 em above its own baseline and 0.2 em below it.
            let baseline = i as f64 * 1.15 * size;
            let min = [left, baseline - 0.8 * size];
            let max = [left + width, baseline + 0.2 * size];
            for (track, path) in paths.iter().enumerate() {
                if path.array_windows().any(|&[a, b]| enters(local(a), local(b), min, max)) {
                    return Some(Crossing { station: &label.station, row: i + 1, track });
                }
            }
        }
    }
    None
}

#[test]
fn moving_a_track_into_the_short_second_row_identifies_the_crossing() {
    let labels = [Label {
        station: "S7".into(),
        text: vec!["海港大道".into(), "东岸".into()],
        at: [3., 4.],
        angle: -45.,
        anchor: Anchor::End,
        font_scale: Some(1.25),
        ..Label::default()
    }];
    // At one cell per em the rows span [-4, 0] and [-2, 0]. Rotate
    // the test tracks forward, independently of the intersection test.
    let point = |x: f64, y: f64| [3. + (x + y) / 2_f64.sqrt(), 4. + (y - x) / 2_f64.sqrt()];
    let mut paths = [vec![point(-3., 0.5), point(-3., 1.2), point(-2., 1.2)], vec![point(-3., 2.), point(1., 2.)]];
    assert_eq!(crossing(&labels, &paths, 0.8), None);

    // Both endpoints are outside. Only the last segment crosses the
    // second row, through its centre at (-1, 1.15 - 0.3).
    paths[1] = vec![point(-3., 2.), point(-3., 0.85), point(1., 0.85)];
    assert_eq!(crossing(&labels, &paths, 0.8), Some(Crossing { station: "S7", row: 2, track: 1 }));
}

// Each line bends into a horizontal run and out again. Repeating it
// at nearby heights leaves the middle line squeezed on both sides.
fn sample(mut seed: u32, spacing: f64, heights: &[f64], options: &Options) -> (Network, Routed, Vec<Label>) {
    let names = [
        "Bay",
        "Mill",
        "北门",
        "Wells",
        "Westminster Waterfront",
        "International Terminal",
        "Museum of Natural History",
        "滨江新城体育中心",
    ];
    let mut network = Network::default();
    let mut points = Vec::new();
    for (line, &y) in heights.iter().enumerate() {
        let mut stops = Vec::new();
        for column in 0..9 {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            let name = names[(seed >> 16) as usize % names.len()];
            let id = format!("S{line}-{column}");
            let x = spacing * column as f64;
            let y = match column {
                0 => y - spacing / 2.,
                8 => y + spacing / 2.,
                _ => y,
            };
            points.push([x, y]);
            stops.push(id.clone());
            network.stations.push(Station { id, name: name.into(), lon: x / 100., lat: -y / 100., ..Station::default() });
        }
        network.lines.push(Line { id: format!("L{line}"), paths: vec![stops], ..Line::default() });
    }
    let graph = graph::build(&network).unwrap();
    let at: Vec<_> = graph.nodes.iter().map(|n| points[n.station.unwrap()]).collect();
    let paths = graph
        .edges
        .iter()
        .map(|edge| {
            let [a, b] = edge.ends.map(|n| at[n]);
            if a[1] == b[1] {
                vec![a, b]
            } else {
                vec![a, [(a[0] + b[0]) / 2., b[1]], b]
            }
        })
        .collect();
    let routed = Routed { at, paths };
    let order = order::bundle(&graph, &routed);
    let labels = label::place(&network, &graph, &routed, &order, options);
    (network, routed, labels)
}

#[test]
fn placed_names_clear_bends_and_parallel_tracks() {
    let options = Options { text_size: 0.32, label_scales: vec![1.125], ..Options::default() };
    let (mut horizontal, mut diagonal, mut wrapped) = (false, false, false);
    for seed in [7, 121, 2025] {
        for (case, spacing, heights) in [("sparse", 10., &[0.][..]), ("bends", 1., &[0.]), ("corridor", 1.6, &[-1.2, 0., 1.2])] {
            let (network, routed, labels) = sample(seed, spacing, heights, &options);
            let context = format!("{case}, seed {seed}");
            assert!(!labels.is_empty(), "{context}");
            assert_eq!(crossing(&labels, &routed.paths, options.text_size), None, "{context}");

            let mut remaining: BTreeMap<_, _> = network.stations.iter().map(|s| (&s.id, &s.name)).collect();
            for label in &labels {
                let id = &label.station;
                let name = remaining.remove(id).unwrap_or_else(|| panic!("{context}: duplicate or unknown {id}"));
                // In this corpus English breaks consume a single space;
                // Chinese suffixes are written without a separator.
                let separator = if name.is_ascii() { " " } else { "" };
                assert_eq!(label.text.join(separator), *name, "{context}: {id}");
                horizontal |= label.angle == 0.;
                diagonal |= label.angle.abs() == 45.;
                wrapped |= label.text.len() > 1;
            }
            if case == "sparse" {
                assert!(remaining.is_empty(), "{context}: missing {remaining:?}");
            }
        }
    }
    assert!(horizontal, "no horizontal labels");
    assert!(diagonal, "no diagonal labels");
    assert!(wrapped, "no wrapped labels");
}
