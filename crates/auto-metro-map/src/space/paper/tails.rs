use crate::{
    graph::Graph,
    model::{Options, Point},
    quality::Centre,
    route::Routed,
    shape,
};

pub(super) struct Tails {
    branches: Vec<Vec<usize>>,
}

impl Tails {
    pub(super) fn new(graph: &Graph) -> Self {
        let mut adjacent = vec![Vec::new(); graph.nodes.len()];
        for (i, e) in graph.edges.iter().enumerate() {
            for &v in &e.ends {
                adjacent[v].push(i);
            }
        }
        let mut linked = vec![false; graph.nodes.len()];
        for &v in graph.links.iter().flatten() {
            linked[v] = true;
        }
        let mut branches = Vec::new();
        for (tip, edges) in adjacent.iter().enumerate() {
            let [edge] = edges.as_slice() else { continue };
            let [line] = graph.edges[*edge].lines.as_slice() else { continue };
            if linked[tip] || graph.nodes[tip].lines.as_slice() != [*line] {
                continue;
            }
            let mut path = vec![tip];
            let (mut node, mut edge) = (tip, *edge);
            loop {
                let [a, b] = graph.edges[edge].ends;
                node = if node == a { b } else { a };
                path.push(node);
                let [left, right] = adjacent[node].as_slice() else { break };
                let next = if *left == edge { *right } else { *left };
                if linked[node]
                    || graph.nodes[node].station.is_none()
                    || graph.nodes[node].lines.as_slice() != [*line]
                    || graph.edges[next].lines.as_slice() != [*line]
                {
                    break;
                }
                edge = next;
            }
            // A service without a junction has no anchored tail.
            if adjacent[node].len() > 1 && path.len() > 2 {
                path.reverse();
                branches.push(path);
            }
        }
        Self { branches }
    }

    pub(super) fn compact(&self, graph: &Graph, centre: &Centre<'_>, targets: &mut [Point], options: &Options) {
        let mut pitches: Vec<_> = graph
            .edges
            .iter()
            .map(|e| {
                let [a, b] = e.ends.map(|n| targets[n]);
                shape::distance(a, b)
            })
            .filter(|d| d.is_finite() && *d > 1e-8)
            .collect();
        pitches.sort_by(f64::total_cmp);
        let Some(&pitch) = pitches.get(pitches.len() / 2) else { return };
        let room = (pitch * 0.92).max(3.5 * options.text_size * options.label_scale(1)).max(0.7);
        let mut p0 = [0.; 2];
        for path in &self.branches {
            for (i, &n) in path.iter().enumerate() {
                let p = targets[n];
                if i > 0 {
                    let a = path[i - 1];
                    let length = shape::distance(p0, p);
                    let r = shape::distance(graph.nodes[n].at, centre.at) / centre.radius.max(1.);
                    let outer = ((r - 1.25) / 0.9).clamp(0., 1.);
                    let shrink = 1. - outer * (1. - (room / length).min(1.));
                    targets[n] = [0, 1].map(|k| targets[a][k] + shrink * (p[k] - p0[k]));
                }
                p0 = p;
            }
        }
    }

    // Turn a straight diagonal terminal run toward the top or bottom of
    // the sheet. Every stop keeps its distance along the line.
    pub(super) fn turn(&self, graph: &Graph, routed: &Routed, needed: f64) -> Vec<Routed> {
        let [low, high] = routed
            .paths
            .iter()
            .flatten()
            .fold([f64::INFINITY, f64::NEG_INFINITY], |[low, high], p| [low.min(p[1]), high.max(p[1])]);
        let mut turns = Vec::new();
        for path in &self.branches {
            let Some(&tip) = path.last() else { continue };
            let y = routed.at[tip][1];
            let sign = if high - y < y - low { 1. } else { -1. };
            let setback = if sign > 0. { high - y } else { y - low };
            if setback > 1.5 {
                continue;
            }
            let mut lengths = Vec::new();
            let mut extra = -setback;
            for &[a, b] in path.array_windows().rev() {
                let [p, q] = [routed.at[a], routed.at[b]];
                let d = q[1] - p[1];
                let Some(edge) = graph.edges.iter().position(|e| e.ends == [a, b] || e.ends == [b, a]) else { break };
                if routed.paths[edge].len() != 2 || d * sign <= 0. || ((q[0] - p[0]).abs() - d.abs()).abs() > 1e-8 {
                    break;
                }
                let length = shape::distance(p, q);
                extra += length - d.abs();
                lengths.push((edge, length));
                if extra > 0. && lengths.len() >= 2 {
                    turns.push(((needed - extra).abs(), a, sign, lengths.clone()));
                }
                if extra > needed {
                    break;
                }
            }
        }
        turns.sort_by(|a, b| a.0.total_cmp(&b.0));
        turns
            .into_iter()
            .take(3)
            .filter_map(|(_, pivot, sign, lengths)| {
                let mut r = routed.clone();
                let [x, mut y] = routed.at[pivot];
                let mut from = pivot;
                for (edge, length) in lengths.into_iter().rev() {
                    let ends = graph.edges[edge].ends;
                    let to = ends.into_iter().find(|&v| v != from)?;
                    y += sign * length;
                    r.at[to] = [x, y];
                    r.paths[edge] = ends.map(|v| r.at[v]).to_vec();
                    from = to;
                }
                Some(r)
            })
            .collect()
    }
}
