use super::*;
use route::printed;

#[derive(Clone, Copy)]
pub(super) struct Badge {
    pub site: Site,
    pub center: Point,
    pub rect: Rect,
    line: usize,
    foot: Point,
    axis: Point,
    aligned: bool,
}

struct Candidate {
    badge: Badge,
    coverage: Coverage,
}

pub(super) struct Sheet<'a> {
    pub drawing: &'a Drawing<'a>,
    pub frame: Rect,
    pub width: f64,
    pub placed: &'a [Badge],
}

impl Sheet<'_> {
    // Work with the same rounded top left and dimensions as the SVG rect.
    // Filter once per straight so a dense map does not cost a full scan
    // for each side, shift and gap.
    fn candidates(&self, route: &Route, line: usize, dims: Point, border: f64) -> Vec<Candidate> {
        let mut out = Vec::new();
        let w = self.width;
        let pad = (0.15 * w).max(0.035);
        let shape = Rect::centered([0.; 2], dims);
        for (edge, e) in route.edges.iter().enumerate() {
            for p in &e.pieces {
                if p.sag != 0. {
                    continue;
                }
                let axis = direction(p.a, p.b);
                let normal = right(axis);
                let margin = shape.reach(axis) + border + 0.35 * w;
                if p.len < 2. * margin {
                    continue;
                }
                let region = Rect::between(p.a, p.b).grow(dims[0] + dims[1] + 5. * w);
                let blocked: Vec<_> = self.drawing.occupied.iter().filter(|b| b.overlaps(region)).collect();
                let names: Vec<_> = self.drawing.names.iter().filter(|n| n.bounds.overlaps(region)).collect();
                let rails: Vec<_> = self.drawing.rails.iter().filter(|r| r.bounds().overlaps(region)).collect();
                let rank = |id| e.members.iter().position(|&i| i == id);
                let mut aligned = Vec::new();
                for b in self.placed {
                    if dot(b.axis, axis).abs() < 0.99999 || point_distance(b.foot, p.a, p.b) >= 9. * w {
                        continue;
                    }
                    let mut d = dot(delta(b.foot, p.a), axis);
                    let mut side = 0.;
                    if let Some(rank_b) = rank(b.line).filter(|_| point_distance(b.foot, p.a, p.b) < 0.02) {
                        // One painted strand can carry multiple IDs. Make a
                        // short row along it in the order of its services.
                        let step = b.rect.reach(axis) + shape.reach(axis) + border + 0.45 * w;
                        d += if rank_b < rank(line).unwrap() { step } else { -step };
                        side = dot(delta(b.center, b.foot), normal).signum();
                    }
                    aligned.push((d, side));
                }
                // Include the midpoint and coordinates already selected for
                // parallel lanes, even when their path directions differ.
                let steps = ((p.len - 2. * margin) / (1.5 * w)).ceil().clamp(1., 128.) as usize;
                let grid = (0..=2 * steps).map(|i| margin + (p.len - 2. * margin) * i as f64 / (2 * steps) as f64);
                'position: for (d, side) in aligned.iter().copied().chain(grid.map(|d| (d, 0.))) {
                    if d < margin || d > p.len - margin {
                        continue;
                    }
                    let foot = along(p.a, axis, d);
                    // A collinear station may have no vertex in the SVG path.
                    // Keep the entire longitudinal projection between stops.
                    let under = Rect::between(along(foot, axis, -margin), along(foot, axis, margin)).grow(0.08 * w);
                    if blocked.iter().any(|r| r.overlaps(under)) {
                        continue;
                    }
                    for gap in [0.65, 0.94, 0.45] {
                        let reach = shape.reach(normal) + border + (0.5 + gap) * w;
                        for sign in [1., -1.] {
                            if side * sign < 0. {
                                continue;
                            }
                            let center = along(foot, normal, sign * reach);
                            let min = Rect::centered(center, dims).min.map(printed);
                            let rect = Rect::between(min, along(min, dims.map(printed), 1.)).grow(border);
                            let safe = rect.grow(pad);
                            if self.frame.nearest(safe.min) != safe.min
                                || self.frame.nearest(safe.max) != safe.max
                                || blocked.iter().any(|r| r.overlaps(safe))
                                || names.iter().any(|n| n.hits(safe))
                            {
                                continue;
                            }
                            let gap = dot(delta(rect.center(), p.a), normal).abs() - rect.reach(normal) - w / 2.;
                            if !(0.4 * w..=w).contains(&gap) {
                                continue;
                            }
                            let own = rect.grow(0.4 * w);
                            let other = rect.grow(1.5 * w);
                            if rails.iter().any(|r| {
                                let shared = e.members.contains(&r.line) && r.a == p.a && r.b == p.b;
                                r.hits(if r.line == line || shared {
                                    own
                                } else if r.line == usize::MAX {
                                    safe
                                } else {
                                    other
                                })
                            }) {
                                continue;
                            }
                            let offset = dot(delta(rect.center(), p.a), axis);
                            let site = Site { edge, offset: p.start + offset };
                            let badge = Badge {
                                site,
                                center,
                                rect,
                                line,
                                foot: along(p.a, axis, offset),
                                axis,
                                aligned: aligned.iter().any(|&(x, s)| (x - offset).abs() < 0.02 && s * sign >= 0.),
                            };
                            out.push(Candidate { badge, coverage: route.coverage(&[site]) });
                            continue 'position;
                        }
                    }
                }
            }
        }
        out
    }
}

fn score(route: &Route, c: &Coverage, targets: &[Site], w: f64, aligned: bool) -> [f64; 5] {
    let (unserved, worst, area) = route.loss(c);
    let worst = worst / w;
    let focus = targets.iter().map(|&s| (route.nearest(c, s) / w - 30.).clamp(0., 90.)).sum::<f64>();
    [unserved, (worst - LIMIT).max(0.), focus, if aligned { 0. } else { 1. }, worst + area / (route.length().max(w) * w)]
}

// Insert one sign at a time. Re-optimise each location with the others
// held fixed so a pair can move to thirds instead of splitting one half
// twice. Only add another sign if the current set still misses the limit.
pub(super) fn choose(route: &Route, line: usize, sheet: &Sheet, dims: Point, border: f64, targets: &[Site]) -> Vec<Badge> {
    let w = sheet.width;
    let candidates = sheet.candidates(route, line, dims, border);
    let mut selected: Vec<Badge> = Vec::new();
    let coverage = |badges: &[Badge]| route.coverage(&badges.iter().map(|b| b.site).collect::<Vec<_>>());
    let mut trial = route.coverage(&[]);
    let mut improve = |fixed: &[Badge], current: Option<Badge>| {
        let base = coverage(fixed);
        let mut best = score(route, &base, targets, w, false);
        let mut pick = None;
        for slot in &candidates {
            let b = slot.badge;
            if fixed.iter().any(|a| a.rect.grow(0.3 * w).overlaps(b.rect)) {
                continue;
            }
            trial.combine(&base, &slot.coverage);
            let value = score(route, &trial, targets, w, b.aligned);
            if value < best {
                best = value;
                pick = Some(b);
            }
        }
        pick.or(current)
    };
    for _ in 0..3 {
        let Some(next) = improve(&selected, None) else { break };
        selected.push(next);
        if selected.len() > 1 {
            for _ in 0..8 {
                let mut changed = false;
                for _ in 0..selected.len() {
                    let old = selected.remove(0);
                    let new = improve(&selected, Some(old)).unwrap();
                    changed |= old.center != new.center;
                    selected.push(new);
                }
                if !changed {
                    break;
                }
            }
        }
        if route.worst(&coverage(&selected)) <= LIMIT * w {
            break;
        }
    }
    selected
}
