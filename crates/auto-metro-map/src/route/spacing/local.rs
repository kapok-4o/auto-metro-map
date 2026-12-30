//! Try directions on physical hops before accepting a contracted line.
//! Positions are solved together so two ends of a cycle still meet.
use super::*;
use crate::{shape::distance, Candidate};

const UNIT: f64 = std::f64::consts::FRAC_1_SQRT_2;
const RAYS: [Point; 8] = [[1., 0.], [UNIT, UNIT], [0., 1.], [-UNIT, UNIT], [-1., 0.], [-UNIT, -UNIT], [0., -1.], [UNIT, -UNIT]];

fn ray(g: &Graph, dirs: &[u8], v: usize, e: usize) -> u8 {
    if g.edges[e].ends[0] == v {
        dirs[e]
    } else {
        (dirs[e] + 4) % 8
    }
}

fn draw(g: &Graph, adj: &[Vec<usize>], start: &[Point], dirs: &[u8]) -> Option<Routed> {
    let mut at = start.to_vec();
    let mut seen = vec![false; at.len()];
    let mut stack = Vec::new();
    for root in 0..at.len() {
        if seen[root] {
            continue;
        }
        stack.push(root);
        seen[root] = true;
        while let Some(v) = stack.pop() {
            let row = &adj[v];
            let mut turn = 0;
            for (i, &e) in row.iter().enumerate() {
                let d = ray(g, dirs, v, e);
                let prev = ray(g, dirs, v, row[(i + row.len() - 1) % row.len()]);
                if row.len() > 1 && d == prev {
                    return None;
                }
                turn += (8 + d - prev) % 8;
                let w = other(g, e, v);
                if !std::mem::replace(&mut seen[w], true) {
                    at[w] = std::array::from_fn(|k| at[v][k] + 1.4 * RAYS[d as usize][k]);
                    stack.push(w);
                }
            }
            if turn > 8 {
                return None;
            }
        }
    }
    let equations: Vec<_> = g
        .edges
        .iter()
        .zip(dirs)
        .map(|(edge, &d)| {
            let [a, b] = edge.ends;
            let [x, y] = RAYS[d as usize];
            Equation { terms: vec![(a, [y, -x]), (b, [-y, x])], rhs: 0. }
        })
        .collect();
    if !project(&equations, &mut at) {
        return None;
    }
    let edges: Vec<_> = g.edges.iter().map(|e| e.ends.to_vec()).collect();
    for (e, &d) in g.edges.iter().zip(dirs) {
        let [a, b] = e.ends.map(|v| at[v]);
        if distance(a, b) < 0.501 || bearing(a, b) != d {
            return None;
        }
    }
    if !clear(&at, &edges, adj) {
        return None;
    }
    let paths = g.edges.iter().map(|e| e.ends.map(|v| at[v]).to_vec()).collect();
    Some(Routed { at, paths })
}

fn errors(g: &Graph, at: &[Point]) -> (f64, f64) {
    let mut sum = 0.;
    let mut worst = 0_f64;
    for e in &g.edges {
        let [a, b] = e.ends;
        let delta = angle(at[a], at[b]) - angle(g.nodes[a].at, g.nodes[b].at);
        let error = delta.abs().to_degrees();
        let error = error.min(360. - error);
        sum += error * error;
        worst = worst.max(error);
    }
    (sum, worst)
}

pub(crate) fn refine_hops(g: &Graph, best: &mut Candidate, fit: impl Fn(&Routed) -> Candidate) {
    if g.nodes.len() > 16
        || best.report.hard_violations != 0
        || g.nodes.iter().any(|n| n.station.is_none())
        || !g.station_groups.is_empty()
        || !circuits(g).is_empty()
    {
        return;
    }
    let at: Vec<_> = best.map.stations.iter().map(|s| s.at).collect();
    let Ok(adj) = rotation(g, &at) else { return };
    // Once the original bearings have been recovered, straightening a
    // fork again can put the terminal back on the wrong side.
    if let Some(improved) = bearings(g, best, &at, &adj, &fit) {
        *best = improved;
    } else {
        junctions(g, best, &at, &adj, fit);
    }
}

fn bearings(
    g: &Graph,
    best: &Candidate,
    at: &[Point],
    adj: &[Vec<usize>],
    fit: impl Fn(&Routed) -> Candidate,
) -> Option<Candidate> {
    if best.report.bends_at_interchanges > 1
        // A shared bend is part of the lane ordering of both services.
        || best.map.tracks.iter().any(|t| t.lines.len() > 1 && t.points.len() > 2)
        || best.report.short_bends != 0
        || best.report.kinks != 0
    {
        return None;
    }
    let (sum, worst) = errors(g, at);
    if worst <= 22.5 {
        return None;
    }
    let dirs: Vec<_> = g
        .edges
        .iter()
        .map(|e| {
            let [a, b] = e.ends.map(|v| g.nodes[v].at);
            bearing(a, b)
        })
        .collect();
    // A single ray change can separate two tracks which rounded to
    // the same port, or soften a turn sharper than a right angle.
    let mut closest = sum;
    let mut candidate = None;
    let mut test = |dirs: &[u8]| {
        if let Some(r) = draw(g, adj, at, dirs) {
            let (cost, max) = errors(g, &r.at);
            if cost < closest && max < worst {
                candidate = Some(r);
                closest = cost;
            }
        }
    };
    test(&dirs);
    let mut trial = dirs.clone();
    for (e, &d) in dirs.iter().enumerate() {
        for offset in [1, 7] {
            trial[e] = (d + offset) % 8;
            test(&trial);
        }
        trial[e] = d;
    }
    let r = candidate?;
    let trial = fit(&r);
    let a = &best.report;
    // Charge extra bends only to a noticeable direction correction.
    // On an isolated line the transfer metric cannot see a lost elbow.
    let uniform = g.edges.iter().all(|e| e.lines == g.edges[0].lines);
    let shared = g.edges.iter().any(|e| e.lines.len() > 1);
    let improved_axis = a.direction_error > 22.5 && trial.report.direction_error < a.direction_error * 0.75;
    let lost_turn = worst > 67.5 || uniform && g.edges.len() <= 3;
    let b = &trial.report;
    if b.hard_violations == 0
        && b.labelled == b.stations
        && b.bends_over_90 == 0
        && b.bends <= a.bends + 2
        && b.direction_error <= a.direction_error + 1e-6
        && (b.bends_at_interchanges <= a.bends_at_interchanges
            || !g.links.is_empty()
            || shared
            || (a.bends == 0 && improved_axis))
        && (b.bends <= a.bends
            || a.direction_error > 22.5
            || a.bends_at_interchanges != 0
            || worst > 90.
            || !g.links.is_empty()
            || uniform)
        && b.bends_at_interchanges <= a.bends_at_interchanges + 1
        && b.short_bends <= a.short_bends
        && b.side_switches <= a.side_switches
        && b.spacing_worst <= a.spacing_worst.max(1.5)
        && trial.longest_walk() <= best.longest_walk().max(2.5)
        && (b.score + 0.9 >= a.score || lost_turn && closest < sum * 0.4)
    {
        return Some(trial);
    }
    None
}

// Compare through services, including both ends of a shared trunk.
// Concentrating two 45 degree turns on the same service makes a jog.
fn turns(g: &Graph, adj: &[Vec<usize>], dirs: &[u8], original: &[u8]) -> Option<(usize, usize, usize)> {
    let mut total = 0;
    let mut transfers = 0;
    let mut line_turns = BTreeMap::new();
    for (v, row) in adj.iter().enumerate() {
        let transfer = g.nodes[v].lines.len() > 1 || g.links.iter().any(|link| link.contains(&v));
        for &line in &g.nodes[v].lines {
            let mut legs = row.iter().copied().filter(|&e| g.edges[e].lines.contains(&line));
            let (Some(a), Some(b), None) = (legs.next(), legs.next(), legs.next()) else { continue };
            let turn = 4 - gap(ray(g, dirs, v, a), ray(g, dirs, v, b));
            // Do not move a right angle onto another service.
            if turn > 2 || (transfer && turn == 2 && gap(ray(g, original, v, a), ray(g, original, v, b)) > 2) {
                return None;
            }
            if turn > 0 {
                total += 1;
                if transfer {
                    transfers += usize::from(turn);
                    *line_turns.entry(line).or_insert(0) += usize::from(turn);
                }
            }
        }
    }
    Some((transfers, line_turns.into_values().max().unwrap_or_default(), total))
}

fn junctions(g: &Graph, best: &mut Candidate, at: &[Point], adj: &[Vec<usize>], fit: impl Fn(&Routed) -> Candidate) {
    let a = &best.report;
    if a.bends_at_interchanges == 0 || best.map.tracks.iter().any(|t| t.points.len() != 2) {
        return;
    }
    let dirs: Vec<_> = g.edges.iter().map(|e| bearing(at[e.ends[0]], at[e.ends[1]])).collect();
    let Some(old) = turns(g, adj, &dirs, &dirs) else { return };
    let mut rank = (old, errors(g, at).0);
    let mut candidate = None;
    let mut trial = dirs.clone();
    for (v, row) in adj.iter().enumerate() {
        if g.nodes[v].lines.len() < 2 && !g.links.iter().any(|link| link.contains(&v)) {
            continue;
        }
        // Moving just one ray can be blocked by its neighbour. Move
        // both at once and check the cyclic order on the completed pair.
        for (i, &e) in row.iter().enumerate() {
            for &f in &row[..i] {
                for u in [0, 1, 7, 2, 6] {
                    for w in [0, 1, 7, 2, 6] {
                        trial[e] = (dirs[e] + u) % 8;
                        trial[f] = (dirs[f] + w) % 8;
                        let Some(key) = turns(g, adj, &trial, &dirs) else { continue };
                        if key >= old || key > rank.0 || key.2 > old.2 + 1 {
                            continue;
                        }
                        if let Some(r) = draw(g, adj, at, &trial) {
                            let score = (key, errors(g, &r.at).0);
                            if score < rank {
                                rank = score;
                                candidate = Some(r);
                            }
                        }
                    }
                }
                trial[e] = dirs[e];
                trial[f] = dirs[f];
            }
        }
    }
    let Some(r) = candidate else { return };
    let trial = fit(&r);
    let b = &trial.report;
    if b.hard_violations == 0
        && b.labelled == b.stations
        && b.bends_over_90 == 0
        && b.bends <= a.bends + 1
        && b.bends_at_interchanges <= a.bends_at_interchanges
        && b.short_bends <= a.short_bends
        && b.kinks <= a.kinks
        && b.side_switches <= a.side_switches
        && b.spacing_worst <= a.spacing_worst.max(1.5)
        && b.score + 3. >= a.score
        && trial.longest_walk() <= best.longest_walk().max(2.5)
    {
        *best = trial;
    }
}
