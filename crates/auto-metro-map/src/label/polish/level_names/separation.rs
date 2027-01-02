//! Final clearance between separate signs. Do not change the line
//! spacing within a name, the chosen words, font size or inclination.
use super::*;

impl Site {
    fn shortfall(&self, other: &Self) -> f64 {
        let mut need = 0_f64;
        for (a, b) in [(&self.boxes, &other.boxes), (&self.printed, &other.printed)] {
            for &r in a {
                for &t in b {
                    if r.stacked(t) {
                        let d = dot(sub(r.center, t.center), normal(r.axis)).abs();
                        need = need.max(r.half[1] + t.half[1] + r.half[1].max(t.half[1]) - d);
                    }
                }
            }
        }
        need + 1e-7
    }

    pub(super) fn stacked(&self, other: &Self) -> bool {
        let any = |a: &[Rect], b: &[Rect]| a.iter().any(|r| b.iter().any(|&s| r.stacked(s)));
        any(&self.printed, &other.printed) || any(&self.boxes, &other.boxes)
    }
}

impl Sheet<'_> {
    // A sequence on diagonal track may be too dense for any one
    // label to slide in isolation. Share the shortfall between the
    // ends of a group before trying the opposite side.
    fn column(&self, sites: &[Site], group: &[usize], side: f64, slope: f64, limits: Point) -> Option<Vec<Site>> {
        let top = self.map.stations[group[0]].at[1];
        let bottom = self.map.stations[*group.last()?].at[1];
        let h = sites[group[0]].label.size(self.size);
        let above = side * slope;
        let step = 1.50001 * h;
        let center = (top + bottom) * 0.5 - above * (0.5 * h + 1.05 * self.u);
        let first = center - step * (group.len() - 1) as f64 * 0.5;
        let mut result = Vec::new();
        for (k, &i) in group.iter().enumerate() {
            let [x, y] = self.map.stations[i].at;
            let mut l = sites[i].label.clone();
            l.anchor = if side > 0. { Anchor::Start } else { Anchor::End };
            let cy = first + step * k as f64;
            let gap = ((y - cy) * above - 0.5 * h).max(0.);
            if gap > 2.5 * self.u {
                return None;
            }
            let radius = 1.67 * self.u;
            let shift = (radius * radius - gap * gap).max(0.).sqrt();
            let s = [shift, 1.9 * self.u, 2.34 * self.u].into_iter().find_map(|dx| {
                l.at = [x + side * dx, cy + 0.3 * h];
                self.trial(i, &l, false).filter(|s| {
                    let r = s.printed[0];
                    r.center[0] - r.half[0] >= limits[0]
                        && r.center[0] + r.half[0] <= limits[1]
                        && sites
                            .iter()
                            .enumerate()
                            .all(|(j, b)| group.contains(&j) || (!s.stacked(b) && !s.conflicts(b, 0.501 * self.u)))
                        && result.iter().all(|b| !s.stacked(b) && !s.conflicts(b, 0.501 * self.u))
                })
            })?;
            result.push(s);
        }
        Some(result)
    }

    fn columns(&self, sites: &mut [Site], pairs: &[(usize, usize)], limits: Point) -> bool {
        let mut neighbours = vec![Vec::new(); sites.len()];
        for &(i, j) in pairs {
            let a = &sites[i].label;
            let b = &sites[j].label;
            let [dx, dy] = sub(self.map.stations[j].at, self.map.stations[i].at);
            if a.angle == 0.
                && b.angle == 0.
                && a.text.len() == 1
                && b.text.len() == 1
                && a.font_scale == b.font_scale
                && (dx.abs() - dy.abs()).abs() < 1e-7
                && dy.abs() > 1e-7
            {
                neighbours[i].push(j);
                neighbours[j].push(i);
            }
        }
        let mut changed = false;
        for start in 0..sites.len() {
            if neighbours[start].len() != 1 {
                continue;
            }
            let mut column = vec![start];
            let mut i = start;
            while let Some(&j) = neighbours[i].iter().find(|&&j| !neighbours[j].is_empty()) {
                neighbours[i].clear();
                column.push(j);
                i = j;
            }
            neighbours[i].clear();
            if column.len() < 2 {
                continue;
            }
            let at = |i: usize| self.map.stations[i].at;
            column.sort_by(|&a, &b| at(a)[1].total_cmp(&at(b)[1]));
            let slope = (at(column[1])[0] - at(column[0])[0]).signum();
            let mut rest = column.as_slice();
            while let Some(&j) = rest.first() {
                let side = (sites[j].boxes[0].center[0] - at(j)[0]).signum();
                let mut used = 1;
                for n in (2..=rest.len().min(6)).rev() {
                    let group = &rest[..n];
                    if let Some(plan) = [side, -side].into_iter().find_map(|s| self.column(sites, group, s, slope, limits)) {
                        for (&k, site) in group.iter().zip(plan) {
                            sites[k] = site;
                        }
                        changed = true;
                        used = n;
                        break;
                    }
                }
                rest = &rest[used..];
            }
        }
        changed
    }

    // Neither name alone may have enough room before the next
    // marker. Split the missing gap, checking both new positions together.
    fn share(&self, sites: &mut [Site], i: usize, j: usize) -> bool {
        let axis = sites[i].boxes[0].axis;
        let sign = dot(sub(sites[i].boxes[0].center, sites[j].boxes[0].center), normal(axis)).signum();
        let space = sites[i].shortfall(&sites[j]);
        let shift = |a: usize, amount: f64| {
            let old = &sites[a];
            let mut l = old.label.clone();
            [0., 1., -1., 2., -2.].into_iter().find_map(|along| {
                l.at = offset(old.label.at, axis, amount * along, amount);
                self.trial(a, &l, old.cost >= 150.).filter(|s| {
                    sites.iter().enumerate().all(|(k, t)| k == i || k == j || (!s.stacked(t) && !s.conflicts(t, self.u * 0.5001)))
                })
            })
        };
        for portion in [0.5, 0.25, 0.75] {
            let Some(a) = shift(i, sign * space * portion) else { continue };
            let Some(b) = shift(j, -sign * space * (1. - portion)) else { continue };
            if !a.stacked(&b) && !a.conflicts(&b, self.u * 0.5001) {
                sites[i] = a;
                sites[j] = b;
                return true;
            }
        }
        false
    }

    fn separate(&self, sites: &mut [Site]) -> bool {
        let mut pairs = vec![];
        for (i, a) in sites.iter().enumerate() {
            for (j, b) in sites[..i].iter().enumerate() {
                if a.stacked(b) {
                    pairs.push((i, j));
                }
            }
        }
        if pairs.is_empty() {
            return false;
        }
        let mut limits = [f64::INFINITY, f64::NEG_INFINITY];
        for r in sites.iter().flat_map(|s| &s.printed) {
            limits[0] = limits[0].min(r.center[0] - r.extent(EAST));
            limits[1] = limits[1].max(r.center[0] + r.extent(EAST));
        }
        let margin = (limits[1] - limits[0]) * 0.009;
        limits = [limits[0] - margin, limits[1] + margin];
        let mut changed = self.columns(sites, &pairs, limits);
        // A small slide often clears an entire block without changing
        // sides. Exhaust those before considering a different anchor.
        for slide in [true, false] {
            for &(i, j) in &pairs {
                if !sites[i].stacked(&sites[j]) {
                    continue;
                }
                if slide && self.share(sites, i, j) {
                    changed = true;
                    continue;
                }
                for (a, b) in [(j, i), (i, j)] {
                    let old = &sites[a];
                    let far = old.cost >= 150.;
                    let free = |s: &Site| {
                        s.printed
                            .iter()
                            .all(|r| r.center[0] - r.extent(EAST) >= limits[0] && r.center[0] + r.extent(EAST) <= limits[1])
                            && sites
                                .iter()
                                .enumerate()
                                .all(|(k, t)| k == a || (!s.stacked(t) && !s.conflicts(t, self.u * 0.5001)))
                    };
                    let mut label = old.label.clone();
                    let next = if slide {
                        let axis = old.boxes[0].axis;
                        let sign = dot(sub(old.boxes[0].center, sites[b].boxes[0].center), normal(axis)).signum();
                        let need = old.shortfall(&sites[b]);
                        [0., 0.5, -0.5, 1., -1., 2., -2.].into_iter().find_map(|along| {
                            label.at = offset(old.label.at, axis, along * need, sign * need);
                            self.trial(a, &label, far).filter(free)
                        })
                    } else if label.angle == 0. {
                        self.horizontal(a, label, far, free)
                    } else {
                        None
                    };
                    if let Some(next) = next {
                        sites[a] = next;
                        changed = true;
                        break;
                    }
                }
            }
        }
        changed
    }
}

// A short second line at a walking transfer can be pinned between the
// connecting path and a platform. Borrow space along both tracks while
// keeping the last bend and the through platform's neighbours fixed.
fn move_stop(map: &mut Map, graph: &Graph, i: usize, delta: Point) {
    let p = offset(map.stations[i].at, EAST, delta[0], delta[1]);
    map.stations[i].at = p;
    map.labels[i].at = offset(map.labels[i].at, EAST, delta[0], delta[1]);
    for (e, t) in graph.edges.iter().zip(&mut map.tracks) {
        if e.ends[0] == i {
            t.points[0] = p;
        }
        if e.ends[1] == i {
            *t.points.last_mut().unwrap() = p;
        }
    }
}

fn open_corner(net: &Network, graph: &Graph, best: &mut Candidate, options: &Options, i: usize, limit: f64) {
    let links = |n| {
        graph.links.iter().filter_map(move |&[a, b]| {
            if a == n {
                Some(b)
            } else if b == n {
                Some(a)
            } else {
                None
            }
        })
    };
    let map = &best.map;
    let neighbours = |n| {
        graph
            .edges
            .iter()
            .zip(&map.tracks)
            .filter_map(|(e, t)| {
                if e.ends[0] == n {
                    Some(t.points[1])
                } else if e.ends[1] == n {
                    Some(t.points[t.points.len() - 2])
                } else {
                    None
                }
            })
            .collect::<Vec<_>>()
    };
    let &[prev] = neighbours(i).as_slice() else { return };
    let p = map.stations[i].at;
    let Some(out) = unit(sub(p, prev)) else { return };
    let pen = map.pen_scale();
    let others: BTreeSet<_> = links(i).flat_map(links).filter(|&j| j != i).collect();
    for j in others {
        let &[a, b] = neighbours(j).as_slice() else { continue };
        let q = map.stations[j].at;
        let Some(mut dir) = unit(sub(a, q)) else { continue };
        if unit(sub(q, b)).is_none_or(|u| dot(u, dir) < 1. - 1e-7) {
            continue;
        }
        if dot(dir, sub(q, p)) < 0. {
            dir = dir.map(|t| -t);
        }
        let spare = dot(sub(a, q), dir).max(dot(sub(b, q), dir));
        for (along, across) in [(0.25, 0.4), (0.3, 0.5), (0.4, 0.6), (0.5, 0.7)] {
            if spare - across * pen < 0.6 * pen {
                continue;
            }
            let mut trial = map.clone();
            move_stop(&mut trial, graph, i, out.map(|v| v * along * pen));
            move_stop(&mut trial, graph, j, dir.map(|v| v * across * pen));
            let sheet = Sheet::for_retry(net, graph, &mut trial, options, false);
            let sites = sheet.sites();
            let mut label = sites[i].label.clone();
            label.text = vec![sheet.words[i].to_owned()];
            let Some(site) = sheet.corner_turn(i, label, &sites) else { continue };
            if !sheet.owns(j, &sites[j]) || sites[j].hits_walk {
                continue;
            }
            drop(sheet);
            trial.labels[i] = site.label;
            let walks = svg::page_details(&trial, options.text_size, None).walks;
            if !map.protected_walks.iter().all(|w| walks.contains(w)) {
                continue;
            }
            let mut proposal = best.clone();
            if sequences::accept(net, graph, options, &mut proposal, trial, limit)
                && drawable(net, graph, options, &proposal.map, &mut proposal.report)
            {
                *best = proposal;
                return;
            }
        }
    }
}

pub(super) fn finish(net: &Network, graph: &Graph, best: &mut Candidate, options: &Options) {
    let size = options.text_size;
    for i in 0..best.map.labels.len() {
        let l = &best.map.labels[i];
        if l.text.len() == 2 && orphan(&l.text[1]) && l.angle != 0. {
            let limit = 1.03 * schematic_width(&mut best.map, size);
            open_corner(net, graph, best, options, i, limit);
        }
    }
    let sheet = Sheet::for_retry(net, graph, &mut best.map, options, false);
    let mut sites = sheet.sites();
    if !sheet.separate(&mut sites) {
        return;
    }
    drop(sheet);
    let mut trial = best.map.clone();
    trial.labels = sites.into_iter().map(|s| s.label).collect();
    let mut report = quality::measure_geometry(net, graph, &trial, size);
    rows::measure(&trial.labels, size, &mut report);
    if report.hard_violations == 0
        && report.crowded_name_pairs == 0
        && schematic_width(&mut trial, size) <= 1.03 * schematic_width(&mut best.map, size)
    {
        report.label_fill = svg::page_details(&trial, size, None).label_fill(None);
        best.map = trial;
        best.report = report;
    }
}
