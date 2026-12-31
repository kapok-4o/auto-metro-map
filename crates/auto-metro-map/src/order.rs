//! The order of lines that run side by side.

use crate::{graph::Graph, math, model::Point, route::Routed};
use std::cmp::Ordering;

const EXACT_LIMIT: usize = 8;

#[derive(Clone, Copy, Debug)]
struct Preference {
    edge: usize,
    left: usize,
    right: usize,
}

#[derive(Clone, Debug)]
struct LineSignature {
    line: usize,
    edges: Vec<Vec<Point>>,
}

#[derive(Clone, Copy, Debug)]
struct Branch {
    edge: usize,
    direction: Point,
}

/// For every edge, its lines from left to right when looking from `ends[0]` to `ends[1]`.
pub fn bundle(graph: &Graph, routed: &Routed) -> Vec<Vec<usize>> {
    let edge_keys = edge_signatures(graph, routed);
    let line_keys = line_signatures(graph, &edge_keys);
    let mut result = canonical_order(graph, &line_keys);
    let incidence = incidence(graph);

    for component in shared_components(graph, &incidence) {
        let lines = component_lines(graph, &component, &line_keys);
        if lines.len() < 2 {
            continue;
        }
        let preferences = preferences(graph, routed, &component, &incidence, &edge_keys);
        let selected = select_order(&lines, &preferences);
        for &edge_index in &component {
            if let Some(edge) = graph.edges.get(edge_index) {
                result[edge_index] = selected.iter().copied().filter(|line| edge.lines.contains(line)).collect();
            }
        }
    }
    carry_through_crossings(graph, routed, &incidence, &edge_keys, &mut result);
    result
}

// Edges are stored by node index. At a crossing both halves can point
// towards the cut, so a common list in storage can mean opposite orders
// on the page. Orient the entire unmarked run before comparing its ends.
fn carry_through_crossings(
    graph: &Graph,
    routed: &Routed,
    incidence: &[Vec<usize>],
    edge_keys: &[Vec<Point>],
    order: &mut [Vec<usize>],
) {
    let mut reversed = vec![None; order.len()];
    for seed in 0..order.len() {
        if order[seed].len() < 2
            || reversed[seed].is_some()
            || !graph.edges[seed].ends.iter().any(|&n| graph.nodes.get(n).is_some_and(|node| node.station.is_none()))
        {
            continue;
        }
        let run = oriented_run(graph, incidence, order, seed, &mut reversed);
        if !run.iter().any(|&e| reversed[e] == Some(true)) {
            continue;
        }

        // A split at either end takes precedence over avoiding swaps under
        // a station. Resolve ties by following the neighbouring lanes.
        let mut exits = preferences(graph, routed, &run, incidence, edge_keys);
        for pref in &mut exits {
            if reversed[pref.edge] == Some(true) {
                std::mem::swap(&mut pref.left, &mut pref.right);
            }
        }
        let lines = &order[seed];
        let mut through = Vec::new();
        for &edge in &run {
            for (end, &node) in graph.edges[edge].ends.iter().enumerate() {
                if graph.nodes.get(node).is_none_or(|n| n.station.is_none()) {
                    continue;
                }
                for &other in &incidence[node] {
                    if run.contains(&other) {
                        continue;
                    }
                    let flip = reversed[edge].unwrap() ^ (graph.edges[other].ends[end] == node);
                    for (i, &a) in order[other].iter().enumerate().filter(|(_, a)| lines.contains(a)) {
                        for &b in order[other][i + 1..].iter().filter(|b| lines.contains(b)) {
                            let (left, right) = if flip { (b, a) } else { (a, b) };
                            through.push(Preference { edge, left, right });
                        }
                    }
                }
            }
        }
        let mut weights = preference_weights(lines, &exits);
        for (row, ties) in weights.iter_mut().zip(preference_weights(lines, &through)) {
            for (weight, tie) in row.iter_mut().zip(ties) {
                *weight = *weight * (through.len() + 1) + tie;
            }
        }
        let selected = weighted_order(lines, &weights);
        for edge in run {
            order[edge].clone_from(&selected);
            if reversed[edge].unwrap() {
                order[edge].reverse();
            }
        }
    }
}

// Follow the same bundle through unmarked nodes and local stops where
// the painter must carry an express lane through without a visible seam.
fn oriented_run(
    graph: &Graph,
    incidence: &[Vec<usize>],
    order: &[Vec<usize>],
    seed: usize,
    reversed: &mut [Option<bool>],
) -> Vec<usize> {
    let lines = &order[seed];
    let mut run = vec![seed];
    reversed[seed] = Some(false);
    let mut i = 0;
    while i < run.len() {
        let edge = run[i];
        i += 1;
        for (end, &node) in graph.edges[edge].ends.iter().enumerate() {
            let Some(stop) = graph.nodes.get(node) else { continue };
            if stop.station.is_some() && lines.iter().all(|l| stop.lines.contains(l)) {
                continue;
            }
            // All edges with this service set inherited the same component
            // order. Other tracks merely cross this one.
            let mut matches = incidence[node].iter().copied().filter(|&e| e != edge && order[e] == *lines);
            let Some(mut next) = matches.next() else { continue };
            if matches.next().is_some() {
                // Two branches of the same bundle can cross one another.
                let Some(other) = graph.straight_on(node, edge, lines[0]) else { continue };
                if order[other] != *lines {
                    continue;
                }
                next = other;
            }
            if reversed[next].is_none() {
                let same_end = graph.edges[next].ends[end] == node;
                reversed[next] = Some(reversed[edge].unwrap() ^ same_end);
                run.push(next);
            }
        }
    }
    run
}

/// Counts pairwise line crossings caused by the supplied bundle orders.
///
/// A crossing is counted at an end of a shared edge when two lines leave the
/// node on different tracks and their relative order changes there. Lines
/// that remain together on another incident edge do not create a crossing at
/// that node.
pub fn count_crossings(graph: &Graph, routed: &Routed, order: &[Vec<usize>]) -> usize {
    let edge_keys = edge_signatures(graph, routed);
    let incidence = incidence(graph);
    let shared: Vec<usize> =
        graph.edges.iter().enumerate().filter_map(|(i, edge)| (unique_lines(&edge.lines).len() > 1).then_some(i)).collect();
    preferences(graph, routed, &shared, &incidence, &edge_keys)
        .into_iter()
        .filter(|preference| {
            let Some(lines) = order.get(preference.edge) else {
                return false;
            };
            let Some(left) = lines.iter().position(|line| *line == preference.left) else {
                return false;
            };
            let Some(right) = lines.iter().position(|line| *line == preference.right) else {
                return false;
            };
            left > right
        })
        .count()
}

fn canonical_order(graph: &Graph, line_keys: &[LineSignature]) -> Vec<Vec<usize>> {
    graph
        .edges
        .iter()
        .map(|edge| {
            let mut lines = unique_lines(&edge.lines);
            sort_lines(&mut lines, line_keys);
            lines
        })
        .collect()
}

fn select_order(lines: &[usize], preferences: &[Preference]) -> Vec<usize> {
    weighted_order(lines, &preference_weights(lines, preferences))
}

fn weighted_order(lines: &[usize], weights: &[Vec<usize>]) -> Vec<usize> {
    if lines.len() <= EXACT_LIMIT {
        return exact_order(lines, weights);
    }
    let mut local_lines: Vec<usize> = (0..lines.len()).collect();
    improve_order(&mut local_lines, weights);
    local_lines.into_iter().map(|local| lines[local]).collect()
}

// The penalty for putting a service first depends only on the set
// remaining. Visit first choices in canonical order to keep the same
// tie break as enumerating permutations from left to right.
fn exact_order(lines: &[usize], weights: &[Vec<usize>]) -> Vec<usize> {
    let mut best = [(0_usize, 0_usize); 1 << EXACT_LIMIT];
    let mut all = (1_usize << lines.len()) - 1;
    for mask in 1..=all {
        best[mask].0 = usize::MAX;
        let mut choices = mask;
        while choices != 0 {
            let first = choices.trailing_zeros() as usize;
            choices &= choices - 1;
            let rest = mask ^ (1 << first);
            let mut cost = best[rest].0;
            let mut others = rest;
            while others != 0 {
                cost += weights[others.trailing_zeros() as usize][first];
                others &= others - 1;
            }
            if cost < best[mask].0 {
                best[mask] = (cost, first);
            }
        }
    }
    let mut result = Vec::with_capacity(lines.len());
    while all != 0 {
        let first = best[all].1;
        result.push(lines[first]);
        all ^= 1 << first;
    }
    result
}

fn improve_order(order: &mut Vec<usize>, weights: &[Vec<usize>]) {
    if order.len() <= 48 {
        loop {
            let mut best_move = None;
            let mut best_gain = 0;
            for from in 0..order.len() {
                for to in 0..order.len() {
                    if from == to {
                        continue;
                    }
                    let gain = insertion_gain(order, from, to, weights);
                    if gain > best_gain {
                        best_gain = gain;
                        best_move = Some((from, to));
                    }
                }
            }
            let Some((from, to)) = best_move else {
                break;
            };
            let line = order.remove(from);
            order.insert(to, line);
        }
    }

    loop {
        let mut best_move = None;
        let mut best_gain = 0;
        for i in 0..order.len().saturating_sub(1) {
            let before = pair_cost(order[i], order[i + 1], weights);
            let after = pair_cost(order[i + 1], order[i], weights);
            if before > after {
                let gain = before - after;
                if gain > best_gain {
                    best_gain = gain;
                    best_move = Some(i);
                }
            }
        }
        let Some(i) = best_move else {
            break;
        };
        order.swap(i, i + 1);
    }
}

fn insertion_gain(order: &[usize], from: usize, to: usize, weights: &[Vec<usize>]) -> i128 {
    if from < to {
        ((from + 1)..=to)
            .map(|i| pair_cost(order[from], order[i], weights) as i128 - pair_cost(order[i], order[from], weights) as i128)
            .sum()
    } else {
        (to..from)
            .map(|i| pair_cost(order[i], order[from], weights) as i128 - pair_cost(order[from], order[i], weights) as i128)
            .sum()
    }
}

fn preference_weights(lines: &[usize], preferences: &[Preference]) -> Vec<Vec<usize>> {
    let mut weights = vec![vec![0; lines.len()]; lines.len()];
    for preference in preferences {
        let Some(left) = lines.iter().position(|line| *line == preference.left) else {
            continue;
        };
        let Some(right) = lines.iter().position(|line| *line == preference.right) else {
            continue;
        };
        if left != right {
            weights[left][right] += 1;
        }
    }
    weights
}

#[cfg(test)]
fn local_order_cost(order: &[usize], weights: &[Vec<usize>]) -> usize {
    let mut cost = 0;
    for (i, &left) in order.iter().enumerate() {
        for &right in order.iter().skip(i + 1) {
            cost += weights[right][left];
        }
    }
    cost
}

fn pair_cost(left: usize, right: usize, weights: &[Vec<usize>]) -> usize {
    weights[right][left]
}

fn shared_components(graph: &Graph, incidence: &[Vec<usize>]) -> Vec<Vec<usize>> {
    let candidates: Vec<usize> =
        graph.edges.iter().enumerate().filter_map(|(i, edge)| (unique_lines(&edge.lines).len() > 1).then_some(i)).collect();
    let mut seen = vec![false; graph.edges.len()];
    let mut components = Vec::new();

    for &seed in &candidates {
        if seen[seed] {
            continue;
        }
        seen[seed] = true;
        let mut component = Vec::new();
        let mut pending = vec![seed];
        while let Some(edge_index) = pending.pop() {
            component.push(edge_index);
            let Some(edge) = graph.edges.get(edge_index) else {
                continue;
            };
            for &node in &edge.ends {
                let Some(incident) = incidence.get(node) else {
                    continue;
                };
                for &other in incident {
                    if seen[other] || other == edge_index {
                        continue;
                    }
                    let Some(other_edge) = graph.edges.get(other) else {
                        continue;
                    };
                    if unique_lines(&edge.lines).iter().any(|line| other_edge.lines.contains(line)) {
                        seen[other] = true;
                        pending.push(other);
                    }
                }
            }
        }
        component.sort_unstable();
        components.push(component);
    }
    components
}

fn component_lines(graph: &Graph, component: &[usize], line_keys: &[LineSignature]) -> Vec<usize> {
    let mut lines = Vec::new();
    for &edge_index in component {
        let Some(edge) = graph.edges.get(edge_index) else {
            continue;
        };
        for line in &edge.lines {
            if !lines.contains(line) {
                lines.push(*line);
            }
        }
    }
    sort_lines(&mut lines, line_keys);
    lines
}

fn preferences(
    graph: &Graph,
    routed: &Routed,
    edges: &[usize],
    incidence: &[Vec<usize>],
    edge_keys: &[Vec<Point>],
) -> Vec<Preference> {
    let mut result = Vec::new();
    for &edge_index in edges {
        let Some(edge) = graph.edges.get(edge_index) else {
            continue;
        };
        let lines = unique_lines(&edge.lines);
        for (endpoint, &node) in edge.ends.iter().enumerate() {
            if node >= graph.nodes.len() {
                continue;
            }
            let Some(tangent) = edge_tangent(graph, routed, edge_index, endpoint) else {
                continue;
            };
            let normal = [tangent[1], -tangent[0]];
            let expected = if endpoint == 0 { [-tangent[0], -tangent[1]] } else { tangent };
            let branches: Vec<Vec<Branch>> =
                lines.iter().map(|line| outgoing_branches(graph, routed, incidence, edge_index, node, *line)).collect();

            for i in 0..lines.len() {
                for j in (i + 1)..lines.len() {
                    if branches[i].iter().any(|left| branches[j].iter().any(|right| left.edge == right.edge)) {
                        continue;
                    }
                    let Some(left_branch) = choose_branch(&branches[i], expected, edge_keys) else {
                        continue;
                    };
                    let Some(right_branch) = choose_branch(&branches[j], expected, edge_keys) else {
                        continue;
                    };
                    let left_side = dot(left_branch.direction, normal);
                    let right_side = dot(right_branch.direction, normal);
                    if (left_side - right_side).abs() <= 1e-9 {
                        continue;
                    }
                    let (left, right) = if left_side > right_side { (lines[i], lines[j]) } else { (lines[j], lines[i]) };
                    result.push(Preference { edge: edge_index, left, right });
                }
            }
        }
    }
    result
}

fn choose_branch(branches: &[Branch], expected: Point, edge_keys: &[Vec<Point>]) -> Option<Branch> {
    branches.iter().copied().min_by(|left, right| {
        let left_score = dot(left.direction, expected);
        let right_score = dot(right.direction, expected);
        match right_score.total_cmp(&left_score) {
            Ordering::Equal => match (edge_keys.get(left.edge), edge_keys.get(right.edge)) {
                (Some(left_key), Some(right_key)) => match compare_point_lists(left_key, right_key) {
                    Ordering::Equal => left.edge.cmp(&right.edge),
                    ordering => ordering,
                },
                _ => left.edge.cmp(&right.edge),
            },
            ordering => ordering,
        }
    })
}

fn outgoing_branches(
    graph: &Graph,
    routed: &Routed,
    incidence: &[Vec<usize>],
    shared_edge: usize,
    node: usize,
    line: usize,
) -> Vec<Branch> {
    let Some(incident) = incidence.get(node) else {
        return Vec::new();
    };
    incident
        .iter()
        .copied()
        .filter(|edge_index| *edge_index != shared_edge)
        .filter(|edge_index| graph.edges.get(*edge_index).is_some_and(|edge| edge.lines.contains(&line)))
        .filter_map(|edge_index| {
            edge_direction_from_node(graph, routed, edge_index, node).map(|direction| Branch { edge: edge_index, direction })
        })
        .collect()
}

fn incidence(graph: &Graph) -> Vec<Vec<usize>> {
    let mut result = vec![Vec::new(); graph.nodes.len()];
    for (edge_index, edge) in graph.edges.iter().enumerate() {
        for &node in &edge.ends {
            if let Some(edges) = result.get_mut(node) {
                if !edges.contains(&edge_index) {
                    edges.push(edge_index);
                }
            }
        }
    }
    result
}

fn edge_tangent(graph: &Graph, routed: &Routed, edge_index: usize, endpoint: usize) -> Option<Point> {
    let edge = graph.edges.get(edge_index)?;
    let path = routed.paths.get(edge_index);
    let direction = match (endpoint, path) {
        (0, Some(points)) => first_direction(points),
        (1, Some(points)) => last_direction(points),
        _ => None,
    };
    direction
        .or_else(|| {
            let node = edge.ends[endpoint];
            let other = edge.ends[1 - endpoint];
            Some(subtract(node_point(graph, routed, other)?, node_point(graph, routed, node)?))
        })
        .and_then(normalize)
}

fn edge_direction_from_node(graph: &Graph, routed: &Routed, edge_index: usize, node: usize) -> Option<Point> {
    let edge = graph.edges.get(edge_index)?;
    let direction = if edge.ends[0] == node {
        routed.paths.get(edge_index).and_then(|points| first_direction(points))
    } else if edge.ends[1] == node {
        routed.paths.get(edge_index).and_then(|points| last_direction(points)).map(negate)
    } else {
        None
    };
    direction
        .or_else(|| {
            let other = if edge.ends[0] == node {
                edge.ends[1]
            } else if edge.ends[1] == node {
                edge.ends[0]
            } else {
                return None;
            };
            Some(subtract(node_point(graph, routed, other)?, node_point(graph, routed, node)?))
        })
        .and_then(normalize)
}

fn first_direction(points: &[Point]) -> Option<Point> {
    points.windows(2).map(|window| subtract(window[1], window[0])).find(|direction| normalize(*direction).is_some())
}

fn last_direction(points: &[Point]) -> Option<Point> {
    points.windows(2).rev().map(|window| subtract(window[1], window[0])).find(|direction| normalize(*direction).is_some())
}

fn node_point(graph: &Graph, routed: &Routed, node: usize) -> Option<Point> {
    routed
        .at
        .get(node)
        .copied()
        .filter(|point| point.iter().all(|value| value.is_finite()))
        .or_else(|| graph.nodes.get(node).map(|n| n.at).filter(|point| point.iter().all(|value| value.is_finite())))
}

fn normalize(point: Point) -> Option<Point> {
    if !point.iter().all(|value| value.is_finite()) {
        return None;
    }
    let length = math::hypot(point[0], point[1]);
    (length > 1e-9).then_some([point[0] / length, point[1] / length])
}

fn subtract(a: Point, b: Point) -> Point {
    [a[0] - b[0], a[1] - b[1]]
}

fn negate(point: Point) -> Point {
    [-point[0], -point[1]]
}

fn dot(a: Point, b: Point) -> f64 {
    a[0] * b[0] + a[1] * b[1]
}

fn edge_signatures(graph: &Graph, routed: &Routed) -> Vec<Vec<Point>> {
    graph
        .edges
        .iter()
        .enumerate()
        .map(|(edge_index, edge)| {
            let mut points = routed.paths.get(edge_index).cloned().unwrap_or_default();
            if points.is_empty() {
                if let (Some(start), Some(end)) =
                    (node_point(graph, routed, edge.ends[0]), node_point(graph, routed, edge.ends[1]))
                {
                    points = vec![start, end];
                }
            }
            let mut reverse = points.clone();
            reverse.reverse();
            if compare_point_lists(&reverse, &points) == Ordering::Less {
                reverse
            } else {
                points
            }
        })
        .collect()
}

fn line_signatures(graph: &Graph, edge_keys: &[Vec<Point>]) -> Vec<LineSignature> {
    let mut line_ids = Vec::new();
    for edge in &graph.edges {
        line_ids.extend(edge.lines.iter().copied());
    }
    line_ids.sort_unstable();
    line_ids.dedup();
    line_ids
        .into_iter()
        .map(|line| {
            let mut edges: Vec<Vec<Point>> = graph
                .edges
                .iter()
                .enumerate()
                .filter(|(_, edge)| edge.lines.contains(&line))
                .map(|(edge_index, _)| edge_keys.get(edge_index).cloned().unwrap_or_default())
                .collect();
            edges.sort_by(|left, right| compare_point_lists(left, right));
            LineSignature { line, edges }
        })
        .collect()
}

fn compare_lines(left: usize, right: usize, line_keys: &[LineSignature]) -> Ordering {
    let left_key = line_keys.iter().find(|key| key.line == left);
    let right_key = line_keys.iter().find(|key| key.line == right);
    match (left_key, right_key) {
        (Some(left_key), Some(right_key)) => match compare_point_list_sets(&left_key.edges, &right_key.edges) {
            Ordering::Equal => left.cmp(&right),
            ordering => ordering,
        },
        _ => left.cmp(&right),
    }
}

fn sort_lines(lines: &mut [usize], line_keys: &[LineSignature]) {
    lines.sort_by(|left, right| compare_lines(*left, *right, line_keys));
}

fn unique_lines(lines: &[usize]) -> Vec<usize> {
    let mut result = Vec::new();
    for &line in lines {
        if !result.contains(&line) {
            result.push(line);
        }
    }
    result
}

fn compare_point_lists(left: &[Point], right: &[Point]) -> Ordering {
    for (a, b) in left.iter().zip(right) {
        match a[0].total_cmp(&b[0]) {
            Ordering::Equal => {}
            ordering => return ordering,
        }
        match a[1].total_cmp(&b[1]) {
            Ordering::Equal => {}
            ordering => return ordering,
        }
    }
    left.len().cmp(&right.len())
}

fn compare_point_list_sets(left: &[Vec<Point>], right: &[Vec<Point>]) -> Ordering {
    for (a, b) in left.iter().zip(right) {
        match compare_point_lists(a, b) {
            Ordering::Equal => {}
            ordering => return ordering,
        }
    }
    left.len().cmp(&right.len())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        graph,
        model::{Line, Station},
        route, shape, Network, Options,
    };
    use std::time::Instant;

    fn split_graph(reverse_lines: bool) -> (Graph, Routed) {
        let shared = if reverse_lines { vec![1, 0] } else { vec![0, 1] };
        let graph = Graph {
            nodes: vec![
                crate::graph::Node { station: Some(0), at: [0.0, 0.0], lines: vec![0, 1] },
                crate::graph::Node { station: Some(1), at: [1.0, 0.0], lines: vec![0, 1] },
                crate::graph::Node { station: Some(2), at: [1.0, -1.0], lines: vec![0] },
                crate::graph::Node { station: Some(3), at: [1.0, 1.0], lines: vec![1] },
            ],
            edges: vec![
                crate::graph::Edge { ends: [0, 1], lines: shared },
                crate::graph::Edge { ends: [1, 2], lines: vec![0] },
                crate::graph::Edge { ends: [1, 3], lines: vec![1] },
            ],
            ..Graph::default()
        };
        let routed = Routed {
            at: graph.nodes.iter().map(|node| node.at).collect(),
            paths: graph.edges.iter().map(|edge| vec![graph.nodes[edge.ends[0]].at, graph.nodes[edge.ends[1]].at]).collect(),
        };
        (graph, routed)
    }

    #[test]
    fn a_split_uses_the_geometric_order() {
        let (graph, routed) = split_graph(true);
        let order = bundle(&graph, &routed);
        assert_eq!(order[0], vec![0, 1]);
        assert_eq!(count_crossings(&graph, &routed, &order), 0);
    }

    #[test]
    fn reversing_edge_line_input_does_not_change_the_result() {
        let (graph_a, routed_a) = split_graph(false);
        let (graph_b, routed_b) = split_graph(true);
        assert_eq!(bundle(&graph_a, &routed_a), bundle(&graph_b, &routed_b));
    }

    #[test]
    fn exact_search_finds_the_best_order_for_conflicting_ends() {
        let (mut graph, routed) = split_graph(false);
        graph.nodes[2].at = [1.0, 1.0];
        graph.nodes[3].at = [1.0, -1.0];
        let mut changed_routed = routed;
        changed_routed.at[2] = graph.nodes[2].at;
        changed_routed.at[3] = graph.nodes[3].at;
        changed_routed.paths[1][1] = graph.nodes[2].at;
        changed_routed.paths[2][1] = graph.nodes[3].at;
        let order = bundle(&graph, &changed_routed);
        assert_eq!(count_crossings(&graph, &changed_routed, &order), 0);
    }

    #[test]
    fn exact_search_matches_exhaustive_permutation_check() {
        let lines = [10, 20, 30];
        let preferences = vec![
            Preference { edge: 0, left: 10, right: 20 },
            Preference { edge: 0, left: 10, right: 20 },
            Preference { edge: 0, left: 20, right: 30 },
            Preference { edge: 0, left: 30, right: 10 },
            Preference { edge: 0, left: 30, right: 10 },
        ];
        let weights = preference_weights(&lines, &preferences);
        let expected = [vec![0, 1, 2], vec![0, 2, 1], vec![1, 0, 2], vec![1, 2, 0], vec![2, 0, 1], vec![2, 1, 0]]
            .into_iter()
            .map(|permutation| local_order_cost(&permutation, &weights))
            .min()
            .unwrap();
        let selected = select_order(&lines, &preferences);
        let selected_local: Vec<usize> =
            selected.iter().map(|line| lines.iter().position(|item| item == line).unwrap()).collect();
        assert_eq!(local_order_cost(&selected_local, &weights), expected);
    }

    #[test]
    fn large_search_improves_the_canonical_order() {
        let lines: Vec<usize> = (0..10).collect();
        let preferences: Vec<Preference> =
            (0..10).flat_map(|left| (0..left).map(move |right| Preference { edge: 0, left, right })).collect();
        let weights = preference_weights(&lines, &preferences);
        let initial: Vec<usize> = (0..10).collect();
        let selected = select_order(&lines, &preferences);
        let selected_local: Vec<usize> =
            selected.iter().map(|line| lines.iter().position(|item| item == line).unwrap()).collect();
        assert!(local_order_cost(&selected_local, &weights) < local_order_cost(&initial, &weights));
    }

    #[test]
    fn malformed_routed_data_does_not_panic() {
        let graph = Graph {
            nodes: vec![crate::graph::Node::default()],
            edges: vec![crate::graph::Edge { ends: [0, usize::MAX], lines: vec![usize::MAX, 2] }],
            ..Graph::default()
        };
        let routed = Routed::default();
        let order = bundle(&graph, &routed);
        assert_eq!(order.len(), 1);
        assert_eq!(count_crossings(&graph, &routed, &order), 0);
    }

    fn split_network(reverse_lines: bool) -> Network {
        let stations = [
            Station { id: "a".into(), name: "A".into(), lon: 0.0, lat: 0.0, ..Station::default() },
            Station { id: "b".into(), name: "B".into(), lon: 1.0, lat: 0.0, ..Station::default() },
            Station { id: "u".into(), name: "U".into(), lon: 1.0, lat: 1.0, ..Station::default() },
            Station { id: "d".into(), name: "D".into(), lon: 1.0, lat: -1.0, ..Station::default() },
        ];
        let line_a = Line {
            id: "A".into(),
            name: "A".into(),
            color: "#111111".into(),
            paths: vec![vec!["a".into(), "b".into(), "u".into()]],
            ..Line::default()
        };
        let line_b = Line {
            id: "B".into(),
            name: "B".into(),
            color: "#222222".into(),
            paths: vec![vec!["a".into(), "b".into(), "d".into()]],
            ..Line::default()
        };
        Network {
            stations: stations.into(),
            lines: if reverse_lines { vec![line_b, line_a] } else { vec![line_a, line_b] },
            ..Network::default()
        }
    }

    fn shared_line_ids(network: &Network, graph: &Graph, order: &[Vec<usize>]) -> Vec<Vec<String>> {
        graph
            .edges
            .iter()
            .enumerate()
            .filter(|(_, edge)| edge.lines.len() > 1)
            .map(|(edge_index, _)| order[edge_index].iter().map(|line| network.lines[*line].id.clone()).collect())
            .collect()
    }

    #[test]
    fn reordering_network_lines_keeps_the_geometric_bundle_order() {
        let network_a = split_network(false);
        let network_b = split_network(true);
        let graph_a = graph::build(&network_a).unwrap();
        let graph_b = graph::build(&network_b).unwrap();
        let routed_a = route::lay_out(&graph_a, &shape::plan(&graph_a, &Options::default()), &Options::default()).unwrap();
        let routed_b = route::lay_out(&graph_b, &shape::plan(&graph_b, &Options::default()), &Options::default()).unwrap();
        let order_a = bundle(&graph_a, &routed_a);
        let order_b = bundle(&graph_b, &routed_b);
        assert_eq!(shared_line_ids(&network_a, &graph_a, &order_a), shared_line_ids(&network_b, &graph_b, &order_b));
    }

    #[test]
    fn real_examples_report_order_improvement() {
        for name in ["berlin", "chengdu", "guangzhou", "london", "paris", "tokyo", "vienna"] {
            // Not every checkout holds every city.
            let Ok(json) = std::fs::read_to_string(format!("../../examples/{name}.json")) else { continue };
            let network: Network = serde_json::from_str(&json).unwrap();
            let graph = graph::build(&network).unwrap();
            let targets = shape::plan(&graph, &Options::default());
            let routed = route::lay_out(&graph, &targets, &Options::default()).unwrap();
            let before = count_crossings(
                &graph,
                &routed,
                &canonical_order(&graph, &line_signatures(&graph, &edge_signatures(&graph, &routed))),
            );
            let started = Instant::now();
            let after_order = bundle(&graph, &routed);
            let elapsed_ms = started.elapsed().as_secs_f64() * 1_000.0;
            let after = count_crossings(&graph, &routed, &after_order);
            println!(
                "{name}: stations={} edges={} before={before} after={after} order_ms={elapsed_ms:.3}",
                graph.nodes.iter().filter(|node| node.station.is_some()).count(),
                graph.edges.len()
            );
            assert!(after <= before);
        }
    }
}
