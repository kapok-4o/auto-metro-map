use super::*;
use model::Point;
use quality::Contact;

/// Route the network through the normal grid stage and return the editable
/// geometry before station spacing and labels are placed.
pub fn export_route(network: &Network, options: &Options) -> Result<RouteSkeleton, LayoutError> {
    let (sorted, graph, _) = super::prepare_layout(network, options)?;
    let natural = options.target_aspect_ratio.map(|_| Options { target_aspect_ratio: None, ..options.clone() });
    let natural_options = natural.as_ref().unwrap_or(options);
    let targets = shape::plan(&graph, natural_options);
    let routed = route::trial(&graph, &targets, natural_options, 0)?;
    skeleton(&sorted, &graph, &routed)
}

/// Load an edited route and continue at station spacing, without running the
/// route search again.
pub fn lay_out_with_route(network: &Network, input: &RouteSkeleton, options: &Options) -> Result<Layout, RouteError> {
    let (sorted, graph, requests) = super::prepare_layout(network, options).map_err(RouteError::Layout)?;
    let routed = validate(&sorted, &graph, input)?;
    let search_options =
        if options.style == Style::Schematic { Options { style: Style::Classic, ..options.clone() } } else { options.clone() };
    let natural = search_options.target_aspect_ratio.map(|_| Options { target_aspect_ratio: None, ..search_options.clone() });
    let natural_options = natural.as_ref().unwrap_or(&search_options);
    let natural_sheet = options.target_aspect_ratio.is_none()
        && options.label_scales.is_empty()
        && requests.is_empty()
        && !options.bilingual
        && graph.station_groups.is_empty();
    let candidate = super::space_route(&sorted, &graph, &routed, natural_options, &requests, natural_sheet);
    let prepared = super::fit_route(&sorted, &graph, &search_options, natural_options, &requests, candidate, false)?;
    let candidate = super::fit_paper(&sorted, &graph, &search_options, &requests, prepared, false);
    let mut result = super::finish_drawing(network, &sorted, &graph, &search_options, &requests, candidate, natural_sheet)
        .map_err(RouteError::Layout)?;
    result.map.water = water::place(&sorted, &graph, &result.map, options);
    Ok(super::finalize_layout(network, &sorted, &graph, options, result))
}

fn skeleton(network: &Network, graph: &graph::Graph, routed: &route::Routed) -> Result<RouteSkeleton, LayoutError> {
    let geographic_targets: Vec<_> = graph.nodes.iter().map(|node| node.at).collect();
    let rotation = route::rotation_order(graph, &geographic_targets)?;
    let stations = station_ids(network, graph);
    let nodes = graph
        .nodes
        .iter()
        .enumerate()
        .zip(stations)
        .map(|((id, node), stations)| RouteNode {
            id,
            stations,
            crossing: node.station.is_none(),
            at: routed.at[id],
            geographic_at: node.at,
        })
        .collect();
    let edges = graph
        .edges
        .iter()
        .enumerate()
        .map(|(id, edge)| RouteEdge {
            id,
            ends: edge.ends,
            lines: edge.lines.iter().map(|&line| network.lines[line].id.clone()).collect(),
            path: routed.paths[id].clone(),
        })
        .collect();
    Ok(RouteSkeleton { nodes, edges, links: graph.links.clone(), rotation })
}

fn station_ids(network: &Network, graph: &graph::Graph) -> Vec<Vec<String>> {
    let mut ids = vec![Vec::new(); graph.nodes.len()];
    for (station, &node) in network.stations.iter().zip(&graph.node_of) {
        if let Some(node) = node {
            ids[node].push(station.id.clone());
        }
    }
    ids
}

const EPS: f64 = 1e-7;
const MAX_DEVIATION: f64 = 0.001;
// Half a unit in the sixth decimal place, plus floating-point roundoff.
const ROUNDING: f64 = 0.5e-6 + 1e-10;
const MAX_ERRORS: usize = 50;

fn same(a: Point, b: Point) -> bool {
    a.into_iter().zip(b).all(|(x, y)| (x - y).abs() <= EPS)
}

fn matches_rounded(a: Point, b: Point) -> bool {
    a.into_iter().zip(b).all(|(x, y)| (x - y).abs() <= ROUNDING)
}

fn finite(p: Point) -> bool {
    p.into_iter().all(f64::is_finite)
}

#[derive(Default)]
struct Problems(Vec<String>);

impl Problems {
    fn full(&self) -> bool {
        self.0.len() >= MAX_ERRORS
    }

    fn add(&mut self, message: String) {
        if !self.full() {
            self.0.push(message);
        }
    }
}

// A crossing can move or rotate. The two halves of each through track
// must still alternate with the halves of the other track.
fn check_crossing_order(graph: &graph::Graph, routed: &route::Routed, node: usize, expected: &[usize], errors: &mut Problems) {
    let Some(&at) = routed.at.get(node) else { return };
    let mut rays = Vec::with_capacity(expected.len());
    for &id in expected {
        let Some(path) = routed.paths.get(id) else { return };
        if path.len() < 2 {
            return;
        }
        let next = if graph.edges[id].ends[0] == node { path[1] } else { path[path.len() - 2] };
        let angle = crate::math::atan2(next[1] - at[1], next[0] - at[0]);
        rays.push((angle, id));
    }
    rays.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut actual: Vec<_> = rays.into_iter().map(|(_, id)| id).collect();
    let Some(start) = actual.iter().position(|&id| id == expected[0]) else { return };
    actual.rotate_left(start);
    if actual != expected && !actual[1..].iter().rev().eq(&expected[1..]) {
        errors.add(format!(
            "crossing node {node} at {at:?} has edges {actual:?}, expected cyclic order {expected:?} or its reverse"
        ));
    }
}

fn validate(network: &Network, graph: &graph::Graph, input: &RouteSkeleton) -> Result<route::Routed, RouteError> {
    let mut errors = Problems::default();
    let stations = station_ids(network, graph);
    let targets: Vec<_> = graph.nodes.iter().map(|node| node.at).collect();
    let rotation =
        route::rotation_order(graph, &targets).map_err(|_| RouteError::Invalid("the graph has no planar rotation".into()))?;

    for (kind, actual, expected) in [
        ("node", input.nodes.len(), graph.nodes.len()),
        ("edge", input.edges.len(), graph.edges.len()),
        ("walking link", input.links.len(), graph.links.len()),
        ("rotation row", input.rotation.len(), rotation.len()),
    ] {
        if actual != expected {
            errors.add(format!("route {kind} count {actual}, expected {expected}"));
        }
    }
    for (id, expected) in graph.nodes.iter().enumerate() {
        if errors.full() {
            break;
        }
        let Some(node) = input.nodes.get(id) else {
            errors.add(format!("missing node {id} at geographic {:?}", expected.at));
            continue;
        };
        let at = node.at;
        if node.id != id {
            errors.add(format!("node {id} at {at:?} has id {}", node.id));
        }
        if node.stations != stations[id] {
            errors.add(format!("node {id} at {at:?} stations {:?}, expected {:?}", node.stations, stations[id]));
        }
        if node.crossing != expected.station.is_none() {
            errors.add(format!("node {id} at {at:?} has the wrong crossing flag"));
        }
        if !finite(at) {
            errors.add(format!("node {id} at {at:?} has a non-finite coordinate"));
        }
        if !matches_rounded(node.geographic_at, expected.at) {
            errors.add(format!("node {id} at {at:?} geographic coordinate {:?}, expected {:?}", node.geographic_at, expected.at));
        }
        if input.rotation.get(id) != Some(&rotation[id]) {
            errors.add(format!("node {id} at {at:?} rotation {:?}, expected {:?}", input.rotation.get(id), rotation[id]));
        }
    }
    for (id, expected) in graph.links.iter().enumerate() {
        if errors.full() {
            break;
        }
        if input.links.get(id) != Some(expected) {
            let points = expected.map(|n| input.nodes.get(n).map(|node| node.at));
            errors.add(format!("walking link {id} {:?}, expected nodes {expected:?} at {points:?}", input.links.get(id)));
        }
    }
    let mut needs_snap = false;
    for (id, expected) in graph.edges.iter().enumerate() {
        if errors.full() {
            break;
        }
        let Some(edge) = input.edges.get(id) else {
            errors.add(format!("missing edge {id} between nodes {:?}", expected.ends));
            continue;
        };
        let points = expected.ends.map(|n| input.nodes.get(n).map(|node| node.at));
        if edge.id != id {
            errors.add(format!("edge {id} at {points:?} has id {}", edge.id));
        }
        if edge.ends != expected.ends {
            errors.add(format!("edge {id} ends {:?}, expected nodes {:?} at {points:?}", edge.ends, expected.ends));
        }
        let lines: Vec<_> = expected.lines.iter().map(|&line| network.lines[line].id.as_str()).collect();
        if edge.lines != lines {
            errors.add(format!("edge {id} at {points:?} lines {:?}, expected {lines:?}", edge.lines));
        }
        if edge.path.len() < 2 {
            errors.add(format!("edge {id} between nodes {:?} at {points:?} needs at least two points", expected.ends));
        }
        for (end, point) in [edge.path.first(), edge.path.last()].into_iter().enumerate() {
            if let (Some(&point), Some(at)) = (point, points[end]) {
                needs_snap |= point != at;
                if !matches_rounded(point, at) {
                    errors.add(format!("edge {id} endpoint {end} at {point:?} misses node {} at {at:?}", expected.ends[end]));
                }
            }
        }
        for (segment, pair) in edge.path.windows(2).enumerate() {
            if errors.full() {
                break;
            }
            let (a, b) = (pair[0], pair[1]);
            if !finite(a) || !finite(b) {
                errors.add(format!("edge {id} segment {segment} {a:?} to {b:?} has a non-finite coordinate"));
            } else if !finite([b[0] - a[0], b[1] - a[1]]) {
                errors.add(format!("edge {id} segment {segment} {a:?} to {b:?} has a non-finite displacement"));
            } else if same(a, b) {
                errors.add(format!("edge {id} segment {segment} {a:?} to {b:?} has zero length"));
            } else {
                let (_, deviation) = space::nearest_step(a, b);
                if deviation > MAX_DEVIATION + 1e-12 {
                    errors.add(format!(
                        "edge {id} segment {segment} {a:?} to {b:?} is {deviation:.12} cells off the nearest of the eight directions (limit {MAX_DEVIATION})"
                    ));
                }
                needs_snap |= deviation > 0.;
            }
        }
    }
    let mut routed = route::Routed {
        at: input.nodes.iter().map(|node| node.at).collect(),
        paths: input.edges.iter().map(|edge| edge.path.clone()).collect(),
    };
    if needs_snap && errors.0.is_empty() {
        routed = snap(graph, input, routed, &mut errors)?;
    }
    for (id, order) in rotation.iter().enumerate() {
        if graph.nodes[id].station.is_none() && order.len() >= 4 {
            check_crossing_order(graph, &routed, id, order, &mut errors);
        }
    }
    check_crossings(graph, &routed, &mut errors);
    if !errors.0.is_empty() {
        return Err(RouteError::Invalid(errors.0.join("\n")));
    }
    Ok(routed)
}

fn snap(
    graph: &graph::Graph,
    input: &RouteSkeleton,
    mut routed: route::Routed,
    errors: &mut Problems,
) -> Result<route::Routed, RouteError> {
    // Use the same endpoint for every incident path, even if the file
    // rounded its copy of the node differently.
    for (path, edge) in routed.paths.iter_mut().zip(&graph.edges) {
        let [a, b] = edge.ends;
        path[0] = routed.at[a];
        *path.last_mut().unwrap() = routed.at[b];
    }
    let snapped = space::snap_bearings(graph, &routed)
        .ok_or_else(|| RouteError::Invalid("could not align the route to the eight directions".into()))?;
    // A very short segment must not collapse or reverse during projection.
    for (edge, path) in input.edges.iter().zip(&snapped.paths) {
        for (segment, (&[a, b], &[p, q])) in edge.path.array_windows().zip(path.array_windows()).enumerate() {
            if same(p, q) || space::bearing(p, q).is_none() || space::nearest_step(a, b).0 != space::nearest_step(p, q).0 {
                errors.add(format!(
                    "edge {} segment {segment} {a:?} to {b:?} cannot keep its direction after snapping to {p:?} and {q:?}",
                    edge.id
                ));
            }
        }
    }
    Ok(snapped)
}

fn check_crossings(graph: &graph::Graph, routed: &route::Routed, errors: &mut Problems) {
    // Use graph indices even for a malformed file. Never index by an unchecked input ID.
    let mut segments: Vec<(usize, usize, [Point; 2])> = Vec::new();
    for (edge, path) in routed.paths.iter().take(graph.edges.len()).enumerate() {
        for (part, pair) in path.windows(2).enumerate() {
            if errors.full() {
                return;
            }
            let ab = [pair[0], pair[1]];
            if !ab.into_iter().all(finite) || same(ab[0], ab[1]) {
                continue;
            }
            for &(other, index, cd) in &segments {
                if errors.full() {
                    return;
                }
                let contact = quality::track_contact(ab, cd);
                let point = match contact {
                    Contact::Overlap => {
                        errors.add(format!("edge {other} segment {index} {cd:?} overlaps edge {edge} segment {part} {ab:?}"));
                        continue;
                    }
                    Contact::Point(p) => p,
                    Contact::None => {
                        // Collinear segments can touch only at a common endpoint.
                        // Keep both coordinates of that endpoint, including on diagonals.
                        let Some(p) = ab.into_iter().find(|&p| cd.into_iter().any(|q| same(p, q))) else { continue };
                        p
                    }
                };
                if edge == other {
                    if index + 1 == part {
                        continue;
                    }
                } else if graph.edges[edge].ends.iter().any(|&node| {
                    graph.edges[other].ends.contains(&node) && routed.at.get(node).is_some_and(|&at| same(at, point))
                }) {
                    continue;
                }
                errors.add(format!("edge {other} segment {index} crosses edge {edge} segment {part} at {point:?}"));
            }
            segments.push((edge, part, ab));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn snap_keeps_shared_endpoints_and_bends_on_their_bearings() {
        let network: Network = serde_json::from_str(include_str!("../../../examples/tiny.json")).unwrap();
        let options = Options::default();
        let (sorted, graph, _) = prepare_layout(&network, &options).unwrap();
        let mut route = export_route(&network, &options).unwrap();
        // The four-way junction is offset by exactly 0.001 on both axes.
        // Edge 0 is diagonal: its perpendicular error is 0.0013 / sqrt(2).
        route.nodes[0].at = [0., 0.0013];
        route.nodes[1].at = [3.001, 3.001];
        route.nodes[7].at = [9., 2.];
        for edge in &mut route.edges {
            edge.path = edge.ends.map(|id| route.nodes[id].at).to_vec();
        }
        route.edges[7].path.insert(1, [8., 3.0005]);
        let routed = validate(&sorted, &graph, &route).unwrap();
        for (edge, path) in route.edges.iter().zip(&routed.paths) {
            let [a, b] = edge.ends;
            assert_eq!(path[0], routed.at[a]);
            assert_eq!(*path.last().unwrap(), routed.at[b]);
            assert_eq!(path.len(), edge.path.len());
            for &[p, q] in path.array_windows() {
                let dx = (p[0] - q[0]).abs();
                let dy = (p[1] - q[1]).abs();
                assert!(dx.min(dy).min((dx - dy).abs()) < 1e-12);
            }
        }
    }
}
