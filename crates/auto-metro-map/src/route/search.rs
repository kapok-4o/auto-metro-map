use super::*;

mod bends;
mod changes;
use changes::Changes;
mod refine;

const STEPS: [Cell; 8] = [[1, 0], [1, 1], [0, 1], [-1, 1], [-1, 0], [-1, -1], [0, -1], [1, -1]];

pub(super) struct Random(pub(super) u64);
impl Random {
    fn next(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.0 = x;
        x
    }
    fn index(&mut self, n: usize) -> usize {
        (self.next() % n as u64) as usize
    }
    fn unit(&mut self) -> f64 {
        (self.next() >> 11) as f64 / (1u64 << 53) as f64
    }
}

// Hard penalties are kept separate so that large distances cannot buy
// an invalid solution, even when the initial targets are very far apart.
#[derive(Default, Copy, Clone, Debug)]
pub(super) struct Cost {
    pub(super) faults: i32,
    soft: f64,
}

impl Cost {
    fn plus(self, other: Self) -> Self {
        Self { faults: self.faults + other.faults, soft: self.soft + other.soft }
    }
    pub(super) fn score(self) -> f64 {
        self.soft + f64::from(self.faults) * 100.
    }
}

// At a fork the two arms of a return loop can leave almost parallel.
// Find the connected arms with the junction removed. A third arm in
// the same component would make the continuation ambiguous again.
fn loop_pair(g: &Graph, adj: &[Vec<usize>], v: usize, line: usize, e: usize, f: usize) -> bool {
    let mut seen = vec![false; g.nodes.len()];
    seen[v] = true;
    let mut stack = vec![other(g, e, v)];
    while let Some(u) = stack.pop() {
        if seen[u] {
            continue;
        }
        seen[u] = true;
        // Two branching ends indicate alternate routes between them.
        if adj[u].iter().filter(|&&e| g.edges[e].lines.contains(&line)).count() > 2 {
            return false;
        }
        for &h in &adj[u] {
            if g.edges[h].lines.contains(&line) {
                stack.push(other(g, h, u));
            }
        }
    }
    seen[other(g, f, v)] && adj[v].iter().all(|&h| h == e || h == f || !g.edges[h].lines.contains(&line) || !seen[other(g, h, v)])
}

impl Junction {
    pub(super) fn continuations(&mut self, g: &Graph, adj: &[Vec<usize>], v: usize) {
        let r = &adj[v];
        // Two services can terminate at the same station. Their
        // relative angle affects clearance but is not a train turn.
        self.terminal = r.len() == 2 && !g.edges[r[0]].lines.iter().any(|l| g.edges[r[1]].lines.contains(l));
        self.crossing = g.nodes[v].station.is_none() && r.len() == 4;
        for (j, &e) in r.iter().enumerate() {
            for (k, &f) in r[..j].iter().enumerate() {
                let mut direct = r.len() == 2;
                let mut shared = false;
                for l in &g.edges[e].lines {
                    if g.edges[f].lines.contains(l) {
                        shared = true;
                        if r.iter().filter(|&&h| g.edges[h].lines.contains(l)).count() == 2 {
                            direct = true;
                        } else if loop_pair(g, adj, v, *l, e, f) {
                            self.returns[j] |= 1 << k;
                        }
                    }
                }
                // A service with three or more arms has no explicit
                // continuation in Graph. Reserve extra angular space
                // for likely through services, allowing tight forks.
                if shared && !direct {
                    let a = other(g, e, v);
                    let b = other(g, f, v);
                    let bearing = |s: usize| angle(g.nodes[v].at, g.nodes[s].at);
                    let cosine = crate::math::cos(bearing(a) - bearing(b));
                    // The two legs of a triangular return loop form a
                    // turn even when they leave the junction almost parallel.
                    let closes = adj[a].iter().any(|&h| {
                        other(g, h, a) == b
                            && g.edges[h].lines.iter().any(|l| g.edges[e].lines.contains(l) && g.edges[f].lines.contains(l))
                    });
                    direct = closes
                        || if r.len() <= 4 {
                            cosine < 0.65
                        } else {
                            cosine < 0.05 || (cosine < 0.5 && (adj[a].len() == 1 || adj[b].len() == 1))
                        };
                }
                if direct {
                    self.through[j] |= 1 << k;
                } else if shared {
                    self.branch[j] |= 1 << k;
                }
            }
        }
    }

    pub(super) fn cost(&self, dirs: [u8; 8], stage: Stage) -> Cost {
        self.placement_cost(dirs, stage, true)
    }

    pub(super) fn placement_cost(&self, dirs: [u8; 8], stage: Stage, align_termini: bool) -> Cost {
        let mut cost = Cost::default();
        let n = self.ends.len();
        if n < 2 {
            return cost;
        }
        let mut mask = 0u8;
        let mut last = dirs[n - 1];
        let mut wraps = 0;
        for (i, &d) in dirs[..n].iter().enumerate() {
            wraps += i32::from(d < last);
            last = d;
            if mask & (1 << d) != 0 {
                cost.faults += 2;
            }
            mask |= 1 << d;
            if self.fixed && self.allowed[i] != 0 && self.allowed[i] & (1 << d) == 0 {
                let nearest = (0..8).filter(|k| self.allowed[i] & (1 << k) != 0).map(|k| gap(d, k)).min().unwrap_or(0);
                cost.faults += i32::from(nearest);
            }
            cost.soft += crate::math::square(f64::from(gap(d, self.preferred[i]))) * 0.12;
            // Keeping two terminating services aligned leaves space between
            // their approaches. The alternative order may use separate rays.
            if self.terminal && !align_termini {
                continue;
            }
            let mut pairs = self.through[i] | self.branch[i];
            while pairs != 0 {
                let k = pairs.trailing_zeros() as usize;
                pairs &= pairs - 1;
                let turn = 4 - gap(d, dirs[k]);
                if self.through[i] & (1 << k) != 0 {
                    cost.faults += i32::from(turn > 2);
                    // At a retained geographic elbow the two chains' own
                    // heading costs decide the turn, not a straightness prior.
                    if self.elbow {
                        continue;
                    }
                    cost.soft += stage.bend_weight()
                        * match turn {
                            0 => 0.,
                            1 => {
                                if matches!(stage, Stage::Repair | Stage::RepairDetail) {
                                    1.4
                                } else {
                                    13.
                                }
                            }
                            _ => {
                                if matches!(stage, Stage::Repair | Stage::RepairDetail) {
                                    2.2
                                } else {
                                    19.
                                }
                            }
                        };
                } else if turn > 2 {
                    if (matches!(stage, Stage::Detail | Stage::RepairDetail) || n >= 5) && self.returns[i] & (1 << k) != 0 {
                        cost.faults += 1;
                    }
                    cost.soft += 4.;
                }
            }
        }
        // At a crossing the two paths alternate in cyclic order.
        // At least one opposite pair must continue straight through.
        if (matches!(stage, Stage::Detail | Stage::RepairDetail) || self.align_first && stage == Stage::Repair)
            && self.crossing
            && gap(dirs[0], dirs[2]) != 4
            && gap(dirs[1], dirs[3]) != 4
        {
            cost.faults += 1;
        }
        // One wrap, irrespective of which incident edge came first.
        cost.faults += 2 * (wraps - 1).max(0);
        cost
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Stage {
    Repair,
    RepairDetail,
    Cool,
    Finish,
    Detail,
}

impl Stage {
    // Moving a transfer can otherwise buy a short walk with a pair of
    // new turns. Keep trial moves cheap, then straighten the final runs.
    fn bend_weight(self) -> f64 {
        if matches!(self, Self::Finish | Self::Detail) {
            2.5
        } else {
            1.
        }
    }
}

#[derive(Clone)]
pub(super) struct Drawing<'a> {
    mesh: &'a Mesh,
    pub(super) heat: f64,
    pub(super) scale: f64,
    pub(super) stage: Stage,
    pub(super) corrected: bool,
    /// Longest random step while repairing contacts, in cells.
    reach: i32,
    align_termini: bool,
    at: Vec<Cell>,
    paths: Vec<Path>,
    index: PathIndex,
    dirs: Vec<[u8; 8]>,
}

#[derive(Copy, Clone, Default)]
struct Move {
    at: Cell,
    paths: [Path; 8],
    cost: Cost,
}

// The open walking segment must avoid track, including at a bend.
// A track directly connecting the two stops may coincide with the walk.
pub(super) fn blocks([a, b]: [Cell; 2], path: Path) -> bool {
    let [c, d] = path.ends;
    if separated(a, b, c, d) || ([a, b].contains(&c) && [a, b].contains(&d)) {
        return false;
    }
    let hit = |p, q| {
        if p == a || p == b || q == a || q == b {
            let other = if p == a || p == b { q } else { p };
            other != a && other != b && intersects(a, b, other, other)
        } else {
            intersects(a, b, p, q)
        }
    };
    hit(c, path.bend) || path.turns() && hit(path.bend, d)
}

// Each bit represents one chain. Intersect the two axis masks before
// checking exact boxes. Buckets wrap, so even a long chain or a sparse
// drawing takes bounded space. Aliases only add candidates.
#[derive(Clone)]
struct PathIndex(Vec<[[u64; 32]; 2]>);

impl PathIndex {
    fn new(paths: &[Path]) -> Self {
        let mut index = Self(vec![[[0; 32]; 2]; paths.len().div_ceil(64)]);
        for (k, p) in paths.iter().enumerate() {
            index.toggle(k, p.ends);
        }
        index
    }

    fn buckets(a: i32, b: i32) -> impl Iterator<Item = usize> {
        let lo = a.min(b) >> 2;
        let hi = (a.max(b) >> 2).min(lo + 31);
        (lo..=hi).map(|i| (i & 31) as usize)
    }

    fn toggle(&mut self, k: usize, [a, b]: [Cell; 2]) {
        let bit = 1 << (k % 64);
        let block = &mut self.0[k / 64];
        for axis in 0..2 {
            for i in Self::buckets(a[axis], b[axis]) {
                block[axis][i] ^= bit;
            }
        }
    }

    fn candidates(&self, low: Cell, high: Cell) -> impl Iterator<Item = usize> + '_ {
        self.0.iter().enumerate().flat_map(move |(k, block)| {
            let mask = |axis: usize| Self::buckets(low[axis], high[axis]).fold(0, |bits, i| bits | block[axis][i]);
            let mut hits = mask(0) & mask(1);
            std::iter::from_fn(move || {
                if hits == 0 {
                    return None;
                }
                let i = hits.trailing_zeros() as usize;
                hits &= hits - 1;
                Some(64 * k + i)
            })
        })
    }
}

#[test]
fn path_index_matches_full_scan_after_moves_and_bucket_wraps() {
    let mut paths: Vec<_> = (-70..70).map(|x| Path::new([x, -x], [x + 3, 2 - x], 0, false)).collect();
    let mut index = PathIndex::new(&paths);
    for k in [0, 63, 64, 129] {
        index.toggle(k, paths[k].ends);
        paths[k] = Path::new([-400, -200], [500, 300], 0, true);
        index.toggle(k, paths[k].ends);
        for x in -80..80 {
            let (low, high) = ([x, -x - 5], [x + 6, -x + 2]);
            let overlaps = |&i: &usize| !separated(low, high, paths[i].ends[0], paths[i].ends[1]);
            let actual: Vec<_> = index.candidates(low, high).filter(overlaps).collect();
            let expected: Vec<_> = (0..paths.len()).filter(overlaps).collect();
            assert_eq!(actual, expected);
        }
    }
}

#[test]
fn cooling_filter_matches_both_folds_at_a_junction() {
    use crate::graph::{Edge, Node};

    let targets = [[0., 0.], [1., 0.], [0., 1.], [-1., 0.], [0., -1.]];
    let mut graph = Graph::default();
    for (v, &at) in targets.iter().enumerate() {
        graph.nodes.push(Node { at, station: Some(v), ..Node::default() });
        if v > 0 {
            graph.edges.push(Edge { ends: [0, v], lines: vec![v - 1] });
        }
    }
    let adj = rotation(&graph, &targets).unwrap();
    let mesh = Mesh::new(&graph, &targets, &adj, &[], 1.);
    let drawing = Drawing::new(&mesh, 1.);
    for v in 1..targets.len() {
        let e = mesh.junctions[v].ends[0];
        for x in -3..=3 {
            for y in -3..=3 {
                let at = [x, y];
                let possible = at != drawing.at[0]
                    && [false, true].into_iter().any(|diagonal| {
                        let path = Path::new(at, drawing.at[0], e.side, diagonal);
                        let mut dirs = drawing.dirs[0];
                        dirs[e.slot] = path.dirs[1 - e.side];
                        mesh.junctions[0].cost(dirs, Stage::Cool).faults == 0
                    });
                assert_eq!(drawing.can_reach(v, at), possible, "arm {v} at {at:?}");
            }
        }
    }
}

#[test]
fn blocked_trial_skips_exit_scoring_but_repair_counts_the_crossing() {
    use crate::graph::{Edge, Node};

    // Both folds from (0, 0) to (4, 1) cross the vertical track.
    let targets = [[0., -3.], [4., 1.], [2., -1.], [2., 2.]];
    let mut graph = Graph::default();
    for (i, &at) in targets.iter().enumerate() {
        graph.nodes.push(Node { at, station: Some(i), lines: vec![i / 2] });
    }
    graph.edges.push(Edge { ends: [0, 1], lines: vec![0] });
    graph.edges.push(Edge { ends: [2, 3], lines: vec![1] });
    let adj = rotation(&graph, &targets).unwrap();
    let mut mesh = Mesh::new(&graph, &targets, &adj, &[], 1.);
    mesh.targets.copy_from_slice(&targets);
    let mut drawing = Drawing::new(&mesh, 1.);
    for stage in [Stage::Repair, Stage::Cool, Stage::Finish, Stage::Detail] {
        drawing.stage = stage;
        let mut near = Neighbourhood::new(&drawing, 0, 3);
        let trial = drawing.try_at(0, [0, 0], &mut near, false);
        assert!(trial.cost.faults > 0);
        if stage == Stage::Repair {
            assert_eq!(trial.cost.faults, 1);
            assert!(trial.cost.soft > 0.);
        } else {
            assert!(near.exit_costs[0].iter().all(Option::is_none));
        }
    }
}

#[derive(Default)]
struct Neighbourhood {
    // Moving a stop changes the walks from that stop against fixed tracks
    // and each incident track against both moving and fixed walks.
    partners: Vec<(Cell, usize)>,
    pinned: bool,
    tracks: Vec<Path>,
    fixed: Vec<[Cell; 2]>,
    // Only edges that can meet a proposed path enter the inner loop.
    nearby: [Vec<(usize, Option<usize>)>; 8],
    // The other end stays fixed while all sites and exits are tried here.
    exit_costs: [[Option<Cost>; 8]; 8],
    exits: [u8; 8],
}

impl Neighbourhood {
    fn new(d: &Drawing, v: usize, r: i32) -> Self {
        let mut near = Self::default();
        near.reset(d, v, d.at[v].map(|x| x - r), d.at[v].map(|x| x + r));
        near
    }

    // Cooling and repair sample just one site. Reuse the lists and
    // cover only the old and proposed sites, plus their incident arms.
    fn for_move(&mut self, d: &Drawing, v: usize, at: Cell) {
        let low = std::array::from_fn(|i| d.at[v][i].min(at[i]));
        let high = std::array::from_fn(|i| d.at[v][i].max(at[i]));
        self.reset(d, v, low, high);
    }

    fn reset(&mut self, d: &Drawing, v: usize, mut low: Cell, mut high: Cell) {
        let row = &d.mesh.junctions[v];
        let Self { fixed, partners, tracks, nearby, pinned, exit_costs, exits } = self;
        *pinned = d.mesh.pinned;
        fixed.clear();
        partners.clear();
        tracks.clear();
        let mut bounds = [[[0; 2]; 2]; 8];
        for (j, end) in row.ends.iter().enumerate() {
            nearby[j].clear();
            exit_costs[j] = [None; 8];
            exits[j] = if matches!(d.stage, Stage::Finish | Stage::Detail) { d.exits(*end) } else { u8::MAX };
            let far = d.at[end.far];
            bounds[j] = [std::array::from_fn(|i| low[i].min(far[i])), std::array::from_fn(|i| high[i].max(far[i]))];
        }
        for &[start, end] in &bounds[..row.ends.len()] {
            for i in 0..2 {
                low[i] = low[i].min(start[i]);
                high[i] = high[i].max(end[i]);
            }
        }
        // Repair is concerned only with track topology. A walking
        // connection across two different faces cannot be made planar.
        if d.stage != Stage::Repair {
            for &[a, b] in &d.mesh.walks {
                if a == v || b == v {
                    let w = if a == v { b } else { a };
                    for i in 0..2 {
                        low[i] = low[i].min(d.at[w][i]);
                        high[i] = high[i].max(d.at[w][i]);
                    }
                    let shared = usize::from(d.mesh.walk_degree[v] > 1) + usize::from(d.mesh.walk_degree[w] > 1);
                    partners.push((d.at[w], shared));
                } else if !separated(low, high, d.at[a], d.at[b]) {
                    fixed.push([d.at[a], d.at[b]]);
                }
            }
        }
        for k in d.index.candidates(low, high) {
            let p = &d.paths[k];
            if separated(low, high, p.ends[0], p.ends[1]) || row.ends.iter().any(|end| end.chain == k) {
                continue;
            }
            if !partners.is_empty() {
                tracks.push(*p);
            }
            let chain = &d.mesh.chains[k];
            for (j, e) in row.ends.iter().enumerate() {
                let [low, high] = bounds[j];
                if !separated(low, high, p.ends[0], p.ends[1]) {
                    let side = if chain.nodes[0] == e.far {
                        Some(0)
                    } else if chain.nodes.last() == Some(&e.far) {
                        Some(1)
                    } else {
                        None
                    };
                    nearby[j].push((k, side));
                }
            }
        }
    }

    fn walk_cost(&self, at: Cell) -> f64 {
        let mut cost = 0.;
        for &(w, shared) in &self.partners {
            let [x, y] = delta(at, w).map(f64::from);
            let dist = (x * x + y * y).sqrt();
            // A fixed ring leaves little room to move a whole group.
            // Keep its markers distinct. On a free grid, favour the
            // internal walks that hold the group together.
            let (target, weight) = match (self.pinned, shared) {
                (true, 0) => (1.25, 1.25),
                (true, _) => (1.75, 1.),
                (false, 2) => (1.25, 1.5),
                (false, _) => (1.25, 1.),
            };
            let excess = (dist - target).max(0.);
            cost += weight * (15. * excess + 2. * crate::math::square(excess) + 10. * (target - dist).max(0.));
            for &p in &self.tracks {
                if blocks([at, w], p) {
                    cost += if self.pinned { 75. } else { 60. };
                }
            }
        }
        if self.pinned {
            cost
        } else {
            1.5 * cost
        }
    }

    fn walk_crossings(&self, at: Cell, p: Path) -> f64 {
        let fixed = self.fixed.iter().filter(|&&link| blocks(link, p)).count();
        let moving = self.partners.iter().filter(|&&(w, _)| blocks([at, w], p)).count();
        (if self.pinned { 75. } else { 90. }) * (fixed + moving) as f64
    }
}

impl<'a> Drawing<'a> {
    pub(super) fn new(mesh: &'a Mesh, scale: f64) -> Self {
        let at: Vec<_> = mesh.targets.iter().map(|p| p.map(|x| (x * scale).round() as i32)).collect();
        let mut paths = vec![Path::default(); mesh.chains.len()];
        let mut dirs = vec![[0; 8]; at.len()];
        for &v in &mesh.active {
            for (j, e) in mesh.junctions[v].ends.iter().enumerate() {
                if e.side != 0 {
                    continue;
                }
                let edge = mesh.chains[e.chain].edges[0];
                let diagonal = mesh.pins[edge].is_some_and(|d| d % 2 != 0);
                let p = Path::new(at[v], at[e.far], 0, diagonal);
                paths[e.chain] = p;
                dirs[v][j] = p.dirs[0];
                dirs[e.far][e.slot] = p.dirs[1];
            }
        }
        let heat = if mesh.pinned { 1.5 } else { 1. };
        let index = PathIndex::new(&paths);
        Self { mesh, heat, at, paths, index, scale, dirs, stage: Stage::Repair, corrected: false, reach: 1, align_termini: true }
    }

    fn set_path(&mut self, k: usize, path: Path) {
        if self.paths[k].ends != path.ends {
            self.index.toggle(k, self.paths[k].ends);
            self.index.toggle(k, path.ends);
        }
        self.paths[k] = path;
    }

    fn contacts(&self, e: End, p: Path, near: &[(usize, Option<usize>)]) -> i32 {
        let mut faults = 0;
        for &(k, side) in near {
            let other = self.paths[k];
            let hit = match side {
                None => p.hits(other),
                Some(s) => p.beyond(1 - e.side, other, s),
            };
            faults += i32::from(hit);
        }
        faults
    }

    // The two folds have the same length, heading and bend penalty.
    // Add each term to the exit cost in its original rounding order.
    fn penalties(&self, e: End, p: Path) -> [f64; 4] {
        let [a, b] = p.ends;
        let n = self.mesh.chains[e.chain].edges.len() as f64;
        let mut terms = [0.; 4];
        if self.stage != Stage::Repair {
            let [x, y] = delta(a, b).map(f64::from);
            let [u, v] = self.mesh.heading[e.chain];
            terms[0] = 20. * (1. - (x * u + y * v) / (x * x + y * y).max(1.).sqrt());
        }
        let ratio = length(a, b) / (self.scale * n);
        if p.turns() {
            terms[1] = self.stage.bend_weight()
                * match self.stage {
                    Stage::Repair | Stage::RepairDetail => 7.,
                    Stage::Cool => 14.,
                    Stage::Finish | Stage::Detail => 23.,
                };
        }
        if matches!(self.stage, Stage::Finish | Stage::Detail) {
            terms[2] = 4. * n * crate::math::square(crate::math::ln(ratio.max(0.1)));
        }
        terms[3] = crate::math::square(ratio - 1.).min(16.) * n.sqrt() * 5. + 2. * (1. / ratio.max(0.08) - 1.).max(0.);
        terms
    }

    // At the far end of a chain a replacement ray must lie strictly
    // between its two neighbours in the cyclic order. With two arms the
    // neighbours coincide, so every ray except that one is available.
    fn exits(&self, e: End) -> u8 {
        let row = &self.mesh.junctions[e.far];
        let n = row.ends.len();
        if n < 2 {
            return u8::MAX;
        }
        let dirs = self.dirs[e.far];
        let left = dirs[if e.slot == 0 { n - 1 } else { e.slot - 1 }];
        let right = dirs[if e.slot + 1 == n { 0 } else { e.slot + 1 }];
        let free = (right.wrapping_sub(left).wrapping_sub(1)) & 7;
        let mask = ((1u8 << free) - 1).rotate_left(u32::from(left) + 1);
        if row.fixed && row.allowed[e.slot] != 0 {
            mask & row.allowed[e.slot]
        } else {
            mask
        }
    }

    // Cooling moves only free junctions. Both shortest folds approach
    // the far end on the axial or diagonal ray of the same octant.
    fn can_reach(&self, v: usize, at: Cell) -> bool {
        self.mesh.junctions[v].ends.iter().all(|&e| {
            let far = self.at[e.far];
            if at == far {
                return false;
            }
            let rays = self.exits(e);
            if rays == u8::MAX {
                return true;
            }
            let [x, y] = delta(far, at);
            let mut mask = 1 << direction(far, at);
            if x.abs() != y.abs() {
                let axis = if x.abs() > y.abs() { [x, 0] } else { [0, y] };
                mask |= 1 << direction([0, 0], axis);
            }
            rays & mask != 0
        })
    }

    // Moving a site may change all its ports at once. Score each fold
    // against fixed paths once, then enumerate only the bent chains.
    fn try_at(&self, v: usize, at: Cell, near: &mut Neighbourhood, current: bool) -> Move {
        self.try_below(v, at, near, current, f64::INFINITY)
    }

    fn try_below(&self, v: usize, at: Cell, near: &mut Neighbourhood, current: bool, ceiling: f64) -> Move {
        let row = &self.mesh.junctions[v];
        let n = row.ends.len();
        // A non-repair trial is accepted only with zero faults. As soon as
        // both possible folds of one arm fail, no combination can be used.
        let legal_only = !current && matches!(self.stage, Stage::Cool | Stage::Finish | Stage::Detail);
        let mut paths = [[Path::default(); 2]; 8];
        let mut costs = [[Cost::default(); 2]; 8];
        let mut variants = 0;
        let mut possible = 0u8;
        let mut lower = Cost::default();
        for (i, &e) in row.ends.iter().enumerate() {
            let fixed = self.mesh.pins[self.mesh.chains[e.chain].edges[0]].is_some();
            let p = if current || fixed { self.paths[e.chain] } else { Path::new(at, self.at[e.far], e.side, false) };
            paths[i][0] = p;
            let folds = if !current && !fixed && p.turns() {
                variants |= 1 << i;
                paths[i][1] = Path::new(at, self.at[e.far], e.side, true);
                2
            } else {
                1
            };
            if legal_only {
                // Every arm needs a distinct ray. Even allowing both folds
                // cannot rescue a prefix with too few available directions.
                let q = paths[i][folds - 1];
                possible |= (1 << p.dirs[e.side]) | (1 << q.dirs[e.side]);
                let exits = (1 << p.dirs[1 - e.side]) | (1 << q.dirs[1 - e.side]);
                if near.exits[i] & exits == 0 || possible.count_ones() as usize <= i || p.ends[0] == p.ends[1] {
                    return Move { cost: Cost { faults: 1, soft: 0. }, ..Move::default() };
                }
            }
            let mut blocked = true;
            for (&path, cost) in paths[i][..folds].iter().zip(&mut costs[i]) {
                // Only the soft cost of the current site enters a cooling delta.
                if !current || self.stage != Stage::Cool {
                    cost.faults = 4 * i32::from(path.ends[0] == path.ends[1]) + self.contacts(e, path, &near.nearby[i]);
                }
                blocked &= cost.faults != 0;
            }
            if legal_only && blocked {
                return Move { cost: costs[i][0], ..Move::default() };
            }
            // A faulty fold can still win the weighted comparison, causing
            // rejection. Keep both scores if either fold is possible.
            let terms = self.penalties(e, p);
            blocked = true;
            for (&path, cost) in paths[i][..folds].iter().zip(&mut costs[i]) {
                let direction = path.dirs[1 - e.side];
                let exit = *near.exit_costs[i][direction as usize].get_or_insert_with(|| {
                    let mut dirs = self.dirs[e.far];
                    dirs[e.slot] = direction;
                    self.mesh.junctions[e.far].placement_cost(dirs, self.stage, self.align_termini)
                });
                cost.faults += exit.faults;
                cost.soft = terms.into_iter().fold(exit.soft, |sum, term| sum + term) + near.walk_crossings(at, path);
                blocked &= cost.faults != 0;
            }
            if legal_only && blocked {
                return Move { cost: costs[i][0], ..Move::default() };
            }
            if ceiling.is_finite() && i + 1 < n {
                let [a, b] = [costs[i][0], costs[i][folds - 1]];
                // Minimise each component independently, including
                // faulty folds in repair. Keep the original arm order.
                lower = lower.plus(Cost { faults: a.faults.min(b.faults), soft: a.soft.min(b.soft) });
                if lower.score() > ceiling + 1e-9 {
                    return Move { cost: Cost { faults: 1, soft: f64::INFINITY }, ..Move::default() };
                }
            }
        }
        let mut best = Move { at, ..Move::default() };
        // The remaining turn, contact, walk and displacement terms
        // are nonnegative. A tie never replaces the incumbent in climb.
        let mut best_value = ceiling;
        let mut choice = variants;
        let mut winning = 0;
        loop {
            let mut cost = Cost::default();
            let selected = |i: usize| paths[i][(choice >> i) & 1];
            let mut dirs = [0; 8];
            for i in 0..n {
                let j = (choice >> i) & 1;
                let p = paths[i][j];
                dirs[i] = p.dirs[row.ends[i].side];
                cost = cost.plus(costs[i][j]);
            }
            if cost.score() < best_value {
                cost = cost.plus(row.placement_cost(dirs, self.stage, self.align_termini));
            }
            if cost.score() < best_value {
                if !current || self.stage != Stage::Cool {
                    for (i, e) in row.ends.iter().enumerate() {
                        for (j, f) in row.ends[..i].iter().enumerate() {
                            cost.faults += i32::from(selected(i).beyond(e.side, selected(j), f.side));
                        }
                    }
                }
                if cost.score() < best_value {
                    best_value = cost.score();
                    best.cost = cost;
                    winning = choice;
                }
            }
            if choice == 0 {
                break;
            }
            choice = (choice - 1) & variants;
        }
        if best_value == ceiling && ceiling.is_finite() {
            return Move { cost: Cost { faults: 1, soft: f64::INFINITY }, ..Move::default() };
        }
        for (i, pair) in paths[..n].iter().enumerate() {
            best.paths[i] = pair[(winning >> i) & 1];
        }
        let t = self.mesh.targets[v];
        let distance = crate::math::hypot(f64::from(at[0]) / self.scale - t[0], f64::from(at[1]) / self.scale - t[1]);
        if self.mesh.corners[v] {
            best.cost.soft += 80. * distance.min(2.);
        }
        if let Some((k, weight)) = row.guide {
            let target = (t[k] * self.scale).round();
            let offset = f64::from(at[k]) - target;
            best.cost.soft += weight * offset.abs().min(6.);
            // Repair is free to find a planar drawing. Once on the axis,
            // finishing moves may slide the junction only along it.
            if matches!(self.stage, Stage::Finish | Stage::Detail) && f64::from(self.at[v][k]) == target && offset != 0. {
                best.cost.faults += 1;
            }
        }
        best.cost.soft += near.walk_cost(at);
        best.cost.soft += distance * 0.55 + crate::math::square(distance.min(10.)) * 0.09;
        best
    }

    fn apply(&mut self, v: usize, m: Move) {
        self.at[v] = m.at;
        for (i, e) in self.mesh.junctions[v].ends.iter().enumerate() {
            let p = m.paths[i];
            self.set_path(e.chain, p);
            self.dirs[v][i] = p.dirs[e.side];
            self.dirs[e.far][e.slot] = p.dirs[1 - e.side];
        }
    }

    pub(super) fn conflicts(&self) -> (i64, Vec<usize>) {
        let mut contacts = vec![0; self.at.len()];
        let mut spans: Vec<_> = self
            .paths
            .iter()
            .zip(&self.mesh.chains)
            .map(|(&path, chain)| {
                let [a, b] = path.ends.map(|p| p[0]);
                (a.min(b), a.max(b), path, [chain.nodes[0], chain.nodes[chain.nodes.len() - 1]])
            })
            .collect();
        spans.sort_unstable_by_key(|&(start, ..)| start);
        // Count each contact once, then charge all four incident ports.
        for (i, &(_, end, path, ends)) in spans.iter().enumerate() {
            for &(_, _, other, sites) in spans[i + 1..].iter().take_while(|&&(start, ..)| start <= end) {
                if ends.iter().all(|v| !sites.contains(v)) && path.hits(other) {
                    for v in ends.into_iter().chain(sites) {
                        contacts[v] += 1;
                    }
                }
            }
        }
        let mut count = 0;
        let mut bad = Vec::new();
        for &v in &self.mesh.active {
            let row = &self.mesh.junctions[v];
            let mut faults = contacts[v] + row.placement_cost(self.dirs[v], self.stage, self.align_termini).faults;
            for (i, e) in row.ends.iter().enumerate() {
                let p = self.paths[e.chain];
                faults += i32::from(p.ends[0] == p.ends[1]);
                for f in &row.ends[..i] {
                    faults += i32::from(p.beyond(e.side, self.paths[f.chain], f.side));
                }
            }
            if faults > 0 {
                count += i64::from(faults);
                bad.push(v);
            }
        }
        (count, bad)
    }

    fn climb(&mut self, v: usize, r: i32, near: &mut Neighbourhood) -> bool {
        near.reset(self, v, self.at[v].map(|x| x - r), self.at[v].map(|x| x + r));
        let [x, y] = self.at[v];
        let r = if self.mesh.junctions[v].fixed { 0 } else { r };
        let mut best = self.try_at(v, [x, y], near, true);
        let initial = best.cost.score();
        for dx in -r..=r {
            for dy in -r..=r {
                let m = self.try_below(v, [x + dx, y + dy], near, false, best.cost.score());
                if (matches!(self.stage, Stage::Repair | Stage::RepairDetail) || m.cost.faults == 0)
                    && m.cost.score() < best.cost.score()
                {
                    best = m;
                }
            }
        }
        if best.cost.score() < initial {
            self.apply(v, best);
            true
        } else {
            false
        }
    }

    // Keep the best legal drawing during cooling. Each delta covers
    // exactly the changed terms: the moved site, its incident chains
    // and the turn costs at their other ends.
    fn polish(&mut self, rng: &mut Random, order: &mut [usize]) {
        self.stage = Stage::Cool;
        let mut best = self.clone();
        let (mut energy, mut minimum) = (0., 0.);

        let mut bends = 0isize;
        let mut near = Neighbourhood::default();
        let mut changes = Changes::new(self);
        // A cached proposal records its exact energy delta. Store only the
        // fold choices, not a copy of eight paths for every grid cell.
        #[derive(Clone, Copy, Default)]
        struct Proposal {
            delta: f64,
            bends: isize,
            diagonal: u8,
        }
        let mut tried = vec![0u32; self.at.len()];
        let mut legal = tried.clone();
        let mut proposals = vec![[Proposal::default(); 25]; self.at.len()];
        let mut current = vec![None; self.at.len()];
        for sweep in 0..140 {
            let heat = if sweep < 80 {
                10. * crate::math::square(1. - sweep as f64 / 80.)
            } else {
                8. * crate::math::square(1. - (sweep - 80) as f64 / 60.)
            };
            let heat = heat * self.heat;
            for i in 0..order.len() {
                let j = i + rng.index(order.len() - i);
                order.swap(i, j);
                let v = order[i];
                if self.mesh.junctions[v].fixed {
                    continue;
                }
                let [x, y] = self.at[v];
                let r = if sweep < 80 { 1 } else { 2 };
                let size = (2 * r + 1) as usize;
                let at = [x + rng.index(size) as i32 - r, y + rng.index(size) as i32 - r];
                if !self.can_reach(v, at) {
                    continue;
                }
                if changes.refresh(self, v, 2) {
                    tried[v] = 0;
                    legal[v] = 0;
                    current[v] = None;
                }
                let slot = ((at[0] - x + 2) * 5 + (at[1] - y + 2)) as usize;
                let bit = 1 << slot;
                if tried[v] & bit == 0 {
                    tried[v] |= bit;
                    near.for_move(self, v, at);
                    let m = self.try_at(v, at, &mut near, false);
                    if m.cost.faults != 0 {
                        continue;
                    }
                    let count = |x: &Move| x.paths.iter().filter(|p| p.turns()).count() as isize;
                    let (old, turns) = *current[v].get_or_insert_with(|| {
                        let old = self.try_at(v, [x, y], &mut near, true);
                        (old.cost.soft, count(&old))
                    });
                    let mut diagonal = 0;
                    for (k, e) in self.mesh.junctions[v].ends.iter().enumerate() {
                        diagonal |= (m.paths[k].dirs[e.side] & 1) << k;
                    }
                    proposals[v][slot] = Proposal { delta: m.cost.soft - old, bends: count(&m) - turns, diagonal };
                    legal[v] |= bit;
                }
                if legal[v] & bit == 0 {
                    continue;
                }
                let Proposal { delta, bends: change, diagonal } = proposals[v][slot];
                if delta < 0. || rng.unit() < crate::math::exp(-delta / heat) {
                    let mut m = Move { at, ..Default::default() };
                    for (k, &e) in self.mesh.junctions[v].ends.iter().enumerate() {
                        m.paths[k] = if self.mesh.pins[self.mesh.chains[e.chain].edges[0]].is_some() {
                            self.paths[e.chain]
                        } else {
                            Path::new(at, self.at[e.far], e.side, diagonal & (1 << k) != 0)
                        };
                    }
                    if at != self.at[v]
                        || self.mesh.junctions[v]
                            .ends
                            .iter()
                            .enumerate()
                            .any(|(k, e)| m.paths[k].bend != self.paths[e.chain].bend)
                    {
                        changes.mark(self, v, at);
                        self.apply(v, m);
                    }
                    bends += change;
                    energy += delta;
                }
            }
            // Rank saved layouts more strongly by bends than trial moves.
            let rank = energy + 3. * bends as f64;
            if rank < minimum {
                best.clone_from(self);
                minimum = rank;
            }
        }
        *self = best;
        self.stage = Stage::Finish;
        changes.reset();
        for _ in 0..4 {
            let mut moved = false;
            for &v in order.iter() {
                if changes.refresh(self, v, 3) {
                    let old = self.at[v];
                    if self.climb(v, 3, &mut near) {
                        changes.mark(self, v, old);
                        moved = true;
                    }
                }
            }
            if !moved {
                break;
            }
        }
    }

    pub(super) fn solve(&mut self, rng: &mut Random) -> bool {
        self.solve_in_order(rng, false)
    }

    fn solve_in_order(&mut self, rng: &mut Random, junctions_first: bool) -> bool {
        // Verify an exact unit grid before accepting it unchanged.
        // There are no interior bends or spacing errors to improve.
        if self.mesh.walks.is_empty()
            && self.scale == 1.
            && self.mesh.active.iter().all(|&v| point(self.at[v]) == self.mesh.targets[v])
            && self
                .paths
                .iter()
                .zip(&self.mesh.chains)
                .all(|(p, c)| !p.turns() && length(p.ends[0], p.ends[1]) == c.edges.len() as f64)
            && self.conflicts().0 == 0
        {
            return true;
        }
        // An isolated sampled circle already has a symmetric lattice
        // guide. Optimizing its bearings independently breaks symmetry.
        if self.mesh.active.iter().all(|&v| self.mesh.corners[v])
            && self.paths.iter().all(|p| !p.turns())
            && self.conflicts().0 == 0
        {
            return true;
        }
        let mut near = Neighbourhood::default();
        let mut order = self.mesh.active.clone();
        if junctions_first {
            order.sort_by_key(|&v| std::cmp::Reverse(self.mesh.junctions[v].ends.len() + self.mesh.walk_degree[v]));
        }
        for pass in 0..5 {
            for i in 0..order.len() {
                if !junctions_first || pass != 0 {
                    let j = i + rng.index(order.len() - i);
                    order.swap(i, j);
                }
                self.climb(order[i], if pass == 0 { 2 } else { 1 }, &mut near);
            }
        }
        self.settle(rng, &mut order, &mut near)
    }

    /// Carry on from a drawing that has only a few contacts left. A finer
    /// lattice keeps everything legal in place and makes room around them.
    /// A station with all eight ports in use can only turn its arms as a
    /// set, so let every further attempt take longer steps.
    pub(super) fn resume(&mut self, rng: &mut Random) -> bool {
        if self.scale < 8. {
            self.scale *= 2.;
            let finer = |p: &mut Cell| *p = p.map(|x| 2 * x);
            self.at.iter_mut().for_each(finer);
            for path in &mut self.paths {
                path.ends.iter_mut().for_each(finer);
                finer(&mut path.bend);
            }
            self.index = PathIndex::new(&self.paths);
        }
        self.reach = (self.reach + 4).max((2. * self.scale).ceil() as i32);
        self.stage = Stage::Repair;
        let mut order = self.mesh.active.clone();
        self.settle(rng, &mut order, &mut Neighbourhood::default())
    }

    fn settle(&mut self, rng: &mut Random, order: &mut [usize], near: &mut Neighbourhood) -> bool {
        if !self.repair(rng) {
            return false;
        }
        self.polish(rng, order);
        self.stage = Stage::Detail;
        // Resolve a coincident pair of corners or a tight return loop by
        // moving one of its arms before disturbing the rest of the map.
        for _ in 0..3 {
            let (_, bad) = self.conflicts();
            if bad.is_empty() {
                return true;
            }
            self.corrected = true;
            for v in bad {
                self.climb(v, 3, near);
                for end in &self.mesh.junctions[v].ends {
                    if self.mesh.junctions[v].placement_cost(self.dirs[v], self.stage, self.align_termini).faults == 0 {
                        break;
                    }
                    self.climb(end.far, 3, near);
                }
            }
        }
        self.stage = Stage::RepairDetail;
        if !self.repair(rng) {
            return false;
        }
        self.stage = Stage::Detail;
        for _ in 0..3 {
            for &v in order.iter() {
                self.climb(v, 3, near);
            }
        }
        self.conflicts().0 == 0
    }

    fn repair(&mut self, rng: &mut Random) -> bool {
        // Search near unresolved conflicts. Restart each cooling run
        // from the drawing with the fewest remaining violations.
        let (mut best_count, mut bad) = self.conflicts();
        let mut best = self.clone();
        let pinned = self.mesh.pins.iter().any(Option::is_some);
        let mut near = Neighbourhood::default();
        let reach = match self.stage {
            Stage::RepairDetail => self.reach.min(self.scale.ceil() as i32),
            _ => self.reach,
        };
        let tries = |bad: usize| if reach > 1 { 12 * bad.max(10) } else { 6 * bad };
        for round in 0..if pinned { 45 } else { 90 } {
            if bad.is_empty() {
                break;
            }
            let temp = 70. * crate::math::square(1. - (round % 15) as f64 / 15.) + 1.;
            for _ in 0..tries(bad.len()) {
                let mut v = bad[rng.index(bad.len())];
                for _ in 0..rng.index(3) {
                    let ends = &self.mesh.junctions[v].ends;
                    v = ends[rng.index(ends.len())].far;
                }
                if self.mesh.junctions[v].fixed {
                    continue;
                }
                let [x, y] = self.at[v];
                let size = (2 * reach + 1) as usize;
                let at = [x + rng.index(size) as i32 - reach, y + rng.index(size) as i32 - reach];
                near.for_move(self, v, at);
                let old = self.try_at(v, [x, y], &mut near, true);
                let m = self.try_at(v, at, &mut near, false);
                let diff = m.cost.score() - old.cost.score();
                if diff < 0. || rng.unit() < crate::math::exp(-diff / temp) {
                    self.apply(v, m);
                }
            }
            for &v in &bad {
                self.climb(v, 1, &mut near);
                if round % 10 == 0 && pinned {
                    for end in &self.mesh.junctions[v].ends {
                        self.climb(end.far, 4, &mut near);
                    }
                    self.climb(v, 4, &mut near);
                }
            }
            let (count, next) = self.conflicts();
            bad = next;
            if count < best_count {
                best_count = count;
                best = self.clone();
            } else if round % 15 == 14 {
                self.clone_from(&best);
                bad = self.conflicts().1;
            }
        }
        if best_count > 0 {
            self.clone_from(&best);
        }
        best_count == 0
    }

    pub(super) fn expand(&self, g: &Graph) -> Routed {
        let mut at: Vec<_> = self.at.iter().copied().map(point).collect();
        let mut paths = vec![Vec::new(); g.edges.len()];
        for (chain, &path) in self.mesh.chains.iter().zip(&self.paths) {
            let [a, b] = path.ends;
            let bend = length(a, path.bend);
            let total = length(a, b);
            let n = chain.edges.len();
            let mut prev = 0.;
            for (j, &e) in chain.edges.iter().enumerate() {
                let (u, v) = (chain.nodes[j], chain.nodes[j + 1]);
                let t = total * ((j + 1) as f64 / n as f64);
                if j + 1 < n {
                    let (p, q, r) =
                        if t <= bend { (a, path.bend, t / bend) } else { (path.bend, b, (t - bend) / (total - bend)) };
                    at[v] = std::array::from_fn(|k| f64::from(p[k]) + f64::from(q[k] - p[k]) * r);
                }
                let mut course = vec![at[u]];
                if prev < bend && bend < t {
                    course.push(point(path.bend));
                }
                course.push(at[v]);
                if g.edges[e].ends[0] != u {
                    course.reverse();
                }
                paths[e] = course;
                prev = t;
            }
        }
        // Isolated stations have no incident edge to participate in the search.
        for &v in &self.mesh.isolated {
            let mut a = self.at[v];
            while self.paths.iter().any(|p| p.hits(Path::new(a, a, 0, false))) || at[..v].contains(&point(a)) {
                a[0] += 1;
            }
            at[v] = point(a);
        }
        Routed { at, paths }
    }
}
