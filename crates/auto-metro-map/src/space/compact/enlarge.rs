//! Spend space on the intervals that block larger type on a natural sheet.
use super::*;
use std::cmp::Reverse;

const SCALES: [f64; 3] = [1.2, 1.4, 1.6];
const LARGE: f64 = SCALES[2];
// Include near misses so opening one gap cannot close the next one.
const NEAR: f64 = 0.18;

struct Block {
    pair: [usize; 2],
    blocked: [bool; 3],
}

struct Survey {
    objects: Vec<Footprint>,
    conflicts: Vec<Block>,
    priority: Vec<usize>,
    hits: Vec<usize>,
}

// Each side grows about its supporting station or bend. This includes the
// offset from a station to the start of its name, not just the text width.
fn edge(object: &Footprint, at: &[Point], scale: f64, k: usize, side: usize) -> f64 {
    let node = object.support[k][side];
    let anchor = dot(at[node], AXES[k]);
    anchor + scale * (object.bounds[k][side] - anchor)
}

pub(super) fn separation(a: &Footprint, b: &Footprint, at: &[Point], scale: f64) -> (f64, [usize; 2], Point) {
    let mut best = (f64::NEG_INFINITY, [0, 0], AXES[0]);
    for (k, axis) in AXES.into_iter().enumerate() {
        for (left, right) in [(a, b), (b, a)] {
            let gap = edge(right, at, scale, k, 0) - edge(left, at, scale, k, 1);
            if gap > best.0 {
                best = (gap, [left.support[k][1], right.support[k][0]], axis);
            }
        }
    }
    best
}

impl Survey {
    fn new(mesh: &Mesh, graph: &Graph, map: &Map, size: f64) -> Self {
        Self::at_scales(mesh, graph, map, size, SCALES)
    }

    fn at_scales(mesh: &Mesh, graph: &Graph, map: &Map, size: f64, scales: [f64; 3]) -> Self {
        let at = &mesh.points;
        let n = map.stations.len();
        let pen = map.pen_scale();
        let line = if map.style == crate::Style::Transit { crate::text::pitch(size) / 2. } else { label::HALF_LINE * pen };
        // Markers and names share station order. Track vertices follow them.
        let mut objects: Vec<_> = (0..n).map(|i| Footprint::segment(at, [i; 2], label::MARKER * pen)).collect();
        objects.extend(map.labels.iter().enumerate().map(|(i, l)| Footprint::name(i, label::name_box(l, size))));
        for (path, e) in mesh.paths.iter().zip(&graph.edges) {
            objects.extend(path.array_windows().map(|&ends| Footprint::segment(at, ends, line * e.lines.len() as f64)));
        }
        let span = |o: &Footprint, k: usize| {
            [o.bounds[k][0].min(edge(o, at, scales[2], k, 0)) - NEAR, o.bounds[k][1].max(edge(o, at, scales[2], k, 1))]
        };
        let mut order: Vec<_> = objects.iter().enumerate().map(|(i, o)| (i, span(o, 0), span(o, 1))).collect();
        order.sort_by(|a, b| a.1[0].total_cmp(&b.1[0]));
        let mut counts = vec![0; n];
        let mut conflicts = Vec::new();
        for (j, &(u, x, y)) in order.iter().enumerate() {
            let a = &objects[u];
            for &(v, p, q) in &order[j + 1..] {
                if p[0] > x[1] {
                    break;
                }
                let b = &objects[v];
                if y[0] > q[1] || y[1] < q[0] || a.ends.iter().any(|i| b.ends.contains(i)) {
                    continue;
                }
                let gaps = scales.map(|s| separation(a, b, at, s).0);
                let blocked = gaps.map(|g| g < EPS);
                let hits = blocked.iter().filter(|&&hit| hit).count();
                if hits > 0 || gaps[2] < NEAR {
                    for i in [u, v] {
                        if i < n * 2 {
                            counts[i % n] += hits;
                        }
                    }
                    conflicts.push(Block { pair: [u, v], blocked });
                }
            }
        }
        conflicts.sort_by_key(|b| Reverse(b.blocked.iter().filter(|&&hit| hit).count()));
        let mut priority: Vec<_> = (0..n).collect();
        priority.sort_by_key(|&i| Reverse((counts[i], graph.nodes[i].lines.len())));
        Self { objects, conflicts, priority, hits: counts }
    }
}

// Solve all directions together. Penalize stretching long segments more heavily.
// A branch beyond an opening is free to translate as one rigid piece.
fn open(
    mesh: &Mesh,
    graph: &Graph,
    survey: &Survey,
    pinned: &[bool],
    (anchor, level, protect): (f64, f64, bool),
    slide_crossings: bool,
) -> Option<Vec<Point>> {
    use super::super::{bearing, distance, Problem};
    let mut problem =
        Problem { coords: mesh.ring_basis(graph, slide_crossings)?.expand(), goals: vec![], bounds: vec![], walks: vec![] };
    let at = &mesh.points;
    // Anchor the outer branches so a crowded intersection can borrow
    // room from a long hop without pushing the whole line off the sheet.
    for (i, p) in at.iter().enumerate() {
        for (k, &v) in p.iter().enumerate() {
            problem.prefer(&vec![(2 * i + k, 1.)], v, anchor);
        }
    }
    let mut intervals: Vec<_> = mesh
        .paths
        .iter()
        .filter(|p| p.len() == 2 && p.iter().all(|&i| i < survey.hits.len()))
        .map(|path| crate::shape::distance(at[path[0]], at[path[1]]))
        .collect();
    intervals.sort_unstable_by(f64::total_cmp);
    let pitch = quality::median(&intervals).unwrap_or_default();
    for path in &mesh.paths {
        for &ends in path.array_windows() {
            let [a, b] = ends.map(|i| at[i]);
            let dir = bearing(a, b)?;
            let row = distance(ends, dir);
            let length = dot(delta(b, a), dir);
            let crowded =
                path.len() == 2 && ends.iter().all(|&i| i < survey.hits.len()) && ends.iter().any(|&i| survey.hits[i] > 0);
            let short = pitch.min(length * 1.25);
            let goal = if length > pitch {
                length * 0.42 + pitch * 0.58
            } else if crowded {
                short
            } else {
                length
            };
            let mut minimum = if crowded { short.max(length * 0.6) } else { length.min(pitch.max(length * 0.65)) };
            // A crossing splits a through hop into multiple graph
            // edges. Leave a full cell for a short approach after fitting.
            if !protect && (path.len() > 2 || ends.iter().any(|&i| i >= survey.hits.len())) && (1. - EPS..1.15).contains(&length)
            {
                minimum = minimum.max(1.10);
            }
            problem.prefer(&row, goal, if length > pitch { 5. } else { 1. });
            problem.require(&row, minimum);
        }
    }
    for &ends in &graph.links {
        for axis in &AXES[..2] {
            let [a, b] = ends.map(|i| at[i]);
            let d = crate::shape::distance(a, b);
            let target = d.clamp(1.25, 2.1);
            problem.prefer(&distance(ends, *axis), dot(delta(b, a), *axis) * target / d, 20.);
        }
    }
    // Keep physical clearance mandatory. Let the typesetter rescue a
    // one-off name conflict by moving it or breaking it at a word boundary.
    let n = survey.hits.len();
    for contact in &survey.conflicts {
        let [a, b] = contact.pair.map(|j| &survey.objects[j]);
        let (gap, pair, axis) = separation(a, b, at, level);
        let span = dot(delta(at[pair[1]], at[pair[0]]), axis);
        if span > EPS {
            let grow = (0.06 - gap).min((LARGE - 1.) * span);
            let row = distance(pair, axis);
            let label = contact.pair.iter().any(|&i| (n..2 * n).contains(&i));
            let locked = contact.pair.iter().any(|&i| (n..2 * n).contains(&i) && pinned[i - n]);
            if !label || locked || protect && contact.blocked[0] {
                problem.require(&row, span + grow);
            } else if grow > 0. {
                let weight = if contact.blocked[0] {
                    2.
                } else if contact.blocked[1] {
                    0.5
                } else {
                    0.10
                };
                problem.prefer(&row, span + grow, weight);
            }
        }
    }
    let initial: Vec<_> = at.iter().flatten().copied().collect();
    let mut points = problem.solve_with_limit(&initial, 1.035)?;
    translate_tails(mesh, graph, survey, &mut points);
    Some(points)
}

// The solver's weak position anchors can stretch even a free tail by a
// fraction of a pixel. Peel untouched branches and restore each segment
// exactly, starting at its attachment to the moving part of the drawing.
fn translate_tails(mesh: &Mesh, graph: &Graph, survey: &Survey, points: &mut [Point]) {
    let mut adjacent = vec![Vec::new(); points.len()];
    for &[a, b] in mesh.paths.iter().flat_map(|path| path.array_windows()).chain(&graph.links) {
        adjacent[a].push(b);
        adjacent[b].push(a);
    }
    let mut fixed = vec![false; points.len()];
    for conflict in &survey.conflicts {
        if conflict.blocked.iter().any(|&b| b) {
            for j in conflict.pair {
                for i in survey.objects[j].ends {
                    fixed[i] = true;
                }
            }
        }
    }
    let mut queue: Vec<_> = (0..points.len()).filter(|&i| !fixed[i] && adjacent[i].len() == 1).collect();
    let mut tails = Vec::new();
    while let Some(i) = queue.pop() {
        if let Some(j) = adjacent[i].pop() {
            tails.push((i, j));
            adjacent[j].retain(|&k| k != i);
            if !fixed[j] && adjacent[j].len() == 1 {
                queue.push(j);
            }
        }
    }
    for (i, j) in tails.into_iter().rev() {
        let d = delta(mesh.points[i], mesh.points[j]);
        points[i] = std::array::from_fn(|k| points[j][k] + d[k]);
    }
}

struct Search<'a> {
    net: &'a Network,
    graph: &'a Graph,
    options: &'a Options,
    start: &'a Candidate,
    mesh: Mesh,
    survey: Survey,
    area: f64,
    upright: bool,
    anchors: Vec<Point>,
    // Baselines relative to their markers in units of the trial pen.
    offsets: Vec<crate::model::Label>,
}

// Small layouts have already had their individual hops repaired. Check
// straight pairs including transfer termini, which need not contribute to
// the whole-line switch count. A shared platform can move off the centre
// line at a rounded turn when the pen grows.
fn preserves_hops(graph: &Graph, before: (&Map, &[Point]), after: (&Map, &[Point]), size: f64) -> bool {
    for (edge, track) in graph.edges.iter().zip(&before.0.tracks) {
        if track.points.len() != 2 {
            continue;
        }
        let [a, b] = edge.ends;
        if a >= before.0.stations.len() || b >= before.0.stations.len() {
            continue;
        }
        let cross = |[x, y]: Point, [u, v]: Point| x * v - y * u;
        let switches = |map: &Map| {
            let dir = delta(map.stations[b].at, map.stations[a].at);
            let [u, v] = edge.ends.map(|i| cross(dir, delta(label::name_box(&map.labels[i], size).center, map.stations[i].at)));
            u.min(v) < -EPS && u.max(v) > EPS
        };
        if switches(after.0) && !switches(before.0) {
            return false;
        }
        if edge.lines.len() > 1 {
            let geo = delta(graph.nodes[b].at, graph.nodes[a].at);
            let nearest = |anchors: &[Point]| {
                let d = delta(anchors[b], anchors[a]);
                cross(geo, d).abs() <= (std::f64::consts::SQRT_2 - 1.) * dot(geo, d)
            };
            if nearest(before.1) && !nearest(after.1) {
                return false;
            }
        }
    }
    true
}

impl Search<'_> {
    fn trial(&mut self, factor: f64, opened: Option<&[Point]>) -> Option<(Map, quality::Report)> {
        let before = &self.start.map;
        let n = before.stations.len();
        let size = self.options.text_size;
        let points: Vec<_> = if let Some(end) = opened {
            let blend = if n > 200 { 1. } else { ((factor - 1.) / (LARGE - 1.)).min(1.5) };
            self.mesh.points.iter().zip(end).map(|(p, q)| std::array::from_fn(|k| p[k] + blend * (q[k] - p[k]))).collect()
        } else {
            self.mesh.points.clone()
        };
        if !points.iter().flatten().all(|x| x.is_finite())
            || super::minimum_gap(points[..n].to_vec()) < 2. * label::MARKER * factor
        {
            return None;
        }
        let small: Vec<_> = points.iter().map(|p| p.map(|v| v / factor)).collect();
        let geometry = self.mesh.routed(self.graph.nodes.len(), &small);
        let mut map = before.clone();
        map.labels.clone_from(&self.offsets);
        for (i, &point) in small.iter().take(n).enumerate() {
            let offset = map.labels[i].at;
            map.labels[i].at = std::array::from_fn(|k| point[k] + offset[k]);
            map.stations[i].at = point;
        }
        if !label::refit_larger(self.net, self.graph, &geometry, self.options, &mut map, &self.survey.priority, self.upright) {
            return None;
        }
        for (track, path) in map.tracks.iter_mut().zip(&geometry.paths) {
            track.points.clone_from(path);
        }
        let old = &self.start.report;
        // The trial is in units of the larger pen. Return to sheet units,
        // taking the extra room out of the route and pen together. Legend
        // and margins stay fixed, so measure again after each correction.
        let seed = map.labels.clone();
        let mut ink = factor;
        let mut prev = 1.;
        for _ in 0..8 {
            let ratio = ink / prev;
            for p in map.stations.iter_mut().map(|s| &mut s.at).chain(map.tracks.iter_mut().flat_map(|t| &mut t.points)) {
                *p = p.map(|v| v * ratio);
            }
            for l in &mut map.labels {
                l.at = l.at.map(|v| v * ratio);
                l.font_scale = Some(ink);
            }
            map.ink_scale = Some(ink);
            let page = svg::compact_page_details(&map, size, None)?;
            let area = page.size[0] * page.size[1];
            if area > self.area {
                if n < 20 && before.tracks.len() >= before.stations.len() {
                    return None;
                }
                prev = ink;
                ink *= (self.area / area).sqrt() * 0.998;
                if ink <= 1. {
                    return None;
                }
                continue;
            }
            let mut report = quality::measure_geometry(self.net, self.graph, &map, size);
            let fill = page.label_fill(None);
            let longest = |m: &Map| {
                m.links.iter().map(|&[a, b]| crate::shape::distance(m.stations[a].at, m.stations[b].at)).fold(0., f64::max)
            };
            let walk = if n > 150 {
                let crossed = before
                    .links
                    .iter()
                    .filter(|&&pair| !quality::walk_clear(&map, pair) && quality::walk_clear(before, pair))
                    .count();
                longest(&map) <= (longest(before) * 1.22).max(2.) + EPS && crossed == 0
            } else {
                walks_fit(before, &map)
            };
            let extra_switches = match n {
                0..=19 => 0,
                // A modest increase in type does not justify breaking
                // several more rows on a short line.
                20..=50 if ink < 1.4 => 1,
                51..=100 if ink < 1.30 => 1,
                20..=80 => 2 + n / 60,
                81..=200 => n / 60,
                _ => n / 23,
            };
            if report.hard_violations != 0
                || report.labelled != old.labelled
                || report.score + if n > 200 { 0.98 } else { 0.17 } < old.score
                || report.side_switches > old.side_switches + extra_switches
                || n < 20
                    && (report.short_bends > old.short_bends
                        || report.near_parallel > old.near_parallel + EPS
                        || !preserves_hops(self.graph, (before, &self.anchors), (&map, &page.anchors), size)
                        || report.label_flips > old.label_flips
                        || report.horizontal_ratio < old.horizontal_ratio
                        || report.score + EPS < old.score)
                || report.horizontal_ratio + 0.055 < old.horizontal_ratio
                || fill <= old.label_fill
                || !map.protected_walks.iter().all(|pair| page.walks.contains(pair))
                || !walk
            {
                return None;
            }
            // A rejected side change must not bias the next, smaller trial.
            self.offsets = seed;
            for (l, &point) in self.offsets.iter_mut().zip(&geometry.at) {
                l.at = delta(l.at, point);
            }
            report.label_fill = fill;
            return Some((map, report));
        }
        None
    }
}

pub(crate) fn fit(net: &Network, graph: &Graph, options: &Options, best: &mut Candidate) {
    let before = &best.map;
    let size = options.text_size;
    if before.ink_scale.is_some()
        || before.aspect.is_some()
        || !before.continuations.is_empty()
        || !options.label_scales.is_empty()
        || !graph.station_groups.is_empty()
        || before.labels.len() < 3
        || before.labels.len() != before.stations.len()
        || before.labels.iter().zip(&before.stations).any(|(l, s)| l.station != s.id)
    {
        return;
    }
    let Some(route) = route::from_map(graph, before) else { return };
    let Some(mesh) = Mesh::new(graph, &route) else { return };
    let survey = Survey::new(&mesh, graph, before, size);
    let n = before.stations.len();
    let needs_space = n >= 20 && survey.conflicts.iter().any(|b| b.blocked[2]);
    let pinned = if needs_space || n > 200 {
        let Some(probe) = dilate(&route, 1. / 1.36) else { return };
        label::pinned(net, graph, &probe, options, &survey.hits)
    } else {
        Vec::new()
    };
    let page = svg::page_details(before, size, None);
    let [w, h] = page.size;
    let mut offsets = before.labels.clone();
    for (l, s) in offsets.iter_mut().zip(&before.stations) {
        l.at = delta(l.at, s.at);
    }
    let mut search = Search {
        net,
        graph,
        options,
        start: best,
        mesh,
        survey,
        area: w * h * 0.9999,
        upright: false,
        anchors: page.anchors,
        offsets,
    };
    let mut winner = None;
    let mut keep = |next: (Map, quality::Report)| {
        if winner.as_ref().is_none_or(|(_, r): &(Map, quality::Report)| r.label_fill < next.1.label_fill) {
            winner = Some(next);
        }
    };
    if n > 200 {
        // Open the tightest gaps first on networks with long names.
        // Extra space at the outer stations is cheaper when hops vary widely.
        let wide = before.labels.iter().filter(|l| label::name_box(l, size).half[0] > 0.8).count() * 2 > n;
        let normal = ((0.015, 1.36, false), if best.report.spacing > 3. { 1.35 } else { 1.4 });
        let protected = if wide { ((0.015, 1.30, true), 1.4) } else { ((0.10, 1.40, false), 1.42) };
        let anchored = ((0.4, 1.50, false), 1.45);
        let close = ((0.4, 1.45, true), 1.35);
        let plans = if wide && best.report.spacing <= 3. {
            [(normal.0, 1.35), protected]
        } else if wide {
            [protected, close]
        } else if best.report.spacing > 3. {
            [normal, anchored]
        } else {
            [normal, protected]
        };
        for (settings, factor) in plans {
            let Some(points) = open(&search.mesh, graph, &search.survey, &pinned, settings, false) else { continue };
            if let Some(next) = search.trial(factor, Some(&points)) {
                let enough = next.0.pen_scale() >= 1.2;
                keep(next);
                if enough {
                    break;
                }
            }
        }
        // With the octagon fixed, a crossing next to a marker can
        // block every pen size. Keep the station spacing, let the
        // crossing slide and reconsider the tilted names on that row.
        let tilted = |l: &crate::model::Label| l.angle != 0. && l.text.iter().any(|t| t.chars().any(crate::text::cjk));
        let small = winner.as_ref().is_none_or(|(map, _)| map.pen_scale() < 1.2);
        if small && before.labels.iter().any(tilted) && paper::ring_edges(graph, before.lines.len()).contains(&true) {
            search.upright = true;
            if let Some(points) = open(&search.mesh, graph, &search.survey, &pinned, (0.4, LARGE, false), true) {
                let wider = search
                    .trial(anchored.1, Some(&points))
                    .filter(|(map, r)| map.pen_scale() >= 1.2 && r.horizontal_ratio >= best.report.horizontal_ratio);
                winner = wider.or(winner);
            }
        }
    } else {
        let opened =
            needs_space.then(|| open(&search.mesh, graph, &search.survey, &pinned, (0.015, 1.36, false), false)).flatten();
        let mut trial = |factor| {
            search
                .trial(factor, opened.as_deref())
                .or_else(|| opened.as_ref().filter(|_| n <= 100).and_then(|_| search.trial(factor, None)))
        };
        if n > 50 {
            // Reuse the same intervals at every size and stop at the first fit.
            let factors: &[f64] = if n > 100 { &[1.225, 1.1125] } else { &[1.5, 1.375, 1.25] };
            if let Some(next) = factors.iter().copied().find_map(trial) {
                keep(next);
            }
        } else {
            // Short isolated lines have room for a much larger first
            // step. Skip further trials once the pen reaches the ceiling.
            let (mut lo, mut hi) = (1., 3.);
            for _ in 0..if n < 20 { 4 } else { 5 } {
                let factor = (lo + hi) * 0.5;
                if let Some(next) = trial(factor) {
                    let enough = next.0.pen_scale() >= 2.25 || (n >= 20 && factor >= 2. && next.0.pen_scale() < 1.5);
                    keep(next);
                    if enough {
                        break;
                    }
                    lo = factor;
                } else {
                    hi = factor;
                }
            }
        }
    }
    if let Some((map, report)) = winner {
        best.map = map;
        best.report = report;
    }
}

/// Widen the intervals of a finished sheet for a heavier pen. The type
/// keeps its size and every segment its bearing. Names travel with their
/// stations, and the caller places the tight ones again.
pub(crate) fn for_pen(graph: &Graph, map: &Map, size: f64) -> Option<Map> {
    let route = route::from_map(graph, map)?;
    let mut mesh = Mesh::new(graph, &route)?;
    let survey = Survey::at_scales(&mesh, graph, map, size, [1., 1.03, 1.08]);
    if !survey.conflicts.iter().any(|b| b.blocked[0]) {
        return None;
    }
    let pinned = vec![false; map.stations.len()];
    mesh.points = open(&mesh, graph, &survey, &pinned, (0.05, 1., false), true)?;
    Some(super::shifted_map(map, &route, &mesh, &super::label_stops(map)))
}

// Reopen type on the cropped sheet without asking the interval solver
// to stretch the newly balanced terminal rows.
pub(crate) fn after_tails(net: &Network, graph: &Graph, options: &Options, best: &mut Candidate) {
    label::size_sheet(net, graph, options, best, if best.map.stations.len() < 200 { 1.12 } else { 1.20 });
}

// Solve the whole sheet together. Each segment keeps its signed bearing.
// Nearby objects retain a separating projection as the long gaps close.
pub(crate) fn pack_sheet(net: &Network, graph: &Graph, options: &Options, best: &mut Candidate, old: &mut svg::PageDetails) {
    let map = &best.map;
    let size = options.text_size;
    let pen = map.pen_scale();
    if !options.label_scales.is_empty()
        || old.size[0] * 14. <= size * pen * svg::DEFAULT_SCALE * 2600.
        || (best.report.label_fill >= 0.04 && map.stations.len() < 200)
        || map.labels.len() != map.stations.len()
        || !graph.station_groups.is_empty()
    {
        return;
    }
    let Some(route) = route::from_map(graph, map) else { return };
    let Some(mut mesh) = Mesh::new(graph, &route) else { return };
    let Some(points) = contract(&mesh, graph, map, size) else { return };
    let ids = super::label_stops(map);
    let start = mesh.points.clone();
    for fraction in [1., 0.65, 0.35] {
        for ((p, a), b) in mesh.points.iter_mut().zip(&start).zip(&points) {
            *p = std::array::from_fn(|k| a[k] + fraction * (b[k] - a[k]));
        }
        let mut next = super::shifted_map(map, &route, &mesh, &ids);
        if next.links.iter().any(|&[a, b]| {
            let length = |m: &Map| crate::shape::distance(m.stations[a].at, m.stations[b].at);
            length(&next) > length(map).max(2.) + EPS
        }) {
            continue;
        }
        let mut report = quality::measure_geometry(net, graph, &next, size);
        if report.hard_violations != 0
            && report.hard_violations
                == report.ambiguous_labels
                    + report.label_marker_overlaps
                    + report.label_track_overlaps
                    + report.label_label_overlaps
        {
            let mut trial = Candidate { map: next, report, lost: vec![], crowded: vec![] };
            label::uniform(net, graph, options, &mut trial);
            next = trial.map;
            report = trial.report;
        }
        if report.hard_violations != 0 || report.score + 1.0 < best.report.score {
            continue;
        }
        let Some(page) = svg::compact_page_details(&next, size, None) else { continue };
        report.label_fill = page.label_fill(None);
        if page.size[0] < old.size[0] * 1.035
            && report.label_fill > best.report.label_fill * 0.95
            && map.protected_walks.iter().all(|p| page.walks.contains(p))
        {
            *old = page;
            best.map = next;
            best.report = report;
            break;
        }
    }
}

fn contract(mesh: &Mesh, graph: &Graph, map: &Map, size: f64) -> Option<Vec<Point>> {
    use super::super::{bearing, distance, Problem};
    let mut problem = Problem { coords: mesh.ring_basis(graph, true)?.expand(), goals: vec![], bounds: vec![], walks: vec![] };
    let at = &mesh.points;
    let pen = map.pen_scale();
    let n = map.stations.len();
    let mut items: Vec<_> = (0..n).map(|i| Footprint::segment(at, [i; 2], 0.235 * pen)).collect();
    items.extend(map.labels.iter().enumerate().map(|(i, l)| Footprint::name(i, label::name_box(l, size))));
    for (path, edge) in mesh.paths.iter().zip(&graph.edges) {
        for &ends in path.array_windows() {
            let [a, b] = ends.map(|i| at[i]);
            let dir = bearing(a, b)?;
            let length = dot(delta(b, a), dir);
            let row = distance(ends, dir);
            let min = if ends.iter().all(|&i| i < n) { 0.92 * pen } else { 0.61 * pen };
            problem.prefer(&row, (0.57 * length).max(min).min(length), 1.);
            problem.require(&row, min.min(length).max(0.46 * length));
            items.push(Footprint::segment(at, ends, pen * (label::HALF_LINE * edge.lines.len() as f64 + 0.024)));
        }
    }
    for &ends in &graph.links {
        for &axis in &AXES[..2] {
            problem.prefer(&distance(ends, axis), dot(delta(at[ends[1]], at[ends[0]]), axis), 30.);
        }
    }
    // Reserve extra clearance in the centre while pulling distant
    // segments toward a shorter common envelope.
    let pressure = 0.2;
    let growth = 1.34;
    for (i, p) in at.iter().enumerate() {
        for (k, &v) in p.iter().enumerate() {
            problem.prefer(&vec![(2 * i + k, 1.)], v * 0.61, pressure);
        }
    }
    let reach = 3. * pen;
    items.sort_by(|a, b| a.bounds[0][0].total_cmp(&b.bounds[0][0]));
    for (i, a) in items.iter().enumerate() {
        for b in items[i + 1..].iter().take_while(|b| b.bounds[0][0] < a.bounds[0][1] + reach) {
            if b.bounds[1][0] > a.bounds[1][1] + reach
                || a.bounds[1][0] > b.bounds[1][1] + reach
                || a.ends.iter().any(|v| b.ends.contains(v))
            {
                continue;
            }
            let (gap, pair, axis) = separation(a, b, at, 1.);
            let span = dot(delta(at[pair[1]], at[pair[0]]), axis);
            if span > EPS && gap < 0.72 * span {
                let want = ((span - gap) * growth + 0.025).min(span * growth);
                problem.require(&distance(pair, axis), want);
            }
        }
    }
    // Start in the proposed envelope so slack inequalities do not
    // pull a long outer arm back to its original length.
    let initial: Vec<_> = at.iter().flatten().map(|v| v * 0.68).collect();
    let points = problem.solve_with_limit(&initial, 1.005)?;
    mesh.paths
        .iter()
        .flat_map(|p| p.array_windows())
        .all(|&[a, b]| bearing(at[a], at[b]) == bearing(points[a], points[b]))
        .then_some(points)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::MapStation;

    #[test]
    fn enlarged_names_share_the_original_sheet() {
        use crate::model::{Line, Station};
        let points: Vec<_> = (0..24).map(|i| [0., i as f64 * 2.]).collect();
        let ids: Vec<_> = (0..points.len()).map(|i| format!("{i:02}")).collect();
        let net = Network {
            stations: points
                .iter()
                .zip(&ids)
                .map(|(&[x, y], id)| Station {
                    id: id.clone(),
                    name: format!("Oak {id}"),
                    lon: x,
                    lat: -y * 0.01,
                    ..Station::default()
                })
                .collect(),
            lines: vec![Line { id: "R".into(), paths: vec![ids], ..Line::default() }],
            ..Network::default()
        };
        let graph = crate::graph::build(&net).unwrap();
        let at: Vec<_> = graph.nodes.iter().map(|n| points[n.station.unwrap()]).collect();
        let paths = graph.edges.iter().map(|e| e.ends.map(|i| at[i]).to_vec()).collect();
        let options = Options::default();
        let mut candidate = Candidate::measure(&net, &graph, &Routed { at, paths }, &options, &[]);
        let page = svg::page_details(&candidate.map, options.text_size, None);
        candidate.report.label_fill = page.label_fill(None);
        let switches = candidate.report.side_switches;
        fit(&net, &graph, &options, &mut candidate);
        let map = &candidate.map;
        let scale = map.ink_scale.expect("room on a vertical line");
        assert!(scale > 1.);
        assert!(map.labels.iter().all(|l| l.font_scale == Some(scale)));
        assert!(candidate.report.side_switches <= switches);
        assert_eq!(candidate.report.labelled, points.len());
        assert_eq!(candidate.report.hard_violations, 0);
        let after = svg::page_details(map, options.text_size, None);
        assert!(after.size[0] * after.size[1] <= page.size[0] * page.size[1]);
        assert!(after.label_fill(None) > page.label_fill(None));
        let restored: Map = serde_json::from_slice(&serde_json::to_vec(map).unwrap()).unwrap();
        assert_eq!(svg::render(&restored, &svg::Theme::default()), svg::render(map, &svg::Theme::default()));
        let measured = quality::measure_network(&net, &graph, &restored);
        assert_eq!(measured.label_fill, candidate.report.label_fill);
    }

    #[test]
    fn recurring_obstructions_are_ranked_ahead_of_single_hits() {
        let points = vec![[0., 0.], [0.60, 0.], [1.12, 0.], [1.56, 0.]];
        let map =
            Map { stations: points.iter().map(|&at| MapStation { at, ..Default::default() }).collect(), ..Default::default() };
        let graph = Graph {
            nodes: points
                .iter()
                .enumerate()
                .map(|(i, &at)| crate::graph::Node { station: Some(i), at, lines: vec![0] })
                .collect(),
            ..Graph::default()
        };
        let mesh = Mesh { points, paths: vec![] };
        let survey = Survey::new(&mesh, &graph, &map, 0.3);
        let conflicts: Vec<_> = survey.conflicts.iter().map(|b| (b.pair, b.blocked)).collect();
        assert_eq!(conflicts, [([2, 3], [true, true, true]), ([1, 2], [false, true, true]), ([0, 1], [false, false, true])]);
        assert_eq!(survey.hits, [1, 3, 5, 3]);
        assert_eq!(survey.priority, [2, 1, 3, 0]);
    }
}
