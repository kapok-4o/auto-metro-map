use super::*;

// A trial only appends geometry. Edits to existing draft labels are
// deferred until every name fits, so rollback needs no copy of the map.
#[derive(Clone, Copy)]
pub(super) struct Checkpoint {
    markers: usize,
    tracks: usize,
    signs: usize,
    stations: usize,
    drawn: usize,
    labels: usize,
}

impl Checkpoint {
    pub(super) fn new(scene: &Scene, map: &Map) -> Self {
        Self {
            markers: scene.markers.len(),
            tracks: scene.tracks.len(),
            signs: scene.signs.len(),
            stations: map.stations.len(),
            drawn: map.tracks.len(),
            labels: map.labels.len(),
        }
    }

    pub(super) fn restore_scene(self, scene: &mut Scene) {
        scene.markers.truncate(self.markers);
        scene.tracks.truncate(self.tracks);
        scene.signs.truncate(self.signs);
    }

    pub(super) fn restore_map(self, map: &mut Map) {
        map.stations.truncate(self.stations);
        map.tracks.truncate(self.drawn);
        map.labels.truncate(self.labels);
    }
}

impl Scene {
    // Work backwards first. Each arriving direction can have a different
    // cheapest continuation, or no continuation at all at a busy junction.
    pub(super) fn connect(
        &mut self,
        map: &mut Map,
        stops: &[Stop],
        sections: &mut [Section],
        drafts: &[(usize, Point)],
    ) -> Option<()> {
        for i in (0..sections.len()).rev() {
            let (head, tail) = sections.split_at_mut(i + 1);
            let paths = &mut head[i].paths;
            let continuation = DIR.map(|u| {
                tail.first()
                    .map_or(0., |next| next.paths.iter().map(|d| d.score + turn(u, d.first())).fold(f64::INFINITY, f64::min))
            });
            for c in paths.iter_mut() {
                c.score += (c.path.len() - 2) as f64 * 2.;
                let v = c.last();
                if let Some(k) = DIR.iter().position(|&u| det(u, v).abs() < EPS && dot(u, v) > 0.) {
                    c.score += continuation[k]
                }
            }
            paths.retain(|c| c.score.is_finite());
            paths.sort_by(|a, b| a.score.total_cmp(&b.score));
            paths.first()?;
        }
        // A later hop can meet a new name, marker or lane. Backtrack by
        // truncating only appended elements, without cloning the base map.
        let mut stack = Vec::new();
        let first_track = self.tracks.len();
        let mut choices = vec![0; sections.len()];
        let mut attempts = 0;
        loop {
            let i = stack.len();
            let state = Checkpoint::new(self, map);
            let mut restore = state;
            if let Some(section) = sections.get_mut(i) {
                let incoming = if i == 0 {
                    None
                } else {
                    let &[a, b] = map.tracks.last()?.points.last_chunk::<2>()?;
                    Some((b, sub(b, a)))
                };
                if let Some((b, heading)) = incoming.filter(|_| choices[i] == 0) {
                    let end = *section.paths.first()?.path.last()?;
                    let axis = sub(end, b);
                    let shared = self.tracks.iter().any(|t| t.ends_at(b) && t.ends_at(end));
                    let score = |c: &Course| {
                        let switch = shared && det(axis, heading) * det(axis, c.first()) > EPS;
                        c.score + turn(heading, c.first()) + if switch { 3. } else { 0. }
                    };
                    section.paths.sort_by(|a, b| score(a).total_cmp(&score(b)));
                }
                if let Some(c) = section.paths.get(choices[i]) {
                    choices[i] += 1;
                    attempts += 1;
                    if attempts > choices.len() + if drafts.is_empty() { 10 } else { 7 } {
                        return None;
                    }
                    if incoming.is_none_or(|(_, v)| turn(v, c.first()).is_finite())
                        && self.accepts(&c.path)
                        && !c.crosses(&self.tracks[first_track..], self.ink)
                        && self.layout(map, &stops[section.start..=section.end], c).is_some()
                    {
                        stack.push(state);
                        continue;
                    }
                } else {
                    choices[i] = 0;
                    restore = stack.pop()?;
                }
            } else {
                let mut names = Vec::new();
                for &(idx, at) in drafts {
                    let mut label = map.labels[idx].clone();
                    if !label.text[0].trim().is_empty() {
                        let Some(sign) = self.place(at, &mut label) else {
                            // Changing an unrelated last hop cannot make
                            // room for a name back at the start.
                            if let Some(k) =
                                sections.iter().position(|s| s.paths.first().is_some_and(|c| c.path.last() == Some(&at)))
                            {
                                while stack.len() > k + 1 {
                                    stack.pop();
                                }
                                choices[k + 1..].fill(0);
                            } else {
                                stack.truncate(1);
                                choices[1..].fill(0);
                            }
                            break;
                        };
                        self.signs.push(sign);
                    }
                    names.push((idx, label));
                }
                if names.len() == drafts.len() {
                    for (idx, label) in names {
                        map.labels[idx] = label;
                    }
                    return Some(());
                }
                restore = stack.pop()?;
            }
            restore.restore_scene(self);
            restore.restore_map(map);
        }
    }

    pub(super) fn layout(&mut self, map: &mut Map, stops: &[Stop], c: &Course) -> Option<()> {
        let first_track = self.tracks.len();
        let service = map.lines.len().checked_sub(1)?;
        self.tracks.extend(c.path.array_windows().map(|&[a, b]| Stroke::new(a, b, self.ink)));
        if stops.len() == 2 && stops.iter().all(|s| matches!(s, Stop::Existing(_))) {
            map.tracks.push(Track { points: c.path.clone(), lines: vec![service] });
            return Some(());
        }
        let mut lengths = vec![0.];
        let mut total = 0.;
        for s in &self.tracks[first_track..] {
            total += s.len;
            lengths.push(total);
        }
        let last = stops.len() - 1;
        let step = total / last as f64;
        let mut cuts = Vec::new();
        for (i, stop) in stops.iter().enumerate() {
            let target = step * i as f64;
            let Stop::New { id, name } = stop else {
                cuts.push((target, if i == 0 { c.path[0] } else { *c.path.last()? }));
                continue;
            };
            let mut label =
                Label { station: id.clone(), text: vec![name.clone()], font_scale: self.new_font_scale, ..Label::default() };
            let samples = if i == 0 || i == last {
                0
            } else if self.level == 5 {
                36
            } else {
                12
            };
            let (cut, at, sign) = (0..=samples).find_map(|k| {
                let shift = ((k + 1) / 2) as f64 * if k % 2 == 0 { 1. } else { -1. };
                let cut = target + shift * step * if samples == 36 { 0.025 } else { 0.075 };
                let j = lengths[1..].partition_point(|&d| d < cut).min(c.path.len() - 2);
                let s = self.tracks[first_track + j];
                let at = if i == last { *c.path.last()? } else { add(s.a, scale(s.axis, cut - lengths[j])) };
                if !valid(at)
                    || self.markers.iter().any(|&m| distance(m, at) < if self.level == 5 { 0.41 } else { 0.46 })
                    || self.tracks[..first_track].iter().any(|t| t.gap(at) <= self.marker + t.radius + EPS)
                    || self.signs.iter().any(|l| l.hides(at, self.marker))
                {
                    return None;
                }
                let sign = if name.trim().is_empty() { None } else { Some(self.place(at, &mut label)?) };
                Some((cut, at, sign))
            })?;
            cuts.push((cut, at));
            map.stations.push(MapStation { id: id.clone(), at, lines: vec![service] });
            self.markers.push(at);
            if let Some(sign) = sign {
                map.labels.push(label);
                self.signs.push(sign);
            }
        }
        for &[(from, a), (to, b)] in cuts.array_windows() {
            let mut points = vec![a];
            for (p, &d) in c.path.iter().zip(&lengths).skip(1).take(c.path.len() - 2) {
                if d > from + 1e-10 && d < to - 1e-10 {
                    points.push(*p);
                }
            }
            points.push(b);
            if self.level < 5
                && (to - from > self.factor() * octile(sub(b, a)) + EPS
                    || dot(sub(points[1], a), sub(b, a)) <= EPS
                    || points.len() > if self.level == 0 { 4 } else { 6 })
            {
                return None;
            }
            for &[p, q] in points.array_windows() {
                let s = Stroke::new(p, q, self.ink);
                if self.markers.iter().any(|&m| m != a && m != b && s.gap(m) < self.clearance()) {
                    return None;
                }
            }
            map.tracks.push(Track { points, lines: vec![service] });
        }
        Some(())
    }

    // Give a long name two balanced rows before increasing the gap.
    // Only split on a space, so joining the rows preserves the spelling.
    pub(super) fn place(&self, p: Point, label: &mut Label) -> Option<Sign> {
        self.place_if(p, label, &|_| true)
    }

    pub(super) fn place_if(&self, p: Point, label: &mut Label, accept: &dyn Fn(&Label) -> bool) -> Option<Sign> {
        // All alignments, gaps and line breaks see the same obstacles.
        let size = label.size(self.size);
        let width = label.text.iter().map(|row| crate::text::text_width(row, size)).fold(0., f64::max);
        let radius = width + size * (1. + LEADING * label.text.len() as f64) + self.marker + 2.1;
        let mut local = self.nearby(Area::new(p, p, radius));
        local.markers.retain(|&m| m != p);
        local.signs.reverse();
        local.tracks.reverse();
        let near = &[0.24, 0.31, 0.43, 0.58];
        if let Some(s) = local.position(p, label, near, accept) {
            return Some(s);
        }
        if let [name] = label.text.as_slice() {
            let cut = name
                .match_indices(' ')
                .map(|(i, _)| i)
                .filter(|&i| i > 0 && i + 1 < name.len())
                .min_by_key(|&i| i.abs_diff(name.len() / 2));
            if let Some(i) = cut {
                let rows = vec![name[..i].to_owned(), name[i + 1..].to_owned()];
                let original = std::mem::replace(&mut label.text, rows);
                if let Some(s) = local.position(p, label, near, accept) {
                    return Some(s);
                }
                if let Some(s) = local.position(p, label, &[0.213, 0.27, 0.36, 0.49, 0.68, 0.8, 1., 1.3, 1.6], accept) {
                    return Some(s);
                }
                label.text = original;
            }
        }
        local
            .position(p, label, &[0.213, 0.27, 0.36, 0.49, 0.68, 0.8, 1.1, 1.5, 2.], accept)
            .or_else(|| local.corner(p, label, accept))
    }

    // At a junction both edges of a name can be blocked. Face a corner
    // towards the stop, keeping the full row between the two approaches.
    fn corner(&self, p: Point, label: &mut Label, accept: &dyn Fn(&Label) -> bool) -> Option<Sign> {
        let [row] = label.text.as_slice() else { return None };
        let size = label.size(self.size);
        let width = crate::text::text_width(row, size);
        let half = [width * 0.5, size * 0.5];
        for gap in [self.marker + 0.015, 0.35, 0.46, 0.6, 0.8, 1., 1.4, 2.] {
            for (axis, angle) in [(DIR[0], 0.), (DIR[7], -45.)] {
                for u in [1., -1.] {
                    for v in [-1., 1.] {
                        for [c, s] in [[DIAG, DIAG], [0.8, 0.6], [0.6, 0.8], [0.96, 0.28], [0.28, 0.96]] {
                            let center =
                                add(p, add(scale(axis, u * (half[0] + gap * c)), scale(normal(axis), v * (half[1] + gap * s))));
                            let sign = Sign::at(p, center, axis, half);
                            if self.tracks.iter().all(|&t| !sign.hits(t))
                                && self.signs.iter().all(|&o| !sign.overlaps(o))
                                && self.markers.iter().all(|&m| m == p || !sign.hides(m, self.marker))
                            {
                                label.angle = angle;
                                label.anchor = if u < 0. { Anchor::End } else { Anchor::Start };
                                label.at = add(center, add(scale(axis, -u * half[0]), scale(normal(axis), 0.3 * size)));
                                if accept(label) {
                                    return Some(sign);
                                }
                            }
                        }
                    }
                }
            }
        }
        None
    }

    // Slide the baseline along each edge before moving it away.
    fn position(&self, p: Point, label: &mut Label, gaps: &[f64], accept: &dyn Fn(&Label) -> bool) -> Option<Sign> {
        let size = label.size(self.size);
        let width = label.text.iter().map(|row| crate::text::text_width(row, size)).fold(0., f64::max);
        let extra = label.text.len().saturating_sub(1) as f64 * LEADING * size;
        let [w, h] = [width / 2., (extra + size) / 2.];
        for &gap in gaps {
            let gap = gap.max(self.marker + 0.013);
            for (axis, angle) in [(DIR[0], 0.), (DIR[7], -45.)] {
                for t in [0., -0.5, 0.5, 1., -1., 0.75, -0.75, 0.25, -0.25] {
                    for side in [1., -1.] {
                        for (x, y, anchor) in [
                            (side * (w + gap), t * h, if side > 0. { Anchor::Start } else { Anchor::End }),
                            (t * w, side * (h + gap), Anchor::Middle),
                        ] {
                            let center = add(p, add(scale(axis, x), scale(normal(axis), y)));
                            let sign = Sign::at(p, center, axis, [w, h]);
                            if self.markers.iter().any(|&m| sign.hides(m, self.marker))
                                || self.signs.iter().any(|&other| sign.overlaps(other))
                                || self.tracks.iter().any(|&s| sign.hits(s))
                            {
                                continue;
                            }
                            let shift = if anchor == Anchor::Middle { 0. } else { -side * w };
                            label.at = add(center, add(scale(axis, shift), scale(normal(axis), 0.3 * size - extra / 2.)));
                            label.anchor = anchor;
                            label.angle = angle;
                            if !accept(label) {
                                continue;
                            }
                            // The shorter row may leave an empty corner next
                            // to the platform. Check the actual nearest letter.
                            if label.text.len() > 1 {
                                let mut precise = sign;
                                precise.sight = crate::label::row_ink(label, self.size)
                                    .into_iter()
                                    .map(|r| Sign::at(p, r.center, r.axis, r.half).sight)
                                    .min_by(|a, b| a.len.total_cmp(&b.len))?;
                                if self.markers.iter().any(|&m| m != p && precise.hides(m, self.marker))
                                    || self.tracks.iter().any(|&s| precise.hits(s))
                                {
                                    continue;
                                }
                                return Some(precise);
                            }
                            return Some(sign);
                        }
                    }
                }
            }
        }
        None
    }
}
