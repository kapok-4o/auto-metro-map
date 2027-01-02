use super::*;

// A circular service can have a tail. Peel terminal branches before
// walking each remaining degree-two component in track order.
pub(crate) fn circuits(g: &Graph) -> Vec<Vec<usize>> {
    use std::collections::BTreeMap;
    let mut lines = BTreeMap::new();
    for edge in &g.edges {
        for &line in &edge.lines {
            let row = lines.entry(line).or_insert_with(BTreeMap::new);
            let [a, b] = edge.ends;
            row.entry(a).or_insert_with(Vec::new).push(b);
            row.entry(b).or_insert_with(Vec::new).push(a);
        }
    }
    let mut rings = Vec::new();
    for mut adj in lines.into_values() {
        let forks: std::collections::BTreeSet<_> = adj.iter().filter_map(|(&v, es)| (es.len() > 2).then_some(v)).collect();
        crate::skeleton::peel(&mut adj);
        // A branch may rejoin the next stop via a triangular bypass.
        // Keep the direct edge only when it leaves a simple main loop.
        let bypass = if adj.len() >= 9 && adj.values().filter(|es| es.len() != 2).count() == 2 {
            adj.iter().find_map(|(&v, es)| {
                let &[a, b] = es.as_slice() else { return None };
                (adj[&a].len() == 3 && adj[&b].len() == 3 && adj[&a].contains(&b) && forks.contains(&v)).then_some((v, a))
            })
        } else {
            None
        };
        if let Some((v, _)) = bypass {
            for u in adj.remove(&v).unwrap() {
                adj.get_mut(&u).unwrap().retain(|&i| i != v);
            }
        }
        while let Some((&start, _)) = adj.first_key_value() {
            let mut ring = Vec::new();
            let mut stack = vec![start];
            let mut simple = true;
            while let Some(v) = stack.pop() {
                if let Some(next) = adj.remove(&v) {
                    simple &= next.len() == 2;
                    ring.push(v);
                    stack.extend(next);
                }
            }
            // A four-stop octagon consumes every available bend.
            // Avoid locking a walk-constrained layout, or a circuit
            // joining several independent lines without a return spur.
            let branches = ring.iter().filter(|&v| forks.contains(v)).count();
            if ring.len() == 4
                && (!g.links.is_empty() || branches == 0 && ring.iter().filter(|&&v| g.nodes[v].lines.len() > 1).count() > 1)
            {
                continue;
            }
            // A pair of forks can also be two branches that rejoin.
            // Keep the broad-loop test for short returns with exits,
            // without promoting medium-sized alternative routes.
            if simple
                && ring.iter().filter(|&&v| g.nodes[v].station.is_some()).count() >= 4
                && (branches <= 1
                    || (!(8..16).contains(&ring.len()) || bypass.is_some_and(|(_, a)| ring.contains(&a)))
                        && ring.iter().all(|&v| g.nodes[v].station.is_some())
                        && broad_loop(g, &ring))
            {
                rings.push(ring);
            }
        }
    }
    rings
}

// Distinguish a ring with several spurs from two nearly parallel
// branches. Compare the enclosed area with a circle of equal perimeter.
fn broad_loop(g: &Graph, ring: &[usize]) -> bool {
    let mut twice = 0.;
    let mut perimeter = 0.;
    for (i, &v) in ring.iter().enumerate() {
        let a = g.nodes[v].at;
        let b = g.nodes[ring[(i + 1) % ring.len()]].at;
        twice += a[0] * b[1] - a[1] * b[0];
        perimeter += crate::shape::distance(a, b);
    }
    twice.abs() * std::f64::consts::TAU > 0.45 * crate::math::square(perimeter)
}

// A regular target ring may contain many degree-two stops on a side.
// Contract its straight runs, but never contract away its corners.
pub(super) fn ring_corners(g: &Graph, targets: &[Point]) -> Vec<bool> {
    use std::collections::BTreeMap;
    let mut lines = BTreeMap::new();
    for edge in &g.edges {
        for line in edge.lines.iter().map(Some).chain(edge.lines.is_empty().then_some(None)) {
            let row = lines.entry(line).or_insert_with(BTreeMap::new);
            let [a, b] = edge.ends;
            row.entry(a).or_insert_with(Vec::new).push(b);
            row.entry(b).or_insert_with(Vec::new).push(a);
        }
    }
    let mut corners = vec![false; g.nodes.len()];
    for line in lines.values() {
        if line.len() < 4 || line.values().any(|v| v.len() != 2) {
            continue;
        }
        let mut turns = Vec::new();
        let mut valid = true;
        for (&v, ns) in line {
            let bearing = |i: usize| {
                let [x, y] = std::array::from_fn(|k| targets[i][k] - targets[v][k]);
                let d = crate::math::atan2(y, x) / std::f64::consts::FRAC_PI_4;
                if (d - d.round()).abs() > 0.25 || x.abs() + y.abs() < 1e-8 {
                    None
                } else {
                    Some((d.round() as i32).rem_euclid(8) as u8)
                }
            };
            if let (Some(a), Some(b)) = (bearing(ns[0]), bearing(ns[1])) {
                match gap(a, b) {
                    4 => continue,
                    2 | 3 => {
                        turns.push(v);
                        continue;
                    }
                    _ => {}
                }
            }
            valid = false;
            break;
        }
        if valid && matches!(turns.len(), 4 | 8) {
            for i in turns {
                corners[i] = true;
            }
        }
    }
    corners
}

// A sampled circle has no distinguished first corner. Align one
// octagon to the sample order, instead of rounding eight points
// independently (which can make opposite sides unequal).
pub(super) fn circular_guide(nodes: &[usize], cuts: &[usize], targets: &mut [Point]) -> bool {
    if nodes.len() <= 8 {
        return false;
    }
    let samples = &nodes[..nodes.len() - 1];
    let centre: Point = std::array::from_fn(|k| samples.iter().map(|&v| targets[v][k]).sum::<f64>() / samples.len() as f64);
    let radius = |p: Point| crate::math::hypot(p[0] - centre[0], p[1] - centre[1]);
    let r = radius(targets[nodes[0]]);
    if r < 0.5 || samples.iter().any(|&v| (radius(targets[v]) - r).abs() > r * 0.04) {
        return false;
    }
    let size = (2. * r * crate::math::cos(std::f64::consts::FRAC_PI_8)).round().max(3.);
    let trim = (size * (1. - 1. / SQRT_2)).round();
    let a = size - trim;
    let oct = [[size, a], [a, size], [trim, size], [0., a], [0., trim], [trim, 0.], [a, 0.], [size, trim]];
    let origin = centre.map(|x| (x - size / 2.).round());
    let sector = |i: usize| angle(centre, targets[nodes[i]]) / std::f64::consts::FRAC_PI_4;
    let start = sector(0).floor() as i32;
    let step = if (sector(cuts[1]) - sector(0)).rem_euclid(8.) < 4. { 1 } else { -1 };
    for (j, &index) in cuts.iter().enumerate() {
        let k = (start + step * j as i32).rem_euclid(8) as usize;
        targets[nodes[index]] = std::array::from_fn(|axis| origin[axis] + oct[k][axis]);
    }
    true
}

// Enumerate the directions at one ring junction up to rotation. A
// crowded outside fan can force a corner, a crowded inside fan can
// forbid it. In either case a nearest-cell fit alone can be impossible.
pub(super) fn corner_modes(g: &Graph, adj: &[Vec<usize>], ring: &[usize]) -> Vec<[bool; 2]> {
    let n = ring.len();
    (0..n)
        .map(|i| {
            let v = ring[i];
            let es = &adj[v];
            let slot = |w| es.iter().position(|&e| other(g, e, v) == w).unwrap_or(0);
            let mut row = Junction::default();
            row.ends.resize(es.len(), End::default());
            row.continuations(g, adj, v);
            let a = slot(ring[(i + n - 1) % n]);
            let b = slot(ring[(i + 1) % n]);
            let mut allowed = [false; 2];
            for mask in (1u8..=255).step_by(2) {
                if mask.count_ones() as usize != es.len() {
                    continue;
                }
                let mut dirs = [0; 8];
                for (k, d) in (0..8).filter(|&d| mask & (1 << d) != 0).enumerate() {
                    dirs[(b + k) % es.len()] = d;
                }
                if matches!(dirs[a], 3 | 4) && row.cost(dirs, Stage::Repair).faults == 0 {
                    allowed[4 - dirs[a] as usize] = true;
                }
            }
            allowed
        })
        .collect()
}

// Removing the ring leaves components on either side. In clockwise
// order, the edges after the forward ring edge and before the reverse
// ring edge lead into the interior.
fn ring_sides(g: &Graph, adj: &[Vec<usize>], ring: &[usize], fixed: &[bool]) -> Vec<i8> {
    let n = ring.len();
    let mut side = vec![0i8; adj.len()];
    let mut queue = std::collections::VecDeque::new();
    for (i, &v) in ring.iter().enumerate() {
        let es = &adj[v];
        let slot = |w| es.iter().position(|&e| other(g, e, v) == w).unwrap_or(0);
        let first = slot(ring[(i + 1) % n]);
        let last = slot(ring[(i + n - 1) % n]);
        let mut region = 1;
        for k in 1..es.len() {
            let j = (first + k) % es.len();
            if j == last {
                region = -1;
                continue;
            }
            let u = other(g, es[j], v);
            if !fixed[u] {
                side[u] = region;
                queue.push_back(u);
            }
        }
    }
    while let Some(v) = queue.pop_front() {
        for &e in &adj[v] {
            let u = other(g, e, v);
            if !fixed[u] && side[u] == 0 {
                side[u] = side[v];
                queue.push_back(u);
            }
        }
    }
    side
}

pub(super) fn shared_circuit(g: &Graph, adj: &[Vec<usize>], ring: &[usize]) -> bool {
    ring.iter()
        .enumerate()
        .all(|(i, &v)| adj[v].iter().any(|&e| other(g, e, v) == ring[(i + 1) % ring.len()] && g.edges[e].lines.len() > 1))
}

pub(super) fn multiple_spurs(g: &Graph, adj: &[Vec<usize>], ring: &[usize]) -> bool {
    let &[v, next, ..] = ring else {
        return false;
    };
    let Some(&e) = adj[v].iter().find(|&&e| other(g, e, v) == next) else {
        return false;
    };
    g.edges[e].lines.iter().any(|line| {
        ring.iter().filter(|&&v| adj[v].iter().filter(|&&e| g.edges[e].lines.contains(line)).count() > 2).take(2).count() == 2
    })
}

// Project a large circular service onto one convex perimeter. Distances
// between stops are measured along the perimeter, splitting a stop interval
// only when a crossing needs its own port.
pub(super) fn fit_ring(
    g: &Graph,
    adj: &[Vec<usize>],
    ring: &[usize],
    targets: &mut [Point],
    scale: f64,
    pins: &mut [Option<u8>],
    frame: RingFrame<'_>,
) -> bool {
    let n = ring.len();
    let stops = ring.iter().filter(|&&v| g.nodes[v].station.is_some()).count();
    if stops < 4 {
        return false;
    }
    let mean: Point = std::array::from_fn(|k| ring.iter().map(|&v| targets[v][k]).sum::<f64>() / n as f64);
    let extent = |k: usize| {
        let values = ring.iter().map(|&v| targets[v][k]);
        values.clone().fold(f64::NEG_INFINITY, f64::max) - values.fold(f64::INFINITY, f64::min)
    };
    let corner_modes = corner_modes(g, adj, ring);
    let forced = corner_modes.iter().filter(|m| !m[0]).count();
    // A common frame leaves parallel corridors between concentric rings.
    let short = stops < 8 || g.local_refinements() && stops < 2 * 8 && circuits(g).len() == 1;
    let ratio = extent(0) / extent(1).max(0.1);
    let nested = frame.centre.is_some();
    let balanced = !nested && forced < 2 && crate::shape::balance_frame(g, ring, adj, ratio);
    let aspect = if let Some(aspect) = frame.aspect {
        aspect
    } else if forced >= 2 || short || balanced {
        // Below two stops per side, trimming a stretched frame can
        // leave less than one interval on both of its short sides.
        1.
    } else if multiple_spurs(g, adj, ring) {
        ratio.clamp(1. / 1.2, 1.2)
    } else {
        ratio.clamp(0.65, 1.75)
    };
    // An octagon with equal sides has perimeter about 3.31 times
    // its width. Leave extra space in the centre for through lines.
    let size = (stops as f64 * 1.24).max(n as f64) * scale / 3.31 * frame.factor;
    // Round the diagonal cut first. Rounding the frame independently
    // can leave a straight side much longer than its adjacent diagonal.
    let size = if (short || balanced) && forced < 2 {
        let cut = (size / (2. + SQRT_2)).round().max(1.);
        2. * cut + (cut * SQRT_2).round()
    } else {
        size
    };
    let w = (size * aspect.sqrt()).round().max(4.) as i32;
    let h = (size / aspect.sqrt()).round().max(4.) as i32;
    let trim = (if forced >= 2 { 0.32 } else { 0.29 } * f64::from(w.min(h))).round() as i32;
    let trim = if frame.rectangle { 0 } else { trim };
    let corners = [[trim, 0], [w - trim, 0], [w, trim], [w, h - trim], [w - trim, h], [trim, h], [0, h - trim], [0, trim]];
    let mut cells = Vec::new();
    let mut offsets = Vec::new();
    let mut length = 0.;
    for i in 0..8 {
        let mut p = corners[i];
        let q = corners[(i + 1) % 8];
        let step = delta(p, q).map(i32::signum);
        while p != q {
            cells.push(p);
            offsets.push(length);
            length += if i % 2 == 0 { 1. } else { SQRT_2 };
            p = [p[0] + step[0], p[1] + step[1]];
        }
    }
    let count = cells.len();
    if count < n {
        return false;
    }
    let corner = |ix: usize| corners.contains(&cells[ix]);
    let mut times = Vec::with_capacity(n);
    for i in 0..n {
        if g.nodes[ring[i]].station.is_none() {
            continue;
        }
        let mut span = 1;
        while g.nodes[ring[(i + span) % n]].station.is_none() {
            span += 1;
        }
        for j in 0..span {
            times.push(length / stops as f64 / span as f64 * (j as f64));
        }
    }
    let mut t = 0.;
    for (i, x) in times.iter_mut().enumerate() {
        if i > 0 && g.nodes[ring[i]].station.is_some() {
            t += length / stops as f64;
        }
        *x += t;
    }
    // No path between two fixed points on the same straight side
    // can bypass the intervening stops on the lattice.
    let mut position = vec![None; adj.len()];
    for (i, &v) in ring.iter().enumerate() {
        position[v] = Some(i);
    }
    let mut chords = Vec::new();
    for (i, &v) in ring.iter().enumerate() {
        for &e in &adj[v] {
            if let Some(j) = position[other(g, e, v)] {
                if j > i + 1 && j - i < n - 1 {
                    chords.push((i, j));
                }
            }
        }
    }
    // Try each starting phase, walking the ring in one direction.
    // Corner feasibility takes precedence over geographic proximity.
    let shared: Vec<_> =
        ring.iter().enumerate().filter_map(|(i, v)| frame.crossing.is_some_and(|r| r.contains(v)).then_some(i)).collect();
    let mut best = f64::INFINITY;
    let mut chosen = Vec::new();
    let mut indices = vec![0; n];
    for start in 0..count {
        let mut score = 0.;
        for i in 0..n {
            let target = (offsets[start] + times[i]) % length;
            let right = offsets.partition_point(|&x| x < target);
            let left = (right + count - 1) % count;
            let prev = if right == 0 { offsets[left] - length } else { offsets[left] };
            let next = if right == count { length } else { offsets[right] };
            let ix = if target - prev < next - target { left } else { right % count };
            let ix = if i > 0 && ix == indices[i - 1] { (ix + 1) % count } else { ix };
            indices[i] = ix;
            let v = ring[i];
            let p = cells[ix];
            let incoming = direction(cells[(ix + count - 1) % count], p);
            let outgoing = direction(p, cells[(ix + 1) % count]);
            let turn = usize::from(incoming != outgoing);
            if frame.rectangle && corner_modes[i] == [false, false] && turn == 0 {
                score += 1e6;
            }
            if !corner_modes[i][turn] {
                score += 1e5;
            }
            if balanced && turn == 1 {
                let transfers = g.nodes[v].lines.len().saturating_sub(1).max(adj[v].len().saturating_sub(2));
                score += 4. * scale * scale * transfers as f64;
            }
            let dx = (targets[v][0] - mean[0]) * scale - f64::from(2 * p[0] - w) / 2.;
            let dy = (targets[v][1] - mean[1]) * scale - f64::from(2 * p[1] - h) / 2.;
            score += dx * dx + dy * dy;
        }
        if indices.iter().enumerate().map(|(i, &ix)| (indices[(i + 1) % n] + count - ix) % count).sum::<usize>() != count
            || (0..n).any(|i| indices[i] == indices[(i + 1) % n])
        {
            continue;
        }
        // A pinned edge has one axial and one diagonal run at most.
        // Two corners inside one hop would be replaced by a chord.
        if stops < 8
            && (0..n).any(|i| {
                let a = indices[i];
                let end = (indices[(i + 1) % n] + count - a) % count;
                (1..end).filter(|j| corner((a + j) % count)).count() > 1
            })
        {
            continue;
        }
        for &(i, j) in &chords {
            let a = cells[indices[i]];
            let b = cells[indices[j]];
            let d = direction(a, b);
            if d == direction(a, cells[(indices[i] + 1) % count]) && d == direction(cells[(indices[j] + count - 1) % count], b)
                || d == direction(a, cells[(indices[i] + count - 1) % count])
                    && d == direction(cells[(indices[j] + 1) % count], b)
            {
                score += 1e5;
            }
        }
        // Put both shared crossings on straight diagonal runs. Slide
        // only within the two surrounding stops, never past a neighbour.
        let inset = (scale.round() as usize).min(trim as usize);
        for &i in &shared {
            let right = cells[indices[i]][0] > w / 2;
            let target = if right { (w - trim) as usize - inset } else { count - trim as usize + inset };
            let target = target % count;
            let before = indices[(i + n - 1) % n];
            let after = indices[(i + 1) % n];
            if target != before && (target + count - before) % count < (after + count - before) % count {
                indices[i] = target;
            }
            let ix = indices[i];
            let expected = if right { 1 } else { 7 };
            if direction(cells[(ix + count - 1) % count], cells[ix]) != expected
                || direction(cells[ix], cells[(ix + 1) % count]) != expected
            {
                score += 1e6;
            }
            let d = ix.abs_diff(target);
            score += 1e4 * d.min(count - d) as f64;
        }
        if score < best {
            best = score;
            chosen.clone_from(&indices);
        }
    }
    if chosen.is_empty() {
        return false;
    }
    let centre = [w, h].map(|x| f64::from(x) / 2.);
    let origin: Point = std::array::from_fn(|k| (frame.centre.unwrap_or(mean)[k] * scale - centre[k]).round());
    let mut shifts = vec![[0.; 2]; targets.len()];
    let mut fixed: Vec<_> = adj.iter().map(|es| es.iter().any(|&e| pins[e].is_some())).collect();
    if ring.iter().any(|&v| fixed[v]) {
        return false;
    }
    for (i, &v) in ring.iter().enumerate() {
        let ix = chosen[i];
        fixed[v] = true;
        shifts[v] = std::array::from_fn(|k| (origin[k] + f64::from(cells[ix][k])) / scale - targets[v][k]);
        let w = ring[(i + 1) % n];
        let Some(e) = adj[v].iter().copied().find(|&e| other(g, e, v) == w) else {
            return false;
        };
        pins[e] = Some(if g.edges[e].ends[0] == v {
            direction(cells[ix], cells[(ix + 1) % count])
        } else {
            let j = chosen[(i + 1) % n];
            direction(cells[j], cells[(j + count - 1) % count])
        });
    }
    // Spread the displacement over neighbouring tracks so that a line
    // crossing the perimeter starts on the correct side of it.
    // A forced rotation can carry a station a long way around the ring.
    // Let its walking partners follow that displacement more closely
    // than the next stop along a track.
    let mut partners = vec![Vec::new(); adj.len()];
    if forced >= 2 {
        for [a, b] in walks(g) {
            partners[a].push(b);
            partners[b].push(a);
        }
    }
    for _ in 0..24 {
        for (v, es) in adj.iter().enumerate() {
            if !fixed[v] && !es.is_empty() {
                shifts[v] = std::array::from_fn(|k| {
                    let trains = es.iter().map(|&e| shifts[other(g, e, v)][k]).sum::<f64>();
                    let transfers = partners[v].iter().map(|&w| shifts[w][k]).sum::<f64>();
                    (trains + 4. * transfers) / (es.len() as f64 + 0.12 + 4. * partners[v].len() as f64)
                });
            }
        }
    }
    // Two pinned corners remove the freedom to rotate the ring.
    // Push exterior branches back outside before the first search.
    if forced >= 2 {
        let side = ring_sides(g, adj, ring, &fixed);
        let mut extra = vec![[0.; 2]; targets.len()];
        for (v, &region) in side.iter().enumerate() {
            if region != -1 {
                continue;
            }
            let [x, y] = std::array::from_fn(|k| (targets[v][k] + shifts[v][k]) * scale - origin[k] - centre[k]);
            let alpha = (x.abs() / centre[0])
                .max(y.abs() / centre[1])
                .max((x.abs() + y.abs()) / (centre[0] + centre[1] - f64::from(trim)));
            let distance = adj[v].iter().filter(|&&e| fixed[other(g, e, v)]).count();
            let border = 1. + (if distance >= 2 { 1.5 } else { 0.95 }) * scale / centre[0].min(centre[1]);
            if alpha < border {
                extra[v] = [x, y].map(|a| a * (border / alpha.max(0.01) - 1.) / scale);
            }
        }
        for _ in 0..12 {
            for (v, es) in adj.iter().enumerate() {
                if side[v] == -1 {
                    let d = std::array::from_fn(|k| {
                        es.iter().map(|&e| extra[other(g, e, v)][k]).sum::<f64>() / (es.len() as f64 + 0.1)
                    });
                    if d[0] * d[0] + d[1] * d[1] > extra[v][0] * extra[v][0] + extra[v][1] * extra[v][1] {
                        extra[v] = d;
                    }
                }
            }
        }
        for (t, d) in shifts.iter_mut().zip(extra) {
            for k in 0..2 {
                t[k] += d[k];
            }
        }
    }
    for (t, d) in targets.iter_mut().zip(shifts) {
        for k in 0..2 {
            t[k] += d[k];
        }
    }
    true
}

// Prefer the perimeter with more stations and fewer intervening crossings.
pub(crate) fn select_perimeters(g: &Graph, rings: &mut Vec<Vec<usize>>) {
    let stops = |r: &[usize]| r.iter().filter(|&&v| g.nodes[v].station.is_some()).count();
    rings.sort_by_key(|r| {
        let stations = stops(r);
        std::cmp::Reverse(stations.saturating_sub(r.len() - stations))
    });
    let mut used = vec![false; g.nodes.len()];
    rings.retain(|ring| {
        if ring.iter().any(|&v| used[v]) {
            return false;
        }
        for &v in ring {
            used[v] = true;
        }
        true
    });
}

pub(super) fn nested(g: &Graph, rings: &[Vec<usize>]) -> bool {
    rings.len() > 1
        && rings[1..].iter().all(|inner| {
            (0..2).all(|k| {
                let outer = rings[0].iter().map(|&v| g.nodes[v].at[k]);
                let lo = outer.clone().fold(f64::INFINITY, f64::min);
                let hi = outer.fold(f64::NEG_INFINITY, f64::max);
                inner.iter().all(|&v| (lo..=hi).contains(&g.nodes[v].at[k]))
            })
        })
}

pub(super) fn crosses_twice(g: &Graph, rings: &[Vec<usize>], other: &[usize]) -> bool {
    let shared: Vec<_> = other.iter().filter(|v| rings[0].contains(v)).collect();
    shared.len() == 2 && shared.iter().all(|&&v| g.nodes[v].station.is_none()) && !rings[1].iter().any(|v| other.contains(v))
}

// A three-hop link to a crossing can fold back onto a pinned side
// when contracted to a single shortest path. Leave the first stop
// after the interchange free to turn on the other side of the ring.
fn returning_link(g: &Graph, adj: &[Vec<usize>], ring: &[usize]) -> Option<usize> {
    for &v in ring.iter().filter(|&&v| g.nodes[v].station.is_some()) {
        for &e in &adj[v] {
            let w = other(g, e, v);
            if ring.contains(&w) || adj[w].len() != 2 {
                continue;
            }
            let u = other(g, *adj[w].iter().find(|&&f| f != e)?, w);
            if ring.contains(&u) || adj[u].len() != 2 {
                continue;
            }
            if adj[u].iter().any(|&h| {
                let t = other(g, h, u);
                ring.contains(&t) && g.nodes[t].station.is_none()
            }) {
                return Some(w);
            }
        }
    }
    None
}

#[derive(Default)]
pub(super) struct RingFit<'a> {
    pub(super) nested: bool,
    pub(super) crossing: Option<&'a [usize]>,
    pub(super) detour: Option<usize>,
    pub(super) rectangle: bool,
}

impl<'a> RingFit<'a> {
    pub(super) fn new(g: &Graph, adj: &[Vec<usize>], rings: &[Vec<usize>], crossing: Option<&'a [usize]>) -> Self {
        let mut fit = Self { nested: nested(g, rings), crossing, ..Self::default() };
        if let [ring] = rings {
            // A four-arm fork may require a right angle on the ring
            // itself, leaving neither a straight nor a 45-degree turn.
            if multiple_spurs(g, adj, ring) {
                fit.rectangle = corner_modes(g, adj, ring).contains(&[false, false]);
            } else if ring.iter().any(|&v| g.nodes[v].station.is_none()) {
                fit.detour = returning_link(g, adj, ring);
            }
        }
        fit
    }

    pub(super) fn frame(&self, centre: Option<Point>, index: usize) -> RingFrame<'a> {
        let mut frame = RingFrame::single();
        frame.centre = centre;
        if self.crossing.is_some() {
            // Leave a wide north side for the two through crossings.
            frame.aspect = Some(1.25);
            if index > 0 {
                frame.crossing = self.crossing;
            }
        } else if self.nested {
            frame.aspect = Some(0.9);
            if index == 0 {
                frame.factor = 0.9;
            }
        } else if self.rectangle {
            frame.aspect = Some(1.);
            frame.rectangle = true;
        } else if self.detour.is_some() {
            frame.aspect = Some(1.5);
        }
        frame
    }
}

pub(super) struct RingFrame<'a> {
    centre: Option<Point>,
    aspect: Option<f64>,
    factor: f64,
    crossing: Option<&'a [usize]>,
    rectangle: bool,
}
impl RingFrame<'_> {
    pub(super) fn single() -> Self {
        Self { centre: None, aspect: None, factor: 1., crossing: None, rectangle: false }
    }
}

// Trace the second octagon through the two already placed crossings.
// Its vertical sides run straight through the first ring's diagonals.
// Each arc gets its own pitch so the two shared vertices never move.
pub(super) fn fit_cross(
    g: &Graph,
    adj: &[Vec<usize>],
    belt: &[usize],
    outer: &[usize],
    targets: &mut [Point],
    scale: f64,
    pins: &mut [Option<u8>],
) -> bool {
    if !belt.iter().all(|&v| adj[v].iter().any(|&e| pins[e].is_some())) {
        return false;
    }
    let cell = |v: usize| targets[v].map(|x| (scale * x).round() as i32);
    let mut r = outer.to_vec();
    let Some(first) = r.iter().enumerate().filter(|(_, v)| belt.contains(v)).max_by_key(|(_, v)| cell(**v)[0]).map(|(i, _)| i)
    else {
        return false;
    };
    r.rotate_left(first);
    let Some(j) = (1..r.len()).find(|&i| belt.contains(&r[i])) else { return false };
    let [right, y] = cell(r[0]);
    let [left, z] = cell(r[j]);
    // Cut a third of the width off each corner, leaving one third
    // for the horizontal. Extend the top beyond both crossings.
    let trim = (f64::from(right - left) / 3.).round() as i32;
    let bottom = belt.iter().map(|&v| cell(v)[1]).max().unwrap() - (0.75 * scale).round() as i32;
    let top = z - trim - trim / 2;
    if trim < 2 || right - left <= 2 * trim || top + trim >= y.min(z) || bottom - trim <= y.max(z) {
        return false;
    }
    let vertices = [
        [right, y],
        [right, bottom - trim],
        [right - trim, bottom],
        [left + trim, bottom],
        [left, bottom - trim],
        [left, z],
        [left, top + trim],
        [left + trim, top],
        [right - trim, top],
        [right, top + trim],
        [right, y],
    ];
    let mut chosen = Vec::new();
    for (arc, count) in [(&vertices[..6], j), (&vertices[5..], r.len() - j)] {
        let mut cells = Vec::new();
        let mut dist = Vec::new();
        let mut len = 0.;
        for &[mut p, q] in arc.array_windows() {
            let step = delta(p, q).map(i32::signum);
            let dir = direction(p, q);
            while p != q {
                cells.push((p, dir));
                dist.push(len);
                len += if dir % 2 == 1 { SQRT_2 } else { 1. };
                p = [p[0] + step[0], p[1] + step[1]];
            }
        }
        if cells.len() < count {
            return false;
        }
        let mut next = 0;
        let mut target = 0.;
        for i in 0..count {
            let right = dist.partition_point(|&x| x < target);
            let left = right.saturating_sub(1);
            let ix = if right == cells.len() || target - dist[left] < dist[right] - target { left } else { right };
            let ix = ix.clamp(next, cells.len() - count + i);
            next = ix + 1;
            chosen.push(cells[ix]);
            target += len / count as f64;
        }
    }
    // Reject a chord across two corners, or a turn at either crossing.
    for i in 0..r.len() {
        let k = (i + 1) % r.len();
        let path = Path::new(chosen[i].0, chosen[k].0, 0, chosen[i].1 % 2 == 1);
        if path.dirs[0] != chosen[i].1 || ((k == 0 || k == j) && gap(path.dirs[1], chosen[k].1) != 4) {
            return false;
        }
    }
    let mut shifts = vec![[0.; 2]; g.nodes.len()];
    for (i, &v) in r.iter().enumerate() {
        let k = (i + 1) % r.len();
        let w = r[k];
        let e = adj[v].iter().copied().find(|&e| other(g, e, v) == w).unwrap();
        let path = Path::new(chosen[i].0, chosen[k].0, 0, chosen[i].1 % 2 == 1);
        pins[e] = Some(path.dirs[usize::from(g.edges[e].ends[0] != v)]);
        shifts[v] = std::array::from_fn(|k| f64::from(chosen[i].0[k]) / scale - targets[v][k]);
    }
    for _ in 0..24 {
        for (v, es) in adj.iter().enumerate() {
            if !es.is_empty() && !es.iter().any(|&e| pins[e].is_some()) {
                shifts[v] = std::array::from_fn(|k| {
                    es.iter().map(|&e| shifts[other(g, e, v)][k]).sum::<f64>() / (es.len() as f64 + 0.12)
                });
            }
        }
    }
    for (p, d) in targets.iter_mut().zip(shifts) {
        for k in 0..2 {
            p[k] += d[k];
        }
    }
    true
}
