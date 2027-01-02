use auto_metro_map::{lay_out_detailed, svg, Error, LayoutError, Network, Options};

fn check_aspect(network: &Network, target: f64) -> f64 {
    let options = Options { target_aspect_ratio: Some(target), ..Options::default() };
    let base = lay_out_detailed(network, &Options::default()).unwrap();
    let layout = lay_out_detailed(network, &options).unwrap();
    let fit = layout.map.aspect.unwrap();
    let drawing = svg::render(&layout.map, &svg::Theme::default());
    let view = drawing.split('"').nth(3).unwrap();
    let mut size = view.split_ascii_whitespace().skip(2).map(|n| n.parse::<f64>().unwrap());
    let actual = size.next().unwrap() / size.next().unwrap();

    assert_eq!(fit.target, target);
    assert!((fit.actual - actual).abs() < 1e-12);
    assert!((fit.relative_error - (actual / target - 1.)).abs() < 1e-12);
    assert_eq!(layout.report.hard_violations, 0);
    assert_eq!(layout.report.labelled, layout.report.stations);
    assert!(layout.report.bends * 10 <= base.report.bends * 11);
    assert!(layout.report.ring_error <= base.report.ring_error + 1e-7);

    fit.relative_error.abs()
}

#[test]
fn poster_and_landscape_fit_the_painted_drawing() {
    let network: Network = serde_json::from_str(include_str!("../../../examples/vienna.json")).unwrap();
    for target in [0.62, 1.78] {
        let error = check_aspect(&network, target);
        assert!(error <= 0.03, "{target} relative error {error:.4}");
    }
}

#[test]
fn rigid_network_reports_the_shortfall() {
    let network: Network = serde_json::from_value(serde_json::json!({
        "name": "Coast", "stations": [
            {"id":"a", "name":"A", "lon":0., "lat":0.},
            {"id":"b", "name":"B", "lon":0.02, "lat":0.}
        ],
        "lines": [{"id":"1", "name":"1", "color":"#0077aa", "paths":[["a","b"]]}]
    }))
    .unwrap();
    assert!(check_aspect(&network, 0.07) > 0.03);
    for target in [f64::MIN_POSITIVE, f64::MAX] {
        let options = Options { target_aspect_ratio: Some(target), ..Options::default() };
        let fit = lay_out_detailed(&network, &options).unwrap().map.aspect.unwrap();
        assert!(fit.actual.is_finite() && fit.relative_error.is_finite());
    }
    for target in [0., -1., f64::NAN, f64::INFINITY] {
        let options = Options { target_aspect_ratio: Some(target), ..Options::default() };
        assert!(matches!(lay_out_detailed(&network, &options), Err(LayoutError::Input(Error::InvalidAspectRatio))));
    }
}

#[test]
fn a_long_route_can_turn_without_skewing_tracks_or_text() {
    let network: Network = serde_json::from_value(serde_json::json!({
        "name": "Coast", "stations": (0..12).map(|i| serde_json::json!({
            "id":i.to_string(), "name":format!("Station {i}"), "lon": i as f64 * 0.01, "lat":0.
        })).collect::<Vec<_>>(),
        "lines": [{"id":"1", "name":"Coast", "color":"#0077aa", "paths":[(0..12).map(|i| i.to_string()).collect::<Vec<_>>()]}]
    }))
    .unwrap();
    let result = lay_out_detailed(&network, &Options { target_aspect_ratio: Some(0.62), ..Default::default() }).unwrap();
    assert!(result.map.aspect.unwrap().actual < 1.);
    assert_eq!(result.report.hard_violations, 0);
    assert_eq!(result.report.labelled, 12);
    assert!(result.map.labels.iter().all(|label| label.angle == 0.));
    assert!(result.map.tracks.iter().all(|track| track.points.array_windows().all(|&[a, b]| (a[0] - b[0]).abs() < 1e-8)));
}

// Shortening the terminal rows of U3 and U4 makes room for larger type, but
// their stops then stand too close together for level names.
#[test]
fn larger_type_does_not_tip_a_row_of_names() {
    let network: Network = serde_json::from_str(include_str!("../../../examples/vienna.json")).unwrap();
    let map = lay_out_detailed(&network, &Options::default()).unwrap().map;
    let slanted: Vec<_> = map.labels.iter().filter(|l| l.angle != 0.).map(|l| l.text.join(" ")).collect();
    assert!(slanted.len() * 20 <= map.labels.len(), "{slanted:?}");
}
