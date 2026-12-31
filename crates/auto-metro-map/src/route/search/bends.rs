use super::*;

impl Mesh {
    fn transfer(&self, g: &Graph, v: usize) -> bool {
        g.nodes[v].station.is_some() && (g.nodes[v].lines.len() > 1 || self.walk_degree[v] != 0)
    }

    // The sole through pair can use the opposite ports if one side
    // has intermediate stops on the way to an independent terminus.
    pub(super) fn through_priority(&self, g: &Graph, v: usize) -> bool {
        let row = &self.junctions[v];
        if row.terminal || !self.transfer(g, v) {
            return false;
        }
        let mut pairs = (0..row.ends.len()).flat_map(|i| (0..i).filter_map(move |j| row.follows(i, j).then_some([i, j])));
        let Some(pair) = pairs.next() else { return false };
        pairs.next().is_none()
            && pair.iter().any(|&i| {
                let e = row.ends[i];
                self.chains[e.chain].edges.len() > 1 && self.junctions[e.far].ends.len() == 1 && self.walk_degree[e.far] == 0
            })
    }
}

// An open run ends when the continuation is ambiguous in either
// direction. In particular, do not pair the two arms of a fork.
impl Junction {
    fn partner(&self, slot: usize) -> Option<usize> {
        if self.terminal {
            return None;
        }
        let unique = |i: usize| {
            let mut exits = (0..self.ends.len()).filter(|&j| self.through[i.max(j)] & (1 << i.min(j)) != 0);
            let j = exits.next()?;
            exits.next().is_none().then_some(j)
        };
        let j = unique(slot)?;
        (unique(j) == Some(slot)).then_some(j)
    }
}

#[derive(Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord)]
struct Turns {
    total: usize,
    transfers: usize,
    right_angles: usize,
}

impl Turns {
    fn junction(&mut self, a: u8, b: u8, transfer: bool) {
        let separation = gap(a, b);
        self.total += usize::from(separation != 4);
        self.transfers += usize::from(transfer && separation != 4);
        self.right_angles += usize::from(separation == 2);
    }
}

#[derive(Clone, Copy, Default)]
struct State {
    at: Cell,
    arrival: u8,
    turns: Turns,
    geometry: f64,
    previous: usize,
    path: Path,
}

impl State {
    fn better(&self, other: &Self) -> bool {
        (self.turns, self.geometry) < (other.turns, other.geometry)
    }
}

fn pivot([x, y]: Cell, distance: f64, [dx, dy]: Cell) -> Cell {
    let steps = (distance / length([0, 0], [dx, dy])).round() as i32;
    [x + dx * steps, y + dy * steps]
}

impl Drawing<'_> {
    pub(in crate::route) fn place_bends(&mut self, g: &Graph) {
        let mut seen = vec![false; self.paths.len()];
        let mut run = Vec::new();
        for &v in &self.mesh.active {
            let row = &self.mesh.junctions[v];
            if row.ends.len() == 4 && g.nodes[v].station.is_some() {
                self.balance_turns(v);
            }
            for (slot, &first) in row.ends.iter().enumerate() {
                if seen[first.chain] || row.partner(slot).is_some() {
                    continue;
                }
                run.clear();
                let mut end = first;
                loop {
                    seen[end.chain] = true;
                    run.push(end);
                    let next = &self.mesh.junctions[end.far];
                    let Some(j) = next.partner(end.slot) else { break };
                    end = next.ends[j];
                }
                if run.len() >= 2 {
                    self.optimize_run(g, v, &run);
                }
            }
        }
    }

    // Two non-alternating pairs of arms cannot both run straight.
    // With two free approaches per service the best attainable maximum
    // turn is 45 degrees: three sectors per pair, one between pairs.
    fn balance_turns(&mut self, v: usize) {
        let row = &self.mesh.junctions[v];
        let Some(first) = (0..2).find(|&i| row.partner(i) == Some(i + 1) && row.partner(i + 2) == Some((i + 3) % 4)) else {
            return;
        };
        if self.mesh.corners[v] || row.ends.iter().any(|e| self.anchored(e.far, true)) {
            return;
        }
        // Adding a second turn is justified only if both geographic
        // changes of heading round to 45 degrees on the lattice.
        let outward = |slot: usize| {
            let end = row.ends[slot];
            let unit = self.mesh.heading[end.chain];
            if end.side == 0 {
                unit
            } else {
                unit.map(|x| -x)
            }
        };
        let mut balanced = true;
        for i in [first, first + 2] {
            let j = (i + 1) % 4;
            let [x, y] = outward(i);
            let [a, b] = outward(j);
            let turn = crate::math::atan2((x * b - y * a).abs(), -(x * a + y * b));
            if (turn / std::f64::consts::FRAC_PI_4).round() != 1. {
                return;
            }
            balanced &= gap(self.dirs[v][i], self.dirs[v][j]) == 3;
        }
        if balanced {
            return;
        }
        let mut best = None;
        let mut cost = f64::INFINITY;
        for start in 0..8 {
            let mut trial = self.clone();
            let mut value = 0.;
            for (i, offset) in [0, 3, 4, 7].into_iter().enumerate() {
                let slot = (first + i) % 4;
                let end = row.ends[slot];
                let a = self.at[v];
                let b = pivot(a, length(a, self.at[end.far]), STEPS[(start + offset) % 8]);
                let path = Path::new(a, b, end.side, false);
                trial.set_chain(v, end, path);
                value += self.penalties(end, path).into_iter().sum::<f64>();
            }
            if value < cost && self.clear_run(&trial, &row.ends) {
                best = Some(trial);
                cost = value;
            }
        }
        if let Some(trial) = best {
            *self = trial;
        }
    }

    fn anchored(&self, v: usize, terminal: bool) -> bool {
        let degree = if terminal { 1 } else { 2 };
        self.mesh.junctions[v].fixed
            || self.mesh.junctions[v].guide.is_some()
            || self.mesh.junctions[v].ends.len() != degree
            || self.mesh.walk_degree[v] != 0
            || self.mesh.corners[v]
    }

    fn sites(&self, v: usize, terminal: bool, fixed: bool) -> Vec<Cell> {
        let [x, y] = self.at[v];
        let mut sites = vec![[x, y]];
        if !fixed && !self.anchored(v, terminal) {
            sites.extend(STEPS.map(|[dx, dy]| [x + dx, y + dy]));
            if terminal {
                let a = self.at[self.mesh.junctions[v].ends[0].far];
                for ray in STEPS {
                    let site = pivot(a, length([x, y], a), ray);
                    if !sites.contains(&site) {
                        sites.push(site);
                    }
                }
            }
        }
        sites
    }

    fn optimize_run(&mut self, g: &Graph, start: usize, run: &[End]) {
        let mut old = Turns::default();
        for (i, end) in run.iter().enumerate() {
            old.total += usize::from(self.paths[end.chain].turns());
            if let Some(next) = run.get(i + 1) {
                old.junction(
                    self.dirs[end.far][end.slot],
                    self.paths[next.chain].dirs[next.side],
                    self.mesh.transfer(g, end.far),
                );
            }
        }
        // Refinement may have moved the only turn just outside the
        // station. Give the free approach a chance to shed it entirely.
        if old.total == 0
            || (old.transfers == 0 && !run[..run.len() - 1].iter().any(|end| self.mesh.through_priority(g, end.far)))
        {
            return;
        }

        // Straightening between independent junctions couples their
        // spacing constraints. Only exchange the two shortest folds in
        // that case. A line with one anchor can realign its free arms.
        // Where two services terminate together the original port
        // stays fixed, but there is no onward track to straighten.
        let fixed = std::iter::once(start)
            .chain(run.iter().map(|e| e.far))
            .enumerate()
            .filter(|&(i, v)| {
                let terminal = i == 0 || i == run.len();
                g.nodes[v].station.is_some()
                    && self.anchored(v, terminal)
                    && !(terminal && self.mesh.junctions[v].terminal && self.mesh.walk_degree[v] == 0)
            })
            .nth(1)
            .is_some();
        if fixed && run.iter().all(|e| !self.paths[e.chain].turns()) {
            return;
        }
        let mut layers = Vec::with_capacity(run.len());
        let mut states: Vec<_> = self.sites(start, true, fixed).into_iter().map(|at| State { at, ..State::default() }).collect();
        let mut v = start;
        for (i, &end) in run.iter().enumerate() {
            let last = i + 1 == run.len();
            let incoming = i.checked_sub(1).map(|j| run[j].slot);
            let slot = self.mesh.junctions[end.far].ends[end.slot].slot;
            let mut layer = Vec::new();
            // Each layer keeps the cheapest prefix per arrival site and
            // ray. A later departure needs both to price the next turn.
            for b in self.sites(end.far, last, fixed) {
                let mut best: [Option<State>; 8] = [None; 8];
                for (previous, state) in states.iter().enumerate() {
                    if state.at == b {
                        continue;
                    }
                    for diagonal in [false, true] {
                        let path = Path::new(state.at, b, end.side, diagonal);
                        if diagonal && !path.turns() {
                            continue;
                        }
                        let arrival = path.dirs[1 - end.side];
                        if last && self.mesh.junctions[end.far].ends.len() > 1 && arrival != self.dirs[end.far][end.slot] {
                            continue;
                        }
                        let depart = path.dirs[end.side];
                        let mut turns = state.turns;
                        if let Some(j) = incoming {
                            let mut dirs = self.dirs[v];
                            dirs[j] = state.arrival;
                            dirs[slot] = depart;
                            if self.mesh.junctions[v].cost(dirs, Stage::Detail).faults != 0 {
                                continue;
                            }
                            turns.junction(state.arrival, depart, self.mesh.transfer(g, v));
                        } else if self.mesh.junctions[v].ends.len() > 1 && depart != self.dirs[v][slot] {
                            continue;
                        }
                        turns.total += usize::from(path.turns());
                        if turns.total > old.total || turns.transfers > old.transfers {
                            continue;
                        }
                        let geometry = state.geometry + self.penalties(end, path).into_iter().sum::<f64>();
                        let candidate = State { at: b, arrival, turns, geometry, previous, path };
                        let entry = &mut best[arrival as usize];
                        if entry.as_ref().is_none_or(|s| candidate.better(s)) {
                            *entry = Some(candidate);
                        }
                    }
                }
                layer.extend(best.into_iter().flatten());
            }
            layers.push(states);
            states = layer;
            v = end.far;
        }

        let Some(mut winner) = states.into_iter().reduce(|a, b| if b.better(&a) { b } else { a }) else { return };
        if winner.turns >= old {
            return;
        }
        let mut trial = self.clone();
        for (i, &end) in run.iter().enumerate().rev() {
            let v = if i == 0 { start } else { run[i - 1].far };
            trial.set_chain(v, end, winner.path);
            winner = layers[i][winner.previous];
        }
        if self.clear_run(&trial, run) {
            *self = trial;
        }
    }

    fn set_chain(&mut self, v: usize, end: End, path: Path) {
        let slot = self.mesh.junctions[end.far].ends[end.slot].slot;
        self.set_path(end.chain, path);
        self.at[v] = path.ends[end.side];
        self.at[end.far] = path.ends[1 - end.side];
        self.dirs[v][slot] = path.dirs[end.side];
        self.dirs[end.far][end.slot] = path.dirs[1 - end.side];
    }

    // The prefix cannot see a nonadjacent self-contact or a track
    // outside this service. Check the whole proposal before committing.
    fn clear_run(&self, trial: &Self, run: &[End]) -> bool {
        trial.conflicts().0 == 0
            && self.mesh.walks.iter().all(|&[a, b]| {
                let walk = [self.at[a], self.at[b]];
                run.iter().all(|e| !blocks(walk, trial.paths[e.chain]) || blocks(walk, self.paths[e.chain]))
            })
    }
}

#[test]
fn a_free_approach_can_lose_its_last_fold_after_the_station_is_straight() {
    use crate::graph::{Edge, Node};

    let points = [[0., 0.], [-1., 0.], [-2., 0.], [1., 0.], [2., 1.], [0., -1.]];
    let mut g = Graph::default();
    for (v, &at) in points.iter().enumerate() {
        let lines = match v {
            0 => vec![0, 1],
            5 => vec![1],
            _ => vec![0],
        };
        g.nodes.push(Node { station: Some(v), at, lines });
    }
    for ends in [[0, 1], [1, 2], [0, 3], [3, 4], [0, 5]] {
        g.edges.push(Edge { ends, lines: vec![usize::from(ends[1] == 5)] });
    }
    let adj = rotation(&g, &points).unwrap();
    let mesh = Mesh::new(&g, &points, &adj, &[], 1.);
    let mut drawing = Drawing::new(&mesh, 1.);
    drawing.stage = Stage::Detail;
    let arm = *mesh.junctions[0].ends.iter().find(|e| e.far == 4).unwrap();
    drawing.set_chain(0, arm, Path::new([0, 0], [2, 1], arm.side, false));
    assert_eq!(drawing.measures(&g).0, 1);
    drawing.place_bends(&g);
    assert_eq!(drawing.measures(&g).0, 0);
    assert_eq!(drawing.conflicts().0, 0);
}

#[test]
fn complementary_folds_keep_a_walking_transfer_straight() {
    use crate::graph::{Edge, Node};

    // The three walks anchor both lines. Between stops each one
    // needs a diagonal and a horizontal step, in either order.
    let points = [[0., 0.], [2., 1.], [4., 2.], [0., -2.], [2., -1.], [4., 0.]];
    let mut g = Graph::default();
    for (i, &at) in points.iter().enumerate() {
        g.nodes.push(Node { station: Some(i), at, lines: vec![i / 3] });
    }
    for i in [0, 1, 3, 4] {
        g.edges.push(Edge { ends: [i + 1, i], lines: vec![i / 3] });
    }
    g.links = vec![[0, 3], [1, 4], [2, 5]];
    let adj = rotation(&g, &points).unwrap();
    let mut mesh = Mesh::new(&g, &points, &adj, &[], 1.);
    mesh.targets = points.to_vec();
    let mut drawing = Drawing::new(&mesh, 1.);
    drawing.stage = Stage::Detail;
    for v in [1, 4] {
        assert_eq!(gap(drawing.dirs[v][0], drawing.dirs[v][1]), 3);
    }
    drawing.place_bends(&g);
    assert_eq!(drawing.expand(&g).at, points);
    assert!(drawing.paths.iter().all(|p| p.turns()));
    for v in [1, 4] {
        assert_eq!(gap(drawing.dirs[v][0], drawing.dirs[v][1]), 4);
    }
    assert_eq!(drawing.conflicts().0, 0);
}

#[test]
fn adjacent_service_pairs_share_the_turn_without_swapping_ports() {
    use crate::graph::{Edge, Node};
    let points = [[0., 0.], [1., 0.], [-1., 0.], [-1., -1.], [1., -1.]];
    let mut g = Graph::default();
    for (i, &at) in points.iter().enumerate() {
        let lines = if i == 0 { vec![0, 1] } else { vec![(i - 1) / 2] };
        g.nodes.push(Node { station: Some(i), at, lines: lines.clone() });
        if i != 0 {
            g.edges.push(Edge { ends: [0, i], lines });
        }
    }
    // Both services turn 45 degrees geographically, but rounding
    // the targets has put the entire turn on the second service.
    g.nodes[2].at = [-1., 1.];
    g.nodes[3].at = [-1., 0.];
    let adj = rotation(&g, &points).unwrap();
    let mesh = Mesh::new(&g, &points, &adj, &[], 1.);
    let mut drawing = Drawing::new(&mesh, 1.);
    drawing.stage = Stage::Detail;
    drawing.place_bends(&g);
    for i in 0..4 {
        let j = mesh.junctions[0].partner(i).unwrap();
        assert_eq!(gap(drawing.dirs[0][i], drawing.dirs[0][j]), 3);
    }
    assert_eq!(drawing.conflicts().0, 0);
}
