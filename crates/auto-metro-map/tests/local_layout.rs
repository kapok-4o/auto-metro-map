use auto_metro_map::{lay_out_detailed, Layout, Network, Options};

fn layout(data: &str) -> Layout {
    let net: Network = serde_json::from_str(data).unwrap();
    let result = lay_out_detailed(&net, &Options::default()).unwrap();
    assert_eq!(result.report.hard_violations, 0);
    assert_eq!(result.report.labelled, result.report.stations);
    result
}

#[test]
fn contraction_keeps_the_two_steps_of_a_right_angle() {
    let drawn = layout(include_str!("data/lost_right_angle.json"));
    assert_eq!(drawn.report.bends, 2);
    let at = |n: usize| drawn.map.stations[drawn.station_of[n].unwrap()].at;
    assert!((at(0)[1] - at(1)[1]).abs() < 1e-6);
    assert!((at(2)[0] - at(3)[0]).abs() < 1e-6);
}

#[test]
fn a_transfer_interval_can_rotate_with_its_approaches() {
    let drawn = layout(include_str!("data/transfer_rotation.json"));
    assert!(drawn.report.direction_error < 8.);
    assert_eq!(drawn.report.bends, 0);
}

#[test]
fn shared_trunk_distributes_turns_between_services() {
    let drawn = layout(include_str!("data/shared_trunk_turns.json"));
    let at = |id: &str| drawn.map.stations.iter().find(|s| s.id == id).unwrap().at;
    let straight = |a, b, c| {
        let [p, q, r] = [a, b, c].map(at);
        ((p[0] - q[0]) * (r[1] - q[1]) - (p[1] - q[1]) * (r[0] - q[0])).abs() < 1e-6
    };
    for (a, b) in [("s40", "s41"), ("s24", "s26")] {
        assert!(straight(a, "s25", "s9") || straight("s25", "s9", b));
    }
}

#[test]
fn compact_uniform_intervals_even_when_the_spacing_ratio_is_perfect() {
    let drawn = layout(include_str!("data/uniform_spacing.json"));
    // Enlarging the names alone fills about 3% even on the uncompressed page.
    assert!(drawn.report.label_fill >= 0.04);
    assert!(drawn.report.spacing_worst <= 1.01);
}

#[test]
fn a_free_end_can_share_space_without_moving_a_walking_transfer() {
    let drawn = layout(include_str!("data/walking_transfer_spacing.json"));
    let at = |id: &str| drawn.map.stations.iter().find(|s| s.id == id).unwrap().at;
    let gap = |id| {
        let [x, y] = at(id);
        let [a, b] = at("s71");
        auto_metro_map::math::hypot(x - a, y - b)
    };
    assert!((gap("s53") / gap("s102") - 1.).abs() < 0.005);
    assert_eq!(drawn.map.links.len(), 2);
}

#[test]
fn a_short_terminal_next_to_a_fixed_long_span_gets_some_room() {
    let drawn = layout(include_str!("data/short_terminal.json"));
    assert!(drawn.report.spacing_worst <= 1.5);
    assert_eq!(drawn.report.bends, 0);
}
