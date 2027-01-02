//! Lines become a graph: nodes are stations and crossings, edges are track.

use crate::{
    math,
    model::{Error, Line, Network, Point, Station},
};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Debug, Default)]
pub struct Graph {
    pub nodes: Vec<Node>,
    pub edges: Vec<Edge>,
    /// Walking transfers between distinct nodes, in canonical order.
    pub links: Vec<[usize; 2]>,
    /// Chains of markers for a single stop, populated during layout.
    pub station_groups: Vec<Vec<usize>>,
    /// Node for each entry in [`Network::stations`]. Merged platforms share a
    /// node. Stations with no scheduled stops have no node.
    pub node_of: Vec<Option<usize>>,
}

impl Graph {
    // Pair searches and repeated label/track scans are quadratic. Bound
    // the extra work on a full layout, including its spacing retries.
    pub(crate) fn local_refinements(&self) -> bool {
        self.node_of.len() <= 80
    }

    /// Collapse only platforms that this graph actually merged. Keep
    /// unused stations and unknown calls visible to the independent checks.
    pub(crate) fn physical_stops(&self, network: &Network) -> Option<(Network, Graph)> {
        let mut aliases = BTreeMap::new();
        for (i, station) in network.stations.iter().enumerate() {
            let Some(v) = self.node_of.get(i).copied().flatten() else { continue };
            let representative = self.nodes.get(v)?.station?;
            if representative != i {
                aliases.insert(&station.id, &network.stations.get(representative)?.id);
            }
        }
        if aliases.is_empty() {
            return None;
        }

        let mut net = network.clone();
        let mut graph = self.clone();
        net.stations.retain(|station| !aliases.contains_key(&station.id));
        let mut ids = BTreeMap::new();
        for (i, s) in net.stations.iter().enumerate() {
            ids.insert(&s.id, i);
        }
        graph.node_of = vec![None; net.stations.len()];
        for (v, node) in graph.nodes.iter_mut().enumerate() {
            if let Some(index) = &mut node.station {
                *index = *ids.get(&network.stations.get(*index)?.id)?;
                graph.node_of[*index].get_or_insert(v);
            }
        }
        let replace = |id: &mut String| {
            if let Some(&canonical) = aliases.get(id) {
                id.clone_from(canonical);
            }
        };
        for path in net.lines.iter_mut().flat_map(|l| &mut l.paths) {
            path.iter_mut().for_each(replace);
            path.dedup();
        }
        net.links.iter_mut().flatten().for_each(replace);
        net.links.retain(|[a, b]| a != b);
        Some((net, graph))
    }

    /// Given an incoming edge at a stationless crossing, returns the index of
    /// the outgoing edge that continues the same line most nearly straight.
    ///
    /// Use this to follow a branch through a crossing, including crossings of
    /// two branches of the same line. Directions come from the original metre
    /// coordinates in [`Node::at`], independent of the routed positions.
    /// Equal angles are resolved by the lower edge index.
    /// Returns `None` at stations, for an invalid arrival or if no exit has a direction.
    pub fn straight_on(&self, node: usize, edge: usize, line: usize) -> Option<usize> {
        let crossing = self.nodes.get(node)?;
        if crossing.station.is_some() {
            return None;
        }
        let outward = |track: &Edge| {
            let [a, b] = track.ends;
            let other = if a == node {
                b
            } else if b == node {
                a
            } else {
                return None;
            };
            if !track.lines.contains(&line) {
                return None;
            }
            let [x, y] = delta(self.nodes.get(other)?.at, crossing.at);
            let norm = math::hypot(x, y);
            (norm > 0.0 && norm.is_finite()).then_some([x / norm, y / norm])
        };
        let [x, y] = outward(self.edges.get(edge)?)?;
        // Both unit vectors point outwards, so opposite rays give the smallest dot product.
        self.edges
            .iter()
            .enumerate()
            .filter(|(i, _)| *i != edge)
            .filter_map(|(i, track)| {
                let [u, v] = outward(track)?;
                Some((i, x * u + y * v))
            })
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .map(|(i, _)| i)
    }
}

#[derive(Clone, Debug, Default)]
pub struct Node {
    /// Index into [`Network::stations`]. The first stop represents merged platforms.
    /// `None` where lines cross without a station.
    pub station: Option<usize>,
    /// True position in metres, x to the east and y to the south.
    pub at: Point,
    /// Lines that stop here, as indices into [`Network::lines`].
    pub lines: Vec<usize>,
}

#[derive(Clone, Debug, Default)]
pub struct Edge {
    pub ends: [usize; 2],
    /// Lines that run here, as indices into [`Network::lines`].
    pub lines: Vec<usize>,
}

// Allow for separate platform coordinates, but not a walk to another stop.
const PLATFORM_RADIUS: f64 = 50.0;

// A track is undirected. Two paths of one service can use it in opposite directions.
type Tracks = BTreeMap<[usize; 2], BTreeSet<usize>>;
type LinePaths = Vec<Vec<usize>>;
type Alternatives = BTreeMap<[usize; 2], BTreeSet<Vec<usize>>>;

fn pair(a: usize, b: usize) -> [usize; 2] {
    [a.min(b), a.max(b)]
}

fn edges(tracks: Tracks) -> Vec<Edge> {
    tracks.into_iter().map(|(ends, lines)| Edge { ends, lines: lines.into_iter().collect() }).collect()
}

fn delta(a: Point, b: Point) -> Point {
    [a[0] - b[0], a[1] - b[1]]
}

fn length([x, y]: Point) -> f64 {
    math::hypot(x, y)
}

fn cross(a: Point, b: Point) -> f64 {
    a[0] * b[1] - a[1] * b[0]
}

/// Builds the tracks used by the network. Single-stop services keep their
/// stations if any service supplies a track. An entirely edgeless network
/// returns [`Error::Empty`].
pub fn build(network: &Network) -> Result<Graph, Error> {
    build_with(network, Coordinates::new(network))
}

pub(crate) fn build_with(network: &Network, coordinates: Coordinates) -> Result<Graph, Error> {
    let services = services(network, coordinates)?;
    let mut graph = graph_from_services(&services, services.nodes.clone());
    // A direct hop that follows local tracks must not leave crossings on its old chord.
    let tracks = graph.edges.clone();
    let crossings = split_crossings(&mut graph)?;
    if !crossings.is_empty() {
        uncross_false_crossings(&services, &mut graph, tracks, crossings);
    }
    Ok(graph)
}

#[derive(Clone, Copy)]
pub(crate) struct Coordinates {
    cells: f64,
    phase: f64,
}

impl Coordinates {
    pub(crate) fn new(net: &Network) -> Self {
        const FINE: f64 = 400_000.;
        const SURVEY_NOISE: f64 = 1e-7;
        // Keep the fine grid for data rounded to whole microdegrees.
        // When finer readings are close to a cell boundary, use a
        // staggered sub-metre grid for the entire projection.
        let near_boundary = |degrees: f64| {
            let microdegrees = degrees * 1e6;
            let fine = degrees * FINE;
            (microdegrees - microdegrees.round()).abs() > 2. * SURVEY_NOISE * 1e6
                && (fine.rem_euclid(1.) - 0.5).abs() < 2. * SURVEY_NOISE * FINE
        };
        if net.stations.iter().any(|s| near_boundary(s.lon % 360.) || near_boundary(s.lat)) {
            Self { cells: 120_000., phase: 0.045 }
        } else {
            Self { cells: FINE, phase: 0. }
        }
    }

    pub(crate) fn station(self, s: &Station) -> Point {
        let snap = |degrees: f64| {
            let value = ((degrees * self.cells + self.phase).round() - self.phase) / self.cells;
            if value == 0. {
                0.
            } else {
                value
            }
        };
        [snap(s.lon % 360.), snap(s.lat)]
    }
}

// The first scheduled stop in line ID order is a stable local origin.
// Water uses this same node. Wrap the difference across the date line.
fn project([lon, lat]: Point, [origin_lon, origin_lat]: Point) -> Point {
    let mut lon = (lon - origin_lon) % 360.;
    if lon.abs() > 180.0 {
        lon -= lon.signum() * 360.0;
    }
    let x = lon * 111_320.0 * math::cos(origin_lat.to_radians());
    let y = (origin_lat - lat) * 110_574.0;
    [x, y]
}

fn ordinal(id: &str) -> (&str, Option<u64>) {
    let prefix = id.trim_end_matches(|c: char| c.is_ascii_digit());
    (prefix, id[prefix.len()..].parse().ok())
}

// Establish the full service before shorter branches. For equal service
// lengths, keep a run of consecutive station numbers in increasing order.
pub(crate) fn path_order(a: &[String], b: &[String]) -> std::cmp::Ordering {
    let first = |path: &[String]| path.first().and_then(|id| ordinal(id).1);
    let consecutive = |path: &[String]| {
        let [a, b, ..] = path else { return false };
        let (p, a) = ordinal(a);
        let (q, b) = ordinal(b);
        p == q && a.and_then(|n| n.checked_add(1)).is_some_and(|n| Some(n) == b)
    };
    b.len()
        .cmp(&a.len())
        .then_with(|| consecutive(b).cmp(&consecutive(a)))
        .then_with(|| first(a).cmp(&first(b)))
        .then_with(|| a.first().cmp(&b.first()))
        .then_with(|| a.cmp(b))
}

fn ordered_paths(line: &Line) -> Vec<&Vec<String>> {
    let mut ordered: Vec<_> = line.paths.iter().collect();
    ordered.sort_by(|a, b| path_order(a, b));
    if ordered.len() <= 2 {
        return ordered;
    }
    let series = ordered
        .iter()
        .flat_map(|p| p.iter())
        .map(|id| {
            let (prefix, number) = ordinal(id);
            number.map(|_| prefix)
        })
        .collect::<Option<BTreeSet<_>>>();
    if !series.is_some_and(|s| s.len() > 1) {
        return ordered;
    }

    // Through services across numbered inventories can have many
    // short turns. Establish the main path and an alternate terminus
    // from each departure before visiting the remaining patterns.
    let mut group = BTreeMap::new();
    for path in &ordered {
        group.entry(path.first()).or_insert_with(|| path.iter().filter_map(|id| ordinal(id).1).max());
    }
    ordered.sort_by_key(|p| (group.get(&p.first()).copied().flatten(), p.first()));
    let mut ends = BTreeSet::new();
    let mut deferred = Vec::new();
    let mut main = Vec::with_capacity(ordered.len());
    for paths in ordered.chunk_by(|a, b| a.first() == b.first()) {
        main.push(paths[0]);
        ends.insert(paths[0].last());
        let mut branches = paths[1..].to_vec();
        branches.sort_by(|a, b| {
            ends.contains(&a.last())
                .cmp(&ends.contains(&b.last()))
                .then_with(|| b.len().cmp(&a.len()))
                .then_with(|| b.last().cmp(&a.last()))
        });
        if let Some((path, others)) = branches.split_first() {
            main.push(*path);
            ends.insert(path.last());
            deferred.extend_from_slice(others);
        }
    }
    main.extend(deferred);
    main
}

pub(crate) fn link_order([a, b]: &[String; 2]) -> [&str; 2] {
    if a <= b {
        [a, b]
    } else {
        [b, a]
    }
}

#[derive(Clone)]
struct Services {
    nodes: Vec<Node>,
    links: Vec<[usize; 2]>,
    node_of: Vec<Option<usize>>,
    paths: Vec<LinePaths>,
    tracks: Tracks,
}

#[cfg(test)]
fn station_graph(network: &Network, coordinates: Coordinates) -> Result<Graph, Error> {
    let services = services(network, coordinates)?;
    Ok(graph_from_services(&services, services.nodes.clone()))
}

fn graph_from_services(services: &Services, nodes: Vec<Node>) -> Graph {
    let mut tracks = services.tracks.clone();
    for (line, line_paths) in services.paths.iter().enumerate() {
        follow_locals(&nodes, line_paths, line, &mut tracks);
    }
    share_tracks(&nodes, services.paths.clone(), &mut tracks);
    Graph {
        nodes,
        links: services.links.clone(),
        node_of: services.node_of.clone(),
        edges: edges(tracks),
        station_groups: Vec::new(),
    }
}

fn services(network: &Network, coordinates: Coordinates) -> Result<Services, Error> {
    let mut index = BTreeMap::new();
    for (i, s) in network.stations.iter().enumerate() {
        if index.insert(s.id.as_str(), i).is_some() {
            return Err(Error::DuplicateId(s.id.clone()));
        }
    }

    let mut nodes = Vec::<Node>::new();
    let mut origin = None;
    let mut node_of = vec![None; network.stations.len()];
    let mut by_name: BTreeMap<&str, Vec<usize>> = BTreeMap::new();
    // Traverse in ID order, retaining the caller's indices on the graph.
    let mut services = BTreeMap::new();
    // A suffix such as "3bis" belongs beside its parent. Use lexical
    // order for such families and natural numbers for plain route numbers.
    let numbered = !network
        .lines
        .iter()
        .any(|l| l.id.starts_with(|c: char| c.is_ascii_digit()) && !l.id.bytes().all(|b| b.is_ascii_digit()));
    for (i, line) in network.lines.iter().enumerate() {
        let number = if numbered { line.id.parse::<u64>().unwrap_or(u64::MAX) } else { 0 };
        let code = line.id.bytes().all(|b| b.is_ascii_uppercase());
        let key = (number, code, &line.id);
        if services.insert(key, i).is_some() {
            return Err(Error::DuplicateId(line.id.clone()));
        }
    }
    let mut paths = vec![Vec::new(); services.len()];
    let mut tracks = Tracks::new();
    for &l in services.values() {
        let line = &network.lines[l];
        let mut line_paths = Vec::new();
        for path in ordered_paths(line) {
            let mut stops = Vec::new();
            for id in path {
                let &s =
                    index.get(id.as_str()).ok_or_else(|| Error::UnknownStation { line: line.id.clone(), station: id.clone() })?;
                let station = &network.stations[s];
                if !station.lon.is_finite() || !(-90.0..=90.0).contains(&station.lat) {
                    return Err(Error::NoLayout);
                }
                let n = *node_of[s].get_or_insert_with(|| {
                    let at = coordinates.station(station);
                    let at = project(at, *origin.get_or_insert(at));
                    // Compare with the first platform, so a chain of close namesakes
                    // cannot pull a distant station into the same group.
                    let candidates = by_name.entry(&station.name).or_default();
                    if !station.name.trim().is_empty() {
                        if let Some(&n) = candidates.iter().find(|&&n| length(delta(at, nodes[n].at)) <= PLATFORM_RADIUS) {
                            return n;
                        }
                    }
                    let n = nodes.len();
                    nodes.push(Node { station: Some(s), at, lines: Vec::new() });
                    candidates.push(n);
                    n
                });
                let lines = &mut nodes[n].lines;
                if lines.last() != Some(&l) {
                    lines.push(l);
                }
                if stops.last() != Some(&n) {
                    stops.push(n);
                }
            }
            for hop in stops.windows(2) {
                tracks.entry(pair(hop[0], hop[1])).or_default().insert(l);
            }
            line_paths.push(stops);
        }
        paths[l] = line_paths;
    }
    for node in &mut nodes {
        node.lines.sort_unstable();
    }
    if tracks.is_empty() {
        return Err(Error::Empty);
    }

    let mut links = Vec::new();
    let node = |id: &str| node_of[*index.get(id)?];
    let mut ordered: Vec<_> = network.links.iter().map(link_order).collect();
    ordered.sort_unstable();
    for [from, to] in ordered {
        if let (Some(a), Some(b)) = (node(from), node(to)) {
            if a != b && !links.contains(&[a, b]) && !links.contains(&[b, a]) {
                links.push([a, b]);
            }
        }
    }
    Ok(Services { nodes, links, node_of, paths, tracks })
}

// An express hop needs a continuous stopping pattern of the same line.
// Neither switching at a fork nor going the long way round the very same
// ring supplies evidence of an express service.
fn local_options(paths: &[Vec<usize>]) -> Alternatives {
    let mut options = Alternatives::new();
    if paths.len() < 2 {
        return options;
    }
    let hops = |path: &[usize]| path.windows(2).map(|w| pair(w[0], w[1])).collect::<BTreeSet<_>>();
    let direct: BTreeSet<_> = paths.iter().flat_map(|path| hops(path)).collect();
    for path in paths.iter().filter(|p| p.len() >= 3) {
        let mut stops = path.clone();
        wrap_ring(&mut stops);
        for &ends in direct.difference(&hops(path)) {
            // Only consider consecutive visits to opposite ends. A later
            // visit could include a full lap after merging platforms.
            let mut previous = None;
            for (i, &stop) in stops.iter().enumerate() {
                if !ends.contains(&stop) {
                    continue;
                }
                let Some(start) = previous.replace(i) else { continue };
                if stops[start] == stop || start >= path.len() - 1 {
                    continue;
                }
                let mut route = stops[start..=i].to_vec();
                if stop == ends[0] {
                    route.reverse();
                }
                options.entry(ends).or_default().insert(route);
            }
        }
    }
    options
}

fn wrap_ring(stops: &mut Vec<usize>) {
    let n = stops.len();
    if n > 3 && stops.first() == stops.last() {
        stops.extend_from_within(1..n - 1);
    }
}

fn path_length(nodes: &[Node], stops: &[usize]) -> f64 {
    stops.windows(2).map(|w| length(delta(nodes[w[0]].at, nodes[w[1]].at))).sum()
}

fn follow_locals(nodes: &[Node], paths: &[Vec<usize>], line: usize, tracks: &mut Tracks) {
    let mut options: Vec<_> = local_options(paths).into_iter().collect();
    options.sort_by(|a, b| path_length(nodes, &a.0).total_cmp(&path_length(nodes, &b.0)));
    let mut resolved = BTreeMap::new();
    let mut used = BTreeSet::new();
    for (ends, routes) in options {
        let span = path_length(nodes, &ends);
        if span == 0.0 || used.contains(&ends) {
            continue;
        }
        // Outbound and return services can use different platforms. Both
        // already carry this line, so only the redundant chord needs removal.
        let local = routes
            .iter()
            .map(|route| expand(route, &resolved))
            .filter_map(|route| {
                let distance = path_length(nodes, &route);
                if distance > 1.8 * span || route.iter().collect::<BTreeSet<_>>().len() != route.len() {
                    return None;
                }
                // A shortcut must not double back through a stop already visited
                // by its own service, for instance on the other side of a loop.
                if paths.iter().any(|path| {
                    path.windows(2).any(|w| pair(w[0], w[1]) == ends)
                        && route[1..route.len() - 1].iter().any(|n| path.contains(n))
                }) {
                    return None;
                }
                Some((distance, route))
            })
            .min_by(|a, b| a.0.total_cmp(&b.0));
        if let Some((_, route)) = local {
            // A bend can make one leg longer than the chord. Keep that leg
            // from being replaced later through the chord we just removed.
            used.extend(route.windows(2).map(|w| pair(w[0], w[1])));
            resolved.insert(ends, route);
            if let Some(lines) = tracks.get_mut(&ends) {
                lines.remove(&line);
                if lines.is_empty() {
                    tracks.remove(&ends);
                }
            }
        }
    }
}

// Only follow a continuous stopping service. A walk through unrelated branches
// could otherwise turn a change of trains into an apparent express corridor.
fn corridor<'a>(nodes: &[Node], path: &'a [usize], end: usize) -> Option<&'a [usize]> {
    let start = nodes[path[0]].at;
    let axis = delta(nodes[end].at, start);
    let span = length(axis);
    if span == 0.0 || path.get(1) == Some(&end) {
        return None;
    }
    // A relative limit rejects triangles on short hops. The cap keeps a long
    // express hop from picking up a parallel line several blocks away.
    let width = (0.08 * span).min(250.0);
    let mut travelled = 0.0;
    let mut progress = 0.0;
    for (i, hop) in path.windows(2).enumerate() {
        let at = nodes[hop[1]].at;
        let step = length(delta(at, nodes[hop[0]].at));
        travelled += step;
        if step >= span || travelled > 1.05 * span {
            return None;
        }
        if hop[1] == end {
            return Some(&path[..i + 2]);
        }
        let offset = delta(at, start);
        let along = offset[0] * axis[0] + offset[1] * axis[1];
        if along <= progress || along >= span * span || cross(offset, axis).abs() > width * span {
            return None;
        }
        progress = along;
    }
    None
}

fn share_tracks(nodes: &[Node], paths: Vec<LinePaths>, tracks: &mut Tracks) {
    let mut neighbours = vec![Vec::new(); nodes.len()];
    for &[a, b] in tracks.keys() {
        neighbours[a].push(b);
        neighbours[b].push(a);
    }
    let mut routes = Alternatives::new();
    let services = paths.into_iter().enumerate().flat_map(|(line, paths)| paths.into_iter().map(move |path| (line, path)));
    for (line, mut path) in services {
        let carries_line = |ends| tracks.get(&ends).is_some_and(|lines| lines.contains(&line));
        let n = path.len();
        wrap_ring(&mut path);
        for i in 0..n.saturating_sub(1) {
            let a = path[i];
            for &b in &neighbours[a] {
                // Respect decisions about loops and branches on the same line.
                if carries_line(pair(a, b)) {
                    continue;
                }
                if let Some(route) = corridor(nodes, &path[i..], b) {
                    // Do not borrow an express chord that no longer exists.
                    if !route.windows(2).all(|w| carries_line(pair(w[0], w[1]))) {
                        continue;
                    }
                    let mut route = route.to_vec();
                    if a > b {
                        route.reverse();
                    }
                    routes.entry(pair(a, b)).or_default().insert(route);
                }
            }
        }
    }

    // Each leg is shorter than its parent hop. Resolve the short ones first
    // so both the geometry and the ambiguity check see the actual local stops.
    let mut candidates: Vec<_> = routes.into_iter().collect();
    let span = |[a, b]: [usize; 2]| length(delta(nodes[a].at, nodes[b].at));
    candidates.sort_by(|a, b| span(a.0).total_cmp(&span(b.0)));
    let mut resolved = BTreeMap::new();
    for (ends, options) in candidates {
        let mut expanded = options.iter().map(|path| expand(path, &resolved));
        let Some(route) = expanded.next() else { continue };
        if expanded.any(|other| other != route) || corridor(nodes, &route, ends[1]) != Some(route.as_slice()) {
            continue;
        }
        if let Some(lines) = tracks.remove(&ends) {
            for hop in route.windows(2) {
                tracks.entry(pair(hop[0], hop[1])).or_default().extend(&lines);
            }
            resolved.insert(ends, route);
        }
    }
}

fn expand(path: &[usize], resolved: &BTreeMap<[usize; 2], Vec<usize>>) -> Vec<usize> {
    let mut route = vec![path[0]];
    for hop in path.windows(2) {
        let (a, b) = (hop[0], hop[1]);
        if let Some(local) = resolved.get(&pair(a, b)) {
            let intermediate = &local[1..local.len() - 1];
            if a < b {
                route.extend(intermediate);
            } else {
                route.extend(intermediate.iter().rev());
            }
        }
        route.push(b);
    }
    route
}

// Require both interiors. An endpoint touch or a collinear overlap does not
// locate an isolated crossing where both tracks should be split.
fn intersection(a: Point, b: Point, c: Point, d: Point) -> Option<(f64, f64, Point)> {
    for k in 0..2 {
        if a[k].max(b[k]) < c[k].min(d[k]) || c[k].max(d[k]) < a[k].min(b[k]) {
            return None;
        }
    }
    let ab = delta(b, a);
    let cd = delta(d, c);
    let ac = delta(c, a);
    let det = cross(ab, cd);
    if det.abs() <= 1e-12 * length(ab) * length(cd) {
        return None;
    }
    let t = cross(ac, cd) / det;
    let u = cross(ac, ab) / det;
    let inside = |f: f64| f > 1e-10 && f < 1.0 - 1e-10;
    (inside(t) && inside(u)).then(|| (t, u, [a[0] + t * ab[0], a[1] + t * ab[1]]))
}

// Look in neighbouring metre squares too, since a multi-way crossing can
// straddle a square boundary after rounding the input coordinates.
#[derive(Default)]
struct Crossings(BTreeMap<[i64; 2], Vec<usize>>);

impl Crossings {
    fn node(&mut self, nodes: &mut Vec<Node>, at: Point) -> usize {
        let [x, y] = at.map(|v| v.floor() as i64);
        for i in x - 1..=x + 1 {
            for j in y - 1..=y + 1 {
                if let Some(nearby) = self.0.get(&[i, j]) {
                    if let Some(&n) = nearby.iter().find(|&&n| length(delta(nodes[n].at, at)) <= 1.0) {
                        return n;
                    }
                }
            }
        }
        let n = nodes.len();
        nodes.push(Node { at, ..Node::default() });
        self.0.entry([x, y]).or_default().push(n);
        n
    }
}

// Each new cut can add one track, even when many tracks meet at
// a single crossing. Bound the work before allocating the split graph.
const MAX_CROSSINGS: usize = 4096;
const MAX_TRACKS: usize = 32_768;

#[derive(Clone, Copy)]
struct Bounds {
    min: Point,
    max: Point,
}

impl Bounds {
    fn overlaps(self, other: Self) -> bool {
        (0..2).all(|k| self.min[k] <= other.max[k] && other.min[k] <= self.max[k])
    }
}

// Search along the wider axis. Skip a prefix only if its furthest end
// falls short of the query. An earlier track can span many shorter ones.
fn crossing_candidates(graph: &Graph) -> impl Iterator<Item = [usize; 2]> {
    let mut min = [f64::INFINITY; 2];
    let mut max = [f64::NEG_INFINITY; 2];
    let bounds: Vec<_> = graph
        .edges
        .iter()
        .map(|edge| {
            let [a, b] = edge.ends.map(|n| graph.nodes[n].at);
            let bounds = Bounds { min: [a[0].min(b[0]), a[1].min(b[1])], max: [a[0].max(b[0]), a[1].max(b[1])] };
            for k in 0..2 {
                min[k] = min[k].min(bounds.min[k]);
                max[k] = max[k].max(bounds.max[k]);
            }
            bounds
        })
        .collect();
    let axis = usize::from(max[1] - min[1] > max[0] - min[0]);
    let mut order: Vec<_> = (0..bounds.len()).collect();
    order.sort_unstable_by(|&i, &j| bounds[i].min[axis].total_cmp(&bounds[j].min[axis]));
    let mut end = f64::NEG_INFINITY;
    let prefix: Vec<_> = order
        .iter()
        .map(|&i| {
            end = end.max(bounds[i].max[axis]);
            end
        })
        .collect();

    // Crossing IDs and the representative of nearby crossings depend on
    // discovery order. Only buffer one row, even for dense networks.
    (0..bounds.len()).flat_map(move |i| {
        let a = bounds[i];
        let start = prefix.partition_point(|&end| end < a.min[axis]);
        let mut neighbours = Vec::new();
        for &j in &order[start..] {
            if bounds[j].min[axis] > a.max[axis] {
                break;
            }
            if j > i && a.overlaps(bounds[j]) {
                neighbours.push(j);
            }
        }
        neighbours.sort_unstable();
        neighbours.into_iter().map(move |j| [i, j])
    })
}

// Original track indices at each crossing, in discovery order. Unlike the
// split edge IDs these survive moving a stop and rebuilding the cuts.
type CrossingTracks = Vec<Vec<usize>>;

fn split_crossings(graph: &mut Graph) -> Result<CrossingTracks, Error> {
    split_crossings_with(graph, crossing_candidates)
}

fn split_crossings_with<I: IntoIterator<Item = [usize; 2]>>(
    graph: &mut Graph,
    candidates: impl FnOnce(&Graph) -> I,
) -> Result<CrossingTracks, Error> {
    let mut budget = MAX_TRACKS.checked_sub(graph.edges.len()).ok_or(Error::NoLayout)?;
    let stations = graph.nodes.len();
    let mut crossings = Crossings::default();
    let mut cuts = vec![BTreeMap::new(); graph.edges.len()];
    for [i, j] in candidates(graph) {
        let edge = &graph.edges[i];
        let other = &graph.edges[j];
        let [a, b] = edge.ends;
        let [c, d] = other.ends;
        if edge.ends.contains(&c) || edge.ends.contains(&d) {
            continue;
        }
        let [p, q, r, s] = [a, b, c, d].map(|n| graph.nodes[n].at);
        if let Some((t, u, at)) = intersection(p, q, r, s) {
            let n = crossings.node(&mut graph.nodes, at);
            if graph.nodes.len() - stations > MAX_CROSSINGS {
                return Err(Error::NoLayout);
            }
            for (edge, fraction) in [(i, t), (j, u)] {
                if let std::collections::btree_map::Entry::Vacant(cut) = cuts[edge].entry(n) {
                    budget = budget.checked_sub(1).ok_or(Error::NoLayout)?;
                    cut.insert(fraction);
                }
            }
        }
    }
    if crossings.0.is_empty() {
        return Ok(Vec::new());
    }
    let mut tracks = Tracks::new();
    let mut participants = vec![Vec::new(); graph.nodes.len() - stations];
    for (i, (edge, cut)) in graph.edges.iter().zip(cuts).enumerate() {
        for &node in cut.keys() {
            participants[node - stations].push(i);
        }
        // A track can cross several others in a different order from discovery.
        let mut ordered: Vec<_> = cut.into_iter().collect();
        ordered.sort_by(|a, b| a.1.total_cmp(&b.1));
        let [mut from, to] = edge.ends;
        for n in ordered.into_iter().map(|(n, _)| n).chain([to]) {
            tracks.entry(pair(from, n)).or_default().extend(&edge.lines);
            from = n;
        }
    }
    graph.edges = edges(tracks);
    Ok(participants)
}

const MAX_FALSE_CROSSING_OFFSET: f64 = 100.0;
const MIN_FALSE_CROSSING_SHIFT: f64 = 15.0;

struct UncrossCandidate {
    start: usize,
    end: Option<usize>,
    moving: Vec<usize>,
    reference: Vec<usize>,
}

// The interior of an ordinary branch has degree two. Even on a loop
// the walk stops when it returns to the stationless crossing.
fn ordinary_branch(graph: &Graph, start: usize, edge: usize, adjacent: &[Vec<usize>], ordinary: &[bool]) -> Vec<usize> {
    let mut path = vec![start];
    let (mut node, mut incoming) = (start, edge);
    loop {
        let [a, b] = graph.edges[incoming].ends;
        node = if node == a { b } else { a };
        path.push(node);
        if !ordinary[node] {
            return path;
        }
        let [first, second] = adjacent[node][..] else { unreachable!() };
        incoming = if incoming == first { second } else { first };
    }
}

fn polygon_area(nodes: &[Node], first: &[usize], second: &[usize]) -> f64 {
    let mut polygon: Vec<_> = first.iter().map(|&n| nodes[n].at).collect();
    polygon.extend(second[1..second.len().saturating_sub(1)].iter().rev().map(|&n| nodes[n].at));
    polygon
        .iter()
        .zip(polygon.iter().cycle().skip(1))
        .take(polygon.len())
        .map(|(&[x, y], &[u, v])| x * v - u * y)
        .sum::<f64>()
        .abs()
        * 0.5
}

fn mean_offset(nodes: &[Node], first: &[usize], second: &[usize]) -> Option<f64> {
    let span = length(delta(nodes[*first.first()?].at, nodes[*first.last()?].at));
    (span > 1e-9 && span.is_finite()).then(|| polygon_area(nodes, first, second) / span)
}

fn uncross_candidates(
    graph: &Graph,
    fixed: &BTreeSet<usize>,
    tracks: &[Edge],
    crossings: &CrossingTracks,
) -> Vec<UncrossCandidate> {
    let mut adjacent = vec![Vec::new(); graph.nodes.len()];
    for (edge, track) in graph.edges.iter().enumerate() {
        for &node in &track.ends {
            adjacent[node].push(edge);
        }
    }
    // Several services can share an ordinary stop if they all continue
    // together. Do not carry a terminal, walk or service change across a line.
    let ordinary: Vec<_> = graph
        .nodes
        .iter()
        .enumerate()
        .map(|(i, node)| {
            node.station.is_some()
                && !fixed.contains(&i)
                && adjacent[i].len() == 2
                && adjacent[i].iter().all(|&e| graph.edges[e].lines == node.lines)
        })
        .collect();
    let mut candidates = Vec::new();
    let stations = graph.nodes.len() - crossings.len();
    for (index, participants) in crossings.iter().enumerate() {
        let start = stations + index;
        let &[a, b] = participants.as_slice() else { continue };
        if adjacent[start].len() != 4 {
            continue;
        }
        let same_line = tracks[a].lines.iter().any(|line| tracks[b].lines.contains(line));
        let branches: Vec<_> = adjacent[start].iter().map(|&e| ordinary_branch(graph, start, e, &adjacent, &ordinary)).collect();
        for (i, first) in branches.iter().enumerate() {
            for second in &branches[..i] {
                let end = *first.last().unwrap();
                if second.last() != Some(&end) || end == start || (end >= stations && end < start) {
                    continue;
                }
                if !same_line && mean_offset(&graph.nodes, first, second).is_none_or(|offset| offset >= MAX_FALSE_CROSSING_OFFSET)
                {
                    continue;
                }
                // Prefer fewer moves, breaking ties in canonical station order.
                // The two projections need not be equally feasible.
                let mut sides = [first, second];
                sides.sort_by_key(|p| (p.len(), *p));
                for [moving, reference] in [sides, [sides[1], sides[0]]] {
                    if moving.len() > 2 {
                        candidates.push(UncrossCandidate {
                            start: index,
                            end: end.checked_sub(stations),
                            moving: moving[1..moving.len() - 1].to_vec(),
                            reference: reference.clone(),
                        });
                    }
                }
            }
        }
        // A single service can double back through itself without a
        // common junction. Try each ordinary endpoint of the two hops.
        if same_line {
            for (moving, reference) in [(a, b), (b, a)] {
                for node in tracks[moving].ends {
                    if ordinary[node] {
                        candidates.push(UncrossCandidate {
                            start: index,
                            end: None,
                            moving: vec![node],
                            reference: tracks[reference].ends.to_vec(),
                        });
                    }
                }
            }
        }
    }
    candidates
}

fn nearest_on_path(point: Point, path: &[Point]) -> Option<(f64, Point, Point)> {
    path.windows(2)
        .filter_map(|pair| {
            let direction = delta(pair[1], pair[0]);
            let norm2 = direction[0] * direction[0] + direction[1] * direction[1];
            if norm2 <= 1e-18 || !norm2.is_finite() {
                return None;
            }
            let t = (delta(point, pair[0])[0] * direction[0] + delta(point, pair[0])[1] * direction[1]) / norm2;
            let t = t.clamp(0., 1.);
            let nearest = [pair[0][0] + t * direction[0], pair[0][1] + t * direction[1]];
            Some((length(delta(nearest, point)), nearest, direction))
        })
        .min_by(|a, b| a.0.total_cmp(&b.0))
}

fn shift_branch(nodes: &mut [Node], candidate: &UncrossCandidate, push: f64) {
    let reference: Vec<_> = candidate.reference.iter().map(|&n| nodes[n].at).collect();
    for &node in &candidate.moving {
        let point = nodes[node].at;
        let Some((distance, nearest, direction)) = nearest_on_path(point, &reference) else { continue };
        let toward = if distance > 1e-9 {
            let d = delta(nearest, point);
            [d[0] / distance, d[1] / distance]
        } else {
            let norm = length(direction);
            [-direction[1] / norm, direction[0] / norm]
        };
        let distance = (distance * push).max(MIN_FALSE_CROSSING_SHIFT);
        nodes[node].at = [nearest[0] + toward[0] * distance, nearest[1] + toward[1] * distance];
    }
}

#[cfg(test)]
fn crossing_count(graph: &Graph) -> usize {
    graph.nodes.iter().filter(|node| node.station.is_none()).count()
}

// The sweep visits pairs in track index order. Deleting one or both
// ends of the lens must leave exactly the other crossings in that order.
fn removes_only_lens(before: &CrossingTracks, after: &CrossingTracks, candidate: &UncrossCandidate) -> bool {
    let other = match before.len().checked_sub(after.len()) {
        Some(1) => None,
        Some(2) => candidate.end,
        _ => return false,
    };
    before.iter().enumerate().filter(|(i, _)| *i != candidate.start && Some(*i) != other).map(|(_, tracks)| tracks).eq(after)
}

fn routes_locally(graph: &Graph) -> bool {
    let options = crate::Options::default();
    let targets = crate::shape::plan(graph, &options);
    crate::route::trial(graph, &targets, &options, 0).is_ok_and(|route| route.paths.iter().all(|path| path.len() <= 3))
}

fn uncross_false_crossings(services: &Services, graph: &mut Graph, tracks: Vec<Edge>, mut crossings: CrossingTracks) {
    let stations = services.nodes.len();
    let mut fixed: BTreeSet<_> = services.links.iter().flatten().copied().collect();
    for path in services.paths.iter().flatten() {
        fixed.extend(path.first());
        fixed.extend(path.last());
    }
    // Every accepted move removes at least one crossing. Recompute the
    // branches because a second lens can become visible after the first.
    'search: while !crossings.is_empty() {
        for candidate in uncross_candidates(graph, &fixed, &tracks, &crossings) {
            // On a straight reference keep half of the old separation.
            // On a bend start close to the elbow to avoid overshooting it.
            let pushes = if candidate.reference.len() == 2 { [0.5, 1., 0.15] } else { [0., 0.5, 1.] };
            for push in pushes {
                let mut next = graph.clone();
                shift_branch(&mut next.nodes, &candidate, push);
                next.nodes.truncate(stations);
                next.edges.clone_from(&tracks);
                let Ok(remaining) = split_crossings(&mut next) else { continue };
                if removes_only_lens(&crossings, &remaining, &candidate) && routes_locally(&next) {
                    *graph = next;
                    crossings = remaining;
                    continue 'search;
                }
            }
        }
        break;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Line;

    // Use metres in the test cases so offsets can be compared with the tolerances.
    fn network(points: &[Point], paths: &[&[usize]]) -> Network {
        let stations = points
            .iter()
            .enumerate()
            .map(|(i, &[x, y])| Station {
                id: i.to_string(),
                name: i.to_string(),
                lon: x / 111_320.0,
                lat: -y / 110_574.0,
                ..Station::default()
            })
            .collect();
        let lines = paths
            .iter()
            .enumerate()
            .map(|(i, stops)| Line {
                id: i.to_string(),
                paths: vec![stops.iter().map(usize::to_string).collect()],
                ..Line::default()
            })
            .collect();
        Network { stations, lines, ..Network::default() }
    }

    fn track(graph: &Graph, a: usize, b: usize) -> &[usize] {
        &graph.edges.iter().find(|e| e.ends == pair(a, b)).unwrap().lines
    }

    fn one_line(points: &[Point], paths: &[&[usize]]) -> Network {
        let mut net = network(points, paths);
        let paths = net.lines.drain(..).flat_map(|line| line.paths).collect();
        net.lines.push(Line { id: "0".into(), paths, ..Line::default() });
        net
    }

    fn crossing_branches(y: f64) -> Network {
        // The two services cross before their ordinary stops and meet again
        // at station 2. The close version is the local false-crossing case.
        network(&[[0., 0.], [100., y], [200., 0.], [0., 2. * y], [100., -y]], &[&[0, 1, 2], &[3, 4, 2]])
    }

    fn path(ids: &[&str]) -> Vec<String> {
        ids.iter().map(|id| (*id).into()).collect()
    }

    #[test]
    fn path_order_treats_overflowing_suffixes_as_unnumbered() {
        let overflow = path(&["A18446744073709551616", "B"]);
        let numbered = path(&["A2", "B"]);
        assert_eq!(path_order(&overflow, &numbered), std::cmp::Ordering::Less);
    }

    #[test]
    fn close_distinct_branches_are_uncrossed() {
        let net = crossing_branches(10.);
        let before = station_graph(&net, Coordinates::new(&net)).unwrap();
        let mut before = before;
        split_crossings(&mut before).unwrap();
        assert_eq!(crossing_count(&before), 1);

        let graph = build(&net).unwrap();
        assert_eq!(crossing_count(&graph), 0);
        assert!(graph.edges.iter().all(|edge| edge.lines.len() == 1));
    }

    #[test]
    fn distant_distinct_branches_keep_the_geographic_crossing() {
        let net = crossing_branches(200.);
        let graph = build(&net).unwrap();
        assert_eq!(crossing_count(&graph), 1);
    }

    #[test]
    fn a_self_crossing_is_eligible_without_the_area_limit() {
        let mut net = crossing_branches(250.);
        assert_eq!(crossing_count(&build(&net).unwrap()), 1);
        let other = net.lines.pop().unwrap();
        net.lines[0].paths.extend(other.paths);
        assert_eq!(crossing_count(&build(&net).unwrap()), 0);
    }

    #[test]
    fn a_single_path_can_double_back_across_itself() {
        let net = network(&[[0., 0.], [300., 300.], [0., 300.], [300., 0.]], &[&[0, 1, 2, 3]]);
        assert_eq!(crossing_count(&build(&net).unwrap()), 0);
    }

    #[test]
    fn try_the_other_side_when_the_first_move_adds_a_crossing() {
        // Equal stop counts. Moving 1 crosses 4–2, but 4 can go across 0–1.
        let net = network(&[[-424., 104.], [155., -38.], [476., 30.], [-159., 160.], [118., -119.]], &[&[0, 1, 2], &[3, 4, 2]]);
        let original = station_graph(&net, Coordinates::new(&net)).unwrap();
        let graph = build(&net).unwrap();
        assert_eq!(crossing_count(&graph), 0);
        assert_eq!(original.nodes[1].at, graph.nodes[1].at);
        let reference = [graph.nodes[0].at, graph.nodes[1].at];
        let (distance, _, _) = nearest_on_path(graph.nodes[4].at, &reference).unwrap();
        assert!((distance - 15.).abs() < 1e-6);
        assert!(routes_locally(&graph));
    }

    #[test]
    fn shared_local_stop_between_two_crossings_can_move() {
        // Two services follow the V through 1. Their approach and exit cross
        // the same straight track, which should remain a single hop.
        let net = network(&[[0., 50.], [100., -40.], [200., 50.], [0., 0.], [200., 0.]], &[&[0, 1, 2], &[2, 1, 0], &[3, 4]]);
        let graph = build(&net).unwrap();
        assert_eq!(crossing_count(&graph), 0);
        assert_eq!(track(&graph, 0, 1), [0, 1]);
        assert_eq!(track(&graph, 1, 2), [0, 1]);
        assert_eq!(track(&graph, 3, 4), [2]);
    }

    #[test]
    fn a_walk_or_service_boundary_pins_the_stop() {
        let mut net = network(&[[0., 50.], [100., -40.], [200., 50.], [0., 0.], [200., 0.]], &[&[0, 1, 2], &[3, 4]]);
        net.links.push(["1".into(), "3".into()]);
        assert_eq!(crossing_count(&build(&net).unwrap()), 2);
        net.links.clear();
        net.lines[0].paths = vec![path(&["0", "1"]), path(&["1", "2"])];
        assert_eq!(crossing_count(&build(&net).unwrap()), 2);
    }

    #[test]
    fn fewer_crossings_cannot_hide_a_new_track_pair() {
        // Moving 1 below the horizontal replaces two crossings with
        // one on the short vertical. Even the minimum push reaches it.
        let net = network(
            &[[0., 50.], [100., -40.], [200., 50.], [0., 0.], [200., 0.], [75., 5.], [75., 49.]],
            &[&[0, 1, 2], &[3, 4], &[5, 6]],
        );
        let mut original = station_graph(&net, Coordinates::new(&net)).unwrap();
        split_crossings(&mut original).unwrap();
        assert_eq!(crossing_count(&original), 2);
        let graph = build(&net).unwrap();
        assert_eq!(crossing_count(&graph), 2);
        assert_eq!(graph.nodes[1].at, original.nodes[1].at);
    }

    #[test]
    fn keep_a_crossing_if_removing_it_forces_a_routing_detour() {
        // The V is clear of the eight-arm hub. Removing its crossings
        // changes the grid search enough to force the hub onto long paths.
        let mut points = [
            [-1800., 50.],
            [-1700., -40.],
            [-1600., 50.],
            [-1800., 0.],
            [-1600., 0.],
            [0., 0.],
            [74., 31.],
            [175., 74.],
            [-74., -31.],
            [-175., -74.],
            [69., 40.],
            [165., 94.],
            [-69., -40.],
            [-165., -94.],
            [64., 48.],
            [152., 113.],
            [-64., -48.],
            [-152., -113.],
            [58., 55.],
            [138., 131.],
            [-58., -55.],
            [-138., -131.],
        ];
        let paths: &[&[usize]] =
            &[&[0, 1, 2], &[3, 4], &[7, 6, 5, 8, 9], &[11, 10, 5, 12, 13], &[15, 14, 5, 16, 17], &[19, 18, 5, 20, 21]];
        let graph = build(&network(&points, paths)).unwrap();
        assert_eq!(crossing_count(&graph), 2);
        assert!(routes_locally(&graph));

        points[1][1] = 20.;
        let moved = build(&network(&points, paths)).unwrap();
        assert_eq!(crossing_count(&moved), 0);
        assert!(!routes_locally(&moved));
    }

    #[test]
    fn a_mean_offset_of_exactly_one_hundred_metres_is_not_local() {
        let points = [[0., 50.], [200., -200.], [400., 50.], [0., 0.], [400., 0.]];
        let net = network(&points, &[&[0, 1, 2], &[3, 4]]);
        let mut graph = station_graph(&net, Coordinates::new(&net)).unwrap();
        // Use exact metres for the boundary instead of snapped degrees.
        for (node, at) in graph.nodes.iter_mut().zip(points) {
            node.at = at;
        }
        let tracks = graph.edges.clone();
        let crossings = split_crossings(&mut graph).unwrap();
        assert_eq!(crossings.len(), 2);
        assert_eq!(mean_offset(&graph.nodes, &[5, 1, 6], &[5, 6]), Some(100.));
        assert!(uncross_candidates(&graph, &BTreeSet::new(), &tracks, &crossings).is_empty());
    }

    #[test]
    fn uncrossing_is_stable_when_input_order_and_coordinates_change() {
        let net = crossing_branches(10.);
        let mut shuffled = net.clone();
        shuffled.stations.reverse();
        shuffled.lines.reverse();
        let tiny = 0.01 / 111_320.0;
        shuffled.stations[0].lon += tiny;
        shuffled.stations[0].lat -= tiny / 2.;
        let a = build(&net).unwrap();
        let b = build(&shuffled).unwrap();
        let at = |network: &Network, graph: &Graph| {
            network
                .stations
                .iter()
                .filter_map(|station| {
                    let node = graph.node_of[network.stations.iter().position(|s| s.id == station.id)?]?;
                    Some((station.id.clone(), graph.nodes[node].at))
                })
                .collect::<BTreeMap<_, _>>()
        };
        assert_eq!(crossing_count(&a), crossing_count(&b));
        assert_eq!(at(&net, &a).keys().collect::<Vec<_>>(), at(&shuffled, &b).keys().collect::<Vec<_>>());
        for (id, p) in at(&net, &a) {
            let q = at(&shuffled, &b)[&id];
            assert!(length(delta(p, q)) < 0.1, "{id}: {p:?} != {q:?}");
        }
    }

    #[test]
    fn path_order_breaks_ties_by_run_number_then_ids() {
        let ranked = [
            path(&["Z9", "Z1", "Z2"]), // Length beats a consecutive start.
            path(&["Z009", "Z010"]),
            path(&["A10", "A11"]),
            path(&["Z", "Z1"]),
            path(&["A01", "A9"]),
            path(&["A1", "A3"]),
            path(&["A1", "B2"]), // A change of series breaks the run.
            path(&["A2", "B10"]),
            path(&["A2", "B2"]), // Same start: compare the remaining IDs lexically.
            path(&["A10", "A9"]),
            path(&["A18446744073709551615", "A0"]), // Adding one must not wrap.
        ];
        for (i, a) in ranked.iter().enumerate() {
            for (j, b) in ranked.iter().enumerate() {
                assert_eq!(path_order(a, b), i.cmp(&j), "{a:?} vs {b:?}");
            }
        }
    }

    #[test]
    fn path_order_is_antisymmetric_and_transitive_on_a_small_set() {
        let ids = ["A", "A0", "A01", "A1", "A2", "B2", "A18446744073709551616"];
        let mut paths = vec![Vec::new()];
        for a in ids {
            paths.push(path(&[a]));
            for b in ids {
                paths.push(path(&[a, b]));
            }
        }

        for a in &paths {
            for b in &paths {
                let ab = path_order(a, b);
                assert_eq!(ab, path_order(b, a).reverse(), "{a:?} vs {b:?}");
                assert_eq!(ab.is_eq(), a == b);
                for c in &paths {
                    if ab.is_le() && path_order(b, c).is_le() {
                        assert!(path_order(a, c).is_le(), "{a:?} <= {b:?} <= {c:?}");
                    }
                }
            }
        }
    }

    fn check_ordered_paths(expected: &[Vec<String>]) {
        let mut line = Line { paths: expected.to_vec(), ..Line::default() };
        let expected = expected.iter().collect::<Vec<_>>();
        for _ in 0..line.paths.len() {
            line.paths.rotate_left(1);
            assert_eq!(ordered_paths(&line), expected);
        }
        line.paths.reverse();
        assert_eq!(ordered_paths(&line), expected);
    }

    #[test]
    fn ordered_paths_requires_three_paths_and_multiple_fully_numbered_series_to_regroup() {
        let longest = path(&["A1", "A2", "A30"]);
        check_ordered_paths(&[longest.clone(), path(&["B3", "B4"])]);
        check_ordered_paths(&[longest.clone(), path(&["A3", "A4"]), path(&["A5", "A6"])]);
        for end in ["B", "B18446744073709551616"] {
            check_ordered_paths(&[longest.clone(), path(&["B3", "B4"]), path(&["B5", end])]);
        }
    }

    #[test]
    fn ordered_paths_visits_each_departure_and_an_alternate_before_short_turns() {
        // Order departures by the main path's highest number (5, 8, 8), then by ID.
        check_ordered_paths(&[
            path(&["B3", "B4", "B5"]),
            path(&["B3", "B90"]),
            path(&["A1", "A2", "A8", "A3"]),
            path(&["A1", "A5", "A7"]),
            path(&["C0", "C1", "C8"]),
            // Remaining branches stay grouped by departure. Prefer unused ends,
            // then longer paths, then descending terminal IDs.
            path(&["B3", "B1", "B5"]),
            path(&["A1", "A4", "A6"]),
            path(&["A1", "A9"]),
            path(&["A1", "A4", "A5", "B90"]),
            path(&["A1", "A4", "B5"]),
            path(&["A1", "A4", "A3"]),
        ]);
    }

    #[test]
    fn reordering_branches_preserves_platform_representatives_and_edge_services() {
        let mut net = network(&[[0., 0.], [30., 0.], [300., 0.], [600., 0.], [600., 150.], [600., -150.]], &[]);
        for (station, id) in net.stations.iter_mut().zip(["A1", "B1", "A2", "B4", "A8", "A9"]) {
            station.id = id.into();
        }
        net.stations[0].name = "Hub".into();
        net.stations[1].name = "Hub".into();

        // The B1 departure ranks first across series, even though A1 starts a
        // consecutive run. The second line calls at both platforms in succession.
        let branches = [path(&["A1", "A2", "A8"]), path(&["A1", "A2", "A9"]), path(&["B1", "A2", "B4"])];
        net.lines = vec![
            Line { id: "1".into(), ..Line::default() },
            Line { id: "2".into(), paths: vec![path(&["A1", "B1", "A2", "A9"])], ..Line::default() },
        ];

        let check = |net: &Network| {
            let graph = build(net).unwrap();
            let id = |node: usize| net.stations[graph.nodes[node].station.unwrap()].id.as_str();
            for (station, node) in net.stations.iter().zip(&graph.node_of) {
                let expected = if station.name == "Hub" { "B1" } else { &station.id };
                assert_eq!(id(node.unwrap()), expected, "platform {}", station.id);
            }

            let mut edges = Vec::new();
            for edge in &graph.edges {
                let mut ends = edge.ends.map(id);
                ends.sort();
                let mut lines = edge.lines.iter().map(|&i| net.lines[i].id.as_str()).collect::<Vec<_>>();
                lines.sort();
                edges.push((ends, lines));
            }
            edges.sort();
            assert_eq!(
                edges,
                [
                    (["A2", "A8"], vec!["1"]),
                    (["A2", "A9"], vec!["1", "2"]),
                    (["A2", "B1"], vec!["1", "2"]),
                    (["A2", "B4"], vec!["1"]),
                ]
            );
        };

        for order in [[0, 1, 2], [0, 2, 1], [1, 0, 2], [1, 2, 0], [2, 0, 1], [2, 1, 0]] {
            net.lines[0].paths = order.map(|i| branches[i].clone()).to_vec();
            check(&net);
            net.stations.reverse();
            net.lines.reverse();
            check(&net);
            net.lines.reverse();
        }
    }

    #[test]
    fn only_the_lines_own_express_can_follow_a_curved_local() {
        let points = [[0., 0.], [500., 600.], [1000., 0.]];
        let mut net = one_line(&points, &[&[2, 0], &[0, 1, 2]]);
        net.lines.push(Line { id: "1".into(), paths: vec![vec!["0".into(), "2".into()]], ..Line::default() });
        let graph = build(&net).unwrap();
        assert_eq!(track(&graph, 0, 2), [1]);
        assert_eq!(track(&graph, 0, 1), [0]);
        assert_eq!(track(&graph, 1, 2), [0]);
        assert_eq!(graph.nodes[1].lines, [0]);

        net.stations[1].lat = 900. / 110_574.;
        let graph = build(&net).unwrap();
        assert_eq!(track(&graph, 0, 2), [0, 1]);
    }

    #[test]
    fn the_detour_limit_includes_local_stops_inside_another_express_hop() {
        // Each shortcut is plausible on its own. Taking both detours in
        // succession would put the longer express over the limit.
        let net =
            one_line(&[[0., 0.], [500., 0.], [1000., 0.], [250., 350.], [750., 400.]], &[&[0, 1, 4, 2], &[0, 3, 1], &[0, 2]]);
        let graph = station_graph(&net, Coordinates::new(&net)).unwrap();
        assert!(!graph.edges.iter().any(|e| e.ends == [0, 1]));
        assert_eq!(track(&graph, 0, 3), [0]);
    }

    #[test]
    fn a_ring_can_supply_a_local_path_but_must_keep_its_own_closing_edge() {
        let net = one_line(&[[500., 200.], [1000., 0.], [500., 1500.], [0., 0.]], &[&[0, 1, 2, 3, 0], &[1, 3]]);
        let graph = build(&net).unwrap();
        assert_eq!(graph.edges.len(), 4);
        assert!(!graph.edges.iter().any(|e| e.ends == [1, 3]));

        let ring = one_line(&[[0., 0.], [500., 20.], [1000., 0.]], &[&[0, 1, 2, 0], &[0, 2, 1, 0]]);
        assert_eq!(build(&ring).unwrap().edges.len(), 3);
    }

    #[test]
    fn neither_switching_branches_nor_looping_through_merged_platforms_is_a_local() {
        let points = [[0., 0.], [400., 0.], [430., 0.], [500., 40.], [1000., 0.]];
        let branches = one_line(&points, &[&[0, 4], &[0, 1], &[1, 4]]);
        assert_eq!(build(&branches).unwrap().edges.len(), 3);

        let mut loop_back = one_line(&points, &[&[0, 4], &[0, 1, 3, 2, 4]]);
        loop_back.stations[2].name = loop_back.stations[1].name.clone();
        let graph = build(&loop_back).unwrap();
        assert_eq!(graph.node_of[1], graph.node_of[2]);
        assert_eq!(track(&graph, 0, 1), [0]);
    }

    #[test]
    fn straight_on_uses_angles_and_checks_both_ends_of_the_continuation() {
        // A long, oblique exit should not win on length. The vertical line
        // also passes through the crossing but is not on the incoming track.
        let mut net =
            one_line(&[[-10., 0.], [10., 0.], [-100., -100.], [100., 100.], [0., -40.], [0., 40.]], &[&[0, 1], &[2, 3]]);
        net.lines.push(Line { id: "1".into(), paths: vec![vec!["4".into(), "5".into()]], ..Line::default() });
        let mut graph = build(&net).unwrap();
        let crossing = 6;
        for (incoming, outgoing) in [(0, 1), (1, 0), (2, 3), (3, 2)] {
            assert_eq!(graph.straight_on(crossing, incoming, 0), Some(outgoing));
        }
        assert_eq!(graph.straight_on(crossing, 0, 1), None);
        assert_eq!(graph.straight_on(crossing, 4, 1), Some(5));
        assert_eq!(graph.straight_on(0, 0, 0), None);
        assert_eq!(graph.straight_on(usize::MAX, 0, 0), None);
        assert_eq!(graph.straight_on(crossing, usize::MAX, 0), None);
        graph.nodes[5].at = graph.nodes[crossing].at;
        assert_eq!(graph.straight_on(crossing, 4, 1), None);
    }

    #[test]
    fn split_shared_track_in_travel_order_and_coalesce_three_way_crossing() {
        let net = network(
            &[[0., 0.], [100., 0.], [80., -10.], [80., 10.], [20., -10.], [20., 10.], [70.4, -10.], [90.4, 10.]],
            &[&[0, 1], &[1, 0], &[2, 3], &[4, 5], &[6, 7]],
        );
        let graph = build(&net).unwrap();
        assert_eq!(graph.nodes.len(), 10);
        assert_eq!(graph.edges.len(), 9);
        for crossing in &graph.nodes[8..] {
            assert!(crossing.station.is_none() && crossing.lines.is_empty());
        }
        let (left, right) = if graph.nodes[8].at[0] < graph.nodes[9].at[0] { (8, 9) } else { (9, 8) };
        assert!((graph.nodes[left].at[0] - graph.nodes[4].at[0]).abs() < 1e-12);
        assert!((graph.nodes[right].at[0] - graph.nodes[2].at[0]).abs() < 1e-12);
        for [a, b] in [[0, left], [left, right], [right, 1]] {
            assert_eq!(track(&graph, a, b), [0, 1]);
        }
        for (line, cross, ends) in [(2, right, [2, 3]), (3, left, [4, 5]), (4, right, [6, 7])] {
            for end in ends {
                assert_eq!(track(&graph, end, cross), [line]);
            }
        }
    }

    #[test]
    fn endpoint_touches_and_collinear_overlaps_are_not_crossings() {
        let net =
            network(&[[0., 0.], [100., 0.], [100., 50.], [40., 0.], [40., 50.], [120., 0.]], &[&[0, 1, 2], &[3, 4], &[3, 5]]);
        let graph = build(&net).unwrap();
        assert_eq!(graph.nodes.len(), 6);
        assert_eq!(graph.edges.len(), 4);
    }

    fn segments(tracks: impl IntoIterator<Item = [Point; 2]>) -> Graph {
        let mut graph = Graph::default();
        for ends in tracks {
            let a = graph.nodes.len();
            graph.nodes.extend(ends.map(|at| Node { at, ..Node::default() }));
            graph.edges.push(Edge { ends: [a, a + 1], lines: vec![graph.edges.len()] });
        }
        graph
    }

    fn compare_with_naive(mut graph: Graph, expected: Result<(), Error>) -> Graph {
        let mut naive = graph.clone();
        let result = split_crossings_with(&mut naive, |g| {
            let count = g.edges.len();
            (0..count).flat_map(move |i| (i + 1..count).map(move |j| [i, j]))
        });
        assert_eq!(result.as_ref().map(|_| ()), expected.as_ref().map(|_| ()));
        assert_eq!(split_crossings(&mut graph), result);
        assert_eq!(graph.nodes.len(), naive.nodes.len());
        for (node, reference) in graph.nodes.iter().zip(naive.nodes) {
            assert_eq!(node.at.map(f64::to_bits), reference.at.map(f64::to_bits));
        }
        assert_eq!(graph.edges.len(), naive.edges.len());
        for (edge, reference) in graph.edges.iter().zip(naive.edges) {
            assert_eq!(edge.ends, reference.ends);
            assert_eq!(edge.lines, reference.lines);
        }
        graph
    }

    #[test]
    fn crossing_scan_matches_naive_splitting_for_edge_cases() {
        let graph = segments([
            [[-10., 0.], [10., 0.]],
            [[0., -10.], [0., 10.]],
            [[-10., -10.], [10., 10.]], // Three tracks at the origin.
            [[5., 0.], [5., 3.]],       // Endpoint touch.
            [[6., 0.], [12., 0.]],      // Collinear overlap.
            [[100., 0.], [200., 0.]],
            [[200. - 2e-8, -1.], [200. - 2e-8, 1.]], // Just inside the endpoint tolerance.
            [[100. + 5e-9, -1.], [100. + 5e-9, 1.]], // Too close to split.
        ]);
        let stations = graph.nodes.len();
        let split = compare_with_naive(graph, Ok(()));
        assert_eq!(split.nodes.len(), stations + 2);
        assert_eq!(split.edges.len(), 13);
    }

    #[test]
    fn crossing_candidates_keep_pair_order_on_both_axes() {
        for vertical in [false, true] {
            let mut graph = segments([
                [[100., 0.], [-100., 0.]],
                [[80., -10.], [80., 10.]],
                [[-80., -10.], [-80., 10.]],
                [[80., -5.], [70., 5.]],
            ]);
            if vertical {
                for node in &mut graph.nodes {
                    node.at.swap(0, 1);
                }
            }
            assert_eq!(crossing_candidates(&graph).collect::<Vec<_>>(), [[0, 1], [0, 2], [0, 3], [1, 3]]);
            compare_with_naive(graph, Ok(()));
        }
    }

    #[test]
    fn sparse_network_only_intersects_neighbours() {
        let groups = (0..2048).flat_map(|i| {
            let x = f64::from(i % 64) * 1000.;
            let y = f64::from(i / 64) * 1000.;
            [[[x, y], [x + 100., y + 100.]], [[x, y + 100.], [x + 100., y]]]
        });
        let graph = segments(groups.clone());
        assert!(crossing_candidates(&graph).eq((0..2048).map(|i| [2 * i, 2 * i + 1])));
        compare_with_naive(segments(groups.take(256)), Ok(()));
    }

    #[test]
    fn crossing_scan_respects_crossing_and_track_limits() {
        let grid = (1..=64).flat_map(|i| {
            let d = f64::from(i) * 10.;
            [[[0., d], [650., d]], [[d, 0.], [d, 650.]]]
        });
        let graph = segments(grid.clone());
        let stations = graph.nodes.len();
        assert_eq!(compare_with_naive(graph, Ok(())).nodes.len(), stations + MAX_CROSSINGS);
        compare_with_naive(segments(grid.chain([[[5., 0.], [5., 20.]]])), Err(Error::NoLayout));

        // The first pair requires two cuts, but there is only room for one.
        let mut graph = segments([[[0., 0.], [10., 10.]], [[0., 10.], [10., 0.]]]);
        graph.edges.resize(MAX_TRACKS - 1, Edge { ends: [0, 1], lines: vec![] });
        compare_with_naive(graph.clone(), Err(Error::NoLayout));
        graph.edges.resize(MAX_TRACKS + 1, Edge::default());
        assert_eq!(split_crossings(&mut graph), Err(Error::NoLayout));
    }

    #[test]
    fn express_uses_local_tracks_without_stopping_or_crossing_the_old_chord() {
        let net = network(
            &[[0., 0.], [500., 30.], [1000., 0.], [500., -10.], [500., 10.]],
            &[&[0, 1, 2], &[2, 0], &[3, 4], &[2, 1, 0]],
        );
        let graph = build(&net).unwrap();
        assert_eq!(graph.nodes.len(), 5);
        assert_eq!(graph.edges.len(), 3);
        assert_eq!(track(&graph, 0, 1), [0, 1, 3]);
        assert_eq!(track(&graph, 1, 2), [0, 1, 3]);
        assert_eq!(graph.nodes[1].lines, [0, 3]);
    }

    #[test]
    fn keep_the_direct_hop_when_the_corridor_is_uncertain() {
        for net in [
            network(&[[0., 0.], [500., 200.], [1000., 0.]], &[&[0, 1, 2], &[0, 2]]),
            network(&[[0., 0.], [500., 20.], [1000., 0.], [500., -20.]], &[&[0, 1, 2], &[0, 2], &[0, 3, 2]]),
            network(&[[0., 0.], [495., 70.], [1000., 0.], [505., -70.]], &[&[0, 1, 3, 2], &[0, 2]]),
            network(&[[0., 0.], [505., 0.], [1000., 0.], [495., 0.]], &[&[0, 1, 3, 2], &[0, 2]]),
        ] {
            let graph = station_graph(&net, Coordinates::new(&net)).unwrap();
            let end = graph.nodes.iter().position(|n| n.station == Some(2)).unwrap();
            assert_eq!(track(&graph, 0, end), [1]);
        }
    }

    #[test]
    fn compare_nested_express_routes_after_expanding_shorter_hops() {
        let net = network(&[[0., 0.], [300., 0.], [600., 0.], [900., 0.]], &[&[3, 0], &[0, 1, 2, 3], &[0, 2, 3]]);
        let graph = build(&net).unwrap();
        assert_eq!(graph.edges.len(), 3);
        assert!(graph.edges.iter().all(|e| e.lines == [0, 1, 2]));
        assert_eq!(graph.nodes[2].lines, [1]);
        assert_eq!(graph.nodes[3].lines, [1, 2]);

        // The extra stop is close enough to the short hop, but outside
        // the corridor of the long one.
        let net = network(&[[0., 0.], [700., 75.], [1000., 0.], [590., 95.]], &[&[0, 1, 2], &[0, 3, 1], &[0, 2]]);
        let graph = build(&net).unwrap();
        assert_eq!(track(&graph, 0, 3), [0, 1]);
        assert_eq!(track(&graph, 0, 2), [2]);
    }

    #[test]
    fn a_local_service_can_wrap_around_a_ring() {
        let net = network(&[[500., 0.], [1000., 0.], [500., 1000.], [0., 0.]], &[&[0, 1, 2, 3, 0], &[1, 3]]);
        let graph = build(&net).unwrap();
        assert_eq!(graph.edges.len(), 4);
        assert_eq!(track(&graph, 0, 1), [0, 1]);
        assert_eq!(track(&graph, 0, 3), [0, 1]);
        assert_eq!(graph.nodes[0].lines, [0]);
    }

    #[test]
    fn merge_nearby_namesakes_and_resolve_only_valid_transfers() {
        let mut net = network(&[[0., 0.], [30., 0.], [600., 0.], [900., 0.], [1200., 0.]], &[&[0, 1, 2], &[3, 1]]);
        for station in &mut net.stations[..3] {
            station.name = "Central".into();
        }
        net.links =
            [["1", "3"], ["2", "0"], ["0", "1"], ["4", "0"], ["1", "unknown"]].map(|link| link.map(str::to_owned)).to_vec();
        let graph = build(&net).unwrap();
        assert_eq!(graph.nodes.len(), 3);
        assert_eq!(graph.nodes[0].station, Some(0));
        assert_eq!(graph.nodes[0].lines, [0, 1]);
        assert_eq!(graph.nodes[1].station, Some(2));
        assert_eq!(graph.edges.len(), 2);
        assert_eq!(graph.links, [[0, 1], [0, 2]]);
        assert_eq!(graph.node_of, [Some(0), Some(0), Some(1), Some(2), None]);
    }

    #[test]
    fn keep_singletons_and_coincident_stations_but_no_self_loops() {
        let mut net = network(&[[0., 0.], [0., 0.], [200., 0.]], &[&[0, 0, 1, 1, 0], &[2], &[1], &[]]);
        let graph = build(&net).unwrap();
        assert_eq!(graph.nodes.len(), 3);
        assert_eq!(graph.nodes[1].lines, [0, 2]);
        assert_eq!(graph.nodes[2].lines, [1]);
        assert_eq!(graph.edges.len(), 1);
        assert_eq!(track(&graph, 0, 1), [0]);
        net.lines.remove(0);
        assert_eq!(build(&net).unwrap_err(), Error::Empty);
    }

    #[test]
    fn duplicate_lines_are_an_input_error() {
        let mut net = network(&[[0., 0.], [100., 0.]], &[&[0, 1]]);
        net.lines.push(net.lines[0].clone());
        assert_eq!(build(&net).unwrap_err(), Error::DuplicateId("0".into()));
    }

    #[test]
    fn limit_crossings_before_splitting_the_tracks() {
        let mut points = Vec::new();
        let mut paths = Vec::new();
        for i in 1..=240 {
            let d = f64::from(i) * 10.;
            let a = points.len();
            points.extend([[0., d], [2410., d], [d, 0.], [d, 2410.]]);
            paths.extend([[a, a + 1], [a + 2, a + 3]]);
        }
        let paths = paths.iter().map(|p| p.as_slice()).collect::<Vec<_>>();
        assert_eq!(build(&network(&points, &paths)).unwrap_err(), Error::NoLayout);
    }

    #[test]
    fn coverage_and_hops_use_the_same_platforms_as_routing() {
        use crate::{lay_out_detailed, quality, Options};
        let mut net = network(&[[0., 0.], [200., 0.], [211., 0.], [400., 0.]], &[&[0, 1, 2, 3], &[3, 2]]);
        net.stations[2].name = net.stations[1].name.clone();
        net.links.push(["1".into(), "2".into()]);
        net.lines.reverse();
        net.stations.reverse();
        let result = lay_out_detailed(&net, &Options::default()).unwrap();
        assert_eq!(result.line_of, [1, 0]);
        assert_eq!(result.station_of, [Some(2), Some(1), Some(1), Some(0)]);
        assert_eq!(result.map.stations[1].lines, [0, 1]);
        assert!(result.map.links.is_empty());
        let report = quality::measure_network(&net, &build(&net).unwrap(), &result.map);
        assert_eq!((report.stations, report.hops, report.hard_violations), (3, 2, 0));
    }

    #[test]
    fn invalid_stations_fail_before_geometry() {
        let mut net = network(&[[0., 0.], [100., 0.]], &[&[0, 1]]);
        net.stations[1].lon = f64::NAN;
        assert_eq!(build(&net).unwrap_err(), Error::NoLayout);
        net.stations[1].lon = 0.;
        net.stations[0].lat = f64::MAX;
        assert_eq!(build(&net).unwrap_err(), Error::NoLayout);
        net.stations[1].id = "0".into();
        assert_eq!(build(&net).unwrap_err(), Error::DuplicateId("0".into()));
    }

    #[test]
    fn crossing_the_date_line_takes_the_short_way() {
        let mut net = network(&[[0., 0.], [0., 0.], [0., -100.], [0., 100.]], &[&[0, 1], &[2, 3]]);
        for (station, lon) in net.stations.iter_mut().zip([179.999, -179.999, 180., -180.]) {
            station.lon = lon;
        }
        let graph = build(&net).unwrap();
        assert_eq!(graph.nodes.len(), 5);
        assert_eq!(graph.edges.len(), 4);
        assert!((graph.nodes[1].at[0] - graph.nodes[0].at[0] - 222.64).abs() < 1e-6);
        assert!((graph.nodes[4].at[0] - 111.32).abs() < 1e-6);
    }

    // Check every original hop on its own line. A crossing or walking link
    // must never be needed to switch lines to reach the next stop.
    fn check_connections(original: &Tracks, graph: &Graph) {
        let mut adjacent = vec![Vec::new(); graph.nodes.len()];
        let mut unique = BTreeSet::new();
        for Edge { ends: [a, b], lines } in &graph.edges {
            assert!(a < b && unique.insert([a, b]));
            assert!(!lines.is_empty() && lines.windows(2).all(|w| w[0] < w[1]));
            adjacent[*a].push((*b, lines));
            adjacent[*b].push((*a, lines));
        }
        for (&[from, to], lines) in original {
            for &line in lines {
                let mut stack = vec![from];
                let mut seen = vec![false; graph.nodes.len()];
                seen[from] = true;
                while let Some(n) = stack.pop() {
                    if n == to {
                        break;
                    }
                    for &(next, serving) in &adjacent[n] {
                        if !seen[next] && serving.contains(&line) {
                            seen[next] = true;
                            stack.push(next);
                        }
                    }
                }
                assert!(seen[to], "line {line} lost hop {from}-{to}");
            }
        }
    }

    fn check_crossings(graph: &Graph) {
        // Test opposite sides independently of the parameters used to split edges.
        let opposite = |a, b, c, d| {
            let axis = delta(b, a);
            cross(axis, delta(c, a)) * cross(axis, delta(d, a)) < 0.0
        };
        for (i, edge) in graph.edges.iter().enumerate() {
            let [a, b] = edge.ends.map(|n| graph.nodes[n].at);
            for other in &graph.edges[i + 1..] {
                let [c, d] = other.ends.map(|n| graph.nodes[n].at);
                assert!(!(opposite(a, b, c, d) && opposite(c, d, a, b)), "uncut tracks {:?} {:?}", edge.ends, other.ends);
            }
        }
    }

    // Reconstruct each directed track from station to station. A connectivity
    // search alone would still succeed after a wrong turn at a self-crossing.
    fn check_continuations(before: &Graph, graph: &Graph) {
        let mut expected = BTreeSet::new();
        for Edge { ends: [a, b], lines } in &before.edges {
            for &line in lines {
                expected.extend([(*a, *b, line), (*b, *a, line)]);
            }
        }
        for (edge, track) in graph.edges.iter().enumerate() {
            let [a, b] = track.ends;
            for (from, first) in [(a, b), (b, a)] {
                if graph.nodes[from].station.is_none() {
                    continue;
                }
                for &line in &track.lines {
                    let mut to = first;
                    let mut incoming = edge;
                    let mut visited = BTreeSet::new();
                    while graph.nodes[to].station.is_none() {
                        assert!(visited.insert(to));
                        let next = graph.straight_on(to, incoming, line).unwrap();
                        assert_eq!(graph.straight_on(to, next, line), Some(incoming));
                        let [x, y] = graph.edges[next].ends;
                        to = if x == to { y } else { x };
                        incoming = next;
                    }
                    assert!(expected.remove(&(from, to, line)), "unexpected continuation on line {line}");
                }
            }
        }
        assert!(expected.is_empty());
    }

    fn remaining_skips(net: &Network, input: &Services, before: &Graph) -> usize {
        let name = |node: usize| &net.stations[input.nodes[node].station.unwrap()].name;
        let mut remaining = 0;
        for (line, paths) in input.paths.iter().enumerate() {
            for (ends, routes) in local_options(paths) {
                if !before.edges.iter().any(|edge| edge.ends == ends && edge.lines.contains(&line)) {
                    continue;
                }
                let span = path_length(&input.nodes, &ends);
                let local = routes.iter().map(|route| path_length(&input.nodes, route)).fold(f64::INFINITY, f64::min);
                println!(
                    "{} {} to {} direct={span:.0}m local={local:.0}m ratio={:.3}",
                    net.lines[line].short,
                    name(ends[0]),
                    name(ends[1]),
                    local / span
                );
                remaining += 1;
            }
        }
        remaining
    }

    #[test]
    fn example_networks() {
        use crate::{lay_out, quality, Options};
        use std::{fs, time::Instant};

        for city in ["berlin", "chengdu", "guangzhou", "london", "paris", "tokyo", "vienna"] {
            let examples = concat!(env!("CARGO_MANIFEST_DIR"), "/../../examples");
            let data = match fs::read(format!("{examples}/{city}.json")) {
                Err(err) if err.kind() == std::io::ErrorKind::NotFound => continue,
                result => result.unwrap(),
            };
            let net: Network = serde_json::from_slice(&data).unwrap();
            let input = services(&net, Coordinates::new(&net)).unwrap();
            let served: BTreeSet<_> = net.lines.iter().flat_map(|l| l.paths.iter().flatten()).collect();
            let merged = served.len() - input.nodes.len();
            // Count each undirected direct track once, even for return services.
            let before = station_graph(&net, Coordinates::new(&net)).unwrap();
            compare_with_naive(before.clone(), Ok(()));
            let rerouted = input.tracks.len() - before.edges.len();
            let remaining = remaining_skips(&net, &input, &before);
            let start = Instant::now();
            let graph = build(&net).unwrap();
            let elapsed = start.elapsed();
            let crossings = graph.nodes.len() - input.nodes.len();
            check_connections(&input.tracks, &graph);
            check_continuations(&before, &graph);
            assert_eq!(graph.node_of.len(), net.stations.len());
            for (station, &node) in net.stations.iter().zip(&graph.node_of) {
                assert_eq!(node.is_some(), served.contains(&station.id));
            }
            let self_crossings = |short: &str| {
                let line = net.lines.iter().position(|l| l.short == short).unwrap();
                (before.nodes.len()..graph.nodes.len())
                    .filter(|n| graph.edges.iter().filter(|e| e.ends.contains(n) && e.lines.contains(&line)).count() == 4)
                    .count()
            };
            if city == "guangzhou" {
                assert_eq!(remaining, 0);
                assert_eq!(self_crossings("14"), 0);
                assert_eq!(self_crossings("21"), 0);
            }
            if city == "paris" {
                assert_eq!(self_crossings("7"), 1);
            }
            check_crossings(&graph);
            assert!(graph.nodes.iter().all(|n| n.at.into_iter().all(f64::is_finite)));
            for (node, before) in graph.nodes.iter().zip(&input.nodes) {
                assert_eq!(node.lines, before.lines);
            }
            assert!(graph.nodes[input.nodes.len()..].iter().all(|n| n.station.is_none() && n.lines.is_empty()));

            let map = lay_out(&net, &Options::default()).unwrap();
            let report = quality::measure_network(&net, &graph, &map);
            assert_eq!((report.missing_stations, report.missing_hops, report.extra_hops), (0, 0, 0));
            assert_eq!(report.stations, input.nodes.len());
            println!(
                "{city} nodes={} crossings={crossings} remaining={remaining} rerouted={rerouted} merged={merged} build={elapsed:.2?} {report:?}",
                graph.nodes.len()
            );
        }
    }
}
