//! Choose a setting for a whole straight section at the final font size.
use super::*;

// Project the station and label centres from left to right. Each name
// must end before the next marker and leave a glyph between names on
// the same baseline. Find the largest common lower bound on intervals.
fn intervals(half: &[f64], span: f64, gap: f64, margin: f64, extend: bool) -> Option<Vec<f64>> {
    let mut x = vec![0.; half.len()];
    let mut right = [0.; 2];
    let mut fit = |pitch: f64| {
        right[0] = 0.;
        right[1] = f64::NEG_INFINITY;
        for i in 1..half.len() {
            x[i] = (x[i - 1] + pitch).max(right[(i - 1) % 2] + margin);
            let left = (x[i - 1] + margin).max(right[i % 2] + gap);
            right[i % 2] = (left + 2. * half[i]).max(x[i]);
        }
        x[half.len() - 1] <= span
    };
    let mut low = margin * 8.;
    let mut high = span / (half.len() - 1) as f64;
    if !fit(low) {
        if !extend {
            return None;
        }
        fit(0.9 * high);
        return Some(x);
    }
    for _ in 0..14 {
        let pitch = (low + high) * 0.5;
        if fit(pitch) {
            low = pitch;
        } else {
            high = pitch;
        }
    }
    fit(low);
    *x.last_mut()? = span;
    Some(x)
}

fn spread_row(map: &mut Map, graph: &Graph, ids: &[usize], widths: &[f64], gap: f64) -> bool {
    let mut left = map.stations[ids[0]].at[0];
    let span = map.stations[*ids.last().unwrap()].at[0] - left;
    let terminal = |i| graph.edges.iter().filter(|e| e.ends.contains(&i)).count() == 1;
    let start = terminal(ids[0]);
    let end = terminal(*ids.last().unwrap());
    let Some(mut xs) = intervals(widths, span, gap, 0.066 * map.pen_scale(), start || end) else { return false };
    let extra = xs.last().unwrap() - span;
    if extra > span * 0.5 {
        return false;
    }
    // Average the feasible projections from both ends. This shares
    // the extra space for long names between the two adjacent gaps.
    let reverse: Vec<_> = widths.iter().copied().rev().collect();
    if let Some(other) = intervals(&reverse, span + extra, gap, 0.066 * map.pen_scale(), false) {
        for (x, back) in xs.iter_mut().zip(other.iter().rev()) {
            *x = (*x + span + extra - back) * 0.5;
        }
    }
    if !end {
        left -= extra;
    }
    let mut moving = vec![false; graph.nodes.len()];
    if extra > 0. {
        moving[if end { *ids.last().unwrap() } else { ids[0] }] = true;
    }
    for &i in &ids[1..ids.len() - 1] {
        moving[i] = true;
    }
    for (edge, t) in graph.edges.iter().zip(&map.tracks) {
        if edge.ends.iter().any(|&i| moving[i])
            && (t.points.len() != 2
                || !edge.ends.iter().all(|i| ids.contains(i))
                || (t.points[0][1] - t.points[1][1]).abs() > 1e-7)
        {
            return false;
        }
    }
    for (&i, x) in ids.iter().zip(xs) {
        if moving[i] {
            map.stations[i].at[0] = left + x;
        }
    }
    for (edge, t) in graph.edges.iter().zip(&mut map.tracks) {
        for (k, &i) in edge.ends.iter().enumerate() {
            if moving[i] {
                t.points[k] = map.stations[i].at;
            }
        }
    }
    true
}

// Names sharing a baseline stand one capital M apart, or a whole glyph
// when either of them is set in ideographs.
fn letter_gap(words: [&str; 2]) -> f64 {
    if words.iter().any(|w| w.chars().any(cjk)) {
        1.001
    } else {
        0.941
    }
}

#[derive(Clone, Copy, PartialEq)]
pub(super) enum Pattern {
    Level,
    Paired,
    Compact,
    Preserve,
    Slanted,
}

struct Setting {
    labels: Vec<Site>,
    cost: f64,
}

impl Sheet<'_> {
    // Pick one phase, never individual exceptions. Both phases are
    // scored with the same stations, text, and outside obstacles.
    fn setting(&self, sites: &[Site], row: &Run, pattern: Pattern, sign: f64) -> Option<Setting> {
        let straight = row.axis == EAST;
        let tilted = pattern == Pattern::Slanted;
        let mut labels = Vec::new();
        let mut cost = 0.;
        let margin = self.u * 0.5001;
        let outside: Vec<_> = sites.iter().enumerate().filter(|(i, _)| !row.nodes.contains(i)).map(|(_, s)| s).collect();
        let mut right = vec![f64::INFINITY; row.nodes.len()];
        if straight && pattern == Pattern::Level {
            for k in (0..row.nodes.len() - 1).rev() {
                let j = row.nodes[k + 1];
                right[k] = self.map.stations[j].at[0] - 0.5 * self.u;
                if let Some(&next) = row.nodes.get(k + 2) {
                    let fs = self.map.labels[next].size(self.size);
                    let w = text_width(self.words[next], fs);
                    right[k] = right[k].min(right[k + 2] - w - letter_gap([self.words[row.nodes[k]], self.words[next]]) * fs);
                }
            }
        }
        for (k, &i) in row.nodes.iter().enumerate() {
            let mut l = sites[i].label.clone();
            let p = self.map.stations[i].at;
            let em = l.size(self.size);
            let side = if straight && !tilted && k % 2 == 1 { -sign } else { sign };
            l.text = vec![self.words[i].to_owned()];
            if matches!(pattern, Pattern::Paired | Pattern::Compact) {
                if let Some(parts) = breaks(self.words[i]).first() {
                    l.text = parts.map(str::to_owned).into();
                } else if pattern == Pattern::Paired {
                    return None;
                }
            }
            let clear = |s: &Site| labels.iter().chain(outside.iter().copied()).all(|b| !s.conflicts(b, margin));
            let site = if pattern == Pattern::Preserve {
                if sites[i].label.angle == 0. {
                    self.site(i, sites[i].label.clone())
                } else {
                    let fits = |s: &Site| {
                        let (d, q) = self.reach(i, s);
                        let path = [self.paint.center(i), q];
                        let obstructs = |b: &Site| b.printed.iter().any(|r| r.intersects_track(path, -PAD));
                        if d > 2.5 && labels.iter().chain(outside.iter().copied()).any(obstructs) {
                            return false;
                        }
                        clear(s)
                            && row.nodes[k + 1..].iter().all(|&j| sites[j].label.angle != 0. || !s.conflicts(&sites[j], margin))
                    };
                    let mut settings = vec![l.clone()];
                    for pair in breaks(self.words[i]) {
                        l.text = pair.map(str::to_owned).into();
                        settings.push(l.clone());
                    }
                    [false, true]
                        .into_iter()
                        .find_map(|far| settings.iter().find_map(|l| self.horizontal(i, l.clone(), far, fits)))?
                }
            } else if tilted {
                if straight {
                    self.slant(i, l, side, clear)?
                } else {
                    l.angle = -45.;
                    l.anchor = if side < 0. { Anchor::Start } else { Anchor::End };
                    [1.65, 1.85, 2.1, 2.4].into_iter().find_map(|gap| {
                        l.at = offset(p, UPHILL, -side * gap * self.u, 0.3 * em);
                        self.trial(i, &l, false).filter(clear)
                    })?
                }
            } else if straight {
                let old = self.site(i, l.clone());
                {
                    let w = old.boxes[0].half[0];
                    let mut slot = l.clone();
                    slot.angle = 0.;
                    slot.anchor = Anchor::Middle;
                    let left = if k == 0 { f64::NEG_INFINITY } else { self.map.stations[row.nodes[k - 1]].at[0] + 0.5 * self.u };
                    let min_x = if k >= 2 {
                        let prev: &Site = &labels[k - 2];
                        let gap = letter_gap([self.words[row.nodes[k - 2]], self.words[i]]);
                        left.max(prev.boxes[0].center[0] + prev.boxes[0].half[0] + gap * em)
                    } else {
                        left
                    };
                    slot.at = [p[0].min(right[k] - w).max(min_x + w), p[1] + side * (1.65 * self.u + 0.5 * em) + 0.3 * em];
                    (pattern == Pattern::Level).then(|| self.trial(i, &slot, false)).flatten().filter(clear)
                }
                .or_else(|| self.beside(i, &old, &[side], |s, _| s.cost < 150. && clear(s)))
                .or_else(|| self.horizontal(i, l, false, |s| (s.boxes[0].center[1] - p[1]) * side > 0. && clear(s)))?
            } else {
                let matches = |s: &Site| dot(normal(row.axis), sub(s.boxes[0].center, p)) * side > 0. && clear(s);
                if l.angle == 0. && l.text == sites[i].label.text && matches(&sites[i]) {
                    self.site(i, l)
                } else {
                    self.horizontal(i, l, false, matches)?
                }
            };
            cost += site.cost + site.boxes[0].distance2(p) / (em * em);
            labels.push(site);
        }
        Some(Setting { labels, cost })
    }

    fn slant(&self, i: usize, mut label: Label, side: f64, clear: impl Fn(&Site) -> bool) -> Option<Site> {
        let p = self.map.stations[i].at;
        let em = label.size(self.size);
        label.angle = -45.;
        label.anchor = if side < 0. { Anchor::Start } else { Anchor::End };
        for gap in [1.62, 1.78, 2., 2.24, 2.45] {
            for dx in [0., 0.4, -0.4, 0.8, -0.8, 1.2, -1.2] {
                let axis = UPHILL;
                let top = gap * self.u + 0.5 * em * FRAC_1_SQRT_2;
                label.at = offset([p[0] + dx * self.u, p[1] + side * top], axis, 0., 0.3 * em);
                if let Some(s) = self.trial(i, &label, false).filter(&clear) {
                    return Some(s);
                }
            }
        }
        None
    }

    pub(super) fn choose(&self, sites: &mut [Site], row: &Run, pattern: Pattern) -> bool {
        let best = [-1., 1.]
            .into_iter()
            .filter_map(|sign| self.setting(sites, row, pattern, sign))
            .min_by(|a, b| a.cost.total_cmp(&b.cost));
        let Some(plan) = best else { return false };
        for (&i, site) in row.nodes.iter().zip(plan.labels) {
            sites[i] = site;
        }
        true
    }

    pub(super) fn corner_turn(&self, i: usize, mut l: Label, sites: &[Site]) -> Option<Site> {
        let at = self.map.stations[i].at;
        let em = l.size(self.size);
        let lead = 0.5 * LEADING * em * (l.text.len() - 1) as f64;
        l.angle = -45.;
        // A centred slant can fit between two converging tracks even
        // when neither end of the word can point at the interchange.
        if sites[i].label.angle == l.angle {
            l.anchor = Anchor::Middle;
            for step in 0..=36_i32 {
                for x in -step..=step {
                    for y in [step - x.abs(), x.abs() - step] {
                        l.at = offset(sites[i].label.at, UPHILL, x as f64 * self.u * 0.25, y as f64 * self.u * 0.25);
                        if let Some(s) = self
                            .trial(i, &l, true)
                            .filter(|s| sites.iter().enumerate().all(|(j, b)| j == i || !s.conflicts(b, self.u * 0.501)))
                        {
                            return Some(s);
                        }
                    }
                }
            }
        }
        for step in 3..=26 {
            for dir in [-1., 1.] {
                l.anchor = if dir > 0. { Anchor::Start } else { Anchor::End };
                for t in -step..=step {
                    l.at = offset(at, UPHILL, dir * step as f64 * 0.5 * self.u, t as f64 * 0.5 * self.u + 0.3 * em - lead);
                    if let Some(s) = self
                        .trial(i, &l, true)
                        .filter(|s| sites.iter().enumerate().all(|(j, b)| j == i || !s.conflicts(b, self.u * 0.501)))
                    {
                        return Some(s);
                    }
                }
            }
        }
        None
    }

    fn mend(&self, sites: &mut [Site]) -> bool {
        let mut changed = false;
        for i in 0..sites.len() {
            let l = &sites[i].label;
            if l.text.len() != 2 || balanced([&l.text[0], &l.text[1]]) {
                continue;
            }
            let mut single = l.clone();
            single.text = vec![self.words[i].to_owned()];
            let mut choices = vec![single.clone()];
            for parts in breaks(self.words[i]) {
                let mut pair = single.clone();
                pair.text = parts.map(str::to_owned).into();
                choices.push(pair);
            }
            let short = orphan(&sites[i].label.text[1]);
            if [false, true].into_iter().any(|far| {
                (!far || short || sites[i].cost >= 150.) && choices.iter().any(|l| self.seek(sites, i, l.clone(), far, true))
            }) {
                changed = true;
                continue;
            }
            if !short {
                continue;
            }
            if let Some(site) = choices.into_iter().find_map(|l| self.corner_turn(i, l, sites)) {
                sites[i] = site;
                changed = true;
            }
        }
        changed
    }
}

pub(super) fn accept(net: &Network, graph: &Graph, options: &Options, best: &mut Candidate, mut map: Map, limit: f64) -> bool {
    let size = options.text_size;
    let mut report = quality::measure_geometry(net, graph, &map, size);
    rows::measure(&map.labels, size, &mut report);
    // A purely cosmetic change of sides must not lower the page score.
    let only_sides = map.labels.iter().zip(&best.map.labels).all(|(a, b)| a.angle == b.angle && a.text == b.text);
    if (only_sides && report.score < best.report.score)
        || report.score + 0.5 < best.report.score
        || report.hard_violations != 0
        || report.crowded_name_pairs != 0
        || schematic_width(&mut map, size) > limit
    {
        return false;
    }
    report.label_fill = svg::page_details(&map, size, None).label_fill(None);
    best.report = report;
    best.map = map;
    true
}

pub(super) fn arrange(net: &Network, graph: &Graph, best: &mut Candidate, options: &Options) {
    let map = &mut best.map;
    let size = options.text_size;
    let mut route =
        Routed { at: map.stations.iter().map(|s| s.at).collect(), paths: map.tracks.iter().map(|t| t.points.clone()).collect() };
    route.at.resize(graph.nodes.len(), [0., 0.]);
    let transfer = interchanges(graph, graph.nodes.len());
    let runs = straight_runs(graph, &route);
    let mut groups = crate::label::rows(graph, &runs, &transfer);
    groups.retain(|r| r.nodes.len() >= 4);
    if groups.is_empty() && map.labels.iter().all(|l| l.text.len() == 1) {
        return;
    }
    let limit = 1.03 * schematic_width(map, size);
    let sheet = Sheet::for_retry(net, graph, map, options, false);
    let mut sites = sheet.sites();
    let mut changed = sheet.mend(&mut sites);
    let mut pending = Vec::new();
    let mut shared = vec![0; sheet.map.stations.len()];
    for run in &runs {
        for section in run.nodes.chunk_by(|&a, &b| !transfer[a] && !transfer[b]) {
            if section.len() >= 4 {
                for &i in section {
                    shared[i] += 1;
                }
            }
        }
    }
    for row in groups {
        let ids = &row.nodes;
        let mixed = ids.iter().any(|&i| sites[i].label.angle != 0.);
        let wrapped = ids.iter().any(|&i| sites[i].label.text.len() > 1);
        let sides: Vec<_> =
            ids.iter().map(|&i| dot(normal(row.axis), sub(sites[i].boxes[0].center, sheet.map.stations[i].at)) > 0.).collect();
        let flips = sides.windows(2).filter(|w| w[0] != w[1]).count();
        if !mixed
            && !wrapped
            && (flips == 0 || flips + 1 == ids.len())
            && (flips != 0
                || row.axis != EAST
                || !ids.windows(2).any(|pair| sites[pair[0]].conflicts(&sites[pair[1]], 0.5 * sheet.u)))
        {
            continue;
        }
        if sheet.choose(&mut sites, &row, Pattern::Level) {
            changed = true;
        } else if row.axis != EAST && mixed {
            if !sheet.choose(&mut sites, &row, Pattern::Preserve) {
                if row.axis == normal(UPHILL) && ids.iter().filter(|&&i| sites[i].label.angle != 0.).count() * 3 >= ids.len() {
                    changed |= sheet.choose(&mut sites, &row, Pattern::Slanted);
                }
            } else {
                changed = true;
            }
        } else if row.axis == EAST && (mixed || wrapped || flips == 0) {
            pending.push(row);
        }
    }
    drop(sheet);
    if changed {
        let mut trial = map.clone();
        trial.labels = sites.into_iter().map(|s| s.label).collect();
        accept(net, graph, options, best, trial, limit);
    }
    for row in pending {
        let ids = &row.nodes;
        let map = &best.map;
        let em = map.labels[ids[0]].size(size);
        let widths: Vec<_> = ids
            .iter()
            .map(|&i| {
                let word = name(&net.stations[graph.nodes[i].station.unwrap()], &options.language);
                text_width(word, map.labels[i].size(size)) * 0.5
            })
            .collect();
        let mut trial = map.clone();
        let tilted = ids.iter().any(|&i| map.labels[i].angle != 0.);
        let words = ids.iter().map(|&i| name(&net.stations[graph.nodes[i].station.unwrap()], &options.language));
        let gap = words.map(|w| letter_gap([w; 2])).fold(0., f64::max) + 0.004;
        if spread_row(&mut trial, graph, ids, &widths, em * gap) {
            let sheet = Sheet::for_retry(net, graph, &mut trial, options, false);
            let mut sites = sheet.sites();
            if sheet.choose(&mut sites, &row, Pattern::Level)
                && sites.iter().enumerate().all(|(i, s)| ids.contains(&i) || sheet.owns(i, s))
            {
                drop(sheet);
                trial.labels = sites.into_iter().map(|s| s.label).collect();
                if accept(net, graph, options, best, trial, limit) {
                    continue;
                }
            }
        }
        let mut trial = best.map.clone();
        let sheet = Sheet::for_retry(net, graph, &mut trial, options, false);
        let mut sites = sheet.sites();
        // Bound the cost of introducing a full row of slants. If the
        // page rejects it, the level alternatives must still get a turn.
        let extra = ids.iter().filter(|&&i| sites[i].label.angle == 0.).count();
        let colliding = ids.windows(2).any(|pair| sites[pair[0]].conflicts(&sites[pair[1]], 0.5 * sheet.u));
        let can_tilt = (tilted || colliding)
            && ids.iter().all(|&i| shared[i] < 2)
            && ((extra <= 4 || (extra <= 6 && extra * 4 <= ids.len() * 3))
                || extra * 15 <= sites.len() && extra <= 6
                || colliding
                || (extra <= 9 && ids.len() >= 9 && extra * 10 <= sites.len()));
        let uniform =
            sheet.choose(&mut sites, &row, Pattern::Paired) || (can_tilt && sheet.choose(&mut sites, &row, Pattern::Slanted));
        if uniform {
            let mut proposed = sheet.map.clone();
            proposed.labels = sites.iter().map(|s| s.label.clone()).collect();
            if accept(net, graph, options, best, proposed, limit) {
                continue;
            }
            sites = sheet.sites();
        }
        if tilted && (sheet.choose(&mut sites, &row, Pattern::Compact) || sheet.choose(&mut sites, &row, Pattern::Preserve)) {
            drop(sheet);
            trial.labels = sites.into_iter().map(|s| s.label).collect();
            accept(net, graph, options, best, trial, limit);
        }
    }
}
