//! Place junctions on a lattice, then interpolate the stops between them.
//! Ring stops can move by fractions of a cell to equalize arc lengths.
//! Their incident segments keep the bearings chosen on the lattice.
//!
//! A shortest octilinear path consists of an axial and a diagonal run, in
//! either order. Keeping both choices local to a move lets a junction change
//! its outgoing directions even when its neighbours stay put.

use crate::{
    graph::Graph,
    model::{Error, Options, Point},
};
use std::f64::consts::SQRT_2;

const PIVOT_HOPS: usize = 8;

mod grid;
mod mesh;
mod rings;
mod search;
mod skeleton;
mod spacing;
mod topology;

use grid::*;
use mesh::*;
use rings::*;
pub(crate) use rings::{circuits, select_perimeters};
use search::*;
pub(crate) use skeleton::{trunks, Frame, Plan};
use spacing::*;
pub(crate) use spacing::{final_turns, open_corridor, refine_hops};
use topology::*;

#[derive(Clone, Debug, Default)]
pub struct Routed {
    /// Position of every node, in grid cells.
    pub at: Vec<Point>,
    /// Course of every edge, from `ends[0]` to `ends[1]`.
    pub paths: Vec<Vec<Point>>,
}

/// Keep the geographical rotation system, even when targets coincide.
/// Crossings must already be nodes. A denser lattice can resolve a
/// positioning conflict, but cannot change a nonplanar rotation system.
/// Work on the closest drawing when every start leaves a contact, before
/// accepting the long detours of the topological one.
pub fn lay_out(graph: &Graph, targets: &[Point], options: &Options) -> Result<Routed, Error> {
    search(graph, targets, options, 0, Effort::Persist, Plan::default()).map(|(route, _)| route)
}

pub(crate) fn rotation_order(graph: &Graph, targets: &[Point]) -> Result<Vec<Vec<usize>>, Error> {
    rotation(graph, targets)
}

pub(crate) fn guided(graph: &Graph, targets: &[Point], options: &Options, plan: Plan) -> Result<(Routed, Frame), Error> {
    search(graph, targets, options, 0, Effort::Start, plan)
}

/// One of several competing starts. Leave a stubborn network to the others,
/// which often find a straighter drawing than a repaired one.
pub(crate) fn trial(graph: &Graph, targets: &[Point], options: &Options, seed: u64) -> Result<Routed, Error> {
    search(graph, targets, options, seed, Effort::Start, Plan::default()).map(|(route, _)| route)
}

// Several projected candidates compete, so use a bounded lattice search.
pub(crate) fn for_paper(graph: &Graph, targets: &[Point], options: &Options) -> Result<Routed, Error> {
    search(graph, targets, options, 0, Effort::Paper, Plan::default()).map(|(route, _)| route)
}

#[derive(Clone, Copy, PartialEq)]
enum Effort {
    Paper,
    Start,
    Persist,
}

fn search(
    graph: &Graph,
    targets: &[Point],
    options: &Options,
    seed: u64,
    effort: Effort,
    plan: Plan,
) -> Result<(Routed, Frame), Error> {
    let paper = effort == Effort::Paper;
    let rotation = rotation(graph, targets)?;
    let mut rings = Vec::new();
    for mut ring in circuits(graph) {
        // A short standalone circuit can lose entire corners when its
        // stops are rounded independently on the coarse lattice.
        let short_loop = ring.len() == graph.nodes.len() && ring.len() < 2 * 8;
        if !short_loop && ring.iter().all(|&v| rotation[v].len() == 2) {
            continue;
        }
        let n = ring.len();
        let area: f64 = (0..n)
            .map(|i| {
                let [x, y] = graph.nodes[ring[i]].at;
                let [a, b] = graph.nodes[ring[(i + 1) % n]].at;
                x * b - a * y
            })
            .sum();
        if area < 0. {
            ring.reverse();
        }
        if let Some(first) = ring.iter().position(|&v| graph.nodes[v].station.is_some()) {
            ring.rotate_left(first);
            rings.push(ring);
        }
    }
    // Reserve shared ports only once. A crossing outer ring can
    // subsequently use the two straight vertical approaches.
    let mut reserved = vec![false; graph.nodes.len()];
    let intersecting = rings.iter().flatten().any(|&v| std::mem::replace(&mut reserved[v], true));
    let stops = |r: &[usize]| r.iter().filter(|&&v| graph.nodes[v].station.is_some()).count();
    rings.sort_by_key(|r| std::cmp::Reverse(stops(r)));
    // The short-loop plan needs a free bend in each interval.
    // Preserve the trunk perimeter when a separate return also exists.
    if rings.iter().any(|r| stops(r) >= 8) {
        rings.retain(|r| stops(r) >= 8);
    }
    let start = 0x94d0_49bb_1331_11eb ^ seed;
    let mut rng = Random(start);
    // On crossing-dense networks with walks, use an independent move
    // order for the unpinned grid and its trunk-guided alternatives.
    if rings.is_empty()
        && options.target_aspect_ratio.is_none()
        && !graph.links.is_empty()
        && graph.nodes.iter().filter(|n| n.station.is_none()).count() * 16 > graph.nodes.len()
    {
        rng = Random(start ^ 5);
    }
    if !rings.is_empty() {
        let mut regular = None;
        let shared = intersecting && shared_circuit(graph, &rotation, &rings[0]);
        let mut inner = false;
        let mut crossing = None;
        if intersecting {
            if !shared {
                let longest = stops(&rings[0]);
                let candidates = (rings.len() == 3).then(|| rings.clone());
                select_perimeters(graph, &mut rings);
                inner = stops(&rings[0]) < longest;
                if let Some(all) = candidates.filter(|_| nested(graph, &rings)) {
                    crossing = all.into_iter().find(|r| !rings.contains(r) && crosses_twice(graph, &rings, r));
                }
            }
            if crossing.is_none() {
                rings.truncate(1);
            }
        }
        let fit = RingFit::new(graph, &rotation, &rings, crossing.as_deref());
        let crowded = rings.iter().any(|ring| corner_modes(graph, &rotation, ring).iter().filter(|m| !m[0]).count() >= 2);
        let spurs = !intersecting && !crowded && rings.iter().any(|ring| multiple_spurs(graph, &rotation, ring));
        // The outside circuit needs room to pass a pinned inner ring.
        // Conversely, a tight frame keeps the approaches to shared
        // track short. Retry a crowded perimeter before rescaling it.
        let scales: &[f64] = if fit.rectangle {
            &[1.5, 2., 2.5]
        } else if fit.detour.is_some() {
            &[1.25, 1.5, 2.]
        } else if fit.nested && crossing.is_none() {
            &[2., 1.75, 2.5, 3.]
        } else if inner {
            &[4., 3.5]
        } else if shared {
            &[1.75, 2.]
        } else if spurs {
            &[1.625; 6]
        } else if crowded {
            &[2.5, 2.5, 3., 2., 1.75, 1.5]
        } else {
            &[2.5, 2., 1.5, 1.75, 3., 2.75]
        };
        // When crossings occupy much of the perimeter, reserve a
        // straight pair of ports during the initial conflict search.
        // Keep the move sequences independent of the number of retries.
        let four = rings.len() == 1 && rings[0].len() == 4;
        let align_first = !intersecting
            && !crowded
            && rings.iter().any(|r| r.iter().filter(|&&v| graph.nodes[v].station.is_none()).count() * 5 >= r.len());
        let order = if fit.rectangle || fit.detour.is_some() {
            6
        } else if inner {
            7
        } else if intersecting && !crowded {
            1
        } else if align_first {
            3
        } else if spurs {
            20
        } else if crowded {
            313
        } else {
            6
        };
        rng = Random(start ^ order);
        let attempts = if paper || intersecting { 2 } else { scales.len() };
        // Exhaust the pinned perimeter with a second move order before
        // falling back to an unconstrained lattice. Keep an existing fit.
        let retry = !paper && options.target_aspect_ratio.is_none() && !intersecting && seed == 0;
        for n in 0..if retry { 2 * attempts } else { attempts } {
            if n == attempts {
                if regular.is_some() {
                    break;
                }
                rng = Random(start ^ order ^ 142);
            }
            let scale = scales[n % attempts];
            let mut mesh = Mesh::fitted(graph, targets, &rotation, &rings, scale, &fit);
            for row in &mut mesh.junctions {
                row.align_first = align_first;
            }
            let frame = mesh.frame(graph, plan);
            let mut drawing = Drawing::new(&mesh, scale);
            if crowded {
                // Trains and walks on a ring with forced corners have
                // fewer free directions. Allow larger uphill moves early.
                drawing.heat *= 1.5;
            }
            if !mesh.pins.iter().any(Option::is_some) {
                continue;
            }
            if drawing.solve(&mut rng) {
                let mut original = drawing.expand(graph);
                drawing.refine(graph);
                drawing.straighten_crossings(graph);
                let mut r = drawing.expand(graph);
                // Alternating corners give four identical intervals already.
                if four {
                    return Ok((r, frame));
                }
                // A legal edit can consume the free space needed for
                // exact arc lengths. Try the original lattice as well.
                for symmetric in [true, false] {
                    if !symmetric && rings.iter().any(|ring| stops(ring) < 8) {
                        break;
                    }
                    // If the corners have to move and the original has
                    // no crossing repairs, keep its approaches first.
                    let mut layouts = [&mut r, &mut original];
                    if !symmetric && !drawing.corrected {
                        layouts.reverse();
                    }
                    for layout in layouts {
                        if [true, false].into_iter().any(|keep| equalize(graph, &rotation, &rings, layout, keep, symmetric)) {
                            return Ok((repair_folds(graph, layout, true, false).unwrap_or_else(|| layout.clone()), frame));
                        }
                    }
                }
                regular.get_or_insert((r, frame));
            }
        }
        if let Some(r) = regular {
            return Ok(r);
        }
    }
    let mut mesh = Mesh::new(graph, targets, &rotation, &[], 1.);
    let frame = mesh.frame(graph, plan);
    let scales = [1., 2., 1.5, 3., 4.];
    let scales = &scales[..if paper { 3 } else { 5 }];
    // A network with many interchanges can finish every start with one or
    // two contacts left. Another start has the same odds, so carry on from
    // the closest drawing.
    let retries = if effort == Effort::Persist { 12 } else { 0 };
    let mut closest: Option<(i64, Drawing)> = None;
    for round in 0..scales.len() + retries {
        let scale = scales.get(round).copied();
        // Start the finer lattice independently of the number of
        // failed attempts to fix a perimeter on the coarse lattice.
        if scale == Some(2.) && !rings.is_empty() && !intersecting {
            rng = Random(start ^ 4);
        }
        let (mut drawing, solved) = match (scale, &closest) {
            (Some(scale), _) => {
                let mut drawing = Drawing::new(&mesh, scale);
                let solved = drawing.solve(&mut rng);
                (drawing, solved)
            }
            (None, Some((_, best))) => {
                let mut drawing = best.clone();
                let solved = drawing.resume(&mut rng);
                (drawing, solved)
            }
            (None, None) => break,
        };
        if solved {
            drawing.refine(graph);
            // A local repair can restore the right ports at the cost
            // of a large rotation elsewhere. On the coarse lattice try
            // a few different orders and spacings. Keep the initial bend
            // budget fixed, so a cheap detour cannot rule out a much
            // better bearing on the next attempt.
            if drawing.corrected && scale == Some(1.) && rings.is_empty() {
                let (budget, mut error) = drawing.measures(graph);
                for (resolution, order) in [(1.5, 0), (1., 3), (1., 43), (2., 1)] {
                    let mut candidate = Drawing::new(&mesh, resolution);
                    if candidate.solve(&mut Random(start ^ order)) {
                        candidate.refine(graph);
                        let score = candidate.measures(graph);
                        if score.0 <= budget && score.1 + 1e-6 < error {
                            drawing = candidate;
                            error = score.1;
                        }
                    }
                }
            }
            if graph.local_refinements() && !paper && rings.is_empty() {
                drawing.try_junctions_first(graph, start);
                drawing.place_bends(graph);
            }
            let mut routed = drawing.expand(graph);
            drawing.pivot_tail(graph, &mut routed);
            // Leave room for names on both sides of a busy junction.
            // An integral multiplier preserves the lattice and relative
            // spacing. Leave linked stops at their searched distances:
            // the spacing stage can make room locally for their names.
            if drawing.stage == Stage::Detail
                && graph.links.is_empty()
                && rotation.iter().any(|es| es.len() >= 3)
                && options.text_size.is_finite()
            {
                // With all eight rays occupied, there is no free
                // direction for a label leader at the junction.
                let room = if rotation.iter().any(|es| es.len() == 8) { 16. } else { 8. };
                let factor = (room * options.text_size / drawing.scale).ceil().clamp(1., 4.);
                for p in routed.at.iter_mut().chain(routed.paths.iter_mut().flatten()) {
                    *p = p.map(|x| x * factor);
                }
            }
            // A short contracted chain may put a marker inside an
            // adjacent bundle. Give the spacing solver a clear starting
            // drawing without changing any bearings or relative lengths.
            let mut factor = 1.;
            for (e, path) in graph.edges.iter().zip(&routed.paths) {
                let length = path.windows(2).map(|w| crate::shape::distance(w[0], w[1])).sum::<f64>();
                if length < 0.4
                    && e.ends.iter().any(|&v| graph.nodes[v].station.is_some())
                    && e.ends.iter().any(|&v| rotation[v].len() >= 3)
                {
                    factor = f64::max(factor, (0.5 / length).ceil());
                }
            }
            if factor > 1. {
                for p in routed.at.iter_mut().chain(routed.paths.iter_mut().flatten()) {
                    *p = p.map(|x| x * factor);
                }
            }
            return Ok((routed, frame));
        }
        let left = drawing.conflicts().0;
        if closest.as_ref().is_none_or(|&(fewest, _)| left <= fewest) {
            closest = Some((left, drawing));
        }
    }
    if paper {
        return Err(Error::NoLayout);
    }
    Ok((unfold(graph, &rotation), Frame::default()))
}

// Spacing can shorten a diagonal that was several cells long on
// the original lattice. Reconstruct the crossing positions from the
// winning tracks, since they have no station markers in the map.
pub(crate) fn open_folds(g: &Graph, map: &crate::Map, fix_rings: bool) -> Option<Routed> {
    repair_folds(g, &from_map(g, map)?, false, fix_rings)
}

pub(crate) fn short_crossing_folds(g: &Graph, map: &crate::Map) -> Vec<(usize, usize)> {
    spacing::folds(g, |i| &map.tracks[i].points)
}

pub(crate) fn from_map(g: &Graph, map: &crate::Map) -> Option<Routed> {
    let mut at = vec![[0.; 2]; g.nodes.len()];
    for (point, station) in at.iter_mut().zip(&map.stations) {
        *point = station.at;
    }
    let mut paths = Vec::new();
    for (edge, track) in g.edges.iter().zip(&map.tracks) {
        at[edge.ends[0]] = *track.points.first()?;
        at[edge.ends[1]] = *track.points.last()?;
        paths.push(track.points.clone());
    }
    Some(Routed { at, paths })
}

#[cfg(test)]
mod tests;
