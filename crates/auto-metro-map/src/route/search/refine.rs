use super::*;

mod local;

// Consecutive interchanges give a long baseline for the direction of a
// service. A bend halfway along a chain must not reset that baseline.
fn baselines(g: &Graph, mesh: &Mesh) -> Vec<Vec<(usize, Point)>> {
    let mut result = vec![Vec::new(); g.nodes.len()];
    let transfer = |v: usize| g.nodes[v].lines.len() > 1 || mesh.walk_degree[v] != 0;
    let lines = |end: &End| &g.edges[mesh.chains[end.chain].edges[0]].lines;
    for &v in &mesh.active {
        if !transfer(v) {
            continue;
        }
        for end in &mesh.junctions[v].ends {
            for line in lines(end) {
                let mut next = *end;
                for _ in 0..mesh.active.len() {
                    let w = next.far;
                    if transfer(w) {
                        let a = g.nodes[v].at;
                        let b = g.nodes[w].at;
                        if v < w && a != b && !result[v].iter().any(|&(u, _)| u == w) {
                            let dir = [b[0] - a[0], b[1] - a[1]];
                            result[v].push((w, dir));
                            result[w].push((v, dir.map(|x| -x)));
                        }
                        break;
                    }
                    let mut exits = mesh.junctions[w].ends.iter().filter(|e| e.chain != next.chain && lines(e).contains(line));
                    let Some(exit) = exits.next() else {
                        break;
                    };
                    if exits.next().is_some() {
                        break;
                    }
                    next = *exit;
                }
            }
        }
    }
    result
}

// Give an avoidable transfer bend one extra bend's weight in the
// ranking. The limit on the actual number of bends stays unchanged.
const BEND_COST: f64 = 32.;

impl Junction {
    pub(super) fn follows(&self, a: usize, b: usize) -> bool {
        (self.through[a.max(b)] | self.returns[a.max(b)]) & (1 << a.min(b)) != 0
    }

    fn changes(&self, dirs: [u8; 8]) -> i32 {
        if self.terminal {
            return 0;
        }
        let mut bends = 0;
        for i in 0..self.ends.len() {
            let mut pairs = self.through[i] | self.returns[i];
            while pairs != 0 {
                let j = pairs.trailing_zeros() as usize;
                pairs &= pairs - 1;
                bends += i32::from(gap(dirs[i], dirs[j]) != 4);
            }
        }
        bends
    }
}

impl Drawing<'_> {
    // A short run between two opposite turns interrupts the apparent
    // direction of a service. Check both folds within the chain and the
    // through directions at either end, even across a stationless node.
    fn doglegs(&self, v: usize, dirs: [u8; 8], paths: &[Path; 8]) -> i32 {
        let row = &self.mesh.junctions[v];
        let mut count = 0;
        for (i, end) in row.ends.iter().enumerate() {
            let p = paths[i];
            let a = p.ends[end.side];
            let b = p.ends[1 - end.side];
            let far = &self.mesh.junctions[end.far];
            let opposite = |d: u8| (d + 4) % 8;
            if p.turns() {
                if length(a, p.bend) <= 3. {
                    count += (0..row.ends.len()).filter(|&j| row.follows(i, j) && dirs[j] == p.dirs[1 - end.side]).count() as i32;
                }
                if length(b, p.bend) <= 3. {
                    count += (0..far.ends.len()).filter(|&j| far.follows(end.slot, j) && self.dirs[end.far][j] == dirs[i]).count()
                        as i32;
                }
            } else if length(a, b) <= 3. {
                for j in 0..row.ends.len() {
                    if row.follows(i, j) && dirs[j] != opposite(dirs[i]) {
                        count += (0..far.ends.len())
                            .filter(|&k| far.follows(end.slot, k) && self.dirs[end.far][k] == opposite(dirs[j]))
                            .count() as i32;
                    }
                }
            }
        }
        count
    }

    // Count a turn at the far end as well. Otherwise straightening one
    // short leg can simply move its two doglegs to the next station.
    fn detail(&self, v: usize, m: &Move, near: &Neighbourhood, axes: &[(usize, Point)], priority: &[bool]) -> (i32, f64) {
        let row = &self.mesh.junctions[v];
        let mut dirs = [0; 8];
        let mut bends = 0;
        let mut transfers = 0;
        let mut count = |u: usize, ports| {
            let turns = self.mesh.junctions[u].changes(ports);
            if priority[u] {
                transfers += turns;
            }
            turns
        };
        let mut walks = near.walk_cost(m.at);
        for (i, end) in row.ends.iter().enumerate() {
            let p = m.paths[i];
            dirs[i] = p.dirs[end.side];
            let mut far = self.dirs[end.far];
            far[end.slot] = p.dirs[1 - end.side];
            bends += i32::from(p.turns()) + count(end.far, far);
            walks += near.walk_crossings(m.at, p);
        }
        bends += count(v, dirs);
        let mut error = 0.;
        for &(w, [x, y]) in axes {
            let [u, t] = delta(m.at, self.at[w]).map(f64::from);
            error += crate::math::atan2(x * t - y * u, x * u + y * t).abs().to_degrees();
        }
        // A fixed perimeter offers few opportunities to remove a jog.
        // Give those moves priority when several corners are forced.
        let weight = if self.heat > 1.5 {
            12.
        } else if self.mesh.pinned {
            0.25
        } else {
            2.
        };
        (
            bends,
            error
                + BEND_COST * f64::from(transfers)
                + if self.heat > 1.5 { 0.35 * m.cost.soft + 1.4 * walks } else { 0.2 * m.cost.soft + 0.7 * walks }
                + weight * f64::from(self.doglegs(v, dirs, &m.paths)),
        )
    }

    // Compare complete alternatives after repairing a conflict. A
    // change at one crossing can displace several transfer intervals.
    pub(in crate::route) fn measures(&self, g: &Graph) -> (usize, f64) {
        let axes = baselines(g, self.mesh);
        let mut bends = self.paths.iter().filter(|p| p.turns()).count();
        let mut sum = 0.;
        let mut count = 0usize;
        for &v in &self.mesh.active {
            bends += self.mesh.junctions[v].changes(self.dirs[v]) as usize;
            for &(w, [x, y]) in &axes[v] {
                if w > v {
                    let [u, t] = delta(self.at[v], self.at[w]).map(f64::from);
                    sum += crate::math::atan2(x * t - y * u, x * u + y * t).abs().to_degrees();
                    count += 1;
                }
            }
        }
        (bends, sum / count.max(1) as f64)
    }

    fn pitch_spread(&self) -> f64 {
        let mut low = f64::INFINITY;
        let mut high = 0_f64;
        for (path, chain) in self.paths.iter().zip(&self.mesh.chains) {
            let pitch = length(path.ends[0], path.ends[1]) / chain.edges.len() as f64;
            low = low.min(pitch);
            high = high.max(pitch);
        }
        high / low
    }

    // Moving one site cannot rotate a whole straight service. On a
    // sparse mesh, try settling the busy junctions before their ends.
    // Compare the resulting through bearings with the original order.
    pub(in crate::route) fn try_junctions_first(&mut self, g: &Graph, start: u64) {
        // Splitting a pair of termini into independent ends adds one
        // vertex. Avoid another full search on densely connected meshes.
        let termini = self.mesh.junctions.iter().filter(|row| row.terminal).count();
        if self.stage != Stage::Detail || self.mesh.chains.len() > self.mesh.active.len() + termini {
            return;
        }
        let (bends, error) = self.measures(g);
        if bends == 0 && error == 0. {
            return;
        }
        let spread = self.pitch_spread();
        let mut other = Self::new(self.mesh, self.scale);
        other.align_termini = false;
        if other.solve_in_order(&mut Random(start), termini == 0) {
            other.refine(g);
            let (turns, deviation) = other.measures(g);
            let pitch = other.pitch_spread();
            if turns <= bends
                && deviation <= error + 1e-6
                && pitch <= spread + 1e-6
                && (turns < bends || deviation + 1e-6 < error || pitch + 1e-6 < spread)
            {
                *self = other;
            }
        }
    }

    // Adjacent diagonal rows are only 1/sqrt(2) cells apart. A single
    // endpoint move would bend a straight isolated chain. Translate both
    // ends together and let expand interpolate its intermediate stops.
    fn separate_diagonals(&mut self) {
        for (i, chain) in self.mesh.chains.iter().enumerate() {
            let p = self.paths[i];
            let ends = [chain.nodes[0], chain.nodes[chain.edges.len()]];
            if p.turns()
                || p.dirs[0].is_multiple_of(2)
                || ends.iter().any(|&v| self.mesh.junctions[v].ends.len() != 1 || self.mesh.walk_degree[v] != 0)
            {
                continue;
            }
            let narrow = |path: Path, q: Path| {
                let run = path.ends.map(point);
                parallel_gap(run, [q.ends[0], q.bend].map(point)).is_some()
                    || q.turns() && parallel_gap(run, [q.bend, q.ends[1]].map(point)).is_some()
            };
            if !self.paths.iter().any(|&q| narrow(p, q)) {
                continue;
            }
            let clear = |path: Path| {
                self.paths.iter().enumerate().all(|(j, &q)| i == j || !path.hits(q) && !narrow(path, q))
                    && self.mesh.walks.iter().all(|&pair| !blocks(pair.map(|v| self.at[v]), path))
            };
            let best = [[1, 0], [-1, 0], [0, 1], [0, -1]]
                .map(|[x, y]| {
                    let [a, b] = p.ends.map(|[u, v]| [u + x, v + y]);
                    Path::new(a, b, 0, false)
                })
                .into_iter()
                .filter(|&q| clear(q))
                .min_by(|a, b| {
                    let error = |q: &Path| {
                        ends.into_iter()
                            .zip(q.ends)
                            .map(|(v, t)| crate::shape::distance(point(t), self.mesh.targets[v].map(|x| x * self.scale)))
                            .sum::<f64>()
                    };
                    error(a).total_cmp(&error(b))
                });
            if let Some(q) = best {
                self.set_path(i, q);
                for (v, at) in ends.into_iter().zip(q.ends) {
                    self.at[v] = at;
                }
            }
        }
    }

    pub(in crate::route) fn refine(&mut self, g: &Graph) {
        if self.stage != Stage::Detail {
            return;
        }
        let axes = baselines(g, self.mesh);
        let mut priority = vec![false; g.nodes.len()];
        for &v in &self.mesh.active {
            priority[v] = self.mesh.junctions[v].trunk || g.local_refinements() && self.mesh.through_priority(g, v);
        }
        let protect_straights = self.mesh.pinned
            && self.mesh.junctions.iter().all(|row| !row.crossing)
            && self.mesh.junctions.iter().any(|row| row.ends.len() >= 5);
        for _ in 0..3 {
            let mut changed = false;
            for &v in &self.mesh.active {
                if self.mesh.junctions[v].fixed {
                    continue;
                }
                let mut near = Neighbourhood::new(self, v, 3);
                let [x, y] = self.at[v];
                let old = self.try_at(v, [x, y], &mut near, true);
                let (count, score) = self.detail(v, &old, &near, &axes[v], &priority);
                let mut best = old;
                let mut minimum = score;
                for dx in -3..=3 {
                    for dy in -3..=3 {
                        let m = self.try_at(v, [x + dx, y + dy], &mut near, false);
                        if m.cost.faults != 0
                            || self.mesh.junctions[v].ends.iter().zip(&m.paths).any(|(end, p)| {
                                length(p.ends[0], p.ends[1]) < 0.5 * self.mesh.chains[end.chain].edges.len() as f64
                            })
                        {
                            continue;
                        }
                        let (bends, value) = self.detail(v, &m, &near, &axes[v], &priority);
                        let rank = value + BEND_COST * f64::from(bends - count);
                        // Do not buy a better bearing by folding another
                        // straight chain when the ring has no crossing ports.
                        if protect_straights
                            && bends == count
                            && m.paths.iter().filter(|p| p.turns()).count() > old.paths.iter().filter(|p| p.turns()).count()
                        {
                            continue;
                        }
                        // On a grid with no walking links, spreading a
                        // junction can improve the bearing at the cost
                        // of longer approaches. Keep the spacing unless
                        // the move also removes a bend.
                        if !self.mesh.pinned
                            && !self.corrected
                            && self.mesh.walks.is_empty()
                            && axes[v].len() >= 2
                            && bends == count
                            && m.cost.soft > old.cost.soft + 10.
                        {
                            continue;
                        }
                        if bends <= count && (value <= score + 3. || self.mesh.pinned) && rank + 1e-6 < minimum {
                            best = m;
                            minimum = rank;
                        }
                    }
                }
                if minimum < score {
                    self.apply(v, best);
                    changed = true;
                }
            }
            if !changed {
                break;
            }
        }
        if g.local_refinements() {
            self.touch_up(&axes);
            if !self.mesh.pinned {
                self.straighten_transfers(g, &axes);
            }
        }
        if !g.local_refinements() && self.mesh.junctions.iter().any(|r| r.trunk) {
            self.straighten_transfers(g, &axes);
        }
        self.separate_diagonals();
    }
}

// A bundled line can approach a ring one cell out of alignment. Move
// its crossing along a straight side and translate the aligned arm with
// it. The position of every ring stop is unchanged.
impl Drawing<'_> {
    // Rebuild both ends of every incident chain. A neighbour must
    // see the same bearing as the vertex that moved.
    fn reconnect(&mut self, v: usize) {
        for (i, e) in self.mesh.junctions[v].ends.iter().enumerate() {
            let p = Path::new(self.at[v], self.at[e.far], e.side, self.dirs[v][i] % 2 == 1);
            self.set_path(e.chain, p);
            self.dirs[v][i] = p.dirs[e.side];
            self.dirs[e.far][e.slot] = p.dirs[1 - e.side];
        }
    }

    pub(in crate::route) fn straighten_crossings(&mut self, g: &Graph) {
        'crossing: for &v in &self.mesh.active {
            let row = &self.mesh.junctions[v];
            if !row.crossing || !row.fixed {
                continue;
            }
            let pinned = |e: &End| self.mesh.pins[self.mesh.chains[e.chain].edges[0]].is_some();
            let sides: Vec<_> = row.ends.iter().filter(|e| pinned(e)).collect();
            let arms: Vec<_> = row.ends.iter().filter(|e| !pinned(e)).collect();
            let ([a, b], [c, d]) = (sides.as_slice(), arms.as_slice()) else {
                continue;
            };
            let dir = |e: &End| self.paths[e.chain].dirs[e.side];
            if gap(dir(a), dir(b)) != 4
                || gap(dir(c), dir(d)) != 3
                || row.ends.iter().any(|e| self.paths[e.chain].turns())
                || arms.iter().any(|e| g.edges[self.mesh.chains[e.chain].edges[0]].lines.len() < 2)
            {
                continue;
            }
            for (&moving, &other) in [(c, d), (d, c)] {
                let w = moving.far;
                let far = &self.mesh.junctions[w];
                // Translate the perpendicular approach so the crossing
                // becomes a right angle without tilting the through line.
                if gap(dir(a), dir(moving)) != 2
                    || far.fixed
                    || far.guide.is_some()
                    || g.nodes[w].station.is_none()
                    || self.mesh.walk_degree[w] == 0
                {
                    continue;
                }

                for side in &sides {
                    let shift = delta(self.at[v], self.at[side.far]).map(i32::signum);
                    let next = std::array::from_fn(|k| self.at[v][k] + shift[k]);
                    if next == self.at[side.far] || direction(next, self.at[other.far]) != (dir(moving) ^ 4) {
                        continue;
                    }
                    let mut trial = self.clone();
                    trial.at[v] = next;
                    trial.at[w] = std::array::from_fn(|k| self.at[w][k] + shift[k]);
                    trial.reconnect(v);
                    trial.reconnect(w);
                    if trial.paths[other.chain].turns()
                        || trial.dirs[w] != self.dirs[w]
                        || trial.conflicts().0 != 0
                        || far.ends.iter().any(|e| trial.paths[e.chain].turns() && !self.paths[e.chain].turns())
                    {
                        continue;
                    }
                    if self
                        .mesh
                        .walks
                        .iter()
                        .any(|&[x, y]| [x, y].contains(&w) && length(trial.at[x], trial.at[y]) > length(self.at[x], self.at[y]))
                    {
                        continue;
                    }
                    *self = trial;
                    continue 'crossing;
                }
            }
        }
    }
}

#[test]
fn place_the_only_bend_between_stops_instead_of_at_the_interchange() {
    use crate::graph::{Edge, Node};
    // The two fixed ends need one change of bearing. The short spur
    // terminates at the interchange and has no through movement there.
    let mut g = Graph::default();
    let targets = [[0., 0.], [-1., 0.], [-2., 0.], [1., 0.], [2., 1.], [2., 2.], [0., -1.]];
    for (v, at) in targets.into_iter().enumerate() {
        let lines = match v {
            0 => vec![0, 1],
            6 => vec![1],
            _ => vec![0],
        };
        g.nodes.push(Node { station: Some(v), at, lines });
    }
    for ends in [[2, 1], [1, 0], [0, 3], [3, 4], [4, 5], [0, 6]] {
        g.edges.push(Edge { ends, lines: vec![usize::from(ends[1] == 6)] });
    }
    let adj = rotation(&g, &targets).unwrap();
    let mut mesh = Mesh::new(&g, &targets, &adj, &[], 1.);
    mesh.junctions[2].fixed = true;
    mesh.junctions[5].fixed = true;
    let mut drawing = Drawing::new(&mesh, 1.);
    drawing.stage = Stage::Detail;
    drawing.refine(&g);
    assert_eq!(drawing.conflicts().0, 0);
    assert_eq!(drawing.measures(&g).0, 1);
    assert_eq!(mesh.junctions[0].changes(drawing.dirs[0]), 0);
}

#[test]
fn retry_can_rotate_a_straight_shared_run_without_stretching_one_hop() {
    use crate::graph::{Edge, Node};
    let targets = [[0., 0.], [1., 1.], [2., 2.]];
    let mut g = Graph::default();
    for (v, &at) in targets.iter().enumerate() {
        g.nodes.push(Node { station: Some(v), at, lines: vec![0, 1] });
        if v > 0 {
            g.edges.push(Edge { ends: [v - 1, v], lines: vec![0, 1] });
        }
    }
    let adj = rotation(&g, &targets).unwrap();
    let mesh = Mesh::new(&g, &targets, &adj, &[], 1.);
    let mut drawing = Drawing::new(&mesh, 1.);
    // The old run is perfectly straight. No single stop can move
    // its bearing to the diagonal without introducing a turn.
    drawing.at = vec![[0, 0], [1, 0], [2, 0]];
    drawing.reconnect(1);
    drawing.stage = Stage::Detail;
    assert!(drawing.measures(&g).1 > 44.);
    drawing.try_junctions_first(&g, 1);
    let (bends, error) = drawing.measures(&g);
    assert_eq!(bends, 0);
    assert!(error < 1e-6);
    assert_eq!(drawing.pitch_spread(), 1.);
}

#[test]
fn move_a_turn_off_the_transfer_only_on_an_exclusive_approach() {
    use crate::graph::{Edge, Node};

    // The two fixed ends cannot be joined without one turn. Moving the
    // junction along the route puts the corner inside one of its hops.
    let targets = [[0., 0.], [-2., 0.], [2., 2.], [0., -1.]];
    for shared in [false, true] {
        let mut g = Graph::default();
        for (v, &at) in targets.iter().enumerate() {
            let mut lines = if v == 3 { vec![1] } else { vec![0] };
            if v == 0 {
                lines.push(1);
            }
            if shared && v != 3 {
                lines.push(2);
            }
            g.nodes.push(Node { station: Some(v), at, lines: lines.clone() });
            if v > 0 {
                g.edges.push(Edge { ends: [0, v], lines });
            }
        }
        let adj = rotation(&g, &targets).unwrap();
        let mut mesh = Mesh::new(&g, &targets, &adj, &[], 1.);
        mesh.junctions[1].fixed = true;
        mesh.junctions[2].fixed = true;
        let mut drawing = Drawing::new(&mesh, 1.);
        drawing.stage = Stage::Detail;
        drawing.straighten_transfers(&g, &baselines(&g, &mesh));
        assert_eq!(drawing.conflicts().0, 0);
        assert_eq!(drawing.measures(&g).0, 1);
        assert_eq!(mesh.junctions[0].changes(drawing.dirs[0]), i32::from(shared));
        assert!(!drawing.paths[mesh.junctions[3].ends[0].chain].turns());
    }
}

#[test]
fn split_the_two_turns_on_a_shared_hop() {
    use crate::graph::{Edge, Node};

    // One line runs diagonally on both sides of a vertical shared hop.
    // The other goes straight through both forks. Changing just one arm
    // either collides with its neighbour or adds a third turn.
    let targets = [[0., 0.], [0., 1.], [-1., -1.], [1., 2.], [0., -1.], [0., 2.]];
    let mut g = Graph::default();
    for (v, &at) in targets.iter().enumerate() {
        let lines = match v {
            0 | 1 => vec![0, 1],
            2 | 3 => vec![0],
            _ => vec![1],
        };
        g.nodes.push(Node { station: Some(v), at, lines: lines.clone() });
        if v > 0 {
            g.edges.push(Edge { ends: [if v == 1 { 0 } else { v % 2 }, v], lines });
        }
    }
    let adj = rotation(&g, &targets).unwrap();
    let mesh = Mesh::new(&g, &targets, &adj, &[], 1.);
    let mut drawing = Drawing::new(&mesh, 1.);
    drawing.stage = Stage::Detail;
    drawing.refine(&g);
    assert_eq!(drawing.conflicts().0, 0);
    assert_eq!(drawing.measures(&g).0, 2);
    for [left, right] in [[2, 3], [4, 5]] {
        let a = direction(drawing.at[left], drawing.at[0]);
        let b = direction(drawing.at[0], drawing.at[1]);
        let c = direction(drawing.at[1], drawing.at[right]);
        assert!(a == b || b == c, "one turn per line at {:?}", drawing.at);
    }
}

#[test]
fn slide_a_crossing_without_moving_the_ring_stops() {
    use crate::graph::{Edge, Node};
    let mut g = Graph::default();
    let targets = vec![[0., 0.], [-2., 0.], [2., 0.], [0., 1.], [1., -1.]];
    for (v, &at) in targets.iter().enumerate() {
        let lines = if v < 3 { vec![0] } else { vec![1, 2] };
        g.nodes.push(Node { station: v.checked_sub(1), at, lines: lines.clone() });
        if v != 0 {
            g.edges.push(Edge { ends: [0, v], lines });
        }
    }
    g.links.push([2, 3]);
    let adj = rotation(&g, &targets).unwrap();
    let mut mesh = Mesh::new(&g, &targets, &adj, &[], 1.);
    mesh.targets = targets.clone();
    mesh.junctions[0].fixed = true;
    mesh.pins[..2].fill(Some(0));
    let mut drawing = Drawing::new(&mesh, 1.);
    drawing.straighten_crossings(&g);
    let result = drawing.expand(&g);
    assert_eq!(result.at[1..=2], targets[1..=2]);
    assert_eq!(result.at[0], [1., 0.]);
    assert_eq!(result.at[3], [1., 1.]);
    assert!(result.paths.iter().all(|p| p.len() == 2));
}
