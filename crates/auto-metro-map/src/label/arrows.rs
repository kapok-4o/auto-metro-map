use super::{dot, normal, offset, sub, unit, Obstacles, Rect, Stroke, EAST, MARKER, PAD};
use crate::{
    continuation::{Request, HEAD_HALF_WIDTH, HEAD_LENGTH, SHAFT_RADIUS, TEXT_SCALE},
    graph::Graph,
    math,
    model::{Continuation, Network, Point},
    route::Routed,
    text::text_width,
};
use std::f64::consts::FRAC_1_SQRT_2 as D;

fn text_half(text: &str, size: f64) -> Point {
    let size = size * TEXT_SCALE;
    [text_width(text, size) * 0.5 + size * 0.14, size * 0.65]
}

pub(crate) fn boxes(sign: &Continuation, size: f64) -> Option<[Rect; 3]> {
    let [a, b] = sign.shaft;
    let [x, y] = sub(b, a);
    let axis = unit([x, y])?;
    let length = math::hypot(x, y);
    let half = text_half(&sign.text, size);
    if !sign.at.into_iter().chain(half).all(f64::is_finite) {
        return None;
    }
    Some([
        Rect { center: offset(a, axis, length / 2., 0.), axis, half: [length / 2. + SHAFT_RADIUS, SHAFT_RADIUS] },
        Rect { center: offset(b, axis, -HEAD_LENGTH / 2., 0.), axis, half: [HEAD_LENGTH / 2., HEAD_HALF_WIDTH] },
        Rect { center: sign.at, axis: EAST, half },
    ])
}

fn preferred(request: &Request, graph: &Graph, routed: &Routed) -> Point {
    let n = request.node;
    let mut arms = graph.edges.iter().zip(&routed.paths).filter(|(e, _)| e.ends.contains(&n) && e.lines.contains(&request.line));
    if let Some((edge, path)) = arms.next() {
        if arms.next().is_none() {
            let near = if edge.ends[0] == n { path.get(1) } else { path.iter().rev().nth(1) };
            if let Some(outward) = near.and_then(|&p| unit(sub(routed.at[n], p))) {
                return outward;
            }
        }
    }
    unit(request.dir).unwrap_or(EAST)
}

fn sign(
    request: &Request,
    station: &str,
    at: Point,
    preferred: Point,
    scene: &Obstacles,
    walks: &[Stroke],
    size: f64,
) -> Option<Continuation> {
    let half = text_half(&request.text, size);
    if !half.into_iter().all(f64::is_finite) {
        return None;
    }
    let mut dirs = [[1., 0.], [D, D], [0., 1.], [-D, D], [-1., 0.], [-D, -D], [0., -1.], [D, -D]];
    dirs.sort_by(|&a, &b| dot(b, preferred).total_cmp(&dot(a, preferred)));
    let clear = |rect: Rect| {
        !scene.reserved.iter().any(|&r| r.overlaps(rect))
            && !scene.tracks.iter().chain(walks).any(|s| rect.hits(s, rect.center))
            && !scene.markers.iter().any(|&(i, p)| {
                let radius = if i == request.node { MARKER } else { MARKER + 0.06 };
                rect.distance2(p) <= math::square(radius + PAD)
            })
    };
    for (start, end) in [(0.33, 0.93), (0.41, 0.98), (0.48, 1.17), (0.56, 1.48)] {
        for dir in dirs.into_iter().filter(|&dir| dot(dir, preferred) >= -1e-7) {
            let shaft = [offset(at, dir, start, 0.), offset(at, dir, end, 0.)];
            let nearby = scene.markers.iter().filter(|&&(i, _)| i != request.node).map(|&(_, p)| p);
            if !crate::continuation::owns_tail(at, shaft[0], nearby) {
                continue;
            }
            let mut sign = Continuation {
                station: station.into(),
                line: request.line,
                toward: request.toward.clone(),
                text: request.text.clone(),
                shaft,
                at: shaft[1],
            };
            let [stem, head, text] = boxes(&sign, size)?;
            if !clear(stem) || !clear(head) {
                continue;
            }
            for side in [dir, normal(dir), normal(dir).map(|x| -x)] {
                for gap in [0.21, 0.37, 0.63] {
                    let center = offset(shaft[1], side, text.extent(side) + gap, 0.);
                    let rect = Rect { center, ..text };
                    if !rect.overlaps(head) && !rect.overlaps(stem) && clear(rect) {
                        sign.at = center;
                        return Some(sign);
                    }
                }
            }
        }
    }
    None
}

pub(super) fn place(
    requests: &[Request],
    network: &Network,
    graph: &Graph,
    routed: &Routed,
    scene: &mut Obstacles,
    size: f64,
    mut missed: impl FnMut(usize),
) -> Vec<Continuation> {
    if requests.is_empty() {
        return Vec::new();
    }
    let walks: Vec<_> = graph
        .links
        .iter()
        .filter_map(|ends| {
            let [a, b] = ends.map(|n| routed.at[n]);
            Some(Stroke { a, b, normal: normal(unit(sub(b, a))?), radius: 0.15, ends: ends.map(Some) })
        })
        .collect();
    let mut signs = Vec::new();
    for request in requests {
        let n = request.node;
        let Some(station) = graph.nodes[n].station.and_then(|s| network.stations.get(s)) else { continue };
        if let Some(sign) = sign(request, &station.id, routed.at[n], preferred(request, graph, routed), scene, &walks, size) {
            scene.reserved.extend(boxes(&sign, size).into_iter().flatten());
            signs.push(sign);
        } else {
            missed(n);
        }
    }
    signs
}
