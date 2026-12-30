use auto_metro_map::{lay_out_detailed, svg, Cut, Layout, Network, Options};
use serde_json::json;

fn network() -> Network {
    serde_json::from_value(json!({
        "name": "Port",
        "stations": [
            {"id":"gate",  "name":"Gate", "lon":0.023,  "lat":0.002},
            {"id":"west",  "name":"West", "lon":0.,     "lat":0.004},
            {"id":"pier",  "name":"Pier", "lon":0.02,   "lat":0.},
            {"id":"hub-b", "name":"Hub",  "lon":0.0201, "lat":0.004},
            {"id":"park",  "name":"Park", "lon":0.01,   "lat":0.},
            {"id":"east",  "name":"East", "lon":0.033,  "lat":0.002},
            {"id":"mid",   "name":"Mid",  "lon":0.01,   "lat":0.004},
            {"id":"hub-a", "name":"Hub",  "lon":0.02,   "lat":0.004},
            {"id":"quay",  "name":"Quay", "lon":0.,     "lat":0.}
        ],
        "lines": [
            {"id":"B", "name":"B", "color":"#bb4400", "paths":[["quay","park","pier"]]},
            {"id":"C", "name":"C", "color":"#229966", "paths":[["gate","east"]]},
            {"id":"A", "name":"A", "color":"#0077aa", "paths":[["west","mid","hub-a"],["hub-b","mid","west"]]}
        ],
        "links": [["west","quay"], ["hub-a","pier"], ["gate","hub-b"], ["pier","gate"]]
    }))
    .unwrap()
}

type Walk = [&'static str; 2];

const WEST: Walk = ["west", "quay"];
const TRIANGLE: [Walk; 3] = [["hub-b", "pier"], ["hub-b", "gate"], ["pier", "gate"]];
const ALL: [Walk; 4] = [WEST, TRIANGLE[0], TRIANGLE[1], TRIANGLE[2]];

fn requests() -> Vec<[String; 2]> {
    // Only the other platform is named for the walk to Gate.
    [
        ["gate", "pier"],
        ["pier", "gate"],
        ["gate", "pier"],
        ["hub-a", "gate"],
        ["pier", "hub-b"],
        ["hub-a", "pier"],
        ["hub-b", "hub-a"],
        ["gate", "gate"],
        ["missing", "quay"],
        ["west", "missing"],
        ["west", "mid"],
    ]
    .map(|ids| ids.map(str::to_owned))
    .to_vec()
}

fn station(net: &Network, layout: &Layout, id: &str) -> Option<usize> {
    let input = net.stations.iter().position(|s| s.id == id).unwrap();
    layout.station_of[input]
}

fn check_walks(net: &Network, layout: &Layout, expected: &[Walk]) {
    let map = &layout.map;
    assert_eq!(layout.station_of.len(), net.stations.len());
    assert_eq!(station(net, layout, "hub-a"), station(net, layout, "hub-b"));
    let mut pairs = Vec::new();
    for walk in expected {
        let mut pair = walk.map(|id| {
            let i = station(net, layout, id).unwrap();
            assert_eq!(map.stations[i].id, id);
            i
        });
        pair.sort_unstable();
        assert!(map.links.contains(&pair) || map.links.contains(&[pair[1], pair[0]]));
        pairs.push(pair);
    }
    pairs.sort_unstable();
    assert_eq!(map.protected_walks, pairs);
    assert!(map.paper_omissions.as_ref().is_none_or(|omissions| omissions.walks.is_empty()));
}

fn painted_walks(layout: &Layout) -> usize {
    let svg = svg::render(&layout.map, &Default::default());
    // Count subpaths on the first stroke only. The outline repeats the path.
    let (_, walks) = svg.split_once(r#"id="walks""#).unwrap();
    let (walks, _) = walks.split_once("</g>").unwrap();
    let (_, path) = walks.split_once(r#" d=""#).unwrap();
    path.split('"').next().unwrap().matches('M').count()
}

fn shuffle<T>(items: &mut [T], seed: &mut u32) {
    for i in (1..items.len()).rev() {
        *seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
        items.swap(i, (*seed >> 16) as usize % (i + 1));
    }
}

#[test]
fn paper_keeps_the_full_triangle_and_the_visible_western_walk() {
    let net = network();
    let options = Options { target_aspect_ratio: Some(0.72), ..Options::default() };
    let automatic = lay_out_detailed(&net, &options).unwrap();
    // Without requests only the two shorter sides of the triangle are painted.
    check_walks(&net, &automatic, &[WEST, TRIANGLE[0], TRIANGLE[1]]);
    assert_eq!(painted_walks(&automatic), ALL.len() - 1);

    let options = Options { important_links: requests(), ..options };
    let layout = lay_out_detailed(&net, &options).unwrap();
    check_walks(&net, &layout, &ALL);
    assert_eq!(painted_walks(&layout), ALL.len());
}

#[test]
fn protected_pairs_survive_input_permutations() {
    let net = network();
    for target_aspect_ratio in [None, Some(0.72), Some(1.78)] {
        let opts = Options { target_aspect_ratio, important_links: requests(), ..Options::default() };
        let expected: &[Walk] = if target_aspect_ratio.is_some() { &ALL } else { &TRIANGLE };
        let base = lay_out_detailed(&net, &opts).unwrap();
        check_walks(&net, &base, expected);
        assert_eq!(painted_walks(&base), ALL.len());
        let bytes = serde_json::to_vec(&base.map).unwrap();
        let drawing = svg::render(&base.map, &Default::default());
        for initial_seed in [12, 37, 91] {
            let mut seed = initial_seed;
            let mut input = net.clone();
            let mut permuted = opts.clone();
            shuffle(&mut input.stations, &mut seed);
            shuffle(&mut input.lines, &mut seed);
            for line in &mut input.lines {
                shuffle(&mut line.paths, &mut seed);
            }
            shuffle(&mut input.links, &mut seed);
            shuffle(&mut permuted.important_links, &mut seed);
            for pair in input.links.iter_mut().chain(&mut permuted.important_links) {
                pair.reverse();
            }
            let result = lay_out_detailed(&input, &permuted).unwrap();
            check_walks(&input, &result, expected);
            assert_eq!(result.map.aspect.map(|fit| fit.target), target_aspect_ratio);
            assert!(serde_json::to_vec(&result.map).unwrap() == bytes, "map for {target_aspect_ratio:?}, seed {initial_seed}");
            assert!(
                svg::render(&result.map, &Default::default()) == drawing,
                "SVG for {target_aspect_ratio:?}, seed {initial_seed}"
            );
        }
    }
}

#[test]
fn cutting_a_requested_endpoint_removes_the_walk_and_reindexes_the_rest() {
    let net = network();
    let mut options = Options { important_links: requests(), ..Options::default() };
    options.important_links.push(WEST.map(str::to_owned));
    let whole = lay_out_detailed(&net, &options).unwrap();
    check_walks(&net, &whole, &ALL);
    options.cuts.push(Cut { line: "A".into(), station: "mid".into(), toward: "west".into() });
    for target in [None, Some(0.72)] {
        options.target_aspect_ratio = target;
        let cut = lay_out_detailed(&net, &options).unwrap();
        assert_eq!(station(&net, &cut, "west"), None);
        assert!(station(&net, &cut, "quay").is_some());
        assert_ne!(station(&net, &cut, "quay"), station(&net, &whole, "quay"));
        assert_eq!(cut.map.links.len(), TRIANGLE.len());
        check_walks(&net, &cut, &TRIANGLE);
        assert_eq!(painted_walks(&cut), TRIANGLE.len());
    }
}
