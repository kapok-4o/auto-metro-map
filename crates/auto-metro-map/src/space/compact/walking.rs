//! Translate neighbouring runs with a station until the first fixed ring,
//! label, short interval or opposite platform uses up the available space.
use super::*;
use crate::shape::distance as length;

fn target(metres: f64, unit: f64) -> f64 {
    if metres <= 300. {
        6. * unit
    } else if metres <= 600. {
        12. * unit
    } else {
        f64::INFINITY
    }
}

fn cap(graph: &Graph, [a, b]: [usize; 2], unit: f64) -> f64 {
    target(length(graph.nodes[a].at, graph.nodes[b].at), unit)
}

// Each constraint i -> j says how far i can move before j must follow.
// A non-parallel segment translates as a unit. No turn can flip, and an
// existing short bend cannot get any shorter.
fn limits(mesh: &Mesh, graph: &Graph, names: &[(usize, label::Rect)], axis: usize) -> Limits {
    let dir = AXES[axis];
    let cross = axis ^ 1;
    let mut limits = vec![vec![]; mesh.points.len()];
    let mut objects = Vec::new();
    for (i, n) in graph.nodes.iter().enumerate() {
        if n.station.is_some() {
            objects.push(Footprint::segment(&mesh.points, [i, i], MARKER_RADIUS));
        }
    }
    for (edge, path) in graph.edges.iter().zip(&mesh.paths) {
        for &[a, b] in path.array_windows() {
            let d = delta(mesh.points[b], mesh.points[a]);
            let run = dot(d, dir);
            let parallel = dot(d, AXES[cross]).abs() < EPS;
            let floor = if a < graph.nodes.len() && b < graph.nodes.len() { 0.65 } else { 0.5 };
            let spare = if parallel { (run.abs() - floor).clamp(0., 0.4 * run.abs()) } else { 0. };
            let extension = if parallel { 0.4 * run.abs() } else { 0. };
            let [lo, hi] = if run > 0. { [a, b] } else { [b, a] };
            limits[lo].push((hi, spare));
            limits[hi].push((lo, extension));
            objects.push(Footprint::segment(&mesh.points, [a, b], 0.08 * edge.lines.len() as f64 + 0.01));
        }
    }
    for &[a, b] in &graph.links {
        // Leave enough room for both markers and never stretch another walk.
        let d = delta(mesh.points[b], mesh.points[a]);
        let x = dot(d, dir);
        let y = dot(d, AXES[cross]);
        let keep = (0.55 * 0.55 - y * y).max(0.).sqrt();
        let [lo, hi] = if x >= 0. { [a, b] } else { [b, a] };
        limits[lo].push((hi, (x.abs() - keep).max(0.)));
        limits[hi].push((lo, 0.));
    }
    objects.extend(names.iter().map(|&(i, r)| Footprint::name(i, r)));
    objects.sort_unstable_by(|a, b| a.bounds[cross][0].total_cmp(&b.bounds[cross][0]));
    for (i, a) in objects.iter().enumerate() {
        for b in objects[i + 1..].iter().take_while(|b| b.bounds[cross][0] <= a.bounds[cross][1]) {
            keep_apart(a, b, dir, &mut limits);
        }
    }
    limits
}

fn pull(mesh: &mut Mesh, graph: &Graph, names: &mut [(usize, label::Rect)], fixed: &[bool], unit: f64, axis: usize) {
    let dir = AXES[axis];
    let forward = limits(mesh, graph, names, axis);
    let mut back = vec![vec![]; mesh.points.len()];
    for (i, list) in forward.iter().enumerate() {
        for &(j, space) in list {
            back[j].push((i, space));
        }
    }
    let mut shifts = vec![0.; mesh.points.len()];
    for &ends in &graph.links {
        let goal = cap(graph, ends, unit);
        let [a, b] = ends;
        let d = delta(mesh.points[b], mesh.points[a]);
        let x = dot(d, dir) + shifts[b] - shifts[a];
        let y = dot(d, AXES[axis ^ 1]);
        let old = math::hypot(x, y);
        if old <= goal + EPS || x.abs() < 0.35 * old {
            continue;
        }
        let [lo, hi] = if x > 0. { [a, b] } else { [b, a] };
        let need = x.abs() - (goal * goal - y * y).max(0.).sqrt();
        // Existing shifts spend part of each allowance. Propagate a push
        // from either side, clipping the entire move at any pinned vertex.
        let mut left = need;
        for (start, end, sign, edges, fraction) in
            [(lo, hi, 1., &forward, 0.5), (hi, lo, -1., &back, 1.), (lo, hi, 1., &forward, 1.)]
        {
            if left < EPS || fixed[start] {
                continue;
            }
            let offset = 1. + shifts.iter().copied().map(f64::abs).fold(0., f64::max);
            let mut seed: Vec<_> = shifts.iter().map(|&v| offset + v * sign).collect();
            seed[start] += left * fraction;
            let proposed = paper::envelope(edges, seed);
            let excess = |i: usize| proposed[i] - offset - shifts[i] * sign;
            let stop = (0..shifts.len()).filter(|&i| fixed[i] || i == end).map(excess).fold(0., f64::max);
            let gain = excess(start) - stop;
            if gain <= EPS {
                continue;
            }
            left -= gain;
            for (s, p) in shifts.iter_mut().zip(proposed) {
                let step = p - offset - *s * sign - stop;
                if step > EPS {
                    *s += sign * step;
                }
            }
        }
    }
    let shift = |p: &mut Point, i: usize| {
        for k in 0..2 {
            p[k] += dir[k] * shifts[i];
        }
    };
    for (i, p) in mesh.points.iter_mut().enumerate() {
        shift(p, i);
    }
    for (i, r) in names {
        shift(&mut r.center, *i);
    }
}

// Some service cycles are assembled from open paths. The track graph
// may already have coalesced an express hop with its stopping service.
// Retain cycle members from the input stopping patterns as well.
pub(crate) fn pin_cycles(net: &Network, graph: &Graph, fixed: &mut [bool]) {
    for (edge, ring) in graph.edges.iter().zip(paper::ring_edges(graph, net.lines.len())) {
        if ring {
            for i in edge.ends {
                fixed[i] = true;
            }
        }
    }
    pin_service_cycles(net, graph, fixed);
}

fn pin_service_cycles(net: &Network, graph: &Graph, fixed: &mut [bool]) {
    let ids: BTreeMap<_, _> = net.stations.iter().zip(&graph.node_of).filter_map(|(s, &v)| Some((&s.id, v?))).collect();
    let mut hops = BTreeMap::<_, Vec<usize>>::new();
    for (line, service) in net.lines.iter().enumerate() {
        for [a, b] in service.paths.iter().flat_map(|p| p.array_windows()) {
            let (Some(&a), Some(&b)) = (ids.get(a), ids.get(b)) else { continue };
            let lines = hops.entry([a.min(b), a.max(b)]).or_default();
            if a != b && lines.last() != Some(&line) {
                lines.push(line);
            }
        }
    }
    let mut raw = Graph::default();
    raw.nodes.resize_with(graph.nodes.len(), Default::default);
    raw.edges = hops.into_iter().map(|(ends, lines)| crate::graph::Edge { ends, lines }).collect();
    for (e, ring) in raw.edges.iter().zip(paper::ring_edges(&raw, net.lines.len())) {
        if ring {
            for i in e.ends {
                fixed[i] = true;
            }
        }
    }
}

pub(crate) fn tighten(net: &Network, graph: &Graph, opts: &Options, best: &mut Candidate) {
    let old = &best.map;
    let unit = svg::Theme::default().line_width * old.pen_scale() / 1.25;
    if graph.links.is_empty()
        || !graph.station_groups.is_empty()
        || !old.continuations.is_empty()
        || !graph.links.iter().any(|&pair| {
            let [a, b] = pair.map(|i| old.stations[i].at);
            length(a, b) > cap(graph, pair, unit) + EPS
        })
    {
        return;
    }
    let Some(route) = route::from_map(graph, old) else { return };
    let Some(mut mesh) = Mesh::new(graph, &route) else { return };
    let mut fixed = vec![false; mesh.points.len()];
    for (path, ring) in mesh.paths.iter().zip(paper::ring_edges(graph, old.lines.len())) {
        if ring {
            for &i in path {
                fixed[i] = true;
            }
        }
    }
    pin_service_cycles(net, graph, &mut fixed);
    let ids = label_stops(old);
    let mut names: Vec<_> = old.labels.iter().zip(&ids).map(|(l, &i)| (i, label::name_box(l, opts.text_size))).collect();
    let original = mesh.points.clone();
    for axis in 0..4 {
        pull(&mut mesh, graph, &mut names, &fixed, unit, axis);
    }
    let moved = mesh.points.clone();
    if !graph.links.iter().any(|&[a, b]| length(moved[a], moved[b]) + EPS < length(original[a], original[b])) {
        return;
    }
    for factor in [1., 0.5, 0.25, 0.1] {
        for ((p, &q), &r) in mesh.points.iter_mut().zip(&original).zip(&moved) {
            *p = std::array::from_fn(|k| q[k] + factor * (r[k] - q[k]));
        }
        let map = shifted_map(old, &route, &mesh, &ids);
        let mut report = quality::measure_geometry(net, graph, &map, opts.text_size);
        let before = &best.report;
        if report.hard_violations != 0
            || report.score + 0.012 < before.score
            || report.labelled != before.labelled
            || report.short_bends > before.short_bends
            || report.bends != before.bends
            || report.ring_error != before.ring_error
            || report.station_swaps > before.station_swaps
            || !old.links.iter().all(|&[a, b]| length(mesh.points[a], mesh.points[b]) <= length(original[a], original[b]) + EPS)
        {
            continue;
        }
        // Row spacing and final wrapping run immediately after this pass.
        let page = svg::page_details(&map, opts.text_size, opts.target_aspect_ratio);
        if !map.protected_walks.iter().all(|p| page.walks.contains(p)) {
            continue;
        }
        report.label_fill = page.label_fill(opts.target_aspect_ratio);
        best.map = map;
        best.report = report;
        return;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::graph::{Edge, Node};

    #[test]
    fn thresholds_are_inclusive_and_measured_in_route_widths() {
        let u = 0.128;
        assert_eq!(target(300., u), 6. * u);
        assert_eq!(target(300.01, u), 12. * u);
        assert_eq!(target(600., u), 12. * u);
        assert!(target(600.01, u).is_infinite());
    }

    #[test]
    fn parallel_services_slide_together_but_a_fixed_ring_does_not_move() {
        let mut graph = Graph { links: vec![[0, 2]], ..Graph::default() };
        for i in 0..4 {
            graph.nodes.push(Node { at: [(i / 2) as f64 * 250., (i % 2) as f64 * 700.], station: Some(i), ..Node::default() });
        }
        for ends in [[0, 1], [2, 3]] {
            graph.edges.push(Edge { ends, lines: vec![0] });
        }
        let mut mesh = Mesh { points: vec![[0., 0.], [0., 2.], [2., 0.], [2., 2.]], paths: vec![vec![0, 1], vec![2, 3]] };
        let original = mesh.points.clone();
        pull(&mut mesh, &graph, &mut [], &[true; 4], 0.128, 0);
        assert_eq!(mesh.points, original);
        pull(&mut mesh, &graph, &mut [], &[true, true, false, false], 0.128, 0);
        assert_eq!(mesh.points[..2], original[..2]);
        assert!((mesh.points[2][0] - 6. * 0.128).abs() < EPS);
        assert_eq!(delta(mesh.points[3], mesh.points[2]), [0., 2.]);
    }
}
