//! Register the centre before lattice search. Keep the coordinate along a
//! corridor free: the stops on it still have to accept intersecting lines.
use super::*;
use std::collections::BTreeSet;

pub(crate) fn trunks(g: &Graph) -> Vec<usize> {
    let walks: BTreeSet<_> = g.links.iter().flatten().copied().collect();
    crate::skeleton::trunks(
        g.nodes.iter().enumerate().filter_map(|(v, n)| n.station.map(|_| (n.lines.as_slice(), walks.contains(&v)))),
    )
}

#[derive(Clone, Copy, Default)]
pub(crate) struct Plan<'a> {
    pub lines: &'a [usize],
    pub local: bool,
}

// The guide is a proposal until the router has resolved crossings.
// From then on spacing may stretch the chosen runs, never rotate them.
#[derive(Default)]
pub(crate) struct Frame {
    edges: Vec<usize>,
}

impl Frame {
    pub(crate) fn preserved(&self, route: &Routed, map: &crate::Map) -> bool {
        self.edges.iter().all(|&edge| {
            let path = &route.paths[edge];
            let [a, b] = [path[0], path[1]];
            let dir = crate::space::bearing(a, b);
            if !path.array_windows().all(|&[p, q]| crate::space::bearing(p, q) == dir) {
                return true;
            }
            map.tracks[edge].points.array_windows().all(|&[p, q]| crate::space::bearing(p, q) == dir)
        })
    }
}

impl Mesh {
    // Walk each contracted chain once. A fork is a boundary, never a guess
    // about which of two outgoing services the incoming train follows.
    fn corridors(&self, g: &Graph, line: usize) -> Vec<Vec<usize>> {
        let on = |e: &End| g.edges[self.chains[e.chain].edges[0]].lines.contains(&line);
        let hub = |&u: &usize| g.nodes[u].lines.len() > 1 || self.walk_degree[u] > 0;
        let mut seen = vec![false; self.chains.len()];
        let mut runs = Vec::new();
        for &v in &self.active {
            let exits = self.junctions[v].ends.iter().filter(|e| on(e));
            if exits.clone().count() == 2 {
                continue;
            }
            for first in exits {
                let mut run = vec![v];
                let mut end = first;
                while !seen[end.chain] {
                    seen[end.chain] = true;
                    run.push(end.far);
                    let mut next = self.junctions[end.far].ends.iter().filter(|e| e.chain != end.chain && on(e));
                    let Some(exit) = next.next() else { break };
                    if next.next().is_some() {
                        break;
                    }
                    end = exit;
                }
                if let (Some(a), Some(b)) = (run.iter().position(hub), run.iter().rposition(hub)) {
                    if b > a + 1 {
                        runs.push(run[a..=b].to_vec());
                    }
                }
            }
        }
        runs
    }

    fn register(&mut self, span: &[usize], rails: &mut [Vec<f64>; 2], weight: f64) {
        let a = self.targets[span[0]];
        let b = self.targets[span[span.len() - 1]];
        let k = usize::from((b[0] - a[0]).abs() > (b[1] - a[1]).abs());
        let along = b[1 - k] - a[1 - k];
        // Don't iron out diagonals, reversals or an intentional dogleg.
        if !span.array_windows().all(|&[u, v]| (self.targets[v][1 - k] - self.targets[u][1 - k]) * along > 0.) {
            return;
        }
        let free = |v: usize| !self.junctions[v].fixed && self.junctions[v].guide.is_none();
        if span.iter().filter(|&&v| free(v)).take(2).count() < 2 {
            return;
        }
        let mut normal: Vec<_> = span.iter().map(|&v| self.targets[v][k]).collect();
        normal.sort_by(f64::total_cmp);
        let range = normal[normal.len() - 1] - normal[0];
        // Linked platforms can approach from either side of a corridor.
        // Let the walk constraints win while resolving their geometry.
        let limit = if self.walks.is_empty() { 1.25 } else { 3. };
        if range > limit || range > 0.34 * along.abs() {
            return;
        }
        // A ring or an earlier trunk wins. Below half a grid cell reuse
        // an existing row. Otherwise the median minimizes total movement.
        let centre = normal[span.len() / 2];
        let rail = span
            .iter()
            .find(|&&v| !free(v))
            .map(|&v| self.targets[v][k])
            .or_else(|| rails[k].iter().find(|&&r| (r - centre).abs() < 0.45).copied())
            .unwrap_or(centre);
        rails[k].push(rail);
        for &v in span {
            let row = &mut self.junctions[v];
            if !row.fixed && row.guide.is_none() {
                row.guide = Some((k, weight));
                self.targets[v][k] = rail;
            }
        }
    }

    pub(super) fn frame(&mut self, g: &Graph, plan: Plan) -> Frame {
        let lines = plan.lines;
        if lines.len() < 2 {
            return Frame::default();
        }
        let pinned: BTreeSet<_> =
            g.edges.iter().zip(&self.pins).filter(|(_, d)| d.is_some()).flat_map(|(e, _)| e.lines.iter().copied()).collect();
        let mut rails = [Vec::new(), Vec::new()];
        // Keep short connections local in a dense web of walks. With
        // sparse walks, let only real interchanges vote on the retry.
        let triples = plan.local && 10 * self.walks.len() >= g.nodes.len();
        // Take the mask from this mesh, not the first four entries in the
        // ranking. A pinned service can itself rank ahead of the fourth trunk.
        let mut held: Vec<_> = self.pins.iter().map(Option::is_some).collect();
        let hubs = plan.local && !triples;
        // For the hub-only fit, release one corridor to make space for
        // the remaining three, and pull those hubs as firmly as a grid
        // without walking constraints.
        let weight = if self.walks.is_empty() || hubs { 6. } else { 1. };
        for &line in lines.iter().filter(|l| !pinned.contains(l)).take(if hubs { 3 } else { 4 }) {
            for mut run in self.corridors(g, line) {
                for &v in &run[1..run.len() - 1] {
                    self.junctions[v].trunk = true;
                    for end in &self.junctions[v].ends {
                        let chain = &self.chains[end.chain];
                        if g.edges[chain.edges[0]].lines.contains(&line) {
                            for &edge in &chain.edges {
                                held[edge] = true;
                            }
                        }
                    }
                }
                if hubs {
                    run.retain(|&v| g.nodes[v].station.is_some() && (g.nodes[v].lines.len() > 1 || self.walk_degree[v] > 0));
                }
                // Long spans claim their row first. Bound the work per
                // junction even when a service runs through an entire city.
                for len in (3..=run.len().min(if triples { 3 } else { 10 })).rev() {
                    for span in run.windows(len) {
                        self.register(span, &mut rails, weight);
                    }
                }
            }
        }
        Frame { edges: (0..held.len()).filter(|&i| held[i]).collect() }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::graph::Node;

    #[test]
    fn spacing_can_stretch_a_trunk_but_cannot_introduce_a_dogleg() {
        use crate::model::{Map, Track};
        let frame = Frame { edges: vec![0] };
        let r = Routed { paths: vec![vec![[0., 1.], [5., 1.]]], ..Routed::default() };
        let mut map = Map { tracks: vec![Track { points: vec![[2., 4.], [8., 4.]], lines: vec![1] }], ..Map::default() };
        assert!(frame.preserved(&r, &map));
        map.tracks[0].points = vec![[2., 4.], [3., 5.], [7., 5.], [8., 4.]];
        assert!(!frame.preserved(&r, &map));
    }

    #[test]
    fn a_fixed_side_claims_two_corridors_but_leaves_a_diagonal_free() {
        let targets = [[0., 4.], [3., 4.3], [5., 4.2], [7., 4.1], [9., 4.2], [12., 4.1], [13., 5.], [14., 6.], [15., 7.]];
        let g = Graph { nodes: vec![Node::default(); 9], ..Graph::default() };
        let mut m = Mesh::new(&g, &targets, &vec![vec![]; 9], &[], 1.);
        m.junctions[0].fixed = true;
        let mut rails = Default::default();
        for span in [[0, 1, 2], [3, 4, 5], [6, 7, 8]] {
            m.register(&span, &mut rails, 6.);
        }
        assert_eq!(m.targets[0], targets[0]);
        assert!(m.junctions[0].guide.is_none());
        for (v, p) in targets.iter().enumerate().take(6).skip(1) {
            assert_eq!(m.targets[v], [p[0], 4.]);
            assert_eq!(m.junctions[v].guide, Some((1, 6.)));
        }
        assert_eq!(m.targets[6..], targets[6..]);
        assert!(m.junctions[6..].iter().all(|row| row.guide.is_none()));
    }
}
