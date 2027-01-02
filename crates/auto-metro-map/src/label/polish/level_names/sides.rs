//! Choose a side on the finished sheet. Keep the other sections fixed
//! while comparing both sides of this one, including its old positions.
use super::*;

#[derive(Clone, Copy, PartialEq)]
enum Pattern {
    Together,
    Alternate,
    Exceptions,
}

struct Plan {
    labels: Vec<Site>,
    cost: f64,
}

fn side(axis: Point, at: Point, site: &Site) -> f64 {
    dot(normal(axis), sub(site.boxes[0].center, at)).signum()
}

// Prefer open paper. Project the nearby rails onto the run normal at
// each stop, so even two short, staggered parallel tails face outwards.
fn exposure(map: &Map, axis: Point, p: Point) -> f64 {
    let mut room = [4.0_f64; 2];
    for t in &map.tracks {
        for &[a, b] in t.points.array_windows() {
            let u = sub(a, p);
            let v = sub(b, p);
            let (x, y) = (dot(u, axis), dot(v, axis));
            if x.min(y) > 0.5 || x.max(y) < -0.5 {
                continue;
            }
            let (a, b) = (dot(u, normal(axis)), dot(v, normal(axis)));
            if a * b <= 1e-7 {
                continue;
            }
            let k = usize::from(a > 0.);
            room[k] = room[k].min(a.abs().min(b.abs()));
        }
    }
    room[0] - room[1]
}

impl Sheet<'_> {
    fn on_side(&self, i: usize, axis: Point, sign: f64, slide: bool, clear: impl Fn(&Site) -> bool) -> Option<Site> {
        let [x, y] = self.map.stations[i].at;
        let mut l = self.map.labels[i].clone();
        let em = l.size(self.size);
        let extra = (l.text.len() - 1) as f64 * LEADING * em;
        let h = 0.5 * (em + extra);
        let baseline = y + 0.3 * em - 0.5 * extra;
        l.angle = 0.;
        let horizontal = axis == EAST;
        let dx = -axis[1].signum() * sign;
        l.anchor = if horizontal {
            Anchor::Middle
        } else if dx > 0. {
            Anchor::Start
        } else {
            Anchor::End
        };
        let mut place = |x_offset, y_offset| {
            l.at = [x + x_offset, baseline + y_offset];
            self.trial(i, &l, true).filter(&clear)
        };
        let gap = 1.66 * self.u;
        if horizontal {
            let mut centred = place(0., sign * (h + gap));
            if centred.is_none() && slide {
                let width = self.map.labels[i].text.iter().map(|t| text_width(t, em)).fold(0., f64::max);
                for shift in [0.125, -0.125, 0.25, -0.25, 0.375, -0.375, 0.5, -0.5] {
                    centred = place(shift * width, sign * (h + gap));
                    if centred.is_some() {
                        break;
                    }
                }
            }
            return centred;
        }
        // On a diagonal the near corner, not the middle of the first
        // letter, must clear the rail by its half width in the normal.
        let gap = if axis[0] == 0. { gap } else { gap.max(h + self.u * 0.94) };
        place(dx * gap, 0.).or_else(|| {
            if !slide {
                return None;
            }
            (1..=16).find_map(|k| {
                let shift = em * k as f64 / 20.;
                place(dx * 1.66 * self.u, sign * shift)
                    .or_else(|| (axis[0] == 0.).then(|| place(dx * 1.66 * self.u, -sign * shift)).flatten())
            })
        })
    }

    fn plan_sides(&self, sites: &[Site], row: &Run, pattern: Pattern, sign: f64) -> Option<Plan> {
        let mut labels = Vec::with_capacity(row.nodes.len());
        let mut cost = 0.;
        let outside: Vec<_> = sites.iter().enumerate().filter(|(j, _)| !row.nodes.contains(j)).map(|(_, s)| s).collect();
        for (k, &i) in row.nodes.iter().enumerate() {
            let want = if pattern == Pattern::Alternate && k % 2 == 1 { -sign } else { sign };
            let old = &sites[i];
            let p = self.map.stations[i].at;
            let clear = |s: &Site| {
                let free = |other: &Site| !s.conflicts(other, 0.5001 * self.u) && !s.stacked(other);
                labels.iter().all(|other| !s.conflicts(other, 0.5001 * self.u))
                    && outside.iter().copied().all(free)
                    && (pattern != Pattern::Exceptions
                        || row.nodes[k + 1..].iter().all(|&j| !s.conflicts(&sites[j], 0.5001 * self.u)))
            };
            let mut next = self.on_side(i, row.axis, want, pattern != Pattern::Together, clear);
            if next.is_none() {
                if side(row.axis, p, old) == want && clear(old) {
                    next = Some(self.site(i, old.label.clone()));
                } else if pattern == Pattern::Together {
                    next = self.on_side(i, row.axis, want, true, clear);
                }
                cost += 1.;
            }
            if next.is_none() && pattern == Pattern::Exceptions {
                next = Some(self.site(i, old.label.clone()));
                cost += 100.;
            }
            let site = next?;
            cost += if site.label.angle == 0. { 0. } else { 3. };
            labels.push(site);
        }
        Some(Plan { labels, cost })
    }

    fn orient(&self, sites: &mut [Site], run: &Run, stop: &[bool]) {
        let mut preferred = 0.;
        for ids in run.nodes.split(|&i| stop[i]).filter(|ids| !ids.is_empty()) {
            if ids.len() == 1 && (preferred == 0. || run.axis == EAST) {
                continue;
            }
            let row = Run { axis: run.axis, nodes: ids.to_vec() };
            let switches = |labels: &[Site]| {
                let mut last = None;
                let mut n = 0;
                for (&i, l) in ids.iter().zip(labels) {
                    let sign = side(row.axis, self.map.stations[i].at, l);
                    if last.is_some_and(|s| s != sign) {
                        n += 1;
                    }
                    last = Some(sign);
                }
                n
            };
            let original = ids
                .windows(2)
                .filter(|w| {
                    let at = |i: usize| side(row.axis, self.map.stations[i].at, &sites[i]);
                    at(w[0]) != at(w[1])
                })
                .count();
            let level = ids.iter().all(|&i| sites[i].label.angle == 0.);
            let old_sign = side(row.axis, self.map.stations[ids[0]].at, &sites[ids[0]]);
            let pressure = ids.iter().map(|&i| exposure(self.map, row.axis, self.map.stations[i].at)).sum::<f64>();
            // Leave a settled side alone on a tie. The neighbouring
            // section and the distance to other rails take priority.
            let bias = if original == 0 { old_sign * 0.5 } else { 0. };
            for pattern in [Pattern::Together, Pattern::Alternate, Pattern::Exceptions] {
                // Once a common baseline fails, preserve a complete
                // horizontal phase without introducing extra breaks.
                if pattern == Pattern::Alternate && row.axis == EAST && level && (original + 1 == ids.len() || original == 0) {
                    preferred = if original == 0 { 2. * old_sign } else { 0. };
                    break;
                }
                if pattern == Pattern::Exceptions && row.axis == EAST && original > 0 && ids.len() > 2 {
                    // Try a projected baseline and balanced breaks before
                    // admitting individual exceptions to the alternation.
                    if self.choose(sites, &row, sequences::Pattern::Level)
                        || (ids.iter().any(|&i| sites[i].label.text.len() > 1)
                            && self.choose(sites, &row, sequences::Pattern::Compact))
                    {
                        preferred = 0.;
                        break;
                    }
                }
                if pattern == Pattern::Alternate && row.axis != EAST {
                    continue;
                }
                let plans = [-1., 1.].into_iter().filter_map(|sign| {
                    let mut plan = self.plan_sides(sites, &row, pattern, sign)?;
                    if pattern == Pattern::Exceptions {
                        let n = switches(&plan.labels);
                        if n > original || (row.axis == EAST && original + 1 == ids.len() && n > 0) {
                            return None;
                        }
                        plan.cost += 200. * n as f64;
                    }
                    plan.cost += sign * (pressure - preferred - bias);
                    Some((sign, plan))
                });
                if let Some((sign, plan)) = plans.min_by(|a, b| a.1.cost.total_cmp(&b.1.cost)) {
                    preferred = if pattern == Pattern::Alternate { 0. } else { sign * 2. };
                    for (&i, site) in ids.iter().zip(plan.labels) {
                        sites[i] = site;
                    }
                    break;
                }
            }
        }
    }
}

pub(super) fn printed_width(map: &mut Map, size: f64) -> f64 {
    let style = std::mem::replace(&mut map.style, Style::Schematic);
    let width = svg::page_details(map, size, None).size[0];
    map.style = style;
    width
}

pub(super) fn finish(net: &Network, graph: &Graph, best: &mut Candidate, options: &Options) {
    let map = &mut best.map;
    let mut route =
        Routed { at: map.stations.iter().map(|s| s.at).collect(), paths: map.tracks.iter().map(|t| t.points.clone()).collect() };
    route.at.resize(graph.nodes.len(), [0., 0.]);
    let mut runs = straight_runs(graph, &route);
    let mut stop = interchanges(graph, graph.nodes.len());
    let mut degree = vec![0; stop.len()];
    for e in &graph.edges {
        for i in e.ends {
            degree[i] += 1;
            stop[i] |= degree[i] > 2;
        }
    }
    let mut seen = vec![false; stop.len()];
    for r in &runs {
        for &i in &r.nodes {
            stop[i] |= std::mem::replace(&mut seen[i], true);
        }
    }
    runs.retain(|r| r.nodes.len() > 1 && r.nodes.iter().filter(|&&i| !stop[i]).count() > 1);
    if runs.is_empty() {
        return;
    }
    runs.sort_by_key(|r| Reverse(r.nodes.len()));
    let mut sheet = Sheet::for_retry(net, graph, map, options, false);
    let mut sites = sheet.sites();
    let mut left = f64::INFINITY;
    let mut right = f64::NEG_INFINITY;
    for r in sites.iter().flat_map(|s| &s.printed) {
        left = left.min(r.center[0] - r.extent(EAST));
        right = right.max(r.center[0] + r.extent(EAST));
    }
    for station in &sheet.map.stations {
        left = left.min(station.at[0]);
        right = right.max(station.at[0]);
    }
    let margin = ((right - left) * 0.014).max(sheet.u);
    sheet.extent = [left - margin, right + margin];
    for run in &runs {
        sheet.orient(&mut sites, run, &stop);
    }
    drop(sheet);
    let mut trial = map.clone();
    trial.labels = sites.into_iter().map(|s| s.label).collect();
    let size = options.text_size;
    let mut report = quality::measure_geometry(net, graph, &trial, size);
    rows::measure(&trial.labels, size, &mut report);
    if report.hard_violations != 0
        || report.labelled != report.stations
        || report.crowded_name_pairs != 0
        || printed_width(&mut trial, size) > 1.03 * printed_width(map, size)
    {
        return;
    }
    let page = svg::page_details(&trial, size, None);
    if !map.protected_walks.iter().all(|p| page.walks.contains(p)) {
        return;
    }
    report.label_fill = page.label_fill(None);
    best.map = trial;
    best.report = report;
}
