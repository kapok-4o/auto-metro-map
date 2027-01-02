//! Retry the surviving slants at the final, fixed type size.
use super::*;

mod clarity;
pub(crate) use clarity::clarify;
mod separation;
mod sequences;
mod sides;

impl Sheet<'_> {
    // The inner end of a row clears both arms of a junction. Vary the
    // two gaps independently so a wide bundle can face a narrow one.
    fn corners(&self, i: usize, sites: &[Site]) -> Option<Site> {
        let [x, y] = self.map.stations[i].at;
        let mut l = sites[i].label.clone();
        l.angle = 0.;
        let em = l.size(self.size);
        let height = (l.text.len() - 1) as f64 * LEADING * em;
        let space = self.u * 0.51;
        for (dx, dy) in [
            (1.2, 1.2),
            (1.6, 0.8),
            (0.8, 1.6),
            (1.6, 1.6),
            (2.1, 0.8),
            (0.8, 2.1),
            (2.1, 1.4),
            (1.4, 2.1),
            (2.1, 2.1),
            (2.7, 0.8),
            (0.8, 2.7),
            (2.7, 1.6),
            (1.6, 2.7),
            (2.7, 2.7),
            (3.5, 0.8),
            (0.8, 3.5),
            (3.5, 1.6),
            (1.6, 3.5),
            (3.5, 2.6),
            (2.6, 3.5),
        ] {
            for sx in [-1., 1.] {
                l.anchor = if sx > 0. { Anchor::Start } else { Anchor::End };
                for sy in [-1., 1.] {
                    l.at = [x + sx * dx * self.u, y + sy * dy * self.u + if sy > 0. { 0.8 * em } else { -0.2 * em - height }];
                    if let Some(site) = self
                        .trial(i, &l, true)
                        .filter(|trial| sites.iter().enumerate().all(|(j, b)| i == j || !trial.conflicts(b, space)))
                    {
                        return Some(site);
                    }
                }
            }
        }
        None
    }

    // Slide along the row as well as changing sides. At an asymmetric
    // stop interval the midpoint between neighbours can be off centre.
    fn beside(&self, i: usize, old: &Site, sides: &[f64], mut fits: impl FnMut(&Site, f64) -> bool) -> Option<Site> {
        let [x, y] = self.map.stations[i].at;
        let mut l = old.label.clone();
        l.angle = 0.;
        l.anchor = Anchor::Middle;
        let em = l.size(self.size);
        let w = old.boxes.iter().map(|r| r.half[0]).fold(0., f64::max);
        let height = (l.text.len() - 1) as f64 * LEADING * em;
        let mut left = (-w).max(self.extent[0] - x + w);
        let mut right = w.min(self.extent[1] - x - w);
        // Equal-height markers must stay outside the entire row.
        for s in &self.map.stations {
            let [dx, dy] = sub(s.at, [x, y]);
            if dy.abs() < 1e-6 {
                if dx < 0. {
                    left = left.max(dx + w + 0.25 * self.u);
                } else if dx > 0. {
                    right = right.min(dx - w - 0.25 * self.u);
                }
            }
        }
        if left > right {
            return None;
        }
        for gap in [1.65, 2.35, 3.1, 4.1] {
            for &side in sides {
                l.at[1] = y + side * gap * self.u + if side > 0. { 0.8 * em } else { -0.2 * em - height };
                for dx in [
                    0_f64.clamp(left, right),
                    (left + right) * 0.5,
                    left,
                    right,
                    0.75 * left + 0.25 * right,
                    0.25 * left + 0.75 * right,
                ] {
                    l.at[0] = x + dx;
                    if !(self.safe)(i, &l) {
                        continue;
                    }
                    let trial = self.site(i, l.clone());
                    if !trial.hits_walk && self.owns(i, &trial) && fits(&trial, side) {
                        return Some(trial);
                    }
                }
            }
        }
        None
    }

    fn stagger(&self, sites: &mut [Site]) {
        let space = 0.51 * self.u;
        for i in 0..sites.len() {
            if sites[i].label.angle == 0. {
                continue;
            }
            let mut move_other = None;
            let mut tried = BTreeSet::new();
            let fit = |trial: &Site, side: f64| {
                let mut hits = sites.iter().enumerate().filter(|(j, b)| *j != i && trial.conflicts(b, space));
                let Some((j, other)) = hits.next() else { return true };
                if hits.next().is_some() || !tried.insert((j, side > 0.)) {
                    return false;
                }
                // Release both reservations together. Keep the original
                // pair if placing the neighbour would disturb a third name.
                let replacement = self.beside(j, other, &[-side], |s, _| {
                    !s.conflicts(trial, space)
                        && sites.iter().enumerate().all(|(k, b)| k == i || k == j || !s.conflicts(b, space))
                });
                move_other = replacement.map(|s| (j, s));
                move_other.is_some()
            };
            if let Some(site) = self.beside(i, &sites[i], &[-1., 1.], fit) {
                sites[i] = site;
                if let Some((j, other)) = move_other {
                    sites[j] = other;
                }
            }
        }
    }

    pub(super) fn level(&self, sites: &mut [Site], transfers: &[bool]) {
        for i in 0..sites.len() {
            if sites[i].label.angle != 0. && transfers[i] {
                if let Some(trial) = self.corners(i, sites) {
                    sites[i] = trial;
                }
            }
        }
        self.stagger(sites);
    }
}

// Slide only through stops on straight horizontal tracks. Both ends of
// the run stay pinned. No bend, crossing or track bearing can move.
fn spread(map: &mut Map, graph: &Graph, fixed: &[bool], size: f64) -> bool {
    let n = map.stations.len();
    let mut neighbours = vec![Vec::new(); n];
    let mut movable: Vec<_> = fixed.iter().take(n).map(|&f| !f).collect();
    for (edge, track) in graph.edges.iter().zip(&map.tracks) {
        let [a, b] = edge.ends;
        for (i, j) in [(a, b), (b, a)] {
            if i >= n {
                continue;
            }
            if j >= n || track.points.len() != 2 || (map.stations[i].at[1] - map.stations[j].at[1]).abs() > 1e-8 {
                movable[i] = false;
            } else {
                neighbours[i].push(j);
            }
        }
    }
    let pen = map.pen_scale();
    let mut changed = false;
    for i in 0..n {
        let label = &map.labels[i];
        let &[a, b] = neighbours[i].as_slice() else { continue };
        if label.angle == 0. {
            continue;
        }
        let x = |j: usize| map.stations[j].at[0];
        let (a, b) = if x(a) < x(b) { (a, b) } else { (b, a) };
        if !(x(a) < x(i) && x(i) < x(b)) {
            continue;
        }
        let width = label.text.iter().map(|t| text_width(t, label.size(size))).fold(0., f64::max);
        let need = width + 0.22 * pen - (x(b) - x(a));
        if need <= 0. {
            continue;
        }
        let spare = |j: usize, sign: f64| {
            if !movable[j] || neighbours[j].len() != 2 {
                return 0.;
            }
            let k = neighbours[j].iter().copied().find(|&k| k != i).unwrap_or(i);
            let outer = (x(k) - x(j)) * sign;
            (outer - pen).clamp(0., 0.32 * outer.max(0.))
        };
        let (left, right) = (spare(a, -1.), spare(b, 1.));
        if left + right < need {
            continue;
        }
        let take = (0.5 * need).max(need - right).min(left);
        for (j, dx) in [(a, -take), (b, need - take)] {
            map.stations[j].at[0] += dx;
            map.labels[j].at[0] += dx;
            movable[j] = false;
        }
        changed = true;
    }
    if changed {
        for (edge, track) in graph.edges.iter().zip(&mut map.tracks) {
            let [a, b] = edge.ends;
            if a < n {
                track.points[0] = map.stations[a].at;
            }
            if b < n {
                *track.points.last_mut().unwrap() = map.stations[b].at;
            }
        }
    }
    changed
}

pub(super) fn schematic_width(map: &mut Map, size: f64) -> f64 {
    // Keep the shared layout search independent of the final stop
    // treatment. This width limit predates schematic name alignment.
    let style = std::mem::replace(&mut map.style, Style::Schematic);
    let width = svg::schematic_trial_width(map, size);
    map.style = style;
    width
}

fn spread_names(net: &Network, graph: &Graph, best: &mut Candidate, options: &Options, limit: f64) {
    let size = options.text_size;
    if !best.map.labels.iter().any(|l| l.angle != 0.) {
        return;
    }
    let mut fixed = interchanges(graph, graph.nodes.len());
    crate::space::compact::walking::pin_cycles(net, graph, &mut fixed);
    let mut trial = best.map.clone();
    if !spread(&mut trial, graph, &fixed, size) {
        return;
    }
    let sheet = Sheet::for_retry(net, graph, &mut trial, options, false);
    let mut sites = sheet.sites();
    sheet.stagger(&mut sites);
    if sites.iter().enumerate().any(|(i, s)| {
        let moved = best.map.stations[i].at != sheet.map.stations[i].at;
        (moved && (s.hits_walk || sites.iter().enumerate().any(|(j, b)| i != j && s.conflicts(b, 0.51 * sheet.u))))
            || !sheet.owns(i, s)
    }) {
        return;
    }
    drop(sheet);
    trial.labels = sites.into_iter().map(|s| s.label).collect();
    let mut report = quality::measure_geometry(net, graph, &trial, size);
    rows::measure(&trial.labels, size, &mut report);
    if report.hard_violations != 0
        || report.crowded_name_pairs != 0
        || report.ring_error != best.report.ring_error
        || report.horizontal_ratio <= best.report.horizontal_ratio
        || report.score < best.report.score
        || schematic_width(&mut trial, size) > limit
    {
        return;
    }
    if drawable(net, graph, options, &trial, &mut report) {
        best.map = trial;
        best.report = report;
    }
}

// All renderers must still be able to draw the same stations and walks.
fn drawable(net: &Network, graph: &Graph, options: &Options, trial: &Map, report: &mut quality::Report) -> bool {
    let page = svg::page_details(trial, options.text_size, None);
    if !trial.protected_walks.iter().all(|p| page.walks.contains(p)) {
        return false;
    }
    report.label_fill = page.label_fill(None);
    let transit = Options { style: Style::Transit, ..options.clone() };
    let mut check = Candidate { map: trial.clone(), report: report.clone(), lost: vec![], crowded: vec![] };
    crate::label::restyle(net, graph, &transit, &mut check).is_ok()
}

// A dash belongs to the first row. Test actual advances rather than
// treating narrow letters and ideographs as equal-width characters.
fn orphan(tail: &str) -> bool {
    !tail.is_empty() && tail.chars().take(4).count() <= 3 && tail.chars().all(|c| c.is_alphabetic() && !cjk(c))
}

fn balanced(rows: [&str; 2]) -> bool {
    if orphan(rows[1]) {
        return false;
    }
    let [a, b] = rows.map(|s| text_width(s, 1.));
    a.max(b) <= 2. * a.min(b) + 1e-7
}

fn breaks(word: &str) -> Vec<[&str; 2]> {
    splits(word).into_iter().filter(|r| balanced(*r)).collect()
}

fn splits(word: &str) -> Vec<[&str; 2]> {
    let mut choices = Vec::new();
    let dash = ['-', '‐', '‑', '–', '—'];
    for (i, c) in word.char_indices() {
        if !c.is_whitespace() && !dash.contains(&c) {
            continue;
        }
        let cut = i + c.len_utf8();
        let rows = [word[..cut].trim_end(), word[cut..].trim_start()];
        if rows[1].starts_with(dash)
            || choices.last() == Some(&rows)
            || rows.iter().any(|row| row.chars().filter(|c| c.is_alphanumeric()).nth(1).is_none())
        {
            continue;
        }
        choices.push(rows);
    }
    if word.chars().any(cjk) {
        if let Some(rows) = pair(word, true) {
            if !choices.contains(&rows) {
                choices.push(rows);
            }
        }
        // Keep common facility and street terms intact. A numbered
        // street may have a district before the number, or a direction
        // after it. Never split a sequence of digits.
        let suffixes = [
            "体育馆",
            "动物园",
            "图书馆",
            "经济区",
            "纪念馆",
            "路口",
            "客运站",
            "車站",
            "園區",
            "航廈",
            "中央",
            "川端",
            "공원앞",
            "입구",
            "구청",
            "시장",
            "종합운동장",
        ];
        for (i, c) in word.char_indices().skip(1) {
            let (prefix, suffix) = word.split_at(i);
            let street = suffix.ends_with(['路', '街', '道']);
            let n = suffix.chars().count();
            let numbered = "一二三四五六七八九十".contains(c) && ((n == 3 && street) || (n == 2 && suffix.ends_with('院')));
            let district = n == 3 && (suffix.ends_with(['町', '前']) || suffix.ends_with("が丘"));
            let directional = "东西南北中".contains(c) && n == 2 && (street || suffix.ends_with('站'));
            let block = prefix.ends_with(|c: char| c.is_ascii_digit()) && cjk(c) && suffix.ends_with(['東', '西', '南', '北']);
            if (prefix.ends_with(['·', '・']) || numbered || district || directional || block || suffixes.contains(&suffix))
                && prefix.chars().nth(1).is_some()
                && n >= 2
                && !choices.contains(&[prefix, suffix])
            {
                choices.push([prefix, suffix]);
            }
        }
    }
    let balance = |rows: &[&str; 2]| {
        let [a, b] = rows.map(|s| text_width(s, 1.));
        (a - b).abs() / (a + b)
    };
    choices.retain(|r| balance(r) < 0.55 && !orphan(r[1]));
    choices.sort_by(|a, b| balance(a).total_cmp(&balance(b)));
    choices
}

impl<'a> Sheet<'a> {
    pub(super) fn for_retry(net: &'a Network, graph: &Graph, map: &'a mut Map, options: &Options, bound_edges: bool) -> Self {
        let size = options.text_size;
        let paint = svg::StationInk::new(map, size);
        let words = (0..map.stations.len())
            .map(|i| name(&net.stations[graph.nodes[i].station.unwrap()], &options.language).trim())
            .collect();
        let extent = if bound_edges {
            map.stations.iter().fold([f64::INFINITY, f64::NEG_INFINITY], |[l, h], s| [l.min(s.at[0] - 1.5), h.max(s.at[0] + 1.5)])
        } else {
            [f64::NEG_INFINITY, f64::INFINITY]
        };
        Self {
            map,
            words,
            size,
            paint,
            extent,
            u: 0.128 * map.pen_scale(),
            safe: Box::new(quality::name_clearance(map, size)),
            rough: Default::default(),
        }
    }

    fn sites(&self) -> Vec<Site> {
        self.map.labels.iter().enumerate().map(|(i, l)| self.site(i, l.clone())).collect()
    }

    fn trial(&self, i: usize, label: &Label, far: bool) -> Option<Site> {
        if !(self.safe)(i, label) {
            return None;
        }
        let s = self.site(i, label.clone());
        if s.printed.iter().any(|r| r.center[0] - r.half[0] < self.extent[0] || r.center[0] + r.half[0] > self.extent[1]) {
            return None;
        }
        if s.hits_walk || (!far && s.cost >= 150.) || !self.owns(i, &s) {
            return None;
        }
        Some(s)
    }

    // Keep the first/last glyph at the inside corner. A short first
    // row can also sit beside an arm with the longer row below it.
    fn horizontal(&self, i: usize, l: Label, far: bool, fits: impl FnMut(&Site) -> bool) -> Option<Site> {
        self.positions(i, l, if far { f64::INFINITY } else { 2.5 }, fits)
    }
    fn positions(&self, i: usize, mut l: Label, limit: f64, mut fits: impl FnMut(&Site) -> bool) -> Option<Site> {
        let far = limit > 2.5;
        let [x, y] = self.map.stations[i].at;
        let em = l.size(self.size);
        let extra = LEADING * em * (l.text.len() - 1) as f64;
        let widths: Vec<_> = l.text.iter().map(|r| text_width(r, em) * 0.5).collect();
        let half = widths.iter().copied().fold(0., f64::max);
        l.angle = 0.;
        // Reject track contacts using the nearby strokes before the
        // complete map and painted ownership checks.
        let reach = half * 2. + extra + em + 11. * self.u;
        let strokes: Vec<_> = self
            .map
            .tracks
            .iter()
            .flat_map(|t| t.points.array_windows().map(move |&edge| (edge, t.lines.len())))
            .filter(|([a, b], _)| {
                a[0].min(b[0]) <= x + reach
                    && a[0].max(b[0]) >= x - reach
                    && a[1].min(b[1]) <= y + reach
                    && a[1].max(b[1]) >= y - reach
            })
            .map(|(edge, n)| (edge, HALF_LINE * self.map.pen_scale() * n as f64 - 1e-6))
            .collect();
        let blocks: Vec<Vec<_>> = widths
            .iter()
            .map(|&w| {
                let rect = Rect { center: [x, y], axis: EAST, half: [w, em * 0.5] };
                strokes
                    .iter()
                    .filter_map(|&([a, b], radius)| {
                        Some(Blocked::new(
                            rect,
                            &Stroke { a, b, radius: radius - PAD, normal: normal(unit(sub(b, a))?), ends: [None; 2] },
                        ))
                    })
                    .collect()
            })
            .collect();
        let mut offer = |sx: f64, dx: f64, dy: f64| {
            l.anchor = if sx > 0. {
                Anchor::Start
            } else if sx < 0. {
                Anchor::End
            } else {
                Anchor::Middle
            };
            l.at = [x + dx, y + dy + 0.3 * em - extra * 0.5];
            for (k, &w) in widths.iter().enumerate() {
                if blocks[k].iter().any(|r| r.contains(dx + sx * w, dy - extra * 0.5 + k as f64 * LEADING * em)) {
                    return None;
                }
            }
            self.trial(i, &l, far).filter(|s| fits(s))
        };
        let h = 0.5 * (em + extra);
        for g in [1.565, 1.66, 1.85, 2.05, 2.22, 2.38, 2.49, 2.8, 3.15, 3.55, 4., 4.6, 5.3, 6., 6.9, 8., 9.4, 10.8] {
            if g > limit {
                break;
            }
            let r = self.u * g;
            for sx in [-1., 1.] {
                for sy in [-1., 1.] {
                    for (a, b) in [(0.7072, 0.7072), (0.89, 0.456), (0.456, 0.89), (0.97, 0.244), (0.244, 0.97)] {
                        if let Some(site) = offer(sx, sx * r * a, sy * (h + r * b)) {
                            return Some(site);
                        }
                    }
                }
            }
            for sign in [-1., 1.] {
                for t in
                    [0., -0.25, 0.25, -0.5, 0.5, -0.75, 0.75, -1., 1., -0.125, 0.125, -0.375, 0.375, -0.625, 0.625, -0.875, 0.875]
                {
                    if let Some(s) = offer(0., t * half, sign * (h + r)).or_else(|| offer(sign, sign * r, t * h)) {
                        return Some(s);
                    }
                    if extra > 0. {
                        if let Some(s) = offer(sign, sign * half * (t - 1.), sign * (h + r))
                            .or_else(|| offer(-sign, -sign * half * (t - 1.), sign * (h + r)))
                        {
                            return Some(s);
                        }
                    }
                }
            }
        }
        if limit.is_infinite() && (widths.len() > 1 || self.words[i].chars().any(cjk) || half > 1.0) {
            // At a diagonal junction the clear wedge can intersect only
            // a narrow range of offsets between the standard bearings.
            for d in 4..=22 {
                let r = 0.5 * self.u * d as f64;
                for k in 0..=d {
                    let t = k as f64 / d as f64;
                    for sx in [-1., 1.] {
                        for sy in [-1., 1.] {
                            if let Some(s) = offer(sx, sx * r * t, sy * (h + r * (1. - t))) {
                                return Some(s);
                            }
                            if extra > 0. && d < 15 {
                                if let Some(s) = offer(sx, -sx * half * t, sy * (h + r)).or_else(|| offer(sx, sx * r, sy * t * h))
                                {
                                    return Some(s);
                                }
                            }
                        }
                    }
                }
            }
        }
        None
    }

    fn seek(&self, sites: &mut [Site], i: usize, l: Label, far: bool, exchange: bool) -> bool {
        let space = 0.5001 * self.u;
        let reach = text_width(self.words[i], l.size(self.size)) + self.u * 12.;
        let near: Vec<_> = sites
            .iter()
            .enumerate()
            .filter_map(|(j, b)| {
                (i != j && b.boxes.iter().any(|r| r.distance2(self.map.stations[i].at) < reach * reach)).then_some(j)
            })
            .collect();
        let mut blocked = Vec::new();
        let mut pairs = Vec::new();
        let direct = self.horizontal(i, l, far, |s| {
            let mut hits = near.iter().copied().filter(|&j| s.conflicts(&sites[j], space));
            let Some(j) = hits.next() else {
                return true;
            };
            if exchange {
                if let Some(k) = hits.next() {
                    if far && hits.next().is_none() && pairs.len() < 3 && !pairs.iter().any(|&(a, b, _)| a == j && b == k) {
                        pairs.push((j, k, s.label.clone()));
                    }
                } else if blocked.len() < 5 && !blocked.iter().any(|&(k, _)| j == k) {
                    blocked.push((j, s.label.clone()));
                }
            }
            false
        });
        if let Some(s) = direct {
            sites[i] = s;
            return true;
        }
        for (j, label) in blocked {
            let trial = self.site(i, label);
            let other = self.horizontal(j, sites[j].label.clone(), sites[j].cost >= 150., |s| {
                !trial.conflicts(s, space) && sites.iter().enumerate().all(|(k, b)| i == k || j == k || !s.conflicts(b, space))
            });
            if let Some(s) = other {
                sites[i] = trial;
                sites[j] = s;
                return true;
            }
        }
        // Both neighbouring names may occupy the only clear quadrant.
        // Commit the three choices together so a failed exchange leaves no gap.
        for (a, b, label) in pairs {
            let trial = self.site(i, label);
            let clear = |s: &Site| {
                !trial.conflicts(s, space)
                    && sites.iter().enumerate().all(|(k, t)| k == i || k == a || k == b || !s.conflicts(t, space))
            };
            for (j, k) in [(a, b), (b, a)] {
                let Some(first) = self.horizontal(j, sites[j].label.clone(), false, clear) else {
                    continue;
                };
                let Some(last) = self.horizontal(k, sites[k].label.clone(), false, |s| clear(s) && !first.conflicts(s, space))
                else {
                    continue;
                };
                sites[i] = trial;
                sites[j] = first;
                sites[k] = last;
                return true;
            }
        }
        false
    }

    // A row of identical signs should keep one setting. Namesakes
    // elsewhere on the map can use independent line breaks.
    fn repeated(&self, i: usize) -> bool {
        let [x, y] = self.map.stations[i].at;
        if !self.words.iter().enumerate().any(|(j, &word)| j != i && word == self.words[i]) {
            return false;
        }
        let mut row = self
            .map
            .stations
            .iter()
            .enumerate()
            .filter(|(_, s)| (s.at[1] - y).abs() < 1e-8)
            .map(|(j, s)| (s.at[0], j))
            .collect::<Vec<_>>();
        row.sort_unstable_by(|a, b| a.0.total_cmp(&b.0));
        let same = |&(_, j): &(f64, usize)| self.words[j] == self.words[i];
        row.windows(3).any(|group| group[0].0 <= x && x <= group[2].0 && group.iter().all(same))
    }

    fn reflow(&self, sites: &mut [Site]) {
        let mut order: Vec<_> = (0..sites.len())
            .filter(|&i| {
                let s = &sites[i];
                s.label.angle != 0. || s.cost >= 150. || s.label.text.len() > 1
            })
            .collect();
        order.sort_by(|&a, &b| text_width(self.words[b], 1.).total_cmp(&text_width(self.words[a], 1.)));
        let wide = self.words.iter().filter(|w| w.chars().any(cjk)).count() > sites.len() / 2;
        let mut remaining = sites.iter().filter(|s| s.label.text.len() > 1).count()
            + if sites.iter().filter(|s| s.label.angle != 0.).count() * 10 > sites.len() && sites.len() > 180 {
                sites.len() / 14
            } else {
                (sites.len() + 14) / 64
            };
        // Exhaust the near, unbroken positions before spending any of
        // the limited second rows or increasing the station-to-text gap.
        for &i in &order {
            let mut single = sites[i].label.clone();
            single.text = vec![self.words[i].to_owned()];
            if self.seek(sites, i, single, sites[i].cost >= 150. && sites[i].label.text.len() > 1, true) {
                continue;
            }
            if sites[i].label.text.len() == 2 && sites[i].cost >= 150. {
                self.seek(sites, i, sites[i].label.clone(), false, true);
            }
        }
        remaining = remaining.saturating_sub(sites.iter().filter(|s| s.label.text.len() > 1).count());
        for i in order {
            if sites[i].label.angle == 0. {
                continue;
            }
            let l = sites[i].label.clone();
            let allow = wide
                || sites[i].cost >= 150.
                || (sites.len() > 240 && (self.words[i].chars().count() >= 11 || sites.len() > 400));
            if l.text.len() == 1 && ((remaining == 0 && !wide) || self.repeated(i)) {
                if allow {
                    self.seek(sites, i, l, true, true);
                }
                continue;
            }
            let mut choices = splits(self.words[i]);
            if l.text.len() == 2 && !choices.contains(&[&l.text[0], &l.text[1]]) {
                choices.push([&l.text[0], &l.text[1]]);
            }
            for far in [false, true] {
                if far && !allow {
                    break;
                }
                if far && self.seek(sites, i, l.clone(), true, true) {
                    break;
                }
                for rows in &choices {
                    if far && rows.as_slice() == l.text.as_slice() {
                        continue;
                    }
                    let mut wrapped = l.clone();
                    wrapped.text = rows.map(str::to_string).into();
                    if self.seek(sites, i, wrapped, far, true) {
                        if l.text.len() == 1 {
                            remaining = remaining.saturating_sub(1);
                        }
                        break;
                    }
                }
                if sites[i].label.angle == 0. {
                    break;
                }
            }
        }
    }
}

fn typeset(net: &Network, graph: &Graph, best: &mut Candidate, options: &Options, limit: f64) {
    let map = &mut best.map;
    if !map.labels.iter().any(|l| l.angle != 0. || l.text.len() > 1) {
        return;
    }
    let size = options.text_size;
    let sheet = Sheet::for_retry(net, graph, map, options, true);
    let mut sites = sheet.sites();
    sheet.reflow(&mut sites);
    drop(sheet);
    if !sites.iter().zip(&map.labels).any(|(s, l)| s.label.angle != l.angle || s.label.text != l.text || s.label.at != l.at) {
        return;
    }
    let old = std::mem::replace(&mut map.labels, sites.into_iter().map(|s| s.label).collect());
    let mut report = quality::measure_geometry(net, graph, map, size);
    rows::measure(&map.labels, size, &mut report);
    if report.hard_violations != 0
        || report.crowded_name_pairs != 0
        || report.score + 0.4 < best.report.score
        || schematic_width(map, size) > limit
    {
        map.labels = old;
        return;
    }
    report.label_fill = svg::page_details(map, size, None).label_fill(None);
    best.report = report;
}

// Only change the drawing when the new corridor admits the requested
// horizontal name. Check other names again because even an unchanged
// neighbour can acquire a closer station after a run moves.
fn try_run(net: &Network, graph: &Graph, options: &Options, map: &mut Map, i: usize) -> bool {
    let sheet = Sheet::for_retry(net, graph, map, options, false);
    let mut sites = sheet.sites();
    let mut label = sites[i].label.clone();
    let wide = sheet.words[i].chars().any(cjk);
    let far = sites[i].cost >= 150. || wide;
    if !sheet.seek(&mut sites, i, label.clone(), far, true) {
        if label.text.len() == 1 && (!wide || sheet.repeated(i)) {
            return false;
        }
        for parts in splits(sheet.words[i]) {
            if parts == sites[i].label.text.as_slice() {
                continue;
            }
            label.text = parts.map(str::to_string).into();
            if sheet.seek(&mut sites, i, label.clone(), far, true) {
                break;
            }
        }
    }
    if sites[i].label.angle != 0. {
        return false;
    }
    for j in 0..sites.len() {
        if i == j {
            continue;
        }
        let s = &sites[j];
        let displaced = !sheet.owns(j, s)
            || s.hits_walk
            || !(sheet.safe)(j, &s.label)
            || sites[..j].iter().any(|b| s.conflicts(b, 0.5 * sheet.u - 1e-7));
        if displaced && !sheet.seek(&mut sites, j, sheet.map.labels[j].clone(), false, false) {
            return false;
        }
    }
    drop(sheet);
    map.labels = sites.into_iter().map(|s| s.label).collect();
    true
}

pub(super) fn finish(net: &Network, graph: &Graph, best: &mut Candidate, options: &Options, width_limit: Option<f64>) {
    let size = options.text_size;
    if best.map.labels.iter().any(|l| l.angle != 0. || l.text.len() > 1) {
        let limit = width_limit.unwrap_or_else(|| 1.03 * schematic_width(&mut best.map, size));
        spread_names(net, graph, best, options, limit);
        typeset(net, graph, best, options, limit);
        move_runs(net, graph, best, options, limit);
    }
    recover(net, graph, best, options, width_limit);
    // Keep one width budget across the final row passes. Moving an end
    // name can displace the classic legend without widening the schematic
    // trial. On a folded sheet this can consume the whole gain in type.
    let folded =
        (!best.map.folded_arms.is_empty()).then(|| (best.clone(), 1.03 * svg::page_details(&best.map, size, None).size[0]));
    sequences::arrange(net, graph, best, options);
    separation::finish(net, graph, best, options);
    sides::finish(net, graph, best, options);
    if let Some((prior, limit)) = folded {
        if svg::page_details(&best.map, size, None).size[0] > limit {
            *best = prior.clone();
            sides::finish(net, graph, best, options);
            if svg::page_details(&best.map, size, None).size[0] > limit {
                // Discard just the side change, keeping the folded geometry.
                *best = prior;
            }
        }
    }
}

impl Sheet<'_> {
    fn reach(&self, i: usize, site: &Site) -> (f64, Point) {
        let p = self.paint.center(i);
        let row = site.printed.iter().min_by(|a, b| a.distance2(p).total_cmp(&b.distance2(p))).unwrap();
        (row.distance2(p).sqrt() / self.u, row.closest(p))
    }

    fn recover(&self, sites: &mut [Site]) -> bool {
        // Identical signs have no competing spelling to disambiguate.
        // Keep their common setting, including on a regular grid.
        if self.words.windows(2).all(|pair| pair[0] == pair[1]) {
            return false;
        }
        let mut order = Vec::new();
        for (i, site) in sites.iter().enumerate() {
            let (d, q) = self.reach(i, site);
            if d <= 2.5 + 1e-7 {
                continue;
            }
            let p = self.paint.center(i);
            let mut priority = 2;
            for (j, b) in sites.iter().enumerate() {
                if i == j {
                    continue;
                }
                for r in &b.printed {
                    if r.distance2(p) < math::square(d * self.u) {
                        priority = priority.min(if r.intersects_track([p, q], -PAD) { 0 } else { 1 });
                    }
                }
            }
            order.push((priority, d, i));
        }
        order.sort_by(|a, b| a.0.cmp(&b.0).then(b.1.total_cmp(&a.1)));
        if order.is_empty() {
            return false;
        }
        let mut changed = false;
        for &(priority, _, i) in &order {
            let l = sites[i].label.clone();
            if self.reach(i, &sites[i]).0 <= 2.5 {
                continue;
            }
            if self.seek(sites, i, l.clone(), false, true) {
                changed = true;
                continue;
            }
            if (priority == 2 || (priority == 1 && self.reach(i, &sites[i]).0 < 4.5)) && l.text.len() == 1 {
                continue;
            }
            for pair in splits(self.words[i]) {
                if pair.as_slice() == l.text.as_slice() {
                    continue;
                }
                let mut wrap = l.clone();
                wrap.text = pair.map(str::to_string).into();
                if self.seek(sites, i, wrap, false, true) {
                    changed = true;
                    break;
                }
            }
        }
        for &(priority, _, i) in &order {
            let (d, _) = self.reach(i, &sites[i]);
            if d <= 2.5 {
                continue;
            }
            let mut labels = vec![sites[i].label.clone()];
            if priority == 0 || (priority == 1 && d > 4.5) || labels[0].text.len() == 2 {
                for pair in splits(self.words[i]) {
                    if pair.as_slice() != labels[0].text.as_slice() {
                        let mut l = labels[0].clone();
                        l.text = pair.map(str::to_string).into();
                        labels.push(l);
                    }
                }
            }
            let near = self.local(i, sites);
            for l in &labels {
                if self.clear_path(sites, i, l.clone(), &near, 2.5) {
                    changed = true;
                    break;
                }
            }
            if self.reach(i, &sites[i]).0 <= 2.5 {
                continue;
            }
            if priority <= 1 && self.clear_path(sites, i, sites[i].label.clone(), &near, d.min(10.8)) {
                changed = true;
            }
        }
        // If the owner has no usable alternative, move the intervening
        // word instead. Keep the sight line clear during the move.
        for &(priority, _, i) in &order {
            if priority != 0 {
                continue;
            }
            let (d, q) = self.reach(i, &sites[i]);
            if d <= 2.5 {
                continue;
            }
            let p = self.paint.center(i);
            for j in self.local(i, sites) {
                if !sites[j].printed.iter().any(|r| r.intersects_track([p, q], -PAD)) {
                    continue;
                }
                let near = self.local(j, sites);
                let free = |b: &Site| {
                    !b.printed.iter().any(|r| r.intersects_track([p, q], -PAD))
                        && near.iter().all(|&k| !b.conflicts(&sites[k], self.u * 0.5001))
                };
                let mut l = sites[j].label.clone();
                let mut other = self.horizontal(j, l.clone(), false, free);
                if other.is_none() && l.text.len() == 1 {
                    for pair in splits(self.words[j]) {
                        l.text = pair.map(str::to_string).into();
                        other = self.horizontal(j, l.clone(), false, free);
                        if other.is_some() {
                            break;
                        }
                    }
                }
                if other.is_none() {
                    let mut l = sites[j].label.clone();
                    let base = l.at;
                    'outer: for step in 1..=16 {
                        for axis in [[1., 0.], [-1., 0.], [0., 1.], [0., -1.]] {
                            l.at = offset(base, axis, 0.25 * self.u * step as f64, 0.);
                            other = self.trial(j, &l, false).filter(free);
                            if other.is_some() {
                                break 'outer;
                            }
                        }
                    }
                }
                if let Some(b) = other {
                    sites[j] = b;
                    changed = true;
                }
            }
        }
        for &(priority, _, i) in &order {
            if priority == 0 && self.stagger_diagonal(sites, i) {
                changed = true;
            }
        }
        // Reclaim second rows after the exchanges, when space may have
        // opened up. Neither the name nor its neighbour may move far.
        if sites.len() > 250 {
            return changed;
        }
        for i in 0..sites.len() {
            if sites[i].label.text.len() < 2 || self.repeated(i) {
                continue;
            }
            let mut l = sites[i].label.clone();
            l.text = vec![self.words[i].to_owned()];
            if self.seek(sites, i, l, false, true) {
                changed = true;
            }
        }
        changed
    }

    // Where one word lies behind another on a diagonal, try a small
    // group of parallel baselines normal to the run. Move only words
    // displaced by a preceding row, when clearing the original sight line.
    fn stagger_diagonal(&self, sites: &mut [Site], i: usize) -> bool {
        let (d, q) = self.reach(i, &sites[i]);
        let p = self.paint.center(i);
        let blocked = |b: &Site| b.printed.iter().any(|r| r.intersects_track([p, q], -PAD));
        if d <= 2.5 || !sites.iter().enumerate().any(|(j, b)| j != i && blocked(b)) {
            return false;
        }
        let axis = [std::f64::consts::FRAC_1_SQRT_2, -std::f64::consts::FRAC_1_SQRT_2];
        for sign in [1., -1.] {
            for t in [0., 0.3, -0.3, 0.5, -0.5] {
                for gap in [1.6, 1.85, 2.2, 2.49] {
                    let mut group = vec![i];
                    let mut trial = Vec::<Site>::new();
                    while group.len() <= 8 && trial.len() < group.len() {
                        let j = group[trial.len()];
                        if j != i {
                            // End the chain as soon as a horizontal position
                            // clears both the new rows and the untouched ones.
                            let free = |b: &Site| {
                                !trial.iter().any(|v| v.conflicts(b, 0.5001 * self.u))
                                    && sites
                                        .iter()
                                        .enumerate()
                                        .all(|(k, v)| group.contains(&k) || !v.conflicts(b, 0.5001 * self.u))
                            };
                            if let Some(b) = self.horizontal(j, sites[j].label.clone(), false, free) {
                                trial.push(b);
                                continue;
                            }
                        }
                        let mut l = sites[j].label.clone();
                        let em = l.size(self.size);
                        l.angle = -45.;
                        l.anchor = if sign > 0. { Anchor::Start } else { Anchor::End };
                        let row = 0.3 + t - 0.5 * LEADING * (l.text.len() - 1) as f64;
                        l.at = offset(self.map.stations[j].at, axis, sign * gap * self.u, em * row);
                        let Some(b) = self.trial(j, &l, false) else { break };
                        let hits = |other: &Site| b.conflicts(other, 0.5001 * self.u);
                        if trial.iter().any(hits) {
                            break;
                        }
                        for (k, other) in sites.iter().enumerate() {
                            if !group.contains(&k) && hits(other) {
                                group.push(k);
                            }
                        }
                        trial.push(b);
                    }
                    // Only carry a longer staircase through a straight run
                    // of short CJK names with full-width glyphs.
                    let compact = group.iter().zip(&trial).filter(|(_, s)| s.label.angle != 0.).all(|(&j, s)| {
                        let along = dot(sub(self.map.stations[j].at, self.map.stations[i].at), axis);
                        along.abs() < 1e-7
                            && self.words[j].chars().all(cjk)
                            && s.boxes.iter().all(|r| r.half[0] <= 5.1 * r.half[1])
                    });
                    if trial.len() == group.len() && (compact || trial.iter().filter(|s| s.label.angle != 0.).count() <= 1) {
                        for (j, b) in group.into_iter().zip(trial) {
                            sites[j] = b;
                        }
                        return true;
                    }
                }
            }
        }
        false
    }

    fn local(&self, i: usize, sites: &[Site]) -> Vec<usize> {
        let reach = text_width(self.words[i], sites[i].label.size(self.size)) + self.u * 15.;
        sites
            .iter()
            .enumerate()
            .filter_map(|(j, b)| {
                (i != j && b.boxes.iter().any(|r| r.distance2(self.map.stations[i].at) < reach * reach)).then_some(j)
            })
            .collect()
    }

    fn clear_path(&self, sites: &mut [Site], i: usize, l: Label, near: &[usize], limit: f64) -> bool {
        let space = 0.5001 * self.u;
        let p = self.paint.center(i);
        let mut attempts = 0;
        let mut changes = vec![];
        let mut seen = Vec::new();
        let direct = self.positions(i, l, limit, |s| {
            let (d, q) = self.reach(i, s);
            if d > limit {
                return false;
            }
            let hit = |b: &Site| s.conflicts(b, space) || b.printed.iter().any(|r| r.intersects_track([p, q], -PAD));
            let mut blocked = near.iter().copied().filter(|&j| hit(&sites[j]));
            let Some(j) = blocked.next() else { return true };
            let k = blocked.next();
            if attempts >= 24 || blocked.next().is_some() {
                return false;
            }
            let key = (j, k, s.label.anchor, s.label.at[0] > p[0], s.label.at[1] > p[1]);
            if seen.contains(&key) {
                return false;
            }
            seen.push(key);
            attempts += 1;
            let mut pending = Vec::<(usize, Site)>::new();
            for n in [Some(j), k].into_iter().flatten() {
                let others = self.local(n, sites);
                let free = |other: &Site| {
                    !hit(other)
                        && pending.iter().all(|(_, a)| !a.conflicts(other, space))
                        && others.iter().all(|&m| m == i || m == j || Some(m) == k || !sites[m].conflicts(other, space))
                };
                let b = &sites[n];
                let bound = self.reach(n, b).0.max(2.5);
                let mut other = self.positions(n, b.label.clone(), bound, free);
                if other.is_none() && b.label.text.len() == 1 && limit <= 2.5 && self.reach(i, &sites[i]).0 > 4. {
                    for pair in splits(self.words[n]) {
                        let mut wrap = b.label.clone();
                        wrap.text = pair.map(str::to_string).into();
                        other = self.positions(n, wrap, bound, free);
                        if other.is_some() {
                            break;
                        }
                    }
                }
                let Some(other) = other else { return false };
                pending.push((n, other));
            }
            changes = pending;
            true
        });
        if let Some(s) = direct {
            sites[i] = s;
            for (j, b) in changes {
                sites[j] = b
            }
            return true;
        }
        false
    }
}

// A later exchange can put a different name between a station and its
// label. Revisit these first, including sheets with no slopes left.
fn recover(net: &Network, graph: &Graph, best: &mut Candidate, options: &Options, width_limit: Option<f64>) {
    let map = &mut best.map;
    let size = options.text_size;
    let sheet = Sheet::for_retry(net, graph, map, options, false);
    let mut sites = sheet.sites();
    if !sheet.recover(&mut sites) {
        return;
    }
    drop(sheet);
    let limit = width_limit.unwrap_or_else(|| 1.03 * schematic_width(map, size));
    let old = std::mem::replace(&mut map.labels, sites.into_iter().map(|s| s.label).collect());
    let mut report = quality::measure_geometry(net, graph, map, size);
    rows::measure(&map.labels, size, &mut report);
    if report.hard_violations != 0 || report.crowded_name_pairs != 0 || schematic_width(map, size) > limit {
        map.labels = old;
        return;
    }
    report.label_fill = svg::page_details(map, size, None).label_fill(None);
    best.report = report;
}

fn move_runs(net: &Network, graph: &Graph, best: &mut Candidate, options: &Options, limit: f64) {
    use crate::space::compact::slide::Runs;
    let mut ids: Vec<_> = best.map.labels.iter().enumerate().filter_map(|(i, l)| (l.angle != 0.).then_some(i)).collect();
    if ids.is_empty() {
        return;
    }
    let hubs = interchanges(graph, best.map.stations.len());
    ids.sort_by_key(|&i| !hubs[i]);
    let Some(mut runs) = Runs::new(net, graph, &best.map) else {
        return;
    };
    let floor = best.report.score - 0.32;
    let mut attempts = 0;
    let size = options.text_size;
    for i in ids {
        if best.map.labels[i].angle == 0. {
            continue;
        }
        let mut n = 0;
        let l = &best.map.labels[i];
        let wide = l.text.iter().any(|row| row.chars().any(cjk));
        let width = l.text.iter().map(|row| text_width(row, l.size(size))).fold(0., f64::max);
        let target = if wide {
            let word = name(&net.stations[graph.nodes[i].station.unwrap()], &options.language).trim();
            splits(word)
                .iter()
                .map(|rows| rows.iter().map(|t| text_width(t, l.size(size))).fold(0., f64::max))
                .fold(width, f64::min)
        } else {
            width
        };
        let edges = runs.nearby(i, 2.);
        let shifts =
            [0.5, -0.5, 0.75, -0.75, 1., -1.].into_iter().flat_map(|value| edges.iter().take(8).map(move |&e| (e, value)));
        let neighbours = if wide { runs.clearance(&best.map, i) } else { Vec::new() };
        let trials = neighbours
            .into_iter()
            .chain(runs.widen(&best.map, i, target))
            .chain(shifts.filter_map(|(edge, offset)| runs.moved(&best.map, edge, offset)));
        let mut accepted = None;
        for mut trial in trials {
            n += 1;
            attempts += 1;
            if attempts > if wide { 32 } else { 7 } {
                return;
            }
            if n > if wide { 16 } else { 3 } {
                break;
            }
            if !try_run(net, graph, options, &mut trial, i) {
                continue;
            }
            let mut report = quality::measure_geometry(net, graph, &trial, size);
            rows::measure(&trial.labels, size, &mut report);
            if report.hard_violations != 0
                || report.crowded_name_pairs != 0
                || report.ring_error != best.report.ring_error
                || report.score < floor
                || report.short_bends > best.report.short_bends
                || report.bends != best.report.bends
                || schematic_width(&mut trial, size) > limit
            {
                continue;
            }
            if !drawable(net, graph, options, &trial, &mut report) {
                continue;
            }
            accepted = Some((trial, report));
            break;
        }
        if let Some((map, report)) = accepted {
            best.map = map;
            best.report = report;
            let Some(next) = Runs::new(net, graph, &best.map) else { return };
            runs = next;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{MapStation, Track};

    fn fixture(points: &[Point], edges: &[[usize; 2]]) -> Map {
        let stations = points.iter().enumerate().map(|(i, &at)| MapStation { id: i.to_string(), at, lines: vec![0] }).collect();
        let tracks = edges.iter().map(|&[a, b]| Track { points: vec![points[a], points[b]], lines: vec![0] }).collect();
        let labels = points
            .iter()
            .enumerate()
            .map(|(i, &[x, y])| Label {
                station: i.to_string(),
                text: vec!["M".into()],
                at: [x, y - 0.3],
                anchor: Anchor::Middle,
                ..Label::default()
            })
            .collect();
        Map { stations, tracks, labels, lines: vec![Default::default()], ..Map::default() }
    }

    fn retry(map: &mut Map, transfers: &[bool]) -> Vec<Label> {
        let size = 0.3;
        let paint = svg::StationInk::new(map, size);
        let sheet = Sheet {
            map,
            words: vec![],
            size,
            u: 0.128,
            paint,
            extent: [f64::NEG_INFINITY, f64::INFINITY],
            safe: Box::new(quality::name_clearance(map, size)),
            rough: Default::default(),
        };
        let mut sites: Vec<_> = map.labels.iter().enumerate().map(|(i, l)| sheet.site(i, l.clone())).collect();
        sheet.level(&mut sites, transfers);
        sites.into_iter().map(|s| s.label).collect()
    }

    #[test]
    fn hub_starts_or_ends_a_level_name_inside_a_free_quadrant() {
        let mut map = fixture(&[[0., 0.], [-3., 0.], [3., 0.], [0., -3.], [0., 3.]], &[[0, 1], [0, 2], [0, 3], [0, 4]]);
        map.labels[0].angle = -45.;
        map.labels[0].text = vec!["Central".into()];
        let labels = retry(&mut map, &[true, false, false, false, false]);
        let hub = &labels[0];
        assert_eq!(hub.angle, 0.);
        assert_ne!(hub.anchor, Anchor::Middle);
        assert!(hub.at[0].abs() > 0.08);
        assert!(quality::name_clearance(&map, 0.3)(0, hub));
        assert_eq!(hub.text, map.labels[0].text);
        assert_eq!(hub.font_scale, map.labels[0].font_scale);
    }

    #[test]
    fn neighbours_share_a_short_horizontal_interval_on_opposite_sides() {
        let mut map = fixture(&[[0., 0.], [1.15, 0.]], &[[0, 1]]);
        for l in &mut map.labels {
            l.text = vec!["中央公園駅".into()];
        }
        map.labels[0].angle = -45.;
        let labels = retry(&mut map, &[false, false]);
        assert!(labels.iter().all(|l| l.angle == 0.));
        assert!(labels[0].at[1] * labels[1].at[1] < 0.);
        assert!(labels.iter().enumerate().all(|(i, l)| quality::name_clearance(&map, 0.3)(i, l)));
    }

    #[test]
    fn borrow_from_both_outer_intervals_without_widening_the_run() {
        let edges = [[0, 1], [1, 2], [2, 3], [3, 4]];
        let mut map = fixture(&[[-4., 0.], [-1., 0.], [0., 0.], [1., 0.], [4., 0.]], &edges);
        map.labels[2].angle = -45.;
        map.labels[2].text = vec!["中央公園東口広場".into()];
        let graph = Graph {
            edges: edges.into_iter().map(|ends| crate::graph::Edge { ends, lines: vec![0] }).collect(),
            nodes: vec![Default::default(); 5],
            ..Graph::default()
        };
        let mut ring = map.clone();
        assert!(!spread(&mut ring, &graph, &[true; 5], 0.3));
        assert!(spread(&mut map, &graph, &[false; 5], 0.3));
        assert_eq!(map.stations[0].at, [-4., 0.]);
        assert_eq!(map.stations[4].at, [4., 0.]);
        assert!(map.stations[1].at[0] < -1.2 && map.stations[3].at[0] > 1.2);
        for (edge, t) in edges.iter().zip(&map.tracks) {
            assert_eq!(t.points, edge.map(|j| map.stations[j].at));
        }
        assert_eq!(retry(&mut map, &[false; 5])[2].angle, 0.);
    }

    #[test]
    fn keep_street_numbers_and_facility_words_together() {
        for (prefix, suffix) in [
            ("滨河", "三经路"),
            ("青山", "北路"),
            ("城西", "体育馆"),
            ("北13", "条東"),
            ("南口", "中央"),
            ("동산", "구청"),
            ("東山", "川原町"),
        ] {
            assert!(breaks(&format!("{prefix}{suffix}")).contains(&[prefix, suffix]));
        }
    }

    #[test]
    fn keep_dash_and_balance_both_rows() {
        let words = ["Trinité - d'Estienne d'Orves", "Chaussée d'Antin - La Fayette", "Notre-Dame-de-Lorette", "North—South"];
        for word in words {
            let choices = breaks(word);
            assert!(!choices.is_empty(), "{word}");
            let [a, b] = choices[0];
            assert!(a.ends_with(['-', '—']) || word[a.len()..].starts_with(' '));
            assert!(!b.starts_with('-'));
            assert_eq!(format!("{}{}", a.replace(' ', ""), b.replace(' ', "")), word.replace(' ', ""));
            assert!((text_width(a, 1.) - text_width(b, 1.)).abs() < 0.45 * text_width(word, 1.));
        }
        assert!(breaks("Broadway A").is_empty());
        assert!(breaks("Broadway").is_empty());
    }

    #[test]
    fn row_short_words_include_alphabetic_scripts_beyond_ascii() {
        for word in ["сад", "नगर", "هيل", "Thọ", "Hà"] {
            assert!(orphan(word), "{word}");
        }
        for word in ["Hill", "12", "E 12", "北路", "구청"] {
            assert!(!orphan(word), "{word}");
        }
    }

    #[test]
    fn row_breaks_keep_short_words_and_reject_unequal_lines() {
        for word in ["Clark St", "Spring St", "Brook Av", "International Park"] {
            assert!(breaks(word).is_empty(), "{word}");
        }
        assert_eq!(breaks("Metropolitan Av/Lorimer St"), [["Metropolitan", "Av/Lorimer St"]]);
        let choices = breaks("West Farms Sq-E Tremont Av");
        assert_eq!(choices[0], ["West Farms Sq-", "E Tremont Av"]);
        assert!(choices.iter().all(|pair| pair[1] != "Av"));
    }

    fn finish_row<const N: usize>(xs: [f64; N], words: [&str; N]) -> Map {
        use crate::graph::{Edge, Node};
        let edges: Vec<_> = (1..N).map(|i| [i - 1, i]).collect();
        let mut map = fixture(&xs.map(|x| [x, 0.]), &edges);
        let mut net = Network::default();
        let mut graph = Graph::default();
        for (i, label) in map.labels.iter_mut().enumerate() {
            let word = words[i];
            label.text = vec![word.into()];
            net.stations.push(Station { id: i.to_string(), name: word.into(), ..Station::default() });
            graph.nodes.push(Node { station: Some(i), lines: vec![0], at: map.stations[i].at });
            graph.node_of.push(Some(i));
            if i > 0 {
                graph.edges.push(Edge { ends: [i - 1, i], lines: vec![0] });
            }
        }
        net.lines.push(crate::model::Line {
            id: "R".into(),
            paths: vec![map.stations.iter().map(|s| s.id.clone()).collect()],
            ..Default::default()
        });
        map.lines[0].id = "R".into();
        let mut best = Candidate { map, report: Default::default(), lost: vec![], crowded: vec![] };
        finish(&net, &graph, &mut best, &Options::classic(), None);
        best.map
    }

    #[test]
    fn row_borrows_space_before_tilting() {
        let map = finish_row([0., 2., 3., 4., 9.], ["MMMMMMMMMM"; 5]);
        assert_eq!(map.stations[0].at, [0., 0.]);
        assert_eq!(map.stations[4].at, [9., 0.]);
        assert!(map.stations[3].at[0] > 4.);
        assert!(map.labels.iter().all(|l| l.angle == 0. && l.text.len() == 1));
        assert!(map.labels.windows(2).all(|w| w[0].at[1] * w[1].at[1] < 0.));
        for (i, track) in map.tracks.iter().enumerate() {
            assert_eq!(track.points, [map.stations[i].at, map.stations[i + 1].at]);
        }
    }

    #[test]
    fn row_tilts_together_when_even_intervals_are_too_short() {
        let map = finish_row([0., 1., 2., 3., 4.], ["MMMMMMMMMM"; 5]);
        assert!(map.labels.iter().all(|l| l.angle == -45. && l.text.len() == 1));
        assert!(map.labels.iter().all(|l| l.anchor == map.labels[0].anchor));
    }

    // A short tail above a much wider line, so that the tail can grow
    // without widening the page. An M would fit between the names it
    // first tries, and a whole glyph must too.
    #[test]
    fn a_tail_named_in_ideographs_grows_before_it_tilts() {
        use crate::graph::{Edge, Node};
        let size = Options::classic().text_size;
        let tail = ["飞鹅岭", "花都汽车城", "广州北站", "花城路", "花果山公园", "花都广场", "马鞍山公园", "莲塘", "清㘵", "清塘"];
        let wide = ["西端", "中西", "中东", "东端"];
        let mut points: Vec<_> = (0..tail.len()).map(|i| [30. + 2.24 * size * i as f64, 0.]).collect();
        points.extend((0..wide.len()).map(|i| [20. * i as f64, 12.]));
        let n = tail.len();
        let edges: Vec<_> = (1..points.len()).filter(|&i| i != n).map(|i| [i - 1, i]).collect();
        let mut map = fixture(&points, &edges);
        let mut net = Network::default();
        let mut graph = Graph::default();
        for (i, word) in tail.into_iter().chain(wide).enumerate() {
            let line = usize::from(i >= n);
            map.labels[i].text = vec![word.into()];
            map.stations[i].lines = vec![line];
            net.stations.push(Station { id: i.to_string(), name: word.into(), ..Station::default() });
            graph.nodes.push(Node { station: Some(i), lines: vec![line], at: points[i] });
            graph.node_of.push(Some(i));
        }
        for (ends, track) in edges.into_iter().zip(&mut map.tracks) {
            track.lines = vec![usize::from(ends[0] >= n)];
            graph.edges.push(Edge { ends, lines: track.lines.clone() });
        }
        map.lines.clear();
        for (id, range) in [("R", 0..n), ("S", n..points.len())] {
            let path = range.map(|i| i.to_string()).collect();
            net.lines.push(crate::model::Line { id: id.into(), paths: vec![path], ..Default::default() });
            map.lines.push(crate::model::MapLine { id: id.into(), ..Default::default() });
        }
        let report = quality::measure_geometry(&net, &graph, &map, size);
        let mut best = Candidate { map, report, lost: vec![], crowded: vec![] };
        finish(&net, &graph, &mut best, &Options::classic(), None);
        let names = &best.map.labels[..n];
        assert!(names.iter().all(|l| l.angle == 0. && l.text.len() == 1), "{names:?}");
        assert!(names.windows(2).all(|w| (w[0].at[1] - 0.5 * size) * (w[1].at[1] - 0.5 * size) < 0.));
        let rows: Vec<_> = names.iter().map(|l| ink(l, size)[0]).collect();
        for pair in rows.windows(3) {
            let space = pair[2].center[0] - pair[2].half[0] - pair[0].center[0] - pair[0].half[0];
            assert!(space >= 2. * pair[0].half[1] - 1e-6, "{space}");
        }
    }

    #[test]
    fn bronx_park_east_is_separate_from_both_west_farms_rows() {
        use crate::graph::{Edge, Node};
        // Five consecutive stops around the shared turn at E 180 St.
        let points = [
            [44.70357498775098, -3.7784134358883974],
            [44.70357498775098, -2.2637126288082374],
            [44.70357498775098, -0.7931361886787855],
            [42.911327589368355, -0.7931361886787855],
            [41.496351764152465, -0.7931361886787855],
        ];
        let edges = [[0, 1], [1, 2], [2, 3], [3, 4]];
        let mut map = fixture(&points, &edges);
        let mut net = Network::default();
        let mut graph = Graph::default();
        let labels = [
            ("Pelham Pkwy", [44.43978050290098, -3.6664252111879265], Anchor::End),
            ("Bronx Park East", [44.439780502900994, -2.1517244041077666], Anchor::End),
            ("E 180 St", [44.96736947260098, -0.5784920913362162], Anchor::Start),
            ("West Farms Sq-E Tremont Av", [44.33998937108689, -1.5630223475034506], Anchor::End),
            ("174 St", [41.989878236274315, -0.24716173184087892], Anchor::Middle),
        ];
        map.lines.clear();
        for id in ["2", "5"] {
            net.lines.push(crate::model::Line {
                id: id.into(),
                paths: vec![map.stations.iter().map(|s| s.id.clone()).collect()],
                ..Default::default()
            });
            map.lines.push(crate::model::MapLine { id: id.into(), ..Default::default() });
        }
        for (edge, t) in edges.into_iter().zip(&mut map.tracks) {
            t.lines = vec![0, 1];
            graph.edges.push(Edge { ends: edge, lines: t.lines.clone() });
        }
        for (i, (word, at, anchor)) in labels.into_iter().enumerate() {
            let l = &mut map.labels[i];
            l.text = vec![word.into()];
            l.at = at;
            l.anchor = anchor;
            l.font_scale = Some(1.4063361946288027);
            map.stations[i].lines = vec![0, 1];
            graph.nodes.push(Node { station: Some(i), at: points[i], lines: vec![0, 1] });
            graph.node_of.push(Some(i));
            net.stations.push(Station { id: i.to_string(), name: word.into(), ..Default::default() });
        }
        map.labels[3].text = vec!["West Farms Sq-".into(), "E Tremont Av".into()];
        let size = Options::classic().text_size;
        let mut best =
            Candidate { report: quality::measure_geometry(&net, &graph, &map, size), map, lost: vec![], crowded: vec![] };
        finish(&net, &graph, &mut best, &Options::classic(), None);
        let labels = &best.map.labels;
        assert_eq!(labels[3].text, ["West Farms Sq-", "E Tremont Av"]);
        assert_eq!(best.report.hard_violations, 0);
        let upper = ink(&labels[1], size)[0];
        for lower in ink(&labels[3], size) {
            if (upper.center[0] - lower.center[0]).abs() < upper.half[0] + lower.half[0] {
                let gap = (upper.center[1] - lower.center[1]).abs() - upper.half[1] - lower.half[1];
                assert!(gap >= upper.half[1] - 1e-7, "gap {gap}, need {}", upper.half[1]);
            }
        }
    }

    #[test]
    fn moscow_terminal_fits_without_a_short_second_line() {
        let bytes = match std::fs::read("../../world/moscow.json") {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return,
            data => data.unwrap(),
        };
        let net: Network = serde_json::from_slice(&bytes).unwrap();
        let map = crate::lay_out(&net, &Options::default()).unwrap();
        let label = map.labels.iter().find(|l| l.text.join(" ") == "Александровский сад").unwrap();
        assert_eq!(label.text.len(), 1);
    }

    #[test]
    fn bring_back_stacked_names() {
        // The Pelham branch now turns between Elder and Morrison. Fix the
        // geometry here so changing the city route cannot shorten this row.
        let words = [
            "3 Av-138 St",
            "Brook Av",
            "Cypress Av",
            "E 143 St-St Mary's St",
            "E 149 St",
            "Longwood Av",
            "Hunts Point Av",
            "Whitlock Av",
            "Elder Av",
            "Morrison Av-Soundview",
            "St Lawrence Av",
            "Parkchester",
            "Castle Hill Av",
            "Zerega Av",
            "Westchester Sq-E Tremont Av",
            "Middletown Rd",
            "Buhre Av",
            "Pelham Bay Park",
        ];
        let mut map = finish_row(std::array::from_fn(|i| i as f64 * 1.8), words);
        map.style = Style::Schematic;
        assert_eq!(map.labels.len(), 18);
        assert!(map.stations.iter().all(|s| s.at[1] == 0.));
        for (label, word) in map.labels.iter().zip(words) {
            assert_eq!(label.text, [word]);
            assert_eq!(label.angle, 0.);
        }
        assert!(map.labels.windows(2).all(|p| p[0].at[1] * p[1].at[1] < 0.));
        let stats = svg::name_stats(&map);
        assert_eq!(stats["tight"], serde_json::json!([]));
        for word in ["Brook Av", "Cypress Av"] {
            assert!(!stats["far"].as_array().unwrap().iter().any(|pair| pair[0] == word), "{word}");
        }
    }

    #[test]
    fn clear_the_view_to_a_remote_station_name() {
        let bytes = match std::fs::read("../../world/urumqi.json") {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return,
            data => data.unwrap(),
        };
        let net: Network = serde_json::from_slice(&bytes).unwrap();
        let map = crate::lay_out(&net, &Options::default()).unwrap();
        let stats = svg::name_stats(&map);
        assert!(stats["reach"].as_array().unwrap().iter().all(|r| r["between"] == serde_json::json!([])));
    }

    #[test]
    fn return_unused_second_rows_before_lending_space() {
        let mut map = fixture(&[[0., 0.], [4., 0.]], &[[0, 1]]);
        map.labels[0].text = vec!["North".into(), "Park".into()];
        map.labels[0].at = [0., -0.9];
        let paint = svg::StationInk::new(&mut map, 0.3);
        let sheet = Sheet {
            map: &map,
            words: vec!["North Park", "M"],
            size: 0.3,
            u: 0.128,
            paint,
            extent: [f64::NEG_INFINITY, f64::INFINITY],
            safe: Box::new(quality::name_clearance(&map, 0.3)),
            rough: Default::default(),
        };
        let mut sites = sheet.sites();
        sheet.recover(&mut sites);
        assert_eq!(sites[0].label.text, ["North Park"]);
        assert!(sheet.reach(0, &sites[0]).0 <= 2.5);
    }
}

#[cfg(test)]
mod side_tests;
