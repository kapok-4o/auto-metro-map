use crate::{
    graph::{Coordinates, Graph},
    label, math,
    model::{Cut, Error, Network, Point},
};
use std::collections::{BTreeMap, BTreeSet};

pub(crate) const TEXT_SCALE: f64 = 0.85;
pub(crate) const SHAFT_RADIUS: f64 = 0.055;
pub(crate) const HEAD_LENGTH: f64 = 0.27;
pub(crate) const HEAD_HALF_WIDTH: f64 = 0.14;

#[derive(Clone)]
pub(crate) struct Request {
    pub node: usize,
    pub line: usize,
    pub toward: String,
    pub text: String,
    pub dir: Point,
}

pub(crate) struct Tail<'a> {
    cut: &'a Cut,
    line: usize,
    text: String,
    dir: Point,
}

fn station(net: &Network, id: &str) -> Option<usize> {
    net.stations.binary_search_by(|s| s.id.as_str().cmp(id)).ok()
}

pub(crate) fn trim<'a>(
    net: &mut Network,
    cuts: &'a [Cut],
    language: &str,
    coordinates: Coordinates,
) -> Result<Vec<Tail<'a>>, Error> {
    if cuts.is_empty() {
        return Ok(Vec::new());
    }
    if let Some(id) = net
        .stations
        .array_windows()
        .find(|[a, b]| a.id == b.id)
        .map(|[a, _]| &a.id)
        .or_else(|| net.lines.array_windows().find(|[a, b]| a.id == b.id).map(|[a, _]| &a.id))
    {
        return Err(Error::DuplicateId(id.clone()));
    }
    let mut by_line = BTreeMap::<_, BTreeSet<_>>::new();
    for cut in cuts {
        let line = net.lines.binary_search_by(|l| l.id.cmp(&cut.line)).map_err(|_| Error::InvalidCut(cut.clone()))?;
        by_line.entry(line).or_default().insert(cut);
    }
    // Validate the hidden calls too. Trimming cannot make an unknown
    // station or an invalid coordinate in the source network disappear.
    let mut originally_served = BTreeSet::new();
    for line in &net.lines {
        for id in line.paths.iter().flatten() {
            originally_served.insert(id.clone());
            let i = station(net, id).ok_or_else(|| Error::UnknownStation { line: line.id.clone(), station: id.clone() })?;
            let s = &net.stations[i];
            if !s.lon.is_finite() || !(-90.0..=90.0).contains(&s.lat) {
                return Err(Error::NoLayout);
            }
        }
    }
    let mut tails = Vec::new();
    for (line, cuts) in by_line {
        let mut applied = BTreeMap::<&Cut, String>::new();
        for path in &mut net.lines[line].paths {
            path.dedup();
            let [first, .., last] = path.as_slice() else { continue };
            if first == last {
                continue;
            }
            let mut low = (0, None);
            let mut high = (path.len() - 1, None);
            for &cut in &cuts {
                if cut.station == cut.toward {
                    return Err(Error::InvalidCut(cut.clone()));
                }
                if first == &cut.toward {
                    if let Some(i) = path.iter().position(|s| s == &cut.station).filter(|&i| i > low.0) {
                        low = (i, Some(cut));
                    }
                } else if last == &cut.toward {
                    if let Some(i) = path.iter().rposition(|s| s == &cut.station).filter(|&i| i < high.0) {
                        high = (i, Some(cut));
                    }
                }
            }
            if low.0 > high.0 {
                return Err(Error::InvalidCut(low.1.or(high.1).ok_or(Error::NoLayout)?.clone()));
            }
            for (cut, next) in [(low.1, low.0.saturating_sub(1)), (high.1, high.0 + 1)] {
                if let Some(cut) = cut {
                    let id = &path[next];
                    applied
                        .entry(cut)
                        .and_modify(|old| {
                            if id < old {
                                old.clone_from(id);
                            }
                        })
                        .or_insert_with(|| id.clone());
                }
            }
            if low.1.is_some() || high.1.is_some() {
                *path = path[low.0..=high.0].to_vec();
            }
        }
        for cut in cuts {
            let invalid = || Error::InvalidCut(cut.clone());
            let next = applied.get(cut).and_then(|id| station(net, id)).ok_or_else(invalid)?;
            let origin = &net.stations[station(net, &cut.station).ok_or_else(invalid)?];
            let terminus = &net.stations[station(net, &cut.toward).ok_or_else(invalid)?];
            let [lon, lat] = coordinates.station(origin);
            let [next_lon, next_lat] = coordinates.station(&net.stations[next]);
            let lon = (next_lon - lon + 540.).rem_euclid(360.) - 180.;
            let dir = [lon * math::cos(lat.to_radians()), lat - next_lat];
            let name = label::name(terminus, language).trim();
            let text = format!("往 {}", if name.is_empty() { &terminus.id } else { name });
            tails.push(Tail { cut, line, text, dir });
        }
    }
    let visible: BTreeSet<_> = net.lines.iter().flat_map(|l| l.paths.iter().flatten()).collect();
    let removed = |id: &String| originally_served.contains(id) && !visible.contains(id);
    net.stations.retain(|s| !removed(&s.id));
    net.links.retain(|link| link.iter().all(|id| !removed(id)));
    Ok(tails)
}

pub(crate) fn requests(net: &Network, graph: &Graph, tails: Vec<Tail<'_>>) -> Result<Vec<Request>, Error> {
    let mut requests = BTreeMap::new();
    for tail in tails {
        let cut = tail.cut;
        let node = station(net, &cut.station).and_then(|i| graph.node_of[i]).ok_or_else(|| Error::InvalidCut(cut.clone()))?;
        requests.entry((node, tail.line, cut.toward.as_str())).or_insert_with(|| Request {
            node,
            line: tail.line,
            toward: cut.toward.clone(),
            text: tail.text,
            dir: tail.dir,
        });
    }
    Ok(requests.into_values().collect())
}

// The tip can point into blank space. The tail identifies its owner.
pub(crate) fn owns_tail(owner: Point, tail: Point, mut neighbours: impl Iterator<Item = Point>) -> bool {
    let distance = |[x, y]: Point| math::hypot(x - tail[0], y - tail[1]);
    let own = distance(owner);
    own.is_finite() && neighbours.all(|p| distance(p) >= own + 0.025)
}

pub(crate) fn head([a, b]: [Point; 2]) -> Option<[Point; 3]> {
    let [x, y] = [b[0] - a[0], b[1] - a[1]];
    let length = math::hypot(x, y);
    if length < 1e-8 || !length.is_finite() {
        return None;
    }
    let [x, y] = [x / length, y / length];
    let base = [b[0] - HEAD_LENGTH * x, b[1] - HEAD_LENGTH * y];
    Some([
        b,
        [base[0] - HEAD_HALF_WIDTH * y, base[1] + HEAD_HALF_WIDTH * x],
        [base[0] + HEAD_HALF_WIDTH * y, base[1] - HEAD_HALF_WIDTH * x],
    ])
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        graph, lay_out,
        model::{Line, Options, Station},
    };

    fn path(ids: &str) -> Vec<String> {
        ids.chars().map(|id| id.to_string()).collect()
    }

    fn network(paths: &[&str]) -> Network {
        let stations = ('a'..='g')
            .enumerate()
            .map(|(i, id)| Station {
                id: id.to_string(),
                name: id.to_ascii_uppercase().to_string(),
                lon: i as f64,
                ..Default::default()
            })
            .collect();
        let paths = paths.iter().map(|ids| path(ids)).collect();
        let line = Line { id: "M".into(), color: "#0077aa".into(), paths, ..Default::default() };
        Network { stations, lines: vec![line], ..Default::default() }
    }

    fn cut(station: &str, toward: &str) -> Cut {
        Cut { line: "M".into(), station: station.into(), toward: toward.into() }
    }

    fn trimmed<'a>(net: &mut Network, cuts: &'a [Cut]) -> Result<Vec<Tail<'a>>, Error> {
        let coordinates = Coordinates::new(net);
        trim(net, cuts, "", coordinates)
    }

    #[test]
    fn repeated_stops_are_matched_from_the_end_being_cut() {
        for (cuts, kept) in [
            (vec![cut("b", "a")], "bcdbecfg"),
            (vec![cut("c", "g")], "abcdbec"),
            (vec![cut("b", "a"), cut("c", "g")], "bcdbec"),
            (vec![cut("b", "a"), cut("b", "g")], "bcdb"),
        ] {
            let mut net = network(&["abcdbecfg"]);
            trimmed(&mut net, &cuts).unwrap();
            assert_eq!(net.lines[0].paths, [path(kept)], "{cuts:?}");
        }
    }

    #[test]
    fn cuts_meeting_at_one_stop_keep_both_requests() {
        let mut net = network(&["abcdefg"]);
        net.lines.insert(0, Line { id: "L".into(), paths: vec![path("ef")], ..Default::default() });
        net.links = vec![["c".into(), "d".into()], ["d".into(), "e".into()]];
        let cuts = [cut("d", "g"), cut("d", "a")];
        let tails = trimmed(&mut net, &cuts).unwrap();
        assert_eq!(net.lines[1].paths, [path("d")]);
        assert_eq!(net.links, [["d", "e"]]);

        let graph = graph::build(&net).unwrap();
        assert_eq!(graph.edges.len(), 1);
        let node = graph.node_of[station(&net, "d").unwrap()].unwrap();
        let arrows = requests(&net, &graph, tails).unwrap();
        let signs: Vec<_> = arrows.iter().map(|r| (r.node, r.line, r.toward.as_str(), r.text.as_str(), r.dir)).collect();
        assert_eq!(signs, [(node, 1, "a", "往 A", [-1., 0.]), (node, 1, "g", "往 G", [1., 0.])]);
    }

    #[test]
    fn crossing_cuts_are_invalid() {
        let mut net = network(&["abcdefg"]);
        let cuts = [cut("e", "a"), cut("c", "g")];
        assert!(matches!(trimmed(&mut net, &cuts), Err(Error::InvalidCut(c)) if cuts.contains(&c)));
    }

    #[test]
    fn a_cut_cannot_hide_an_unknown_station() {
        let mut net = network(&["abcdexg"]);
        let error = trimmed(&mut net, &[cut("d", "g")]).err();
        assert_eq!(error, Some(Error::UnknownStation { line: "M".into(), station: "x".into() }));
    }

    #[test]
    fn a_cut_cannot_hide_an_invalid_latitude() {
        let mut net = network(&["abcdefg"]);
        net.stations[1].lat = 91.;
        assert_eq!(trimmed(&mut net, &[cut("d", "a")]).err(), Some(Error::NoLayout));
    }

    #[test]
    fn reversing_and_repeating_cuts_does_not_duplicate_arrows() {
        let net = network(&["abcdefg", "gfedcba"]);
        let draw = |cuts| lay_out(&net, &Options { cuts, ..Default::default() }).unwrap();
        let once = draw(vec![cut("c", "a"), cut("e", "g")]);
        let repeated = draw(vec![cut("e", "g"), cut("c", "a"), cut("e", "g"), cut("c", "a")]);
        let arrows: Vec<_> = repeated.continuations.iter().map(|r| (r.station.as_str(), r.toward.as_str())).collect();
        assert_eq!(arrows, [("c", "a"), ("e", "g")]);
        assert_eq!(serde_json::to_vec(&once).unwrap(), serde_json::to_vec(&repeated).unwrap());
    }

    #[test]
    fn shared_cuts_use_the_smallest_adjacent_id_in_either_path_order() {
        let cuts = [cut("d", "a")];
        for paths in [["abcdefg", "abdcefg"], ["abdcefg", "abcdefg"]] {
            let mut net = network(&paths);
            net.stations[3].lat = 60.;
            net.stations[1].lat = 61.;
            // From d to b, two degrees west at 60 degrees north and one degree north.
            let [dx, dy] = trimmed(&mut net, &cuts).unwrap()[0].dir;
            assert!((dx + 1.).abs() < 1e-12);
            assert_eq!(dy, -1.);
        }
    }

    #[test]
    fn the_first_omitted_hop_wraps_at_the_date_line() {
        let mut net = network(&["abcdefg"]);
        let east = 179.9;
        net.stations[3].lon = east;
        net.stations[4].lon = -east;
        let dir = trimmed(&mut net, &[cut("d", "g")]).unwrap()[0].dir;
        assert_eq!(dir, [2. * (180. - east), 0.]);
    }
}
