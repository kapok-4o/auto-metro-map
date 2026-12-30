//! Expand an oversubscribed vertex only after the physical track graph is known.
//! Keep the station index on every marker. A connector is a walking link, never
//! a rail edge, so it cannot introduce a stop or satisfy a missing train hop.

use crate::{graph::Graph, math, Error, Layout, LayoutError, Network};
use std::collections::{BTreeMap, BTreeSet};

type Partition = Vec<Vec<usize>>;

struct Hub {
    node: usize,
    degree: usize,
    choices: Vec<Partition>,
}

// A path of k markers has 8k - 2(k - 1) free ports. Distribute spare
// capacity evenly first, but allow an uneven cut to keep a train together.
fn sizes(degree: usize) -> Vec<Vec<usize>> {
    let count = (degree - 2).div_ceil(6);
    let mut capacities = vec![6; count];
    capacities[0] = 7;
    capacities[count - 1] = 7;
    let spare = capacities.iter().sum::<usize>() - degree;
    let mut balanced = capacities.clone();
    for _ in 0..spare {
        *balanced.iter_mut().max().unwrap() -= 1;
    }
    let mut result = vec![balanced];
    for left in 0..=spare {
        let mut sizes = capacities.clone();
        sizes[0] -= left;
        sizes[count - 1] -= spare - left;
        if !result.contains(&sizes) {
            result.push(sizes);
        }
    }
    result
}

impl Hub {
    fn plan(graph: &Graph, node: usize, degree: usize) -> Self {
        let [x, y] = graph.nodes[node].at;
        let mut angles = Vec::new();
        let mut by_line = BTreeMap::<usize, Vec<usize>>::new();
        for (i, edge) in graph.edges.iter().enumerate().filter(|(_, e)| e.ends.contains(&node)) {
            let to = edge.ends[usize::from(edge.ends[0] == node)];
            let [u, v] = graph.nodes[to].at;
            angles.push((math::atan2(v - y, u - x), i));
            for &line in &edge.lines {
                by_line.entry(line).or_default().push(i);
            }
        }
        angles.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
        let mut circle: Vec<_> = angles.iter().map(|&(_, i)| i).collect();
        let sizes = sizes(degree);
        let lines = |&i: &usize| &graph.edges[i].lines;
        let mut choices = BTreeSet::new();
        // For each seam try both an angular sweep and one that pulls
        // the outgoing arms of a through service next to its arrival.
        for _ in 0..degree.min(64) {
            let mut trains = Vec::new();
            let mut used = BTreeSet::new();
            for &e in &circle {
                if used.insert(e) {
                    trains.push(e);
                    for line in lines(&e) {
                        for &f in &by_line[line] {
                            if used.insert(f) {
                                trains.push(f);
                            }
                        }
                    }
                }
            }
            for order in [&circle, &trains] {
                for widths in &sizes {
                    let mut edges = order.as_slice();
                    let mut groups = Vec::new();
                    for &width in widths {
                        let (group, rest) = edges.split_at(width);
                        let mut group = group.to_vec();
                        group.sort_unstable();
                        groups.push(group);
                        edges = rest;
                    }
                    let services: usize = groups.iter().map(|g| g.iter().flat_map(lines).collect::<BTreeSet<_>>().len()).sum();
                    let imbalance: usize = widths.iter().map(|w| w * w).sum();
                    let mut assigned = BTreeMap::new();
                    for (j, g) in groups.iter().enumerate() {
                        for &i in g {
                            assigned.insert(i, j);
                        }
                    }
                    let cuts =
                        circle.iter().zip(circle.iter().cycle().skip(1)).filter(|(i, j)| assigned[i] != assigned[j]).count();
                    choices.insert((services, cuts, imbalance, groups));
                }
            }
            circle.rotate_left(1);
        }
        Self { node, degree, choices: choices.into_iter().map(|(_, _, _, g)| g).collect() }
    }
}

// All station indices, including the primary marker, stay stable. Insert
// secondary markers just before the unmarked crossing suffix.
fn expand(original: &Graph, hubs: &[Hub], choice: &[usize]) -> Graph {
    let mut graph = original.clone();
    let start = graph.nodes.partition_point(|node| node.station.is_some());
    let crossings = graph.nodes.split_off(start);
    let extra: usize = hubs.iter().map(|h| h.choices[0].len() - 1).sum();
    for v in graph.edges.iter_mut().flat_map(|e| &mut e.ends) {
        if *v >= start {
            *v += extra;
        }
    }
    for (hub, &index) in hubs.iter().zip(choice) {
        let mut group = vec![hub.node];
        let stop = &original.nodes[hub.node];
        let mut unassigned: BTreeSet<_> = stop.lines.iter().copied().collect();
        for (i, edges) in hub.choices[index].iter().enumerate() {
            let marker = if i == 0 {
                hub.node
            } else {
                group.push(graph.nodes.len());
                graph.nodes.push(stop.clone());
                graph.nodes.len() - 1
            };
            let mut serving = BTreeSet::new();
            for &e in edges {
                let edge = &mut graph.edges[e];
                let side = usize::from(edge.ends[1] == hub.node);
                edge.ends[side] = marker;
                for &l in &edge.lines {
                    if stop.lines.contains(&l) {
                        serving.insert(l);
                        unassigned.remove(&l);
                    }
                }
            }
            graph.nodes[marker].lines = serving.into_iter().collect();
        }
        // A single-stop path has no incident rail.
        let primary = &mut graph.nodes[hub.node].lines;
        primary.extend(unassigned);
        primary.sort_unstable();
        graph.links.extend(group.array_windows().copied());
        graph.station_groups.push(group);
    }
    graph.nodes.extend(crossings);
    graph
}

pub(super) fn layout(
    net: &Network,
    graph: &Graph,
    draw: impl Fn(&Graph) -> Result<Layout, LayoutError>,
) -> Result<Layout, LayoutError> {
    let mut degrees = vec![0; graph.nodes.len()];
    for &i in graph.edges.iter().flat_map(|e| &e.ends) {
        degrees[i] += 1;
    }
    let hubs: Vec<_> = degrees
        .into_iter()
        .enumerate()
        .filter(|&(i, d)| d > 8 && graph.nodes[i].station.is_some())
        .map(|(i, d)| Hub::plan(graph, i, d))
        .collect();
    let Some(first) = hubs.first() else { return draw(graph) };
    let mut choice = vec![0; hubs.len()];
    loop {
        let expanded = expand(graph, &hubs, &choice);
        if let Ok(layout) = draw(&expanded) {
            return Ok(layout);
        }
        let Some(i) = hubs.iter().enumerate().position(|(i, h)| choice[i] + 1 < h.choices.len()) else { break };
        choice[..i].fill(0);
        choice[i] += 1;
    }
    let station = net.stations[graph.nodes[first.node].station.unwrap()].id.clone();
    Err(Error::HubLayout { station, directions: first.degree }.into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        graph::{Edge, Node},
        model::Station,
        quality::Report,
        Map,
    };
    use std::cell::Cell;

    fn wheel(degree: usize) -> Graph {
        let mut g = Graph::default();
        let lines: Vec<_> = (0..degree).collect();
        g.nodes.push(Node { station: Some(0), lines: lines.clone(), ..Default::default() });
        for i in lines {
            let (y, x) = math::sin_cos(i as f64 * std::f64::consts::TAU / degree as f64);
            g.nodes.push(Node { station: Some(i + 1), at: [x, y], lines: vec![i] });
            g.edges.push(Edge { ends: [0, i + 1], lines: vec![i] });
        }
        g.node_of = (0..=degree).map(Some).collect();
        g
    }

    #[test]
    fn allocations_reserve_each_end_of_every_connector() {
        assert_eq!(sizes(9), [vec![5, 4], vec![7, 2], vec![6, 3], vec![4, 5], vec![3, 6], vec![2, 7]]);
        assert_eq!(sizes(14), [vec![7, 7]]);
        assert_eq!(sizes(20), [vec![7, 6, 7]]);
        for degree in 9..=45 {
            let alternatives = sizes(degree);
            let mut distinct = BTreeSet::new();
            for widths in alternatives {
                assert_eq!(widths.iter().sum::<usize>(), degree);
                assert_eq!(widths.len(), (degree + 3) / 6);
                for (i, &width) in widths.iter().enumerate() {
                    let links = usize::from(i > 0) + usize::from(i + 1 < widths.len());
                    assert!(width > 0 && width + links <= 8);
                }
                assert!(distinct.insert(widths));
            }
        }
    }

    #[test]
    fn only_actual_stations_can_split() {
        let mut g = wheel(8);
        for size in [8, 9] {
            if size == 9 {
                g = wheel(9);
                g.nodes[0].station = None;
            }
            let calls = Cell::new(0);
            let _ = layout(&Network::default(), &g, |graph| {
                assert!(std::ptr::eq(&g, graph));
                calls.set(calls.get() + 1);
                Err(Error::NoLayout.into())
            });
            assert_eq!(calls.get(), 1);
        }
    }

    #[test]
    fn a_rejected_seam_retries_the_next_partition_and_reports_exhaustion() {
        let net = Network { stations: vec![Station { id: "hub".into(), ..Default::default() }], ..Default::default() };
        let g = wheel(9);
        let calls = Cell::new(0);
        let wanted = Hub::plan(&g, 0, 9);
        assert_eq!(wanted.choices.len(), 54);
        assert_eq!(wanted.choices[0].iter().map(Vec::len).collect::<Vec<_>>(), [4, 5]);
        let error = layout(&net, &g, |candidate| {
            let i = calls.get();
            assert!(i < wanted.choices.len());
            assert_eq!(candidate.nodes[0].lines, wanted.choices[i][0]);
            calls.set(i + 1);
            Err(Error::NoLayout.into())
        })
        .unwrap_err();
        assert_eq!(calls.get(), wanted.choices.len());
        assert!(matches!(error,LayoutError::Input(Error::HubLayout{ref station,directions:9}) if station=="hub"));
        assert!(error.to_string().contains("hub") && error.to_string().contains('9'));
        calls.set(0);
        let result = layout(&net, &g, |_| {
            calls.set(calls.get() + 1);
            if calls.get() == 1 {
                return Err(Error::NoLayout.into());
            }
            Ok(Layout { map: Map::default(), report: Report::default(), station_of: vec![Some(0)], line_of: vec![] })
        })
        .unwrap();
        assert_eq!(result.station_of, [Some(0)]);
        assert_eq!(calls.get(), 2);
    }

    #[test]
    fn moving_the_crossing_suffix_does_not_change_the_stop_table() {
        let mut g = wheel(16);
        let crossing = g.nodes.len();
        g.nodes.push(Node { at: [0.5, 0.], ..Default::default() });
        g.edges[0].ends = [crossing, 0];
        g.edges.push(Edge { ends: [1, crossing], lines: vec![0] });
        g.nodes[0].lines.push(16);
        let hub = Hub::plan(&g, 0, 16);
        let split = expand(&g, &[hub], &[0]);
        assert_eq!(split.node_of, g.node_of);
        assert_eq!(split.nodes.len(), 20);
        assert_eq!(split.station_groups, [vec![0, 17, 18]]);
        assert_eq!(split.links, [[0, 17], [17, 18]]);
        assert_eq!(split.edges[16].ends, [1, 19]);
        assert_eq!(split.edges[0].ends[0], 19);
        assert!(split.nodes[19].station.is_none());
        assert!(split.nodes[0].lines.contains(&16));
        for (i, e) in split.edges[..16].iter().enumerate() {
            let hub = e.ends[usize::from(i == 0)];
            assert_eq!(split.nodes[hub].station, Some(0));
            assert!(split.nodes[hub].lines.contains(&i));
            if i != 0 {
                assert_eq!(e.ends[1], i + 1);
            }
        }
    }

    #[test]
    fn one_through_train_prefers_two_contiguous_sectors_to_a_balanced_split() {
        let mut g = wheel(10);
        g.edges[5].lines[0] = 0;
        let best = Hub::plan(&g, 0, 10).choices.remove(0);
        let group = best.iter().find(|g| g.contains(&0)).unwrap();
        assert!(group.contains(&5));
        // The shortest contiguous arc containing two opposite ends has
        // six arms. A five-five cut must either split the train or zigzag.
        assert_eq!(group.len(), 6);
        assert_eq!((0..10).filter(|&i| group.contains(&i) != group.contains(&((i + 1) % 10))).count(), 2);
    }

    #[test]
    fn prefer_continuity_to_angular_sectors_and_break_ties_geographically() {
        let mut graph = wheel(10);
        graph.edges.rotate_left(2);
        graph.edges.swap(0, 5);
        graph.edges.swap(1, 3);
        let partitions = Hub::plan(&graph, 0, 10).choices;
        let best = &partitions[0];
        for node in &mut graph.nodes {
            node.at[0] += 5.;
            node.at[1] += 7.;
        }
        assert_eq!(partitions, Hub::plan(&graph, 0, 10).choices);
        assert_eq!(best.iter().map(Vec::len).collect::<Vec<_>>(), [5, 5]);
        // All angular cuts, including the unbalanced fallbacks, must
        // follow the neighbours even if edge storage order is unrelated.
        for group in partitions.iter().flatten() {
            let mut arms: Vec<_> = group.iter().map(|&i| graph.edges[i].ends[1]).collect();
            arms.sort_unstable();
            assert_eq!(arms.iter().zip(arms.iter().cycle().skip(1)).filter(|(a, b)| (**b + 10 - **a) % 10 != 1).count(), 1);
        }
        for e in &mut graph.edges {
            if (6..=8).contains(&e.ends[1]) {
                e.lines[0] -= 5;
            }
        }
        let through = Hub::plan(&graph, 0, 10).choices.remove(0);
        for line in 0..3 {
            assert_eq!(through.iter().filter(|g| g.iter().any(|&e| graph.edges[e].lines.contains(&line))).count(), 1);
        }
    }
}
