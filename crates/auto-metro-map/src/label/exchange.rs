//! Reconsider a pair together after the last greedy placement. At a
//! junction the same name can affect several straight stretches.
use super::*;

const EPS: f64 = 1e-7;

#[derive(Clone, Copy)]
struct Neighbour {
    node: usize,
    axis: Point,
}

// A service can end here or continue straight. A bend on a different
// service at the same station need not interrupt this one.
fn neighbours(graph: &Graph, routed: &Routed, count: usize) -> Vec<Vec<Neighbour>> {
    let mut arms = vec![Vec::new(); count];
    let mut straight = Vec::new();
    for (edge, path) in graph.edges.iter().zip(&routed.paths) {
        let [a, b] = edge.ends;
        if a >= count || b >= count || path.len() < 2 {
            continue;
        }
        let mut dirs = path.windows(2).filter_map(|p| unit(sub(p[1], p[0])));
        let Some(axis) = dirs.next() else { continue };
        let mut last = axis;
        let mut aligned = true;
        for d in dirs {
            aligned &= dot(d, axis) > 1. - EPS;
            last = d;
        }
        arms[a].push((edge, axis));
        arms[b].push((edge, [-last[0], -last[1]]));
        if aligned && graph.nodes[a].station.is_some() && graph.nodes[b].station.is_some() {
            straight.push((edge, axis));
        }
    }
    let mut adjacent = vec![Vec::new(); count];
    for (edge, axis) in straight {
        let [a, b] = edge.ends;
        let follows = |n: usize, line, sign: f64| {
            let mut end = true;
            for (other, dir) in &arms[n] {
                if other.ends != edge.ends && other.lines.contains(&line) {
                    end = false;
                    if sign * dot(*dir, axis) < -1. + EPS {
                        return true;
                    }
                }
            }
            end
        };
        if edge.lines.iter().any(|&l| {
            graph.nodes[a].lines.contains(&l) && graph.nodes[b].lines.contains(&l) && follows(a, l, 1.) && follows(b, l, -1.)
        }) {
            adjacent[a].push(Neighbour { node: b, axis });
            adjacent[b].push(Neighbour { node: a, axis });
        }
    }
    adjacent
}

fn switched(axis: Point, a: Point, b: Point) -> bool {
    let (u, v) = (dot(normal(axis), a), dot(normal(axis), b));
    u.min(v) < -EPS && u.max(v) > EPS
}

struct Pass<'a> {
    at: &'a [Point],
    lists: &'a [Positions],
    adjacent: Vec<Vec<Neighbour>>,
    picked: &'a mut [Option<Choice>],
}

struct Alternative {
    choice: Choice,
    offset: Point,
    flips: usize,
    gap: f64,
}

impl Pass<'_> {
    fn flips(&self, n: usize, offset: Point, skip: usize) -> usize {
        self.adjacent[n]
            .iter()
            .filter(|&&Neighbour { node, axis }| {
                node != skip && self.picked[node].is_some_and(|p| switched(axis, offset, sub(p.rect.center, self.at[node])))
            })
            .count()
    }

    fn allowed(&self, n: usize, old: Choice, c: Choice) -> bool {
        let at = self.at[n];
        // Preserve planned angles unless a distant outlier can move
        // closer by adopting the common angle of its neighbours.
        if c.rect.axis != old.rect.axis {
            let gap = old.rect.distance2(at);
            if gap <= math::square(2. * (MARKER + CLEARANCE))
                || c.rect.distance2(at) >= gap
                || self.adjacent[n].is_empty()
                || !self.adjacent[n].iter().all(|q| self.picked[q.node].is_some_and(|p| p.rect.axis == c.rect.axis))
            {
                return false;
            }
        }
        let old_offset = sub(old.rect.center, at);
        let offset = sub(c.rect.center, at);
        // A name on the track extension has no side. Do not turn a
        // distinct side into an indeterminate one to erase a switch.
        self.adjacent[n].iter().all(|q| {
            let cross = normal(q.axis);
            dot(offset, cross).abs() > EPS || dot(old_offset, cross).abs() <= EPS
        })
    }

    // Keep the current assignment even if it came from the wider rescue
    // search. Test each replacement against fixed names only once.
    fn alternatives(&self, n: usize, current: Choice, other: usize) -> Vec<Alternative> {
        let at = self.at[n];
        let list = &self.lists[n].choices;
        let fixed = self.picked.iter().enumerate().filter(|(i, _)| *i != n && *i != other).filter_map(|(_, c)| c.as_ref());
        let near = nearby_names(list, at, fixed);
        let allowed = |c: &Choice| self.allowed(n, current, *c) && near.iter().all(|p| !c.rect.overlaps(p.rect));
        std::iter::once(current)
            .chain(list.iter().copied().filter(allowed))
            .map(|choice| {
                let offset = sub(choice.rect.center, at);
                // Mirrored placements have equal gaps up to round-off.
                let gap = (choice.rect.distance2(at).sqrt() / EPS).round();
                Alternative { choice, offset, flips: self.flips(n, offset, other), gap }
            })
            .collect()
    }

    fn exchange(&mut self, a: usize, b: usize, axis: Option<Point>) {
        let (Some(u), Some(v)) = (self.picked[a], self.picked[b]) else { return };
        let left = self.alternatives(a, u, b);
        let right = self.alternatives(b, v, a);
        // Only incident pairs change. Count the shared edge once, using
        // both proposed positions, even when the two names move together.
        let rank = |x: &Alternative, y: &Alternative| {
            let shared = axis.is_some_and(|d| switched(d, x.offset, y.offset));
            (x.flips + y.flips + usize::from(shared), x.gap + y.gap, x.choice.cost + y.choice.cost)
        };
        let initial = rank(&left[0], &right[0]);
        let mut best = initial;
        for x in &left {
            if x.flips > best.0 || (best.0 == 0 && x.gap > best.1) {
                continue;
            }
            for y in &right {
                let score = rank(x, y);
                if score.0 == initial.0 && score.1 >= initial.1 {
                    continue;
                }
                if score < best && !x.choice.rect.overlaps(y.choice.rect) {
                    best = score;
                    self.picked[a] = Some(x.choice);
                    self.picked[b] = Some(y.choice);
                }
            }
        }
    }

    fn switches(&self, n: usize) -> usize {
        self.picked[n].map_or(0, |c| self.flips(n, sub(c.rect.center, self.at[n]), n))
    }

    fn bring_closer(&mut self, n: usize) {
        let Some(old) = self.picked[n] else { return };
        let at = self.at[n];
        let mut gap = old.rect.distance2(at);
        if gap <= math::square(MARKER + CLEARANCE) + EPS {
            return;
        }
        let mut blockers = Vec::new();
        for &c in &self.lists[n].choices {
            let d = c.rect.distance2(at);
            if d + EPS >= gap || !self.allowed(n, old, c) {
                continue;
            }
            let mut hits = self
                .picked
                .iter()
                .enumerate()
                .filter_map(|(i, p)| (i != n && p.is_some_and(|p| p.rect.overlaps(c.rect))).then_some(i));
            if let Some(i) = hits.next() {
                if !blockers.contains(&i) && hits.next().is_none() {
                    blockers.push(i);
                }
            } else if self.flips(n, sub(c.rect.center, at), n) <= self.switches(n) {
                gap = d;
                self.picked[n] = Some(c);
            }
        }
        for i in blockers {
            let axis = self.adjacent[n].iter().find(|q| q.node == i).map(|q| q.axis);
            self.exchange(n, i, axis);
        }
    }
}

pub(super) fn improve(graph: &Graph, routed: &Routed, lists: &[Positions], picked: &mut [Option<Choice>]) {
    let adjacent = neighbours(graph, routed, picked.len());
    let mut pass = Pass { at: &routed.at, lists, adjacent, picked };
    // A stop between two switches can often fix both. Give ordinary
    // stops first choice before changing a junction shared with another row.
    let mut pending = Vec::new();
    for (n, node) in graph.nodes.iter().take(lists.len()).enumerate() {
        let switches = pass.switches(n);
        if switches > 0 {
            pending.push((Reverse(switches), node.lines.len(), n));
        }
    }
    pending.sort_unstable();
    for (_, _, n) in pending {
        // Moving the two names on the uniform side can remove a switch
        // that moving just the boundary station would relocate.
        for i in 0..pass.adjacent[n].len() {
            if pass.switches(n) == 0 {
                break;
            }
            let Neighbour { node, axis } = pass.adjacent[n][i];
            pass.exchange(n, node, Some(axis));
        }
    }
    for n in 0..lists.len() {
        pass.bring_closer(n);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::graph::{Edge, Node};

    fn option(center: Point) -> Choice {
        Choice { rect: Rect { center, half: [0.2; 2], axis: EAST }, anchor: Anchor::Middle, rows: 1, cost: 0. }
    }

    fn positions(centres: &[Point]) -> Positions {
        Positions { choices: centres.iter().copied().map(option).collect(), ..Positions::default() }
    }

    #[test]
    fn move_two_neighbours_when_moving_one_only_shifts_the_switch() {
        let at = vec![[0., 0.], [0., 2.], [0., 4.]];
        let graph = Graph {
            nodes: at.iter().enumerate().map(|(n, &at)| Node { station: Some(n), at, lines: vec![0] }).collect(),
            edges: vec![Edge { ends: [0, 1], lines: vec![0] }, Edge { ends: [1, 2], lines: vec![0] }],
            ..Graph::default()
        };
        let paths = graph.edges.iter().map(|e| e.ends.map(|n| at[n]).to_vec()).collect();
        let lists = [positions(&[[1., 0.], [0., -0.5], [-1., 0.]]), positions(&[[1., 2.], [-1., 2.]]), positions(&[[-1., 4.]])];
        let mut picked = assign(&lists, &[1; 3]);
        improve(&graph, &Routed { at, paths }, &lists, &mut picked);
        assert!(picked.iter().all(|p| p.unwrap().rect.center[0] == -1.));
    }

    #[test]
    fn a_distant_name_can_match_the_angle_of_its_neighbour() {
        let at = [[0., 0.], [2., 0.]];
        let mut lists = [positions(&[[0., 1.], [0., 0.5]]), positions(&[[2., 0.5]])];
        lists[0].choices[1].rect.axis = UPHILL;
        lists[1].choices[0].rect.axis = UPHILL;
        let mut picked = assign(&lists, &[1, 1]);
        let adjacent = vec![vec![Neighbour { node: 1, axis: EAST }], vec![Neighbour { node: 0, axis: EAST }]];
        Pass { at: &at, lists: &lists, adjacent, picked: &mut picked }.bring_closer(0);
        assert_eq!(picked[0].unwrap().rect.center, [0., 0.5]);
        assert_eq!(picked[0].unwrap().rect.axis, UPHILL);
    }

    #[test]
    fn move_a_blocker_only_when_both_names_fit_and_the_total_gap_shrinks() {
        let routed = Routed { at: vec![[0., 0.], [1., 0.], [1., 1.]], paths: vec![] };
        for (alternative, accepted) in [([1., -0.5], true), ([1., -2.], false), ([1., 0.5], false)] {
            let lists = [positions(&[[-1., 0.], [0.5, 0.]]), positions(&[[0.5, 0.], alternative]), positions(&[[1., 0.5]])];
            let mut picked = assign(&lists, &[1; 3]);
            improve(&Graph::default(), &routed, &lists, &mut picked);
            let centres = picked.into_iter().map(|p| p.unwrap().rect.center).collect::<Vec<_>>();
            assert_eq!(centres[0], if accepted { [0.5, 0.] } else { [-1., 0.] });
            assert_eq!(centres[1], if accepted { alternative } else { [0.5, 0.] });
            assert_eq!(centres[2], [1., 0.5]);
        }
    }
}
