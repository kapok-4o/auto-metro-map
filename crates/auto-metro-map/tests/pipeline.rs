use auto_metro_map::{lay_out, svg, Error, Network, Options};

fn tiny() -> Network {
    serde_json::from_str(include_str!("../../../examples/tiny.json")).unwrap()
}

#[test]
fn every_station_and_hop_is_on_the_map() {
    let map = lay_out(&tiny(), &Options::default()).unwrap();
    assert_eq!(map.stations.len(), 8);
    // Market to Harbour and Market to Mill Lane are shared by two lines each.
    assert_eq!(map.tracks.len(), 8);
    assert_eq!(map.tracks.iter().map(|t| t.lines.len()).sum::<usize>(), 10);
}

#[test]
fn an_unknown_station_is_an_error() {
    let mut network = tiny();
    network.lines[0].paths[0].push("nowhere".into());
    let error = lay_out(&network, &Options::default()).unwrap_err();
    assert_eq!(error, Error::UnknownStation { line: "1".into(), station: "nowhere".into() });
}

#[test]
fn names_are_escaped_in_svg() {
    let mut network = tiny();
    network.stations[0].name = "Fish & <Chips>".into();
    let map = lay_out(&network, &Options::default()).unwrap();
    assert!(svg::render(&map, &svg::Theme::default()).contains("Fish &amp; &lt;Chips&gt;"));
}

#[test]
fn the_same_input_gives_the_same_map() {
    let draw = || svg::render(&lay_out(&tiny(), &Options::default()).unwrap(), &svg::Theme::default());
    assert_eq!(draw(), draw());
}
