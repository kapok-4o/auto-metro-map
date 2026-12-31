use super::*;

// An offset through a shared hop can lock both forks. Turning one
// approach first would use an occupied port or add a bend. Try two
// neighbouring sites together, including two arms of the same fork.
struct Patch<'a> {
    moved: &'a [usize],
    radius: i32,
    sites: Vec<usize>,
    chains: Vec<usize>,
    nearby: Vec<[usize; 2]>,
}

fn runs(p: Path) -> impl Iterator<Item = [Cell; 2]> {
    let [a, b] = p.ends;
    [[a, p.bend], [p.bend, b]].into_iter().take(1 + usize::from(p.turns()))
}

// Compare projections in lattice coordinates. For a diagonal, one
// step of the integer normal is 1/sqrt(2) cells across the track.
fn parallel(p: Path, q: Path) -> f64 {
    if p.ends.iter().any(|v| q.ends.contains(v)) {
        return 0.;
    }
    let mut total = 0.;
    for [a, b] in runs(p) {
        let [x, y] = delta(a, b).map(i32::signum);
        let normal = |[u, v]: Cell| x * v - y * u;
        let along = |[u, v]: Cell| x * u + y * v;
        let interval = |a, b| {
            let (l, r) = (along(a), along(b));
            (l.min(r), l.max(r))
        };
        for [c, d] in runs(q) {
            if normal(c) == normal(d) && normal(a).abs_diff(normal(c)) == 1 {
                let (l, r) = interval(a, b);
                let (s, t) = interval(c, d);
                total += f64::from((r.min(t) - l.max(s)).max(0)) / if x * y == 0 { 1. } else { SQRT_2 };
            }
        }
    }
    total
}

fn error([x, y]: Point, step: Cell) -> f64 {
    let [u, v] = step.map(f64::from);
    crate::math::atan2(x * v - y * u, x * u + y * v).abs() / std::f64::consts::FRAC_PI_4
}

#[derive(Default)]
struct Rating {
    bends: i32,
    transfers: i32,
    right_angles: i32,
    axes: f64,
    offsets: i32,
    short: i32,
    parallel: f64,
    bearing: f64,
    skew: usize,
    spacing: f64,
}

impl Rating {
    fn cost(&self) -> f64 {
        // One unit is one octant of bearing error or one cell of
        // parallel track. Removing a dogleg can require turning both
        // free arms of a fork by one octant.
        f64::from(2 * (self.bends + self.offsets) + self.short) + self.parallel + self.axes + self.bearing + self.spacing
    }
}

impl<'a> Patch<'a> {
    fn new(d: &Drawing, moved: &'a [usize], radius: i32) -> Self {
        let mut sites = moved.to_vec();
        let mut chains = Vec::new();
        for &v in moved {
            for e in &d.mesh.junctions[v].ends {
                sites.push(e.far);
                chains.push(e.chain);
            }
        }
        sites.sort_unstable();
        sites.dedup();
        chains.sort_unstable();
        chains.dedup();
        let mut nearby = Vec::new();
        for &i in &chains {
            let [a, b] = d.paths[i].ends;
            // Both tracks can move, plus one cell of clearance.
            let margin = 2 * radius + 1;
            let low = std::array::from_fn(|k| a[k].min(b[k]) - margin);
            let high = std::array::from_fn(|k| a[k].max(b[k]) + margin);
            for (j, q) in d.paths.iter().enumerate() {
                if (j > i || !chains.contains(&j)) && !separated(low, high, q.ends[0], q.ends[1]) {
                    nearby.push([i, j]);
                }
            }
        }
        Self { moved, radius, sites, chains, nearby }
    }

    fn rate(&self, d: &Drawing, axes: &[Vec<(usize, Point)>]) -> Option<Rating> {
        let mut r = Rating::default();
        for &v in &self.sites {
            let row = &d.mesh.junctions[v];
            let dirs = d.dirs[v];
            if row.placement_cost(dirs, d.stage, d.align_termini).faults != 0 {
                return None;
            }
            let turns = row.changes(dirs);
            r.bends += turns;
            if !axes[v].is_empty() || d.mesh.walk_degree[v] != 0 || row.ends.len() >= 3 && !row.crossing {
                r.transfers += turns;
            }
            if turns > 0 {
                for i in 0..row.ends.len() {
                    for j in 0..i {
                        r.right_angles += i32::from(row.follows(i, j) && gap(dirs[i], dirs[j]) <= 2);
                    }
                }
            }
            r.offsets += d.offsets(v);
        }
        for &v in self.moved {
            for &(w, axis) in &axes[v] {
                if !self.moved.contains(&w) || v < w {
                    let angle = error(axis, delta(d.at[v], d.at[w]));
                    r.skew += usize::from(angle > 0.5);
                    r.axes += angle;
                }
            }
        }
        for &i in &self.chains {
            let p = d.paths[i];
            let [a, b] = p.ends;
            let pitch = length(a, b) / d.mesh.chains[i].edges.len() as f64;
            if pitch < 0.5 {
                return None;
            }
            r.spacing += crate::math::square(crate::math::ln(pitch / d.scale));
            let angle = error(d.mesh.heading[i], delta(a, b));
            r.skew += usize::from(angle > 0.5);
            r.bearing += angle;
            if p.turns() {
                r.bends += 1;
                // Expansion spaces the intermediate stops by arc length.
                let arm = length(a, p.bend) % pitch;
                r.short += i32::from(arm.min(pitch - arm) < 0.5);
            }
        }
        for &[i, j] in &self.nearby {
            r.parallel += parallel(d.paths[i], d.paths[j]);
        }
        Some(r)
    }

    fn legal(&self, d: &Drawing, original: &Drawing) -> bool {
        for &v in self.moved {
            let mut near = Neighbourhood::new(d, v, 0);
            let state = d.try_at(v, d.at[v], &mut near, true);
            if state.cost.faults != 0 {
                return false;
            }
            if !d.mesh.walks.is_empty() {
                let walks = |near: &Neighbourhood, at, paths: &[Path]| {
                    near.walk_cost(at) + paths.iter().map(|&p| near.walk_crossings(at, p)).sum::<f64>()
                };
                let mut before = Neighbourhood::new(original, v, 0);
                let old = original.try_at(v, original.at[v], &mut before, true);
                let n = d.mesh.junctions[v].ends.len();
                if walks(&near, state.at, &state.paths[..n]) > walks(&before, old.at, &old.paths[..n]) + 1e-6 {
                    return false;
                }
            }
        }
        true
    }

    fn improve(&self, d: &mut Drawing, axes: &[Vec<(usize, Point)>]) {
        let Some(old) = self.rate(d, axes) else { return };
        // An isolated straight has no neighbouring directions to unlock.
        if old.bends == 0 && old.offsets == 0 && old.parallel == 0. && (old.skew == 0 || self.chains.len() == 1) {
            return;
        }
        let mut best = old.cost();
        let mut trial = d.clone();
        let mut winner = None;
        for i in 0..9 {
            for j in 0..9 {
                for &v in &self.sites {
                    trial.dirs[v] = d.dirs[v];
                }
                for (&v, step) in self.moved.iter().zip([i, j]) {
                    let [x, y] = d.at[v];
                    trial.at[v] = [x + step % 3 - 1, y + step / 3 - 1];
                }
                for &v in self.moved {
                    trial.reconnect(v);
                }
                let Some(r) = self.rate(&trial, axes) else { continue };
                // Spacing is solved again after this pass. Never disturb
                // an aligned neighbourhood just for a cheaper length.
                let fixed = r.bends < old.bends
                    || r.offsets < old.offsets
                    || r.short < old.short
                    || r.parallel + 1e-6 < old.parallel
                    || (r.skew < old.skew && r.bearing + r.axes < old.bearing + old.axes);
                if fixed
                    && r.bends <= old.bends
                    && r.transfers <= old.transfers
                    && r.right_angles <= old.right_angles
                    && r.axes <= old.axes + 1e-6
                    && r.offsets <= old.offsets
                    && r.short <= old.short
                    && r.parallel <= old.parallel + 1e-6
                    && (r.cost() + 1e-6 < best || (winner.is_none() && r.offsets < old.offsets && r.cost() <= best + 1e-6))
                    && self.legal(&trial, d)
                {
                    best = r.cost();
                    winner = Some(trial.clone());
                }
            }
        }
        if let Some(winner) = winner {
            *d = winner;
        }
    }

    // A displaced approach can keep its old turn outside the station.
    // Only spend that turn on the same service, never on a shared leg.
    // Keep both adjacent intervals explicit: inserting stops into a new
    // fold changes their pitch and can put a marker near the corner.
    fn align_approach(&self, g: &Graph, d: &Drawing, trial: &mut Drawing, hub: usize) -> bool {
        let mut folds = self.chains.iter().copied().filter(|&i| !d.paths[i].turns() && trial.paths[i].turns());
        let Some(chain) = folds.next() else { return true };
        let row = &d.mesh.junctions[hub];
        let Some(i) = row.ends.iter().position(|e| e.chain == chain) else { return false };
        let [edge] = d.mesh.chains[chain].edges.as_slice() else { return false };
        if folds.next().is_some() || g.edges[*edge].lines.len() != 1 {
            return false;
        }
        let mut exits = (0..row.ends.len()).filter(|&j| row.follows(i, j));
        let Some(j) = exits.next() else { return false };
        if exits.next().is_some() || d.mesh.chains[row.ends[j].chain].edges.len() != 1 || gap(d.dirs[hub][i], d.dirs[hub][j]) == 4
        {
            return false;
        }
        let e = row.ends[i];
        let dir = trial.dirs[hub][j] ^ 4;
        let path = Path::new(trial.at[hub], trial.at[e.far], e.side, dir % 2 == 1);
        trial.set_path(chain, path);
        trial.dirs[hub][i] = path.dirs[e.side];
        trial.dirs[e.far][e.slot] = path.dirs[1 - e.side];
        path.dirs[e.side] == dir
    }

    // Compare each continuation separately. Counting bends alone can
    // trade the straight service at a fork for the one that was turning.
    fn preserves_turns(&self, d: &Drawing, trial: &Drawing) -> bool {
        self.sites.iter().all(|&v| {
            let row = &d.mesh.junctions[v];
            let before = d.dirs[v];
            let after = trial.dirs[v];
            row.terminal
                || (0..row.ends.len())
                    .all(|i| (0..i).all(|j| !row.follows(i, j) || gap(after[i], after[j]) >= gap(before[i], before[j])))
        })
    }

    fn slide<'d>(
        &self,
        g: &Graph,
        d: &Drawing<'d>,
        axes: &[Vec<(usize, Point)>],
        hub: usize,
        best: &mut (i32, f64, Option<Drawing<'d>>),
    ) {
        let Some(old) = self.rate(d, axes) else { return };
        let row = &d.mesh.junctions[hub];
        let turns = row.changes(d.dirs[hub]);
        let mut trial = d.clone();
        let radius = self.radius;
        for dx in -radius..=radius {
            for dy in -radius..=radius {
                if dx == 0 && dy == 0 {
                    continue;
                }
                for &v in &self.sites {
                    trial.dirs[v] = d.dirs[v];
                }
                for &v in self.moved {
                    let [x, y] = d.at[v];
                    trial.at[v] = [x + dx, y + dy];
                }
                for &v in self.moved {
                    trial.reconnect(v);
                }
                if !self.align_approach(g, d, &mut trial, hub) {
                    continue;
                }
                let saved = turns - row.changes(trial.dirs[hub]);
                if saved <= 0 || !self.preserves_turns(d, &trial) {
                    continue;
                }
                let Some(r) = self.rate(&trial, axes) else { continue };
                // A transfer turn costs an extra octant of heading error.
                let gain = old.cost() - r.cost() + f64::from(saved);
                let removed = old.bends - r.bends;
                if gain > 1e-6
                    && (removed > best.0 || removed == best.0 && gain > best.1 + 1e-6)
                    && r.short <= old.short
                    && r.offsets <= old.offsets
                    && self.legal(&trial, d)
                {
                    *best = (removed, gain, Some(trial.clone()));
                }
            }
        }
    }
}

impl Drawing<'_> {
    pub(super) fn straighten_transfers(&mut self, g: &Graph, axes: &[Vec<(usize, Point)>]) {
        let mesh = self.mesh;
        let movable = |v: usize| {
            g.nodes[v].station.is_some() && !mesh.junctions[v].fixed && !mesh.corners[v] && mesh.junctions[v].guide.is_none()
        };
        let transfer = |v: usize| movable(v) && (g.nodes[v].lines.len() > 1 || mesh.walk_degree[v] != 0);
        let mut pending = vec![false; self.at.len()];
        for &v in &mesh.active {
            pending[v] = transfer(v) && (g.local_refinements() || mesh.junctions[v].trunk);
        }
        for _ in 0..12 {
            let next =
                mesh.active.iter().copied().filter(|&v| pending[v]).max_by_key(|&v| mesh.junctions[v].changes(self.dirs[v]));
            let Some(v) = next else { break };
            let row = &mesh.junctions[v];
            if row.changes(self.dirs[v]) == 0 {
                break;
            }
            pending[v] = false;
            let mut best = (0, 0., None);
            for u in std::iter::once(v).chain(row.ends.iter().map(|e| e.far).filter(|&w| movable(w))) {
                let radius = if u == v { 2 } else { 1 };
                Patch::new(self, &[u], radius).slide(g, self, axes, v, &mut best);
                // A short free arm can follow its junction without
                // changing any bearing or interval on the arm itself.
                let mut group = vec![u];
                for e in &mesh.junctions[u].ends {
                    let w = e.far;
                    if w != v
                        && movable(w)
                        && mesh.junctions[w].ends.len() == 1
                        && mesh.walk_degree[w] == 0
                        && mesh.chains[e.chain].edges.len() <= 3
                    {
                        group.push(w);
                        Patch::new(self, &[u, w], radius).slide(g, self, axes, v, &mut best);
                    }
                }
                if group.len() > 2 {
                    Patch::new(self, &group, radius).slide(g, self, axes, v, &mut best);
                }
            }
            if let Some(winner) = best.2 {
                *self = winner;
                for e in &row.ends {
                    pending[e.far] = transfer(e.far);
                }
            }
        }
    }

    fn offsets(&self, v: usize) -> i32 {
        let mut paths = [Path::default(); 8];
        for (p, e) in paths.iter_mut().zip(&self.mesh.junctions[v].ends) {
            *p = self.paths[e.chain];
        }
        self.doglegs(v, self.dirs[v], &paths)
    }

    pub(super) fn touch_up(&mut self, axes: &[Vec<(usize, Point)>]) {
        let mut pairs = Vec::new();
        for &v in &self.mesh.active {
            let row = &self.mesh.junctions[v];
            let offsets = self.offsets(v);
            let bends = row.changes(self.dirs[v]) + row.ends.iter().filter(|e| self.paths[e.chain].turns()).count() as i32;
            let skew = row.ends.iter().enumerate().any(|(i, _)| self.dirs[v][i] != row.preferred[i]);
            // Moving the end of a contracted chain also moves every
            // interpolated stop. Confine the edit to short approaches.
            let movable = |w: usize| {
                let site = &self.mesh.junctions[w];
                !site.fixed
                    && site.guide.is_none()
                    && !self.mesh.corners[w]
                    && site.ends.iter().all(|e| self.mesh.chains[e.chain].edges.len() <= 3)
            };
            for (i, e) in row.ends.iter().enumerate() {
                if !movable(e.far) {
                    continue;
                }
                for w in row.ends[..i].iter().map(|f| f.far).chain([v]).filter(|&w| movable(w)) {
                    pairs.push((std::cmp::Reverse((offsets, bends, skew)), [w.min(e.far), w.max(e.far)]));
                }
            }
        }
        pairs.sort_unstable();
        // Cap work independently of network size, even at busy hubs.
        let mut seen = Vec::new();
        for (_, pair) in pairs {
            if !seen.contains(&pair) {
                Patch::new(self, &pair, 1).improve(self, axes);
                seen.push(pair);
                if seen.len() == 12 {
                    break;
                }
            }
        }
    }
}

// A single long hop can determine the heading of a whole contracted
// line, even when the remaining stops run back in the other direction.
// Only a free-standing run can afford a new turn: at a junction the
// chosen heading also protects other services and their label space.
impl Drawing<'_> {
    pub(in crate::route) fn pivot_tail(&self, g: &Graph, r: &mut Routed) {
        let free = |v: usize| self.mesh.junctions[v].ends.len() == 1 && self.mesh.walk_degree[v] == 0 && !self.mesh.corners[v];
        for &v in self.mesh.active.iter().filter(|&&v| free(v)).take(12) {
            let e = self.mesh.junctions[v].ends[0];
            let chain = &self.mesh.chains[e.chain];
            let n = chain.edges.len();
            let path = self.paths[e.chain];
            if !(2..=crate::route::PIVOT_HOPS).contains(&n) || path.turns() || !free(e.far) {
                continue;
            }
            let at = |i: usize| chain.nodes[if e.side == 1 { i } else { n - i }];
            let vector = |i: usize| {
                let [p, q] = [at(i), at(i + 1)].map(|u| g.nodes[u].at);
                [q[0] - p[0], q[1] - p[1]]
            };
            let dist = |i| {
                let [x, y] = vector(i);
                crate::math::hypot(x, y)
            };
            let start = self.at[e.far];
            let dir = path.dirs[1 - e.side];
            let step = STEPS[usize::from(dir)];
            if dist(0) <= (1..n).map(dist).sum::<f64>() || error(vector(0), step) > 1. {
                continue;
            }
            let worst = |s| (1..n).map(|i| error(vector(i), s)).fold(0., f64::max);
            // Pay for a new corner only if the worst hop improves by
            // a full octant and none of the new errors exceeds one.
            let before = worst(step);
            if before <= 1. {
                continue;
            }
            let pitch = length(start, self.at[v]) / n as f64;
            let stride = |s: Cell| s.map(|k| k * (pitch / length([0, 0], s)).round().max(1.) as i32);
            let first = stride(step);
            let pivot: Cell = std::array::from_fn(|k| start[k] + first[k]);
            let mut turn = None;
            let mut best = f64::INFINITY;
            for (i, &s) in STEPS.iter().enumerate() {
                let score = worst(s);
                if gap(dir, i as u8) > 2 || score > 1. || score + 1. > before || score >= best {
                    continue;
                }
                let next = stride(s);
                let end = std::array::from_fn(|k| pivot[k] + next[k] * (n as i32 - 1));
                let tail = Path::new(pivot, end, 0, false);
                if self.paths.iter().enumerate().any(|(i, &p)| i != e.chain && tail.hits(p))
                    || self.mesh.walks.iter().any(|link| blocks(link.map(|w| self.at[w]), tail))
                    || self.mesh.isolated.iter().any(|&w| {
                        let a = r.at[w].map(|x| x as i32);
                        tail.hits(Path::new(a, a, 0, false))
                    })
                {
                    continue;
                }
                turn = Some(next);
                best = score;
            }
            if let Some(next) = turn {
                for i in 1..=n {
                    r.at[at(i)] = point(std::array::from_fn(|k| pivot[k] + next[k] * (i as i32 - 1)));
                }
                for &i in &chain.edges {
                    r.paths[i] = g.edges[i].ends.map(|w| r.at[w]).to_vec();
                }
                // Subsequent collision tests would need the expanded paths.
                return;
            }
        }
    }
}
