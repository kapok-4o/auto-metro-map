use super::*;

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

impl Junction {
    fn follows(&self, a: usize, b: usize) -> bool {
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
    fn detail(&self, v: usize, m: &Move, near: &Neighbourhood, axes: &[(usize, Point)]) -> (i32, f64) {
        let row = &self.mesh.junctions[v];
        let mut dirs = [0; 8];
        let mut bends = 0;
        let mut walks = near.walk_cost(m.at);
        for (i, end) in row.ends.iter().enumerate() {
            let p = m.paths[i];
            dirs[i] = p.dirs[end.side];
            let mut far = self.dirs[end.far];
            far[end.slot] = p.dirs[1 - end.side];
            bends += i32::from(p.turns()) + self.mesh.junctions[end.far].changes(far);
            walks += near.walk_crossings(m.at, p);
        }
        bends += row.changes(dirs);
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

    pub(in crate::route) fn refine(&mut self, g: &Graph) {
        if self.stage != Stage::Detail {
            return;
        }
        let axes = baselines(g, self.mesh);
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
                let (count, score) = self.detail(v, &old, &near, &axes[v]);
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
                        let (bends, value) = self.detail(v, &m, &near, &axes[v]);
                        let rank = value + 32. * f64::from(bends - count);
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
            self.paths[e.chain] = p;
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
                if gap(dir(a), dir(moving)) != 2 || far.fixed || g.nodes[w].station.is_none() || self.mesh.walk_degree[w] == 0 {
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
