use super::*;

fn crosses(s: Stroke, t: Stroke) -> bool {
    s.crossing(t).is_some_and(|[d, e]| d.min(s.len - d) > EPS || e.min(t.len - e) > EPS)
}

fn awkward(points: &[Point]) -> bool {
    let Some(&[a, p]) = points.first_chunk() else { return true };
    let Some(&b) = points.last() else { return true };
    dot(sub(p, a), sub(b, a)) <= EPS
        || points.len() > 6
        || points.array_windows().map(|&[x, y]| distance(x, y)).sum::<f64>() > RELAXED * octile(sub(b, a)) + EPS
}

impl Scene {
    // The last tier ranks actual conflicts ahead of bends and length.
    // Ordinary crossings are free. A name or marker is charged only once.
    fn conflicts(&self, c: &Course) -> usize {
        let a = c.path[0];
        let b = c.path[c.path.len() - 1];
        let strokes: Vec<_> = c.path.array_windows().map(|&[p, q]| Stroke::new(p, q, INK)).collect();
        let markers =
            self.markers.iter().filter(|&&m| m != a && m != b && strokes.iter().any(|s| s.gap(m) <= MARKER + INK + EPS)).count();
        let names = self.signs.iter().filter(|l| strokes.iter().any(|&s| l.hits(s))).count();
        let tracks = self
            .tracks
            .iter()
            .filter(|&&s| {
                strokes.iter().any(|t| {
                    det(t.axis, s.axis).abs() < EPS
                        && t.bad_spacing(s)
                        && det(t.axis, sub(t.a, s.a)).abs() < t.radius + s.radius + EPS
                })
            })
            .count();
        markers + names + tracks
    }

    fn least_blocked(&self, a: Point, b: Point) -> Course {
        let d = sub(b, a);
        let [x, y] = d.map(f64::abs);
        let mut best = Course::new(vec![a, b]);
        let mut rank = (usize::MAX, f64::INFINITY);
        let mut offer = |p: Vec<Point>| {
            let c = Course::new(p);
            if !c.score.is_finite() {
                return;
            }
            let key = (self.conflicts(&c), c.score);
            if key < rank {
                rank = key;
                best = c
            }
        };
        if x.min(y) < 1e-9 || (x - y).abs() < 1e-9 {
            offer(vec![a, b]);
        }
        for u in DIR {
            if dot(u, d) <= EPS {
                continue;
            }
            for h in [0., 0.25, 0.5, 1., 1.5, 2., octile(d) * 0.33, octile(d) * 0.67] {
                let p = add(a, scale(u, h));
                for v in DIR {
                    let rem = sub(b, p);
                    let side = det(v, rem).abs();
                    let along = dot(v, rem);
                    if side < EPS || along < EPS || (h == 0. && dot(v, d) <= EPS) {
                        continue;
                    }
                    for t in [along, along - side] {
                        if t <= EPS {
                            continue;
                        }
                        let q = add(p, scale(v, t));
                        if h == 0. {
                            offer(vec![a, q, b])
                        } else if dot(u, v) >= -EPS && det(u, v).abs() > EPS {
                            offer(vec![a, p, q, b])
                        }
                    }
                }
            }
        }
        best
    }

    pub(super) fn finish_preview(&mut self, map: &mut Map, stops: &[Stop], sections: &[Section], drafts: &[(usize, Point)]) {
        let service = map.lines.len() - 1;
        for section in sections {
            let interval = &stops[section.start..=section.end];
            let mut paths: Vec<_> = section.paths.iter().collect();
            let incoming = map
                .tracks
                .last()
                .filter(|t| t.lines == [service])
                .and_then(|t| t.points.last_chunk::<2>())
                .map(|&[a, b]| sub(b, a));
            let score = |c: &Course| c.score + incoming.map_or(0., |v| turn(v, c.first()).min(100.));
            paths.sort_by(|a, b| score(a).total_cmp(&score(b)));
            let end = |stop: &Stop| match stop {
                Stop::Existing(id) => map.stations.iter().find(|s| &s.id == id).map(|s| s.at),
                _ => None,
            };
            let a = end(&interval[0]).or_else(|| paths.first()?.path.first().copied()).unwrap_or_default();
            let b = end(&interval[interval.len() - 1]).or_else(|| paths.first()?.path.last().copied()).unwrap_or_default();
            let mut done = false;
            let mut alternatives = Vec::new();
            if !paths.iter().any(|c| score(c) < c.score + 99. && self.accepts(&c.path)) {
                self.search(a, b, interval.len() - 1, &mut alternatives, incoming);
                paths.extend(&alternatives);
                paths.sort_by(|a, b| score(a).total_cmp(&score(b)));
            }
            for &c in paths.iter().take(12) {
                if !self.accepts(&c.path) || score(c) > c.score + 99. {
                    continue;
                }
                let state = Checkpoint::new(self, map);
                if self.layout(map, interval, c).is_some() {
                    done = true;
                    break;
                }
                state.restore_scene(self);
                state.restore_map(map);
            }
            if done {
                continue;
            }
            let mut reversed = Vec::new();
            self.search(b, a, interval.len() - 1, &mut reversed, None);
            for c in &mut reversed {
                c.path.reverse()
            }
            paths.extend(&reversed);
            let direct = self.nearby(Area::new(a, b, octile(sub(b, a)) + 3.)).least_blocked(a, b);
            paths.push(&direct);
            let mut ranked: Vec<_> =
                paths.iter().map(|&c| (self.conflicts(c) + usize::from(score(c) > c.score + 99.), c)).collect();
            ranked.sort_by(|(n, c), (m, d)| n.cmp(m).then(score(c).total_cmp(&score(d))));
            let mut chosen = &direct;
            let mut best = usize::MAX;
            for (n, c) in ranked.into_iter().take(12) {
                if n > best {
                    break;
                }
                let state = Checkpoint::new(self, map);
                if self.layout(map, interval, c).is_some() {
                    done = true;
                    break;
                }
                state.restore_scene(self);
                state.restore_map(map);
                if n < best {
                    chosen = c;
                    best = n
                }
            }
            if !done {
                self.force(map, interval, chosen)
            }
        }
        for &(i, p) in drafts {
            let label = &mut map.labels[i];
            if !label.text[0].trim().is_empty() {
                let sign = self.place_or_offset(p, label);
                self.signs.push(sign);
            }
        }
    }

    // A fixed preview can leave an isolated label without a clear side.
    // Keep the other hops and names in place. Try to reconnect just this
    // stop on the one-cell disk around its original click.
    pub(super) fn repair(&mut self, base: &Map, map: &mut Map, fixed: &[(usize, usize)], drafts: &[(usize, usize)]) {
        let first = base.tracks.len();
        let mut budget = 112;
        for &(label, j) in drafts {
            if budget == 0 {
                break;
            }
            let Some(k) = fixed.iter().position(|&(_, i)| i == j) else { continue };
            if fixed[k + 1..].iter().any(|&(_, i)| i == j) {
                continue;
            }
            let lo = k.saturating_sub(1);
            let hi = (k + 1).min(fixed.len() - 1);
            let center = base.stations[j].at;
            let mut local = self.clone();
            local.markers.remove(j);
            local.signs.extend(
                drafts
                    .iter()
                    .filter(|&&(i, _)| i != label)
                    .map(|&(i, index)| Sign::new(self.markers[index], &map.labels[i], self.size)),
            );
            let mut broken = false;
            let mut other_hops = Vec::new();
            for (i, t) in map.tracks[first..].iter().enumerate() {
                if (lo..hi).contains(&i) {
                    continue;
                }
                for &[p, q] in t.points.array_windows() {
                    let other = Stroke::new(p, q, INK);
                    other_hops.push(other);
                    local.tracks.push(other);
                }
            }
            let keep = other_hops.len();
            for t in &map.tracks[first + lo..first + hi] {
                broken |= awkward(&t.points);
                for &[p, q] in t.points.array_windows() {
                    let stroke = Stroke::new(p, q, INK);
                    broken |= other_hops.iter().any(|&s| crosses(s, stroke));
                    other_hops.push(stroke);
                }
            }
            other_hops.truncate(keep);
            let sign = Sign::new(self.markers[j], &map.labels[label], self.size);
            if !broken
                && !local.tracks.iter().any(|&t| sign.hits(t))
                && !local.signs.iter().any(|&s| sign.overlaps(s))
                && !local.markers.iter().any(|&p| sign.hides(p))
                && sign.sight.len >= MARKER - EPS
                && map.tracks[first + lo..first + hi].iter().all(|t| {
                    local.accepts(&t.points) && t.points.array_windows().all(|&[p, q]| !sign.hits(Stroke::new(p, q, INK)))
                })
            {
                continue;
            }
            let mut paper = local.nearby(Area::new(
                center,
                center,
                4. + distance(self.markers[fixed[lo].1], center).max(distance(self.markers[fixed[hi].1], center)),
            ));
            let old_len = paper.tracks.len();
            let mut searches = 6;
            let touches_ink = local.tracks.iter().any(|&t| sign.hits(t))
                || map.tracks[first + lo..first + hi].iter().any(|t| {
                    !local.accepts(&t.points) || t.points.array_windows().any(|&[a, b]| sign.hits(Stroke::new(a, b, INK)))
                });
            let mut attempts = 0;
            'sites: for r in [0., 0.5, 0.96, 0.75, 0.25, 0.625, 0.875, 0.375, 0.125] {
                for u in DIR {
                    if budget == 0 {
                        return;
                    }
                    if r == 0. && u != DIR[0] {
                        continue;
                    }
                    let at = add(center, scale(u, r));
                    paper.tracks.truncate(old_len);
                    if !paper.site_free(usize::MAX, at) {
                        continue;
                    }
                    budget -= 1;
                    attempts += 1;
                    if attempts > if touches_ink { 64 } else { 8 } {
                        break 'sites;
                    }
                    let mut courses = |from, to| {
                        if from == to {
                            return vec![Course::new(vec![at, at])];
                        }
                        let mut ways = paper.enumerate(from, to, 1, RELAXED, touches_ink);
                        if ways.is_empty() && (attempts <= 3 || touches_ink) {
                            paper.extra_bends(from, to, &mut ways, false);
                        }
                        if ways.is_empty() && touches_ink && from != at && attempts <= 3 {
                            ways.extend(paper.short_exits(from, to, 1));
                        }
                        if ways.is_empty() && searches > 0 {
                            searches -= 1;
                            let mut back = Vec::new();
                            paper.extra_bends(to, from, &mut back, false);
                            for mut c in back {
                                c.path.reverse();
                                ways.push(c);
                            }
                            if ways.is_empty() && touches_ink {
                                paper.search(from, to, 1, &mut ways, None);
                            }
                        }
                        ways.sort_by_key(|c| awkward(&c.path));
                        ways.retain(|c| {
                            !c.path.array_windows().any(|&[p, q]| other_hops.iter().any(|&s| crosses(Stroke::new(p, q, INK), s)))
                        });
                        ways.truncate(12);
                        ways
                    };
                    let left = courses(if k > 0 { self.markers[fixed[lo].1] } else { at }, at);
                    if left.is_empty() {
                        continue;
                    }
                    let right = courses(at, if k < hi { self.markers[fixed[hi].1] } else { at });
                    let mut label_tries = 0;
                    for prev in &left {
                        for next in &right {
                            if broken && !touches_ink && (awkward(&prev.path) && k > 0 || awkward(&next.path) && k < hi) {
                                continue;
                            }
                            if k > 0 && k < hi && !turn(prev.last(), next.first()).is_finite() {
                                continue;
                            }
                            if lo > 0
                                && map.tracks[first + lo - 1]
                                    .points
                                    .last_chunk()
                                    .is_some_and(|&[a, b]| !turn(sub(b, a), prev.first()).is_finite())
                            {
                                continue;
                            }
                            if hi + 1 < fixed.len()
                                && map.tracks[first + hi]
                                    .points
                                    .first_chunk()
                                    .is_some_and(|&[a, b]| !turn(next.last(), sub(b, a)).is_finite())
                            {
                                continue;
                            }
                            paper.tracks.truncate(old_len);
                            for c in [prev, next] {
                                paper
                                    .tracks
                                    .extend(c.path.array_windows().filter(|[a, b]| a != b).map(|&[a, b]| Stroke::new(a, b, INK)));
                            }
                            if paper.tracks[old_len..]
                                .iter()
                                .enumerate()
                                .any(|(idx, &s)| paper.tracks[old_len..old_len + idx].iter().any(|&t| crosses(s, t)))
                            {
                                continue;
                            }
                            label_tries += 1;
                            if label_tries > 16 {
                                continue;
                            }
                            let mut text = base.labels[label].clone();
                            if !text.text[0].trim().is_empty() && paper.place(at, &mut text).is_none() {
                                continue;
                            }
                            self.markers[j] = at;
                            map.stations[j].at = at;
                            map.labels[label] = text;
                            if k > 0 {
                                map.tracks[first + lo].points.clone_from(&prev.path);
                            }
                            if k < hi {
                                map.tracks[first + k].points.clone_from(&next.path);
                            }
                            break 'sites;
                        }
                    }
                }
            }
        }
    }

    fn place_or_offset(&self, p: Point, label: &mut Label) -> Sign {
        if let Some(sign) = self.place(p, label) {
            return sign;
        }
        let mut best = None;
        for gap in [0.35, 0.7, 1., 1.4, 2., 3., 4., 6.] {
            for u in DIR {
                let mut candidate = label.clone();
                candidate.at = add(p, scale(u, gap));
                candidate.anchor = if u[0] < 0. { Anchor::End } else { Anchor::Start };
                let sign = Sign::new(p, &candidate, self.size);
                let hits = self.signs.iter().filter(|&&l| l.overlaps(sign)).count()
                    + self.markers.iter().filter(|&&m| m != p && sign.hides(m)).count()
                    + self.tracks.iter().filter(|&&s| sign.hits(s)).count();
                if best.is_none_or(|n| hits < n) {
                    *label = candidate;
                    best = Some(hits);
                    if hits == 0 {
                        return sign;
                    }
                }
            }
        }
        Sign::new(p, label, self.size)
    }

    fn force(&mut self, map: &mut Map, stops: &[Stop], c: &Course) {
        let service = map.lines.len() - 1;
        let first = self.tracks.len();
        self.tracks.extend(c.path.array_windows().map(|&[a, b]| Stroke::new(a, b, INK)));
        let mut lengths = vec![0.];
        let mut total = 0.;
        for t in &self.tracks[first..] {
            total += t.len;
            lengths.push(total)
        }
        let mut cuts = Vec::new();
        for (i, stop) in stops.iter().enumerate() {
            let cut = total * (i as f64 / (stops.len() - 1) as f64);
            let j = lengths[1..].partition_point(|&d| d < cut).min(c.path.len() - 2);
            let t = self.tracks[first + j];
            let at = if i == 0 {
                c.path[0]
            } else if i + 1 == stops.len() {
                c.path[c.path.len() - 1]
            } else {
                add(t.a, scale(t.axis, cut - lengths[j]))
            };
            cuts.push((cut, at));
            if let Stop::New { id, name } = stop {
                self.markers.push(at);
                map.stations.push(MapStation { id: id.clone(), at, lines: vec![service] });
                if !name.trim().is_empty() {
                    let mut label = Label {
                        station: id.clone(),
                        text: vec![name.clone()],
                        font_scale: self.new_font_scale,
                        ..Label::default()
                    };
                    self.signs.push(self.place_or_offset(at, &mut label));
                    map.labels.push(label);
                }
            }
        }
        for &[(lo, a), (hi, b)] in cuts.array_windows() {
            let mut points = vec![a];
            points.extend(c.path.iter().zip(&lengths).filter(|&(_, &d)| d > lo + EPS && d < hi - EPS).map(|(&p, _)| p));
            points.push(b);
            map.tracks.push(Track { points, lines: vec![service] });
        }
    }
}
