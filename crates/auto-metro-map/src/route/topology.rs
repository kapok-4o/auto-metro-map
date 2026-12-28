use super::*;

// Cut every non-tree edge into two leaves. In a planar rotation the
// leaves of each cut form a non-interleaving pair on the tree boundary.
// Give each subtree a separate strip and close the pairs above the root.
// This costs more bends than the local search, but needs no free cells
// in an existing drawing and does not depend on geographical separation.
pub(super) fn unfold(g: &Graph, adj: &[Vec<usize>]) -> Routed {
    let n = adj.len();
    let mut parent = vec![None; n];
    let mut depth = vec![0usize; n];
    let mut order = Vec::new();
    let mut children = adj.to_vec();
    let mut seen = vec![false; n];
    for root in 0..n {
        if seen[root] {
            continue;
        }
        seen[root] = true;
        let mut next = order.len();
        order.push(root);
        while next < order.len() {
            let v = order[next];
            next += 1;
            if let Some(e) = parent[v] {
                let row = &mut children[v];
                // Start immediately clockwise of the incoming (south) ray.
                let i = row.iter().position(|&k| k == e).unwrap_or(0);
                row.rotate_left(i + 1);
                row.pop();
            }
            for &e in &children[v] {
                let w = other(g, e, v);
                if !seen[w] {
                    seen[w] = true;
                    depth[w] = depth[v] + 1;
                    parent[w] = Some(e);
                    order.push(w);
                }
            }
        }
    }
    let mut width = vec![0.; n];
    for &v in order.iter().rev() {
        let mut span: f64 = 0.;
        for &e in &children[v] {
            let w = other(g, e, v);
            span += if parent[w] == Some(e) { width[w] } else { 16. };
        }
        width[v] = span.max(16.);
    }
    let mut at = vec![[0.; 2]; n];
    let mut paths: Vec<Vec<Point>> = vec![Vec::new(); g.edges.len()];
    let mut left = vec![0.; n];
    let ceiling = -20. * (depth.iter().copied().max().unwrap_or(0) + 1) as f64;
    let mut offset = 0.;
    for &v in &order {
        if parent[v].is_none() {
            left[v] = offset;
            offset += width[v];
        }
        let x = left[v] + width[v] * 0.5;
        let y = -20. * depth[v] as f64;
        at[v] = [x, y];
        let mut column = left[v];
        let count = children[v].len();
        let ports = tree_ports(g, adj, v, parent[v]);
        for (i, &e) in children[v].iter().enumerate() {
            let w = other(g, e, v);
            let child = parent[w] == Some(e);
            let span = if child { width[w] } else { 16. };
            if child {
                left[w] = column;
            }
            let dest = column + span * 0.5;
            column += span;
            // Fan out to eight distinct upward rays. The south ray is
            // available to a child edge only at a root of degree eight.
            let port = ports[i];
            let dx = port as f64 - 4.;
            let side = dx.signum();
            let mut arm = vec![at[v]];
            match port {
                0 => arm.extend([[x, y + 2.], [x - 3., y + 2.], [x - 4., y + 1.]]),
                1 | 7 => arm.extend([[x + side, y + 1.], [x + 2. * side, y + 1.], [x + dx, y]]),
                2 | 6 => arm.extend([[x + side, y], [x + dx, y - 1.]]),
                3 | 5 => arm.push([x + dx, y - 1.]),
                _ => {}
            }
            // The outermost arm turns first, clearing the vertical
            // lanes of all the arms that still need to turn that way.
            if dest != x + dx {
                let lane = if dest < x + dx { i } else { count - 1 - i };
                let h = y - 3. - lane as f64;
                arm.extend([[x + dx, h], [dest, h]]);
            }
            if child {
                arm.push([dest, y - 20.]);
            } else if paths[e].is_empty() {
                arm.push([dest, -1.]);
                paths[e] = arm;
                continue;
            } else {
                let mut first = std::mem::take(&mut paths[e]);
                let [from, _] = first.pop().unwrap_or([dest, 0.]);
                let h = ceiling - (from - dest).abs();
                arm.extend([[dest, h], [from, h]]);
                arm.extend(first.into_iter().rev());
            }
            if g.edges[e].ends[0] != v {
                arm.reverse();
            }
            paths[e] = arm;
        }
    }
    Routed { at, paths }
}

fn tree_ports(g: &Graph, adj: &[Vec<usize>], v: usize, parent: Option<usize>) -> Vec<usize> {
    let n = adj[v].len();
    let mut junction = Junction::default();
    junction.ends.resize(n, End::default());
    junction.continuations(g, adj, v);
    let first = adj[v].iter().position(|&e| Some(e) == parent).unwrap_or(0);
    let mut best = Vec::new();
    let mut minimum = f64::INFINITY;
    for mask in 0u16..256 {
        if mask.count_ones() as usize != n || (parent.is_some() && mask & 1 == 0) {
            continue;
        }
        let mut dirs = [0; 8];
        let mut cost = 0.;
        let mut ports = Vec::new();
        for (k, i) in (0..8).filter(|&i| mask & (1 << i) != 0).enumerate() {
            dirs[(first + k) % n] = ((i + 2) % 8) as u8;
            if i != 0 || parent.is_none() {
                cost += (i as f64 - 4.).abs() * 0.1;
                ports.push(i);
            }
        }
        cost += junction.cost(dirs, Stage::Repair).score();
        if cost < minimum {
            minimum = cost;
            best = ports;
        }
    }
    best
}

pub(super) fn angle(a: Point, b: Point) -> f64 {
    crate::math::atan2(b[1] - a[1], b[0] - a[0])
}

pub(super) fn rotation(graph: &Graph, targets: &[Point]) -> Result<Vec<Vec<usize>>, Error> {
    let n = graph.nodes.len();
    if targets.len() != n
        || targets.iter().flatten().any(|x| !x.is_finite())
        || graph.nodes.iter().any(|v| v.at.iter().any(|x| !x.is_finite()))
    {
        return Err(Error::NoLayout);
    }
    let mut adj = vec![Vec::new(); n];
    for (i, e) in graph.edges.iter().enumerate() {
        let [a, b] = e.ends;
        if a >= n
            || b >= n
            || a == b
            || adj[a].len() >= 8
            || adj[b].len() >= 8
            || adj[a].iter().any(|&j: &usize| graph.edges[j].ends.contains(&b))
        {
            return Err(Error::NoLayout);
        }
        adj[a].push(i);
        adj[b].push(i);
    }
    for (i, edges) in adj.iter_mut().enumerate() {
        edges.sort_by(|&a, &b| {
            let bearing = |e| angle(graph.nodes[i].at, graph.nodes[other(graph, e, i)].at);
            // Coincident platforms supply no angular order. The
            // targets can still distinguish their incident tracks.
            let proposed = |e| angle(targets[i], targets[other(graph, e, i)]);
            bearing(a).total_cmp(&bearing(b)).then_with(|| proposed(a).total_cmp(&proposed(b)))
        });
    }
    // Trace the left boundary of each face. Missing crossing nodes can
    // make the specified rotation impossible on *any* planar grid.
    let mut seen = vec![[false; 2]; graph.edges.len()];
    let mut visited = vec![false; n];
    let mut components = 0;
    let mut faces = 0;
    for i in 0..n {
        if visited[i] || adj[i].is_empty() {
            continue;
        }
        components += 1;
        let mut stack = vec![i];
        while let Some(v) = stack.pop() {
            if visited[v] {
                continue;
            }
            visited[v] = true;
            for &edge in &adj[v] {
                stack.push(other(graph, edge, v));
                let (mut a, mut e) = (v, edge);
                let mut side = usize::from(graph.edges[e].ends[1] == a);
                if seen[e][side] {
                    continue;
                }
                faces += 1;
                while !seen[e][side] {
                    seen[e][side] = true;
                    a = other(graph, e, a);
                    let row = &adj[a];
                    let j = row.iter().position(|&k| k == e).ok_or(Error::NoLayout)?;
                    e = row[(j + 1) % row.len()];
                    side = usize::from(graph.edges[e].ends[1] == a);
                }
            }
        }
    }
    let vertices = visited.iter().filter(|&&v| v).count();
    if vertices + faces != graph.edges.len() + 2 * components {
        return Err(Error::NoLayout);
    }
    Ok(adj)
}

pub(super) fn other(g: &Graph, e: usize, i: usize) -> usize {
    let [a, b] = g.edges[e].ends;
    if a == i {
        b
    } else {
        a
    }
}
