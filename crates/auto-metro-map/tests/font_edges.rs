use auto_metro_map::{
    grow::{add_line_with_report, NewLine, Stop},
    lay_out,
    model::{Line, Station},
    svg, Error, Map, Network, Options,
};

const TEXT_SIZE: f64 = 1. / 40.;

fn options(label_scales: Vec<f64>) -> Options {
    assert_eq!(TEXT_SIZE * svg::Theme::default().scale, 1.);
    Options { text_size: TEXT_SIZE, label_scales, ..Options::default() }
}

fn two_stops() -> Network {
    Network {
        stations: vec![
            Station { id: "a".into(), name: "West".into(), ..Default::default() },
            Station { id: "b".into(), name: "East".into(), lon: 0.01, ..Default::default() },
        ],
        lines: vec![Line {
            id: "A".into(),
            color: "#006699".into(),
            paths: vec![vec!["a".into(), "b".into()]],
            ..Default::default()
        }],
        ..Default::default()
    }
}

fn branch() -> NewLine {
    NewLine {
        id: "B".into(),
        name: "Branch".into(),
        short: "B".into(),
        color: "#cc6600".into(),
        stops: vec![Stop::Existing("b".into()), Stop::New { id: "c".into(), name: "North".into() }],
    }
}

fn layout_and_add(scales: Vec<f64>) -> (Map, Map) {
    let options = options(scales);
    let map = lay_out(&two_stops(), &options).unwrap();
    let addition = add_line_with_report(&map, &branch(), &options).unwrap();
    (map, addition.map)
}

fn assert_label_sizes(map: &Map, count: usize, pixels: &str) {
    fn font_size(element: &str) -> Option<&str> {
        let tag = element.split_once('>')?.0;
        Some(tag.split_once(r#"font-size=""#)?.1.split_once('"')?.0)
    }

    let image = svg::render(map, &svg::Theme { text_size: TEXT_SIZE, ..Default::default() });
    let base = font_size(&image).unwrap();
    assert_eq!(base, "1");
    let labels = image.split_once(r#"id="labels""#).unwrap().1.split_once("</g>").unwrap().0;
    let sizes: Vec<_> = labels.split("<text ").skip(1).map(|text| font_size(text).unwrap_or(base)).collect();
    assert_eq!(sizes, vec![pixels; count]);
}

#[test]
fn both_pixel_limits_are_inclusive() {
    // Even after adding the branch, no station needs the three-line tier.
    let (map, grown) = layout_and_add(vec![1., 2., 256.]);
    assert_label_sizes(&map, 2, "1");
    assert_label_sizes(&grown, 3, "1");
}

#[test]
fn equal_tiers_render_at_the_same_size() {
    let (map, grown) = layout_and_add(vec![2., 2., 256.]);
    assert_label_sizes(&map, 2, "2");
    assert_label_sizes(&grown, 3, "2");
}

#[test]
fn adjacent_values_inside_the_limits_are_valid() {
    layout_and_add(vec![1_f64.next_up(), 2., 256_f64.next_down()]);
}

#[test]
fn both_entry_points_reject_out_of_range_sizes_even_in_unused_tiers() {
    let net = two_stops();
    let map = lay_out(&net, &options(vec![1.])).unwrap();
    let line = branch();
    for scales in [vec![1_f64.next_down()], vec![256_f64.next_up()], vec![1., 2., 256_f64.next_up()], vec![1., f64::NAN, 256.]] {
        let options = options(scales);
        assert_eq!(lay_out(&net, &options).unwrap_err(), Error::InvalidLabelScales, "layout: {:?}", options.label_scales);
        assert_eq!(
            add_line_with_report(&map, &line, &options).unwrap_err(),
            Error::InvalidLabelScales,
            "addition: {:?}",
            options.label_scales
        );
    }
}
