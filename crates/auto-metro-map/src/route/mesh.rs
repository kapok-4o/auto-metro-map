use super::*;

// A completely collapsed target cloud carries no directions. Recover
// an initial spacing from the geographical embedding in that case.
fn geographic_seed(g: &Graph) -> Option<Vec<Point>> {
    let mut hops: Vec<_> = g
        .edges
        .iter()
        .map(|e| {
            let [a, b] = e.ends.map(|i| g.nodes[i].at);
            crate::math::hypot(a[0] - b[0], a[1] - b[1])
        })
        .filter(|d| d.is_finite() && *d > 0.)
        .collect();
    if hops.is_empty() {
        return None;
    }
    let k = hops.len() / 2;
    let unit = *hops.select_nth_unstable_by(k, f64::total_cmp).1;
    let base: Point = std::array::from_fn(|k| g.nodes.iter().map(|v| v.at[k]).fold(f64::INFINITY, f64::min));
    Some(g.nodes.iter().map(|v| std::array::from_fn(|k| ((v.at[k] - base[k]) / unit).min(1000000.))).collect())
}

// A single very short hop can make the shape stage enlarge the whole
// city. Keep a local move comparable to a typical hop in either extreme.
fn spread(g: &Graph, targets: &[Point]) -> Vec<Point> {
    let mut targets: Vec<_> = targets.iter().map(|p| p.map(|x| x.clamp(-1000000., 1000000.))).collect();
    let mut lengths: Vec<_> = g
        .edges
        .iter()
        .map(|e| {
            let [a, b] = e.ends.map(|i| targets[i]);
            crate::math::hypot(a[0] - b[0], a[1] - b[1])
        })
        .collect();
    if !lengths.is_empty() {
        let k = lengths.len() / 2;
        let typical = *lengths.select_nth_unstable_by(k, f64::total_cmp).1;
        if typical < 1e-8 {
            if let Some(seed) = geographic_seed(g) {
                return seed;
            }
        }
        if !(0.8..=2.0).contains(&typical) {
            let centre: Point = std::array::from_fn(|i| targets.iter().map(|p| p[i]).sum::<f64>() / targets.len() as f64);
            for p in &mut targets {
                *p = std::array::from_fn(|i| (centre[i] + (p[i] - centre[i]) / typical.max(0.01)).clamp(-1000000., 1000000.));
            }
        }
    }
    targets
}

pub(super) struct Chain {
    pub(super) nodes: Vec<usize>,
    pub(super) edges: Vec<usize>,
}

#[derive(Clone, Copy, Default)]
pub(super) struct End {
    pub(super) chain: usize,
    pub(super) far: usize,
    pub(super) slot: usize,
    pub(super) side: usize,
}

#[derive(Default)]
pub(super) struct Junction {
    pub(super) ends: Vec<End>,
    pub(super) crossing: bool,
    pub(super) terminal: bool,
    pub(super) elbow: bool,
    pub(super) align_first: bool,
    // Coordinate of the target to hold once the trunk settles.
    pub(super) guide: Option<(usize, f64)>,
    pub(super) trunk: bool,
    pub(super) returns: [u8; 8],
    pub(super) through: [u8; 8],
    pub(super) branch: [u8; 8],
    pub(super) preferred: [u8; 8],
    pub(super) fixed: bool,
    pub(super) allowed: [u8; 8],
}

// On an open line a single long approach can set the bearing of the
// whole chain, even reversing the stops beyond it. Keep the join if
// the approach outweighs the rest and turns by more than one octant.
fn elbow(g: &Graph, nodes: &[usize]) -> Option<usize> {
    let last = nodes.len() - 1;
    // On a short independent chain, pivot_tail can check every hop and
    // the new segment against nearby track. Splitting it here would hide
    // the far terminus from that check and let refinement undo the turn.
    if last <= super::PIVOT_HOPS {
        return None;
    }
    let point = |i: usize| g.nodes[nodes[i]].at;
    let length = |i| crate::shape::distance(point(i), point(i + 1));
    let total = (0..last).map(length).sum::<f64>();
    let cut = if length(0) > total / 2. {
        1
    } else if length(last - 1) > total / 2. {
        last - 1
    } else {
        return None;
    };
    let [x, y] = point(cut);
    let [a, b] = point(0);
    let [c, d] = point(last);
    let (u, v) = (x - a, y - b);
    let (s, t) = (c - x, d - y);
    (u * s + v * t < (u * t - v * s).abs()).then_some(cut)
}

// Split parallel chains so that a move never changes two ports at
// the same neighbour. This also leaves room to draw small faces.
fn contract(
    g: &Graph,
    adj: &[Vec<usize>],
    targets: &mut [Point],
    corners: &mut [bool],
    junctions: &mut [Junction],
) -> Vec<Chain> {
    let n = g.nodes.len();
    // A walking transfer is a junction even if only one train calls.
    // Interpolation along a contracted chain would lose its position.
    let mut linked = vec![false; n];
    for [a, b] in walks(g) {
        linked[a] = true;
        linked[b] = true;
    }
    let keep: Vec<_> = adj
        .iter()
        .enumerate()
        .map(|(i, r)| corners[i] || linked[i] || r.len() != 2 || g.nodes[i].station.is_none() || g.nodes[i].lines.len() > 1)
        .collect();
    let mut visited = vec![false; g.edges.len()];
    let mut runs = Vec::new();
    let mut copies = std::collections::BTreeMap::new();
    // Start with junctions. The second pass finds isolated cycles.
    for i in (0..n).filter(|&v| keep[v]).chain(0..n) {
        for &edge in &adj[i] {
            if visited[edge] {
                continue;
            }
            let mut nodes = vec![i];
            let mut edges = Vec::new();
            let (mut v, mut e) = (i, edge);
            loop {
                visited[e] = true;
                edges.push(e);
                v = other(g, e, v);
                nodes.push(v);
                if keep[v] || v == i {
                    break;
                }
                e = if adj[v][0] == e { adj[v][1] } else { adj[v][0] };
            }
            let pair = [i.min(v), i.max(v)];
            *copies.entry(pair).or_insert(0usize) += 1;
            runs.push((pair, Chain { nodes, edges }));
        }
    }
    let mut chains = Vec::new();
    for (pair, run) in runs {
        let len = run.edges.len();
        let mut cuts = vec![0];
        if pair[0] == pair[1] {
            let count = len.min(8);
            cuts.extend((1..count).map(|j| (j * len + count / 2) / count));
            if circular_guide(&run.nodes, &cuts, targets) {
                for &j in &cuts {
                    corners[run.nodes[j]] = true;
                }
            }
        } else if len > 1 && copies[&pair] > 1 {
            cuts.push(len / 2);
        } else if len > 1 && pair.iter().all(|&v| adj[v].len() == 1 && !linked[v]) {
            if let Some(cut) = elbow(g, &run.nodes) {
                junctions[run.nodes[cut]].elbow = true;
                cuts.push(cut);
            }
        }
        if cuts.len() == 1 {
            chains.push(run);
            continue;
        }
        cuts.push(len);
        for w in cuts.windows(2) {
            let (a, b) = (w[0], w[1]);
            chains.push(Chain { nodes: run.nodes[a..=b].to_vec(), edges: run.edges[a..b].to_vec() });
        }
    }
    chains
}

pub(super) fn walks(g: &Graph) -> impl Iterator<Item = [usize; 2]> + '_ {
    g.links.iter().copied().filter(|&[a, b]| a != b && a < g.nodes.len() && b < g.nodes.len())
}

pub(super) struct Mesh {
    pub(super) walks: Vec<[usize; 2]>,
    pub(super) walk_degree: Vec<usize>,
    pub(super) pinned: bool,
    pub(super) isolated: Vec<usize>,
    pub(super) corners: Vec<bool>,
    pub(super) junctions: Vec<Junction>,
    pub(super) chains: Vec<Chain>,
    pub(super) active: Vec<usize>,
    pub(super) targets: Vec<Point>,
    pub(super) heading: Vec<Point>,
    pub(super) pins: Vec<Option<u8>>,
}

impl Mesh {
    pub(super) fn new(g: &Graph, targets: &[Point], adj: &[Vec<usize>], rings: &[Vec<usize>], scale: f64) -> Self {
        let fit = RingFit::new(g, adj, rings, None);
        Self::fitted(g, targets, adj, rings, scale, &fit)
    }

    pub(super) fn fitted(
        g: &Graph,
        targets: &[Point],
        adj: &[Vec<usize>],
        rings: &[Vec<usize>],
        scale: f64,
        fit: &RingFit<'_>,
    ) -> Self {
        let n = g.nodes.len();
        let mut corners = ring_corners(g, targets);
        let mut targets = spread(g, targets);
        let mut pins = vec![None; g.edges.len()];
        // Take one centre before any of the surrounding lines are displaced.
        let centre = fit.nested.then(|| {
            let inner = rings.last().unwrap();
            std::array::from_fn(|k| inner.iter().map(|&v| targets[v][k]).sum::<f64>() / inner.len() as f64)
        });
        for i in 0..rings.len() {
            let ring = &rings[if fit.nested { rings.len() - 1 - i } else { i }];
            let frame = fit.frame(centre, i);
            if fit_ring(g, adj, ring, &mut targets, scale, &mut pins, frame) {
                for &v in ring {
                    corners[v] = true;
                }
            }
        }
        if let Some(outer) = fit.crossing {
            if fit_cross(g, adj, &rings[0], outer, &mut targets, scale, &mut pins) {
                for &v in outer {
                    corners[v] = true;
                }
            }
        }
        let isolated = adj.iter().enumerate().filter_map(|(i, row)| row.is_empty().then_some(i)).collect();
        // A branch may leave the ring and rejoin it. Keep a stop near
        // crowded junctions so its course can turn more than once.
        let mut keep = corners.clone();
        if let Some(v) = fit.detour {
            keep[v] = true;
        }
        for ring in rings {
            for &v in ring {
                // A chord between fixed stations cannot use the same
                // straight side as the ring. Keep its intermediate stop
                // mobile so both approaches can take a separate port.
                for &e in &adj[v] {
                    let w = other(g, e, v);
                    if !corners[w] && adj[w].len() == 2 && adj[w].iter().any(|&f| f != e && corners[other(g, f, w)]) {
                        keep[w] = true;
                    }
                }
                if adj[v].len() >= 5 {
                    for &e in &adj[v] {
                        let w = other(g, e, v);
                        if adj[w].len() == 2 && adj[w].iter().any(|&f| f != e && adj[other(g, f, w)].len() == 2) {
                            keep[w] = true;
                        }
                    }
                }
            }
        }
        let mut junctions: Vec<_> = (0..n).map(|_| Junction::default()).collect();
        let cuts = if rings.is_empty() { &mut corners } else { &mut keep };
        let chains = contract(g, adj, &mut targets, cuts, &mut junctions);
        let mut active = Vec::new();
        for (c, chain) in chains.iter().enumerate() {
            let last = chain.edges.len();
            for side in 0..2 {
                let (a, b) = if side == 0 { (0, last) } else { (last, 0) };
                let (v, far) = (chain.nodes[a], chain.nodes[b]);
                let pos = |x: usize, e| adj[x].iter().position(|&k| k == e).unwrap_or_default();
                let slot = pos(far, chain.edges[b.saturating_sub(1)]);
                let j = pos(v, chain.edges[a.saturating_sub(1)]);
                let row = &mut junctions[v];
                if row.ends.is_empty() {
                    active.push(v);
                    row.ends.resize(adj[v].len(), End::default());
                }
                row.ends[j] = End { chain: c, far, slot, side };
                let p = g.nodes[v].at;
                let q = g.nodes[other(g, adj[v][j], v)].at;
                row.preferred[j] = ((angle(p, q) / std::f64::consts::FRAC_PI_4).round() as i32).rem_euclid(8) as u8;
            }
        }
        for &v in &active {
            let row = &mut junctions[v];
            row.continuations(g, adj, v);
            // Count the free directions between fixed ring arms, including
            // the interval that wraps across the start of the row.
            row.fixed = adj[v].iter().any(|&e| pins[e].is_some());
            if !row.fixed {
                continue;
            }
            let deg = adj[v].len();
            let mut previous = None;
            for i in 0..2 * deg {
                let j = i % deg;
                let e = adj[v][j];
                if pins[e].is_none() {
                    continue;
                }
                let a = targets[v].map(|x| (x * scale).round() as i32);
                let b = targets[other(g, e, v)].map(|x| (x * scale).round() as i32);
                let p = Path::new(a, b, 0, pins[e].is_some_and(|d| (d % 2 == 1) == (g.edges[e].ends[0] == v)));
                let dir = p.dirs[0];
                if let Some((first, start)) = previous {
                    let free = (dir + 8 - start) % 8;
                    for k in first + 1..i {
                        for off in (k - first)..=usize::from(free).saturating_sub(i - k) {
                            row.allowed[k % deg] |= 1 << ((usize::from(start) + off) % 8);
                        }
                    }
                }
                previous = Some((i, dir));
            }
        }
        // At this point only the parity of a pinned direction matters:
        // reversing a folded edge swaps its axial and diagonal runs.
        for c in &chains {
            let e = c.edges[0];
            if g.edges[e].ends[0] != c.nodes[0] {
                if let Some(d) = &mut pins[e] {
                    *d ^= 1;
                }
            }
        }
        let heading = chains
            .iter()
            .map(|c| {
                let a = g.nodes[c.nodes[0]].at;
                let b = g.nodes[c.nodes[c.edges.len()]].at;
                let [dx, dy] = [b[0] - a[0], b[1] - a[1]];
                let d = crate::math::hypot(dx, dy);
                if d > 0. && d.is_finite() {
                    [dx / d, dy / d]
                } else {
                    [0.; 2]
                }
            })
            .collect();
        let walks: Vec<_> = walks(g).collect();
        let mut walk_degree = vec![0; n];
        for &[a, b] in &walks {
            walk_degree[a] += 1;
            walk_degree[b] += 1;
        }
        let pinned = pins.iter().any(Option::is_some);
        Self { walks, walk_degree, pinned, isolated, corners, junctions, chains, active, targets, heading, pins }
    }
}
