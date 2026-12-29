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
