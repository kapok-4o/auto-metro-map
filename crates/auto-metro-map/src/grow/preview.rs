use super::*;

pub(super) fn crosses(s: Stroke, t: Stroke) -> bool {
    if !s.area.intersects(t.area) {
        return false;
    }
    // A hairpin can cover its own incoming stroke without ever
    // crossing its centreline. Use the fitted pen on both legs.
    if det(s.axis, t.axis).abs() < EPS {
        return det(s.axis, sub(t.a, s.a)).abs() < s.radius + t.radius && s.bad_spacing(t);
    }
    s.crossing(t).is_some_and(|[d, e]| d.min(s.len - d) > EPS || e.min(t.len - e) > EPS)
}

impl Course {
    pub(super) fn crosses(&self, earlier: &[Stroke], ink: f64) -> bool {
        self.path.array_windows().enumerate().any(|(i, &[a, b])| {
            let piece = Stroke::new(a, b, ink);
            earlier.iter().any(|&t| crosses(piece, t))
                || self.path[..i + 1].array_windows().any(|&[p, q]| crosses(piece, Stroke::new(p, q, ink)))
        })
    }
}

fn awkward(points: &[Point]) -> bool {
    let Some(&[a, p]) = points.first_chunk() else { return true };
    let Some(&b) = points.last() else { return true };
    dot(sub(p, a), sub(b, a)) <= EPS
        || points.len() > 6
        || points.array_windows().map(|&[x, y]| distance(x, y)).sum::<f64>() > RELAXED * octile(sub(b, a)) + EPS
}

#[derive(Clone, Copy, PartialEq)]
enum Repair {
    Direct,
    Standard,
    Wider,
}

impl Scene {
    // The last tier ranks actual conflicts ahead of bends and length.
    // Ordinary crossings are free. A name or marker is charged only once.
    fn conflicts(&self, c: &Course) -> usize {
        let a = c.path[0];
        let b = c.path[c.path.len() - 1];
        let strokes: Vec<_> = c.path.array_windows().map(|&[p, q]| Stroke::new(p, q, self.ink)).collect();
        let markers = self
            .markers
            .iter()
            .filter(|&&m| m != a && m != b && strokes.iter().any(|s| s.gap(m) <= self.marker + self.ink + EPS))
            .count();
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

    fn least_blocked(&self, a: Point, b: Point, earlier: &[Stroke], incoming: Option<Point>) -> Course {
        let d = sub(b, a);
        let [x, y] = d.map(f64::abs);
        let mut best = Course::new(vec![a, b]);
        let mut rank = (true, true, usize::MAX, f64::INFINITY);
        let mut offer = |p: Vec<Point>| {
            let c = Course::new(p);
            if !c.score.is_finite() {
                return;
            }
            let sharp = incoming.is_some_and(|v| !turn(v, c.first()).is_finite());
            let key = (c.crosses(earlier, self.ink), sharp, self.conflicts(&c), c.score);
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
        let first_track = self.tracks.len();
        for section in sections {
            let interval = &stops[section.start..=section.end];
            let mut paths: Vec<_> = section.paths.iter().collect();
            let incoming = map
                .tracks
                .last()
                .filter(|t| t.lines == [service])
                .and_then(|t| t.points.last_chunk::<2>())
                .map(|&[a, b]| sub(b, a));
            let angle = |c: &Course| incoming.map_or(0., |v| turn(v, c.first()));
            let score = |c: &Course| c.score + angle(c);
            paths.sort_by(|a, b| score(a).total_cmp(&score(b)));
            let end = |stop: &Stop| match stop {
                Stop::Existing(id) => map.stations.iter().find(|s| &s.id == id).map(|s| s.at),
                _ => None,
            };
            let a = end(&interval[0]).or_else(|| paths.first()?.path.first().copied()).unwrap_or_default();
            let b = end(&interval[interval.len() - 1]).or_else(|| paths.first()?.path.last().copied()).unwrap_or_default();
            let mut done = false;
            let mut alternatives = Vec::new();
            if !paths
                .iter()
                .any(|c| angle(c).is_finite() && self.accepts(&c.path) && !c.crosses(&self.tracks[first_track..], self.ink))
            {
                self.search(a, b, interval.len() - 1, &mut alternatives, incoming);
                paths.extend(&alternatives);
                paths.sort_by(|a, b| score(a).total_cmp(&score(b)));
            }
            for &c in paths.iter().take(12) {
                if !self.accepts(&c.path) || !angle(c).is_finite() || c.crosses(&self.tracks[first_track..], self.ink) {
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
            // On a forced connection, probe the finer repair grid from both
            // ends before accepting a path through a fixed name. An entry
            // from the reverse search still has to clear the previous hop.
            if interval.iter().any(|stop| matches!(stop, Stop::New { .. })) {
                for reverse in [false, true] {
                    let mut more = Vec::new();
                    if reverse {
                        self.walk(&[b], a, interval.len() - 1, &mut more, None, true);
                        for c in &mut more {
                            c.path.reverse();
                        }
                    } else {
                        self.walk(&[a], b, interval.len() - 1, &mut more, incoming, true);
                    }
                    for c in more {
                        if !angle(&c).is_finite() || !self.accepts(&c.path) || c.crosses(&self.tracks[first_track..], self.ink) {
                            continue;
                        }
                        let state = Checkpoint::new(self, map);
                        if self.layout(map, interval, &c).is_some() {
                            done = true;
                            break;
                        }
                        state.restore_scene(self);
                        state.restore_map(map);
                    }
                    if done {
                        break;
                    }
                }
                if done {
                    continue;
                }
            }
            let earlier = &self.tracks[first_track..];
            let direct = self.nearby(Area::new(a, b, octile(sub(b, a)) + 3.)).least_blocked(a, b, earlier, incoming);
            paths.push(&direct);
            let mut ranked: Vec<_> =
                paths.iter().map(|&c| ((c.crosses(earlier, self.ink), !angle(c).is_finite(), self.conflicts(c)), c)).collect();
            // A forced departure may cut through the existing station name.
            // Try clearing the whole row before placing intermediate stops
            // on an obstructed course. Fixed clicks have their own repair
            // pass, which also knows the departure at the following stop.
            let detour;
            if interval.iter().any(|stop| matches!(stop, Stop::New { .. }))
                && !ranked.iter().any(|(n, _)| *n == (false, false, 0))
            {
                detour = self.bypass(a, b, earlier, incoming, None);
                if let Some(c) = &detour {
                    ranked.push(((false, false, 0), c));
                }
            }
            ranked.sort_by(|(n, c), (m, d)| n.cmp(m).then(score(c).total_cmp(&score(d))));
            let mut chosen = &direct;
            let mut best = (true, true, usize::MAX);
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
    pub(super) fn repair(
        &mut self,
        base: &Map,
        map: &mut Map,
        fixed: &[(usize, usize)],
        drafts: &[(usize, usize)],
        retry: bool,
    ) -> bool {
        // The far endpoint can clear an obstructed arrival. Try short
        // connections from the tail before widening the bend search.
        if !retry && drafts.len() > 1 {
            let mut paper = self.clone();
            let mut trial = map.clone();
            if paper.reconnect(base, &mut trial, fixed, drafts, Repair::Direct) {
                self.markers = paper.markers;
                *map = trial;
                return true;
            }
        }
        self.reconnect(base, map, fixed, drafts, if retry { Repair::Wider } else { Repair::Standard })
    }
    fn reconnect(
        &mut self,
        base: &Map,
        map: &mut Map,
        fixed: &[(usize, usize)],
        drafts: &[(usize, usize)],
        pass: Repair,
    ) -> bool {
        let quick = pass == Repair::Direct;
        let retry = pass == Repair::Wider;
        let first = base.tracks.len();
        let mut budget = if retry { 320 } else { 112 };
        let mut directions = DIR.to_vec();
        if retry {
            directions.extend(DIR.into_iter().zip(DIR.into_iter().cycle().skip(1)).map(|(a, b)| {
                let between = add(a, b);
                scale(between, 1. / length(between))
            }));
        }
        'drafts: for n in 0..drafts.len() {
            let (label, j) = drafts[if quick { drafts.len() - 1 - n } else { n }];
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
                    let other = Stroke::new(p, q, self.ink);
                    other_hops.push(other);
                    local.tracks.push(other);
                }
            }
            let keep = other_hops.len();
            let adjacent = &map.tracks[first + lo..first + hi];
            if let [left, right] = adjacent {
                let &[a, b] = left.points.last_chunk().expect("a hop has two endpoints");
                let &[c, d] = right.points.first_chunk().expect("a hop has two endpoints");
                broken |= !turn(sub(b, a), sub(d, c)).is_finite();
            }
            for t in adjacent {
                broken |= awkward(&t.points);
                for &[p, q] in t.points.array_windows() {
                    let stroke = Stroke::new(p, q, self.ink);
                    broken |= other_hops.iter().any(|&s| crosses(s, stroke));
                    other_hops.push(stroke);
                }
            }
            other_hops.truncate(keep);
            let sign = Sign::new(self.markers[j], &map.labels[label], self.size);
            if !broken
                && !local.tracks.iter().any(|&t| sign.hits(t))
                && !local.signs.iter().any(|&s| sign.overlaps(s))
                && !local.markers.iter().any(|&p| sign.hides(p, local.marker))
                && sign.sight.len >= self.marker - EPS
                && map.tracks[first + lo..first + hi].iter().all(|t| {
                    local.accepts(&t.points) && t.points.array_windows().all(|&[p, q]| !sign.hits(Stroke::new(p, q, self.ink)))
                })
            {
                continue;
            }
            let trapped = local.tracks.iter().any(|&t| sign.hits(t)) || local.signs.iter().any(|&s| sign.overlaps(s));
            let mut paper = local.nearby(Area::new(
                center,
                center,
                4. + distance(self.markers[fixed[lo].1], center).max(distance(self.markers[fixed[hi].1], center)),
            ));
            let old_len = paper.tracks.len();
            let old_signs = paper.signs.len();
            let mut searches = if quick {
                0
            } else if trapped {
                if retry {
                    20
                } else {
                    6
                }
            } else if retry {
                3
            } else {
                1
            };
            let before = (lo > 0).then(|| {
                let &[a, b] = map.tracks[first + lo - 1].points.last_chunk().expect("a hop has two endpoints");
                sub(b, a)
            });
            let after = (hi + 1 < fixed.len()).then(|| {
                let &[a, b] = map.tracks[first + hi].points.first_chunk().expect("a hop has two endpoints");
                sub(b, a)
            });
            let touches_ink = local.tracks.iter().any(|&t| sign.hits(t))
                || map.tracks[first + lo..first + hi].iter().any(|t| {
                    !local.accepts(&t.points) || t.points.array_windows().any(|&[a, b]| sign.hits(Stroke::new(a, b, self.ink)))
                });
            let right_first =
                !trapped && adjacent.len() == 2 && !local.accepts(&adjacent[1].points) && local.accepts(&adjacent[0].points);
            // Moving the next stop already tested the shared hop.
            if quick && ((!touches_ink && !trapped) || right_first) {
                continue;
            }
            let mut attempts = 0;
            let radii = [0., 0.5, 0.96, 0.75, 0.25, 0.625, 0.875, 0.375, 0.125];
            // A narrow slot between tracks can fall between the eighth-cell
            // rings. On the wider retry also sample diagonals at offsets
            // of one, two and three marker radii along each coordinate.
            let extra = (retry && trapped).then_some([3., 2., 1.]).into_iter().flatten().map(|n| n * MARKER / DIAG);
            'sites: for r in radii.into_iter().chain(extra) {
                for &u in &directions {
                    if budget == 0 {
                        break 'drafts;
                    }
                    if r == 0. && u != DIR[0] {
                        continue;
                    }
                    let at = add(center, scale(u, r));
                    paper.tracks.truncate(old_len);
                    paper.signs.truncate(old_signs);
                    if !paper.site_free(usize::MAX, at) {
                        continue;
                    }
                    budget -= 1;
                    attempts += 1;
                    if attempts
                        > if trapped {
                            64
                        } else if touches_ink {
                            16
                        } else {
                            4
                        }
                    {
                        break 'sites;
                    }
                    let mut text = base.labels[label].clone();
                    text.font_scale = self.new_font_scale;
                    let named = !text.text[0].trim().is_empty();
                    // A trapped name must fit even without the adjacent
                    // hops. Reserve it once instead of typesetting it for
                    // every combination of incoming and outgoing tracks.
                    let reserve = retry || trapped;
                    if reserve && named {
                        let Some(sign) = paper.place(at, &mut text) else { continue };
                        paper.signs.push(sign);
                    }
                    let mut courses = |from, to, arrival: Option<Point>, departure: Option<Point>| {
                        if from == to {
                            return vec![Course::new(vec![at, at])];
                        }
                        let fits = |c: &Course| {
                            !c.crosses(&other_hops, self.ink)
                                && arrival.is_none_or(|v| turn(v, c.first()).is_finite())
                                && departure.is_none_or(|v| turn(c.last(), v).is_finite())
                        };
                        let mut ways = paper.enumerate(from, to, 1, RELAXED, touches_ink);
                        ways.retain(fits);
                        if !quick && ways.is_empty() && (attempts <= 3 || trapped) {
                            paper.extra_bends(from, to, &mut ways, false);
                            ways.retain(fits);
                        }
                        if !quick && ways.is_empty() && touches_ink && from != at && attempts <= if trapped { 3 } else { 1 } {
                            ways.extend(paper.short_exits(from, to, 1).into_iter().filter(fits));
                        }
                        if ways.is_empty() && searches > 0 {
                            searches -= 1;
                            let mut back = Vec::new();
                            paper.extra_bends(to, from, &mut back, false);
                            for mut c in back {
                                c.path.reverse();
                                if fits(&c) {
                                    ways.push(c);
                                }
                            }
                            if ways.is_empty() && touches_ink {
                                paper.search(from, to, 1, &mut ways, arrival);
                                ways.retain(fits);
                            }
                        }
                        if ways.is_empty() && retry && touches_ink && attempts <= if trapped { 4 } else { 2 } {
                            paper.walk(&[from], to, 1, &mut ways, arrival, true);
                            ways.retain(fits);
                        }
                        ways.sort_by_key(|c| awkward(&c.path));
                        ways.truncate(12);
                        ways
                    };
                    // If only the outgoing hop is obstructed, reject
                    // unreachable sites before rebuilding the clear hop.
                    let from = if k > 0 { self.markers[fixed[lo].1] } else { at };
                    let to = if k < hi { self.markers[fixed[hi].1] } else { at };
                    let (left, right) = if right_first {
                        let right = courses(at, to, None, after);
                        if right.is_empty() {
                            continue;
                        }
                        (courses(from, at, before, None), right)
                    } else {
                        let left = courses(from, at, before, None);
                        if left.is_empty() {
                            continue;
                        }
                        (left, courses(at, to, None, after))
                    };
                    let mut label_tries = 0;
                    for prev in &left {
                        for next in &right {
                            if broken && !touches_ink && (awkward(&prev.path) && k > 0 || awkward(&next.path) && k < hi) {
                                continue;
                            }
                            if k > 0 && k < hi && !turn(prev.last(), next.first()).is_finite() {
                                continue;
                            }
                            paper.tracks.truncate(old_len);
                            for c in [prev, next] {
                                paper.tracks.extend(
                                    c.path.array_windows().filter(|[a, b]| a != b).map(|&[a, b]| Stroke::new(a, b, self.ink)),
                                );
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
                            let mut placed = text.clone();
                            if !reserve && named && paper.place(at, &mut placed).is_none() {
                                continue;
                            }
                            self.markers[j] = at;
                            map.stations[j].at = at;
                            map.labels[label] = placed;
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
        let mut finished = self.clone();
        let mut placed = finished.fit_drafts(map, first, drafts);
        let old_signs = self.signs.len();
        let mut clear = true;
        for k in first..map.tracks.len() {
            let path = &map.tracks[k].points;
            if self.accepts(path)
                && finished.signs[old_signs..]
                    .iter()
                    .all(|sign| path.array_windows().all(|&[a, b]| !sign.hits(Stroke::new(a, b, self.ink))))
            {
                continue;
            }
            let mut paper = self.clone();
            paper.signs.clone_from(&finished.signs);
            let mut others = Vec::new();
            for (j, t) in map.tracks.iter().enumerate().skip(first) {
                if j != k {
                    others.extend(t.points.array_windows().map(|&[p, q]| Stroke::new(p, q, self.ink)));
                }
            }
            paper.tracks.extend_from_slice(&others);
            let incoming = (k > first).then(|| {
                let &[p, q] = map.tracks[k - 1].points.last_chunk().unwrap();
                sub(q, p)
            });
            let outgoing = map.tracks.get(k + 1).map(|t| sub(t.points[1], t.points[0]));
            let a = path[0];
            let b = *path.last().unwrap();
            let detour = paper.bypass(a, b, &others, incoming, outgoing).or_else(|| {
                let mut paths = vec![];
                paper.walk_clear(&[a], b, 1, &mut paths, incoming, true, (&others, outgoing));
                let fits = |c: &Course| {
                    !c.crosses(&others, self.ink)
                        && incoming.is_none_or(|d| turn(d, c.first()).is_finite())
                        && outgoing.is_none_or(|d| turn(c.last(), d).is_finite())
                };
                paths.retain(fits);
                if paths.is_empty() {
                    paper.walk_clear(
                        &[b],
                        a,
                        1,
                        &mut paths,
                        outgoing.map(|d| scale(d, -1.)),
                        true,
                        (&others, incoming.map(|d| scale(d, -1.))),
                    );
                    for c in &mut paths {
                        c.path.reverse();
                    }
                    paths.retain(fits);
                }
                paths.into_iter().min_by(|a, b| a.score.total_cmp(&b.score))
            });
            if let Some(c) = detour {
                map.tracks[k].points = c.path;
            } else {
                clear = false;
            }
        }
        // A detour may have opened the missing label slot. Retry only
        // the signs against the new strokes before exploring more bends.
        if clear && !placed {
            placed = self.clone().fit_drafts(map, first, drafts);
        }
        if quick && clear && placed {
            // Moving a draft can also make its marker nearer to the
            // wrong name, without any text or track intersection.
            for &(i, j) in drafts {
                let label = &map.labels[i];
                if label.text.iter().all(|t| t.trim().is_empty()) {
                    continue;
                }
                let sign = Sign::new(self.markers[j], label, self.size);
                if self.markers.iter().enumerate().any(|(k, &p)| k != j && sign.hides(p, self.marker)) {
                    return false;
                }
            }
            let mut strokes = Vec::new();
            for track in &map.tracks[first..] {
                for &[a, b] in track.points.array_windows() {
                    let stroke = Stroke::new(a, b, self.ink);
                    if strokes.iter().any(|&other| crosses(stroke, other)) {
                        return false;
                    }
                    strokes.push(stroke);
                }
            }
        }
        clear && placed
    }

    fn fit_drafts(&mut self, map: &mut Map, first: usize, drafts: &[(usize, usize)]) -> bool {
        // A later repair can open room for an earlier draft name. Use
        // the final courses when checking for labels still touching ink.
        self.tracks
            .extend(map.tracks[first..].iter().flat_map(|t| t.points.array_windows()).map(|&[a, b]| Stroke::new(a, b, self.ink)));
        let old_signs = self.signs.len();
        let mut clear = true;
        for &(i, j) in drafts {
            let at = self.markers[j];
            let sign = Sign::new(at, &map.labels[i], self.size);
            if map.labels[i].text[0].trim().is_empty() {
                continue;
            }
            self.signs.extend(
                drafts
                    .iter()
                    .filter(|&&(k, _)| k != i && !map.labels[k].text[0].trim().is_empty())
                    .map(|&(k, n)| Sign::new(self.markers[n], &map.labels[k], self.size)),
            );
            if self.tracks.iter().any(|&t| sign.hits(t)) || self.signs.iter().any(|&other| sign.overlaps(other)) {
                clear &= self.place(at, &mut map.labels[i]).is_some();
            }
            self.signs.truncate(old_signs);
        }
        for &(i, j) in drafts {
            if !map.labels[i].text[0].trim().is_empty() {
                self.signs.push(Sign::new(self.markers[j], &map.labels[i], self.size));
            }
        }
        clear
    }

    // A continuous row of names can be wider than the entire length
    // budget for a short hop. Try crossing just beyond either end of
    // that row. The short diagonal legs keep the approaches independent
    // of the direction of the bypass.
    fn bypass(&self, a: Point, b: Point, others: &[Stroke], incoming: Option<Point>, outgoing: Option<Point>) -> Option<Course> {
        let mut best = None;
        let mut score = f64::INFINITY;
        for axis in [DIR[0], DIR[2], DIR[1], DIR[7]] {
            let along = normal(axis);
            let projection = |p| dot(p, axis);
            let mut span = [projection(a).min(projection(b)), projection(a).max(projection(b))];
            let lo = dot(a, along).min(dot(b, along));
            let hi = dot(a, along).max(dot(b, along));
            let mut intervals: Vec<_> = self
                .signs
                .iter()
                .filter_map(|l| {
                    let y = dot(l.center, along);
                    if y + l.extent(along) < lo || y - l.extent(along) > hi {
                        return None;
                    }
                    let x = projection(l.center);
                    let r = l.extent(axis) + self.ink + 0.01;
                    Some([x - r, x + r])
                })
                .collect();
            intervals.sort_by(|l, r| l[0].total_cmp(&r[0]));
            for &[x, y] in &intervals {
                if x <= span[1] && y > span[1] {
                    span[1] = y;
                }
            }
            for &[x, y] in intervals.iter().rev() {
                if y >= span[0] && x < span[0] {
                    span[0] = x;
                }
            }
            for edge in span {
                let sign = (edge - projection(a)).signum();
                for pad in [0., 0.25, 0.5, 1.] {
                    let lane = edge + sign * pad;
                    let arm = |p, d: f64| {
                        let length = lane - projection(p);
                        let q = add(p, scale(axis, length));
                        let u = add(p, scale(axis, d.abs() * sign));
                        (add(u, scale(along, d)), add(q, scale(along, d)))
                    };
                    for left in [0., 0.35, -0.35, 0.65, -0.65] {
                        let (p, u) = arm(a, left);
                        for right in [0., 0.35, -0.35, 0.65, -0.65] {
                            let (q, v) = arm(b, right);
                            let mut path = vec![a];
                            if left != 0. {
                                path.push(p);
                            }
                            path.extend([u, v]);
                            if right != 0. {
                                path.push(q);
                            }
                            path.push(b);
                            let c = Course::new(path);
                            let cost = c.score
                                + incoming.map_or(0., |d| turn(d, c.first()))
                                + outgoing.map_or(0., |d| turn(c.last(), d));
                            if cost < score && !c.crosses(others, self.ink) && self.accepts(&c.path) {
                                best = Some(c);
                                score = cost;
                            }
                        }
                    }
                }
            }
        }
        best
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
                if sign.ink_gap_squared(p) < crate::math::square(self.marker) {
                    continue;
                }
                let hits = self.signs.iter().filter(|&&l| l.overlaps(sign)).count()
                    + self.markers.iter().filter(|&&m| m != p && sign.hides(m, self.marker)).count()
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
        self.tracks.extend(c.path.array_windows().map(|&[a, b]| Stroke::new(a, b, self.ink)));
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
