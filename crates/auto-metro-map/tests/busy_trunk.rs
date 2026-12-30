use auto_metro_map::{
    graph::{Edge, Graph, Node},
    order::{bundle, count_crossings},
    route::Routed,
};

fn busy_trunk(n: usize, mut seed: u32) -> (Graph, Routed) {
    let mut shuffled = || {
        let mut lines: Vec<_> = (0..n).collect();
        for i in (1..n).rev() {
            seed ^= seed << 13;
            seed ^= seed >> 17;
            seed ^= seed << 5;
            lines.swap(i, seed as usize % (i + 1));
        }
        lines
    };
    // Shuffle twice so the routes through the junctions change with the seed.
    let incoming = shuffled();
    let outgoing = shuffled();

    let mut graph = Graph::default();
    let mut routed = Routed {
        at: vec![
            // Three eastbound trunk segments.
            [0., 0.],
            [2., 0.],
            [4., 0.],
            [6., 0.],
            // Stagger the entrances so geometric sorting alone gives a poor order.
            [-1., -1.],
            [-3., 0.],
            [-2., 2.],
            // Two intermediate exits, then the final split.
            [3., 1.],
            [5., -1.],
            [7., -1.],
            [7., 1.],
        ],
        paths: Vec::new(),
    };
    for (i, &at) in routed.at.iter().enumerate() {
        graph.nodes.push(Node { station: Some(i), at, lines: Vec::new() });
        graph.node_of.push(Some(i));
    }
    let mut track = |ends: [usize; 2], lines: &[usize]| {
        for node in ends {
            graph.nodes[node].lines.extend_from_slice(lines);
        }
        graph.edges.push(Edge { ends, lines: lines.to_vec() });
        routed.paths.push(ends.map(|i| routed.at[i]).to_vec());
    };
    for (i, group) in incoming.chunks(n / 3).enumerate() {
        track([4 + i, 0], group);
    }
    track([0, 1], &outgoing);
    track([1, 7], &outgoing[..2]);
    track([1, 2], &outgoing[2..]);
    track([2, 8], &outgoing[2..4]);
    track([2, 3], &outgoing[4..]);
    let (upper, lower) = outgoing[4..].split_at((n - 4) / 2);
    track([3, 9], upper);
    track([3, 10], lower);
    for node in &mut graph.nodes {
        node.lines.sort_unstable();
        node.lines.dedup();
    }
    (graph, routed)
}

fn project(graph: &Graph, total: &[usize]) -> Vec<Vec<usize>> {
    graph.edges.iter().map(|edge| total.iter().copied().filter(|line| edge.lines.contains(line)).collect()).collect()
}

fn check_trunk(n: usize, seed: u32) {
    let (mut graph, routed) = busy_trunk(n, seed);
    let case = format!("{n} lines, seed {seed}");
    let order = bundle(&graph, &routed);
    assert_eq!(order.len(), graph.edges.len(), "{case}");
    for (edge, lanes) in graph.edges.iter().zip(&order) {
        let mut expected = edge.lines.clone();
        expected.sort_unstable();
        expected.dedup();
        let mut actual = lanes.clone();
        actual.sort_unstable();
        assert_eq!(actual, expected, "{case}, wrong lines on {:?}", edge.ends);
    }

    // Every branch shares lines with the trunk, so one order covers the entire graph.
    let trunk = graph.edges.iter().position(|edge| edge.lines.len() == n).expect("all lines share a track");
    let total = &order[trunk];
    assert_eq!(order, project(&graph, total), "{case}, inconsistent with trunk {total:?}");

    let score = count_crossings(&graph, &routed, &order);
    for from in 0..n {
        for to in 0..n {
            if from == to {
                continue;
            }
            let mut moved = total.clone();
            let line = moved.remove(from);
            moved.insert(to, line);
            let candidate = count_crossings(&graph, &routed, &project(&graph, &moved));
            assert!(
                candidate >= score,
                "{case}, {total:?}: moving line {line} from {from} to {to} reduces crossings from {score} to {candidate}"
            );
        }
    }

    for edge in &mut graph.edges {
        edge.lines.reverse();
    }
    assert_eq!(bundle(&graph, &routed), order, "{case}, reversing edge inputs changed the order");
    assert_eq!(count_crossings(&graph, &routed, &order), score, "{case}, reversing edge inputs changed the score");
}

#[test]
fn no_single_line_insertion_reduces_crossings() {
    for n in [9, 12] {
        for seed in [2, 7, 26, 180] {
            check_trunk(n, seed);
        }
    }
}

#[test]
fn adjacent_swaps_can_miss_an_improving_insertion() {
    // In line-number order these two cases require moving past a tie to save crossings.
    for (n, seed, from) in [(9, 26, 0), (12, 180, 1)] {
        let (graph, routed) = busy_trunk(n, seed);
        let score = |total: &[usize]| count_crossings(&graph, &routed, &project(&graph, total));
        let mut total: Vec<_> = (0..n).collect();
        let before = score(&total);
        for i in 1..n {
            total.swap(i - 1, i);
            let after = score(&total);
            assert!(after >= before, "seed {seed}, swapping positions {} and {i} saved crossings ({before} to {after})", i - 1);
            total.swap(i - 1, i);
        }
        let line = total.remove(from);
        total.push(line);
        let after = score(&total);
        assert!(
            after < before,
            "seed {seed}, moving line {line} to the end gave {after} crossings, expected fewer than {before}"
        );
    }
}
