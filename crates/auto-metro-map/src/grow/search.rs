use super::*;

impl Scene {
    pub(super) fn witness(&self, map: &Map, a: Point, b: Point) -> String {
        if a == b {
            if let Some(t) = self.tracks.iter().position(|s| s.gap(a) <= s.radius + self.marker + EPS) {
                return format!("track segment {t} at click");
            }
            if let Some(sign) = self.signs.iter().find(|l| l.hides(a, self.marker)) {
                return self.owner(map, sign.owner, "label");
            }
            return "occupied click".into();
        }
        match self.obstruction(a, b) {
            Some(Obstacle::Station(i)) => self.owner(map, self.markers[i], "station"),
            Some(Obstacle::Name(i)) => self.owner(map, self.signs[i].owner, "label"),
            Some(Obstacle::Track(i)) => format!("parallel track segment {i}"),
            None => "approach or bend at crossing".into(),
        }
    }

    fn owner(&self, map: &Map, p: Point, kind: &str) -> String {
        map.stations.iter().find(|s| s.at == p).map_or_else(|| format!("{kind} at {p:?}"), |s| format!("{kind} {}", s.id))
    }

    pub(super) fn routes(&self, a: Point, b: Point, parts: usize) -> Vec<Course> {
        if distance(a, b) < EPS {
            return Vec::new();
        }
        if self.level == 0 {
            return self.bounded(a, b, parts, LIMIT);
        }
        if self.level <= 2
            && self.markers.iter().any(|&p| p != a && p != b && distance(a, p).min(distance(b, p)) < self.clearance())
        {
            return Vec::new();
        }
        let mut paths = Vec::new();
        let span = octile(sub(b, a));
        if self.level != 2 && (span < 12. || self.level == 5) {
            paths = self.enumerate(a, b, parts, self.factor(), false);
        }
        if paths.is_empty() && matches!(self.level, 1 | 5) && span < 12. {
            let nearby = self.nearby(Area::new(a, b, 1. + 0.5 * self.factor() * span));
            nearby.extra_bends(a, b, &mut paths, false);
            if paths.is_empty() && self.level <= 2 {
                nearby.extra_bends(b, a, &mut paths, true);
            }
            if paths.is_empty() && parts == 1 && span <= 9. {
                nearby.join_rays(a, b, &mut paths);
            }
        }

        // A short hop through closely spaced stations can still need a
        // detour. Try the bounded search before relaxing its clearance.
        if paths.is_empty()
            && (self.level == 5 || (self.level == 1 && parts > 1) || ((1..=2).contains(&self.level) && span < 10.))
        {
            self.search(a, b, parts, &mut paths, None);
            // The bounded search samples turns from the departure end.
            // A long approach to a busy stop can hide the narrow exit
            // that is visible when searching from the other direction.
            if paths.is_empty() && self.level == 1 && parts > 1 {
                self.search(b, a, parts, &mut paths, None);
                for path in &mut paths {
                    path.path.reverse();
                }
            }
        }
        paths
    }

    // Grow a short prefix on each free ray, then join it to the exact
    // endpoint with an elbow. Keep a bounded number of prefixes at each
    // depth, so four turns don't require a search over a full map grid.
    pub(super) fn extra_bends(&self, a: Point, b: Point, paths: &mut Vec<Course>, reverse: bool) {
        let limit = self.factor() * octile(sub(b, a));
        let mut front = vec![(0., 0., [a; 3])];
        let short_exit = self.level == 5 && self.tracks.iter().any(|t| t.ends_at(a));
        for depth in 1..=3 {
            let mut next = Vec::new();
            for (_, used, path) in &front {
                let p = path[depth - 1];
                let delta = sub(b, p);
                for v in DIR {
                    if depth == 1 {
                        if !reverse && dot(v, delta) <= EPS {
                            continue;
                        }
                    } else {
                        let prev = sub(p, path[depth - 2]);
                        if dot(v, prev) < -EPS || det(v, prev).abs() < EPS {
                            continue;
                        }
                    }
                    let d = octile(delta);
                    let short = [0.04, 0.085, 0.12, 0.2, 0.25];
                    let regular = [0.16, 0.29, 0.46, 0.65, 0.87, 1.12, 1.5, 2., d * 0.36, d * 0.63];
                    for t in
                        regular.into_iter().chain(short.into_iter().take(if depth == 1 && short_exit { short.len() } else { 0 }))
                    {
                        let q = add(p, scale(v, t));
                        let remain = sub(b, q);
                        let estimate = used + t + octile(remain);
                        if estimate > limit + EPS || !self.clear(Stroke::new(p, q, self.ink), a, b) {
                            continue;
                        }
                        if depth < 3 {
                            let mut steps = *path;
                            steps[depth] = q;
                            next.push((estimate + 0.07 * (t - 0.7).abs(), used + t, steps));
                        }
                        if depth == 1 {
                            continue;
                        }
                        for u in DIR {
                            if dot(u, v) < -EPS || det(u, v).abs() < EPS {
                                continue;
                            }
                            let side = det(u, remain);
                            let along = dot(u, remain);
                            if along < 0.08 || side.abs() < 0.08 {
                                continue;
                            }
                            for h in [along - side.abs(), along] {
                                if h < 0.08 {
                                    continue;
                                }
                                let r = add(q, scale(u, h));
                                if used + t + h + distance(r, b) > limit + EPS
                                    || !self.clear(Stroke::new(r, b, self.ink), a, b)
                                    || !self.clear(Stroke::new(q, r, self.ink), a, b)
                                {
                                    continue;
                                }
                                let mut points = Vec::with_capacity(depth + 3);
                                points.extend_from_slice(&path[..depth]);
                                points.extend([q, r, b]);
                                if reverse {
                                    if dot(sub(r, b), sub(a, b)) <= EPS {
                                        continue;
                                    }
                                    points.reverse();
                                }
                                let c = Course::new(points);
                                if c.score.is_finite() {
                                    paths.push(c)
                                }
                                if paths.len() >= 8 {
                                    return;
                                }
                            }
                        }
                    }
                }
            }
            if !paths.is_empty() {
                return;
            }
            next.sort_by(|l, r| l.0.total_cmp(&r.0));
            next.truncate(if depth == 1 { 8 } else { 12 });
            front = next;
        }
    }

    // Project the free rays from both ends onto the normal of a middle
    // segment. Overlapping intervals give a continuous range of offsets
    // for that segment, including narrow gaps between parallel tracks.
    fn join_rays(&self, a: Point, b: Point, paths: &mut Vec<Course>) {
        const MIN: f64 = 0.035;
        #[derive(Clone, Copy)]
        struct Ray {
            at: Point,
            dir: Point,
            used: f64,
            reach: f64,
        }
        let delta = sub(b, a);
        let span = octile(delta);
        let limit = self.factor() * span;
        let rays = |from: Point, to: Point| {
            let mut rays = Vec::new();
            let reach = |p, u, used: f64| {
                let open = |t| {
                    let q = add(p, scale(u, t));
                    used + t + octile(sub(q, to)) <= limit + EPS && self.clear(Stroke::new(p, q, self.ink), from, to)
                };
                if !open(MIN) {
                    return 0.;
                }
                let (mut lo, mut hi) = (MIN, limit - used);
                for _ in 0..8 {
                    let mid = 0.5 * (lo + hi);
                    if open(mid) {
                        lo = mid
                    } else {
                        hi = mid
                    }
                }
                lo
            };
            for u in DIR {
                if from == a && dot(u, delta) <= EPS {
                    continue;
                }
                let far = reach(from, u, 0.);
                if far < MIN {
                    continue;
                }
                rays.push(Ray { at: from, dir: u, used: 0., reach: far });
                let n = (far / 0.25).ceil().clamp(1., 7.) as usize;
                for used in [0.18, 0.25456, 0.26, 0.3677, 1., 1.4143]
                    .into_iter()
                    .filter(|&t| t <= far)
                    .chain((0..=n).map(|i| MIN + (far - MIN) * (i as f64 / n as f64)))
                {
                    let at = add(from, scale(u, used));
                    for v in DIR {
                        if dot(u, v) < -EPS || det(u, v).abs() < EPS {
                            continue;
                        }
                        let len = reach(at, v, used);
                        if len >= MIN {
                            rays.push(Ray { at, dir: v, used, reach: len })
                        }
                    }
                }
            }
            rays
        };
        let left = rays(a, b);
        if left.is_empty() {
            return;
        }
        let right = rays(b, a);
        let mut directions = DIR;
        directions.sort_by(|&u, &v| dot(v, delta).total_cmp(&dot(u, delta)));
        let mut found = 0;
        let mut budget = 480;
        for axis in directions {
            let project = |r: &Ray, sign: f64| {
                let step = det(axis, r.dir);
                if step.abs() < EPS || sign * dot(axis, r.dir) < -EPS {
                    return None;
                }
                let z = det(axis, r.at);
                let x = z + step * MIN;
                let y = z + step * r.reach;
                Some((x.min(y), x.max(y), z, 1. / step))
            };
            let mut ends: Vec<_> = right.iter().filter_map(|r| Some((project(r, -1.)?, r))).collect();
            ends.sort_by(|((x, ..), _), ((y, ..), _)| x.total_cmp(y));
            for start in &left {
                let Some((lo, hi, x, dx)) = project(start, 1.) else { continue };
                for &((lower, upper, y, dy), end) in &ends {
                    if lower > hi {
                        break;
                    }
                    if upper < lo || start.used + end.used == 0. {
                        continue;
                    }
                    let low = lo.max(lower);
                    let high = hi.min(upper);
                    let mut range = Interval { lo: low, hi: high };
                    let along = dot(axis, sub(end.at, start.at));
                    let (u, v) = (dot(axis, start.dir), dot(axis, end.dir));
                    let h0 = along + x * dx * u - y * dy * v;
                    let slope = dy * v - dx * u;
                    let cost = start.used + end.used + h0 - x * dx - y * dy;
                    if !range.require(h0, slope, MIN) || !range.require(limit - cost, -slope - dx - dy, 0.) {
                        continue;
                    }
                    for w in [0.5, 0.05, 0.95, 0.25, 0.75] {
                        let z = range.lo + (range.hi - range.lo) * w;
                        let p = add(start.at, scale(start.dir, (z - x) * dx));
                        let q = add(end.at, scale(end.dir, (z - y) * dy));
                        if budget == 0 {
                            return;
                        }
                        budget -= 1;
                        if !self.clear(Stroke::new(p, q, self.ink), a, b) {
                            continue;
                        }
                        let mut line = vec![a];
                        if start.used > 0. {
                            line.push(start.at);
                        }
                        line.extend([p, q]);
                        if end.used > 0. {
                            line.push(end.at);
                        }
                        line.push(b);
                        // Turns within an interchange circle can hide the
                        // actual departure direction.
                        if (self.level < 5 && distance(a, line[1]) < self.marker && self.tracks.iter().any(|t| t.ends_at(a)))
                            || !self.accepts(&line)
                        {
                            continue;
                        }
                        paths.push(Course::new(line));
                        found += 1;
                        if found >= 12 {
                            return;
                        }
                        break;
                    }
                }
            }
        }
    }

    // When the eight sample offsets miss a narrow opening, approach
    // the click from its neighbour. End the last leg at the projection
    // of the click on the ray, staying inside the one-cell disk.
    pub(super) fn slide(&mut self, fixed: &[(usize, usize)], drafts: &[(usize, usize)], sections: &mut [Section], map: &Map) {
        let mut budget = 10;
        for i in 0..sections.len() {
            if !sections[i].paths.is_empty() {
                continue;
            }
            for reverse in [false, true] {
                let k = if reverse { i } else { i + 1 };
                let j = fixed[k].1;
                let Some(&(label, _)) = drafts.iter().find(|&&(_, n)| n == j) else { continue };
                if fixed.iter().filter(|&&(_, n)| n == j).count() != 1 {
                    continue;
                }
                let original = map.stations[j].at;
                let start = self.markers[fixed[if reverse { i + 1 } else { i }].1];
                let previous = self.markers[j];
                let mut local = self.nearby(Area::new(start, original, 2. + distance(start, original)));
                let Some(idx) = local.markers.iter().position(|&p| p == self.markers[j]) else { continue };
                local.markers.swap_remove(idx);
                let mut ways = local.approaches(start, original, reverse);
                ways.sort_by(|a, b| a.score.total_cmp(&b.score));
                let mut tried = vec![];
                for way in ways {
                    let site = if reverse { way.path[0] } else { *way.path.last().unwrap_or(&original) };
                    if budget == 0 {
                        return;
                    }
                    if tried.iter().any(|&p| distance(p, site) < 0.16) {
                        continue;
                    }
                    tried.push(site);
                    budget -= 1;
                    let mut label = map.labels[label].clone();
                    if !label.text[0].trim().is_empty() && local.place(site, &mut label).is_none() {
                        continue;
                    }
                    let adjacent = if reverse { i.checked_sub(1) } else { (i + 1 < sections.len()).then_some(i + 1) };
                    if let Some(h) = adjacent {
                        let (a, b) =
                            if reverse { (self.markers[fixed[h].1], site) } else { (site, self.markers[fixed[h + 1].1]) };
                        self.markers[j] = site;
                        let mut paths = self.enumerate(a, b, 1, RELAXED, false);
                        if paths.is_empty() && budget >= 2 && tried.len() < 3 {
                            budget -= 2;
                            self.nearby(Area::new(a, b, 2. + distance(a, b))).extra_bends(a, b, &mut paths, false);
                        }
                        paths.retain(|p| {
                            if reverse { turn(p.last(), way.first()) } else { turn(way.last(), p.first()) }.is_finite()
                        });
                        if paths.is_empty() && !sections[h].paths.is_empty() {
                            self.markers[j] = previous;
                            continue;
                        }
                        sections[h].paths = paths;
                    }
                    self.markers[j] = site;
                    sections[i].paths.push(way);
                    break;
                }
                if !sections[i].paths.is_empty() {
                    break;
                }
            }
        }
    }

    // If neither click can be reached from its fixed neighbour, look
    // for a chord between the two disks. Both outer courses must still
    // connect. Stage the replacement until all three intervals fit.
    pub(super) fn bridge(&mut self, fixed: &[(usize, usize)], drafts: &[(usize, usize)], sections: &mut [Section], map: &Map) {
        let mut budget = 14;
        for i in 0..sections.len() {
            if !sections[i].paths.is_empty() {
                continue;
            }
            if budget == 0 {
                return;
            }
            let (x, y) = (fixed[i].1, fixed[i + 1].1);
            let free = |j| drafts.iter().any(|&(_, n)| n == j) && fixed.iter().filter(|&&(_, n)| n == j).count() == 1;
            if !free(x) || !free(y) {
                continue;
            }
            let (a, b) = (map.stations[x].at, map.stations[y].at);
            let mut local = self.nearby(Area::new(a, b, 3. + distance(a, b)));
            local.markers.retain(|&m| m != self.markers[x] && m != self.markers[y]);
            let candidates = |p| {
                let mut points = Vec::new();
                for r in [0., 0.48, 0.93] {
                    for u in DIR {
                        let q = add(p, scale(u, r));
                        if local.site_free(usize::MAX, q) {
                            points.push(q)
                        }
                        if r == 0. {
                            break;
                        }
                    }
                }
                points
            };
            let left = candidates(a);
            let right = candidates(b);
            // The outer hops depend on one site each, not on the pair.
            let left: Vec<_> = left.into_iter().map(|p| (p, i > 0 && !local.quick(self.markers[fixed[i - 1].1], p))).collect();
            let right: Vec<_> =
                right.into_iter().map(|q| (q, i + 1 < sections.len() && !local.quick(q, self.markers[fixed[i + 2].1]))).collect();
            let mut choices = Vec::new();
            for &(p, slow_left) in &left {
                for &(q, slow_right) in &right {
                    if distance(p, q) < 0.46 || dot(sub(q, p), sub(b, a)) <= EPS {
                        continue;
                    }
                    let mut cost = distance(p, a) + distance(q, b);
                    if !local.quick(p, q) {
                        cost += 2.
                    }
                    if slow_left {
                        cost += 0.6
                    }
                    if slow_right {
                        cost += 0.6
                    }
                    choices.push((cost, p, q));
                }
            }
            choices.sort_by(|a, b| a.0.total_cmp(&b.0));
            let previous = (self.markers[x], self.markers[y]);
            for (_, p, q) in choices {
                if budget == 0 {
                    return;
                }
                budget -= 1;
                let middle = local.enumerate(p, q, 1, RELAXED, false);
                if middle.is_empty() {
                    continue;
                }
                let lo = i.saturating_sub(1);
                let end = (i + 2).min(sections.len());
                let mut trial = sections[lo..end].to_vec();
                trial[i - lo].paths = middle;
                self.markers[x] = p;
                self.markers[y] = q;
                for h in (lo..end).filter(|&h| h != i) {
                    let (start, finish) = (self.markers[fixed[h].1], self.markers[fixed[h + 1].1]);
                    trial[h - lo].paths = self.enumerate(start, finish, 1, RELAXED, false);
                }
                if trial.windows(2).all(|pair| pair[0].joins(&pair[1])) {
                    sections[lo..end].clone_from_slice(&trial);
                    break;
                }
                (self.markers[x], self.markers[y]) = previous;
            }
        }
    }

    pub(super) fn approaches(&self, start: Point, goal: Point, reverse: bool) -> Vec<Course> {
        let mut paths = Vec::new();
        let mut layer = vec![(0., 0., [start; 5])];
        for depth in 0..5 {
            let mut next = Vec::new();
            for (_, used, prefix) in &layer {
                let p = prefix[depth];
                let d = sub(goal, p);
                for u in DIR {
                    if depth == 0 {
                        if !reverse && dot(u, d) < -1. {
                            continue;
                        }
                    } else {
                        let v = sub(p, prefix[depth - 1]);
                        if dot(v, u) < -EPS || det(u, v).abs() < EPS {
                            continue;
                        }
                    }
                    let h = dot(d, u);
                    let cross = det(u, d).abs();
                    if cross < 1. {
                        for t in [h, h - 0.42, h + 0.42, h - 0.82, h + 0.82] {
                            if t < 0.12 {
                                continue;
                            }
                            let q = add(p, scale(u, t));
                            let shift = distance(q, goal);
                            if shift > 1.
                                || used + t > RELAXED * octile(sub(q, start))
                                || !self.site_free(usize::MAX, q)
                                || !self.clear(Stroke::new(p, q, self.ink), start, q)
                            {
                                continue;
                            }
                            let mut path = prefix[..=depth].to_vec();
                            path.push(q);
                            if reverse {
                                path.reverse()
                            }
                            if dot(sub(path[1], path[0]), sub(*path.last().unwrap_or(&q), path[0])) <= EPS {
                                continue;
                            }
                            let mut course = Course::new(path);
                            course.score += shift * 3.;
                            paths.push(course);
                            if paths.len() > 56 {
                                return paths;
                            }
                        }
                    }
                    if depth == 4 {
                        continue;
                    }
                    for t in [0.13, 0.18, 0.255, 0.36, 0.54, 0.78, 1., 1.4, 1.8, 2.4, h - cross, h] {
                        if t < 0.12 {
                            continue;
                        }
                        let q = add(p, scale(u, t));
                        let cost = used + t;
                        let estimate = cost + octile(sub(goal, q));
                        if estimate > RELAXED * (octile(sub(goal, start)) + 1.)
                            || !self.clear(Stroke::new(p, q, self.ink), start, goal)
                        {
                            continue;
                        }
                        let mut push = *prefix;
                        push[depth + 1] = q;
                        next.push((estimate + 0.20 * distance(q, goal), cost, push));
                    }
                }
            }
            if paths.len() >= 12 {
                break;
            }
            next.sort_by(|a, b| a.0.total_cmp(&b.0));
            layer.clear();
            for node in next {
                if !layer.iter().any(|(_, _, p)| distance(p[depth + 1], node.2[depth + 1]) < 0.10) {
                    layer.push(node);
                    if layer.len() == 22 {
                        break;
                    }
                }
            }
        }
        paths
    }

    // Decide which sites need attention before moving any of them.
    // Invalidating an adjacent course must not displace the next stop.
    pub(super) fn shift(&mut self, fixed: &[(usize, usize)], drafts: &[(usize, usize)], sections: &mut [Section], map: &Map) {
        let mut affected = vec![false; fixed.len()];
        for (i, section) in sections.iter().take(fixed.len().saturating_sub(1)).enumerate() {
            if section.paths.is_empty() {
                affected[i] = true;
                affected[i + 1] = true;
            } else if i > 0 && !sections[i - 1].joins(section) {
                affected[i] = true;
            }
        }
        for &(label, j) in drafts {
            let Some(k) = fixed.iter().position(|&(_, i)| i == j) else { continue };
            let original = map.stations[j].at;
            if self.markers[j] != original {
                continue;
            }
            let adjacent: Vec<_> = fixed
                .iter()
                .enumerate()
                .filter(|&(_, &(_, i))| i == j)
                .flat_map(|(k, _)| [k.checked_sub(1), (k + 1 < fixed.len()).then_some(k)].into_iter().flatten())
                .collect();
            let mut text = map.labels[label].clone();
            let free = self.site_free(j, original);
            if free && !affected[k] && (text.text[0].is_empty() || self.place(original, &mut text).is_some()) {
                continue;
            }
            let radius =
                adjacent.iter().map(|&i| distance(self.markers[fixed[i].1], self.markers[fixed[i + 1].1])).fold(0., f64::max);
            let mut local = self.nearby(Area::new(original, original, 3. + radius));
            if let Some(index) = local.markers.iter().position(|&p| p == original) {
                local.markers.swap_remove(index);
            }
            let mut best = None;
            let mut chosen = original;
            let mut sites = Vec::new();
            for r in [0.16, 0.32, 0.48, 0.64, 0.83, 0.99] {
                sites.extend(DIR.iter().map(|&dir| add(original, scale(dir, r))));
            }
            if self.level == 1 {
                // A draft next to a parallel line can miss the usable lane
                // by a fraction of a cell. Project onto both lane offsets,
                // including the point where a direct approach meets them.
                for &t in &local.tracks {
                    if t.gap(original) > 1.8 {
                        continue;
                    }
                    let n = normal(t.axis);
                    for d in [t.radius + self.ink + 0.02, 1.] {
                        let side = dot(n, sub(original, t.a));
                        let p = add(original, scale(n, d.copysign(side) - side));
                        if distance(p, original) > 1. {
                            continue;
                        }
                        sites.push(p);
                        for &i in &adjacent {
                            let other = if fixed[i].1 == j { fixed[i + 1].1 } else { fixed[i].1 };
                            let q = self.markers[other];
                            for u in DIR {
                                let slope = dot(n, u);
                                if slope.abs() < EPS {
                                    continue;
                                }
                                let h = dot(n, sub(p, q)) / slope;
                                if h < 0.12 {
                                    continue;
                                }
                                let at = add(q, scale(u, h));
                                if distance(at, original) <= 1. {
                                    sites.push(at)
                                }
                            }
                        }
                    }
                }
                sites.sort_by(|&a, &b| distance(a, original).total_cmp(&distance(b, original)));
                sites.dedup_by(|a, b| distance(*a, *b) < EPS);
            }
            for p in sites.into_iter().take(80) {
                if !local.site_free(usize::MAX, p) {
                    continue;
                }
                self.markers[j] = p;
                let mut score = 0;
                for &i in &adjacent {
                    let a = self.markers[fixed[i].1];
                    let b = self.markers[fixed[i + 1].1];
                    if local.quick(a, b) {
                        score += 30;
                        continue;
                    }
                    let next = if a == p { b } else { a };
                    let count = DIR
                        .iter()
                        .filter(|&&u| {
                            dot(u, sub(next, p)) > EPS && local.clear(Stroke::new(p, add(p, scale(u, 0.36)), self.ink), p, next)
                        })
                        .count();
                    score += count;
                }
                if best.is_some_and(|n| score <= n) {
                    continue;
                }
                if !text.text[0].trim().is_empty() && local.place(p, &mut text.clone()).is_none() {
                    continue;
                }
                chosen = p;
                best = Some(score);
                if score == 30 * adjacent.len() {
                    break;
                }
            }
            self.markers[j] = chosen;
            if chosen != original {
                for i in adjacent {
                    sections[i].paths.clear();
                }
            }
        }
    }

    pub(super) fn quick(&self, a: Point, b: Point) -> bool {
        let d = sub(b, a);
        DIR.into_iter().any(|u| {
            let side = det(u, d).abs();
            let along = dot(u, d);
            if side < EPS {
                return along > EPS && self.accepts(&[a, b]);
            }
            [along - side, along].into_iter().any(|h| h > EPS && self.accepts(&[a, add(a, scale(u, h)), b]))
        })
    }

    pub(super) fn search(&self, a: Point, b: Point, parts: usize, paths: &mut Vec<Course>, incoming: Option<Point>) {
        self.walk(&[a], b, parts, paths, incoming, false);
    }

    pub(super) fn short_exits(&self, a: Point, b: Point, parts: usize) -> Vec<Course> {
        let local = self.nearby(Area::new(a, a, 2.));
        let mut found = Vec::new();
        for u in DIR {
            if local.clear(Stroke::new(a, add(a, scale(u, 0.27)), self.ink), a, b) {
                let mut more = Vec::new();
                self.walk(&[a, add(a, scale(u, 0.27))], b, parts, &mut more, None, true);
                found.extend(more);
                continue;
            }
            let mut options = Vec::new();
            for t in [0.21, 0.17, 0.14, 0.115, 0.08, 0.045] {
                let p = add(a, scale(u, t));
                if !local.clear(Stroke::new(a, p, self.ink), a, b) {
                    continue;
                }
                for v in DIR {
                    if dot(u, v) < -EPS || det(u, v).abs() < EPS {
                        continue;
                    }
                    for h in [0.46, 0.24, 0.13] {
                        let q = add(p, scale(v, h));
                        if !local.clear(Stroke::new(p, q, self.ink), a, b) {
                            continue;
                        }
                        options.push([a, p, q]);
                        break;
                    }
                }
            }
            options.sort_by(|l, r| distance(l[2], b).total_cmp(&distance(r[2], b)));
            for stub in options.iter().take(6) {
                let mut more = Vec::new();
                self.walk(stub, b, parts, &mut more, None, true);
                if !more.is_empty() {
                    found.extend(more);
                    break;
                }
            }
        }
        found
    }

    pub(super) fn walk(
        &self,
        prefix: &[Point],
        b: Point,
        parts: usize,
        paths: &mut Vec<Course>,
        incoming: Option<Point>,
        repair: bool,
    ) {
        self.walk_clear(prefix, b, parts, paths, incoming, repair, (&[], None));
    }

    // Include the other new hops and the arrival turn during the search.
    // Rejecting them after taking the first five paths can discard every
    // result before a legal detour is reached.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn walk_clear(
        &self,
        prefix: &[Point],
        b: Point,
        parts: usize,
        paths: &mut Vec<Course>,
        incoming: Option<Point>,
        repair: bool,
        (avoid, departure): (&[Stroke], Option<Point>),
    ) {
        let a = prefix[0];
        let start = prefix[prefix.len() - 1];
        let incoming = prefix.last_chunk::<2>().map(|&[p, q]| sub(q, p)).or(incoming);
        use std::{
            cmp::Reverse,
            collections::{BinaryHeap, HashMap},
        };
        let limit = (octile(sub(b, a)) * self.factor()).max(if repair {
            (parts as f64 * 3.).max(16.)
        } else if self.level == 5 {
            8.
        } else {
            0.
        });
        let goal = self.nearby(Area::new(b, b, 7.));
        let short = distance(a, b) < 10.;
        let first = if repair {
            if parts > 1 {
                0.35
            } else {
                0.21
            }
        } else if self.level == 2 {
            0.19
        } else {
            0.46
        };
        for pitch in [first, if repair { 0.135 } else { 0.27 }, 0.18, 0.09].into_iter().take(if self.level != 5 {
            1
        } else if repair {
            4
        } else if short {
            2
        } else {
            3
        }) {
            let pos = |x: i32, y: i32| add(start, [x as f64 * pitch, y as f64 * pitch]);
            let origin = (0i32, 0i32, 8usize);
            let mut queue = BinaryHeap::from([Reverse((0i64, 0i64, origin))]);
            let mut visited = HashMap::from([(origin, (0i64, origin))]);
            let mut tiles = HashMap::new();
            // The heap resolves equal costs by position and heading. The
            // tables are only used for direct lookups, never for iteration.
            let budget = if repair {
                7000
            } else if self.level == 2 {
                70
            } else if self.level == 1 {
                380
            } else if short {
                200
            } else if self.level == 5 {
                2400
            } else {
                400
            };
            let mut expanded = std::collections::HashSet::new();
            for _ in 0..budget {
                let Some(Reverse((_, cost, state @ (x, y, k)))) = queue.pop() else { break };
                if visited.get(&state).is_none_or(|&(v, _)| v != cost) {
                    continue;
                }
                if self.level == 5 && !expanded.insert((x, y, if !short && parts == 1 { k } else { 0 })) {
                    continue;
                }
                let p = pos(x, y);
                let delta = sub(b, p);
                if k != 8
                    && length(delta)
                        < if self.level == 5 && parts > 1 {
                            3.0
                        } else if self.level == 2 {
                            2.4
                        } else {
                            5.
                        }
                {
                    let mut rev = vec![p];
                    let mut cursor = state;
                    while cursor != origin {
                        let Some(&(_, parent)) = visited.get(&cursor) else { return };
                        if cursor.2 != parent.2 {
                            rev.push(pos(parent.0, parent.1))
                        }
                        cursor = parent;
                    }
                    rev.extend(prefix[..prefix.len() - 1].iter().rev());
                    rev.reverse();
                    if self.level == 5 || rev.len() <= parts.saturating_mul(4) + 2 {
                        for u in DIR {
                            if dot(u, DIR[k]) < -EPS || dot(delta, u) < 0.12 {
                                continue;
                            }
                            let side = det(u, delta);
                            let mut finish = |d: f64| {
                                if d < 0.12 {
                                    return;
                                }
                                let corner = add(p, scale(u, d));
                                if (side.abs() > 1e-9 && !goal.clear(Stroke::new(corner, b, self.ink), a, b))
                                    || !goal.clear(Stroke::new(p, corner, self.ink), a, b)
                                {
                                    return;
                                }
                                let mut path = rev.clone();
                                if dot(u, DIR[k]) > 1. - EPS {
                                    path.pop();
                                }
                                if side.abs() > 1e-9 {
                                    path.push(add(p, scale(u, d)))
                                }
                                path.push(b);
                                let length = path.array_windows().map(|&[a, b]| distance(a, b)).sum::<f64>();
                                if length > limit || (self.level < 5 && parts == 1 && path.len() > 6) || !self.accepts(&path) {
                                    return;
                                }
                                let c = Course::new(path);
                                if c.score.is_finite()
                                    && !c.crosses(avoid, self.ink)
                                    && departure.is_none_or(|v| turn(c.last(), v).is_finite())
                                    && !paths.iter().any(|old| old.path == c.path)
                                {
                                    paths.push(c)
                                }
                            };
                            finish(dot(delta, u));
                            if side.abs() > 1e-9 {
                                finish(dot(delta, u) - side.abs());
                            }
                        }
                        if paths.len() >= 5 {
                            return;
                        }
                    }
                }
                let tile = (x.div_euclid(8), y.div_euclid(8));
                let local = tiles.entry(tile).or_insert_with(|| {
                    self.nearby(Area::new(pos(8 * tile.0, 8 * tile.1), pos(8 * tile.0 + 8, 8 * tile.1 + 8), 2.))
                });
                for (j, u) in DIR.into_iter().enumerate() {
                    if (k == 8 && incoming.is_some_and(|v| dot(v, u) < -EPS))
                        || (k == 8 && parts == 1 && self.level < 5 && dot(u, delta) <= EPS)
                        || (k != 8 && dot(DIR[k], u) < -EPS)
                    {
                        continue;
                    }
                    let next = (x + u[0].round() as i32, y + u[1].round() as i32, j);
                    if expanded.contains(&(next.0, next.1, if !short && parts == 1 { j } else { 0 })) {
                        continue;
                    }
                    let q = pos(next.0, next.1);
                    let h = octile(sub(b, q));
                    if h + octile(sub(q, a)) > limit {
                        continue;
                    }
                    let s = Stroke::new(p, q, self.ink);
                    // A clear rail may still pass too close to the existing
                    // signs to insert a station. On the last attempt prefer
                    // space for the intermediate platforms.
                    let crowded = repair
                        && parts > 1
                        && (local.signs.iter().any(|s| s.hides(q, self.marker))
                            || local.markers.iter().any(|&p| distance(p, q) < 0.41)
                            || local.tracks.iter().any(|t| t.gap(q) < self.marker + t.radius));
                    let g =
                        cost + (s.len * if crowded { 200. } else { 100. }).round() as i64 + if j == k || k == 8 { 0 } else { 65 };
                    if visited.get(&next).is_some_and(|&(prev, _)| prev <= g)
                        || !local.clear(s, a, b)
                        || avoid.iter().any(|&t| super::preview::crosses(s, t))
                    {
                        continue;
                    }
                    visited.insert(next, (g, state));
                    queue.push(Reverse((g.saturating_add((148. * h) as i64), g, next)));
                }
            }
            if !paths.is_empty() {
                break;
            }
        }
    }

    // A longer path needs a concrete witness on a shortest octilinear
    // route. Identify it in map order so diagnostics can be reproduced.
    fn obstruction(&self, a: Point, b: Point) -> Option<Obstacle> {
        let [x, y] = sub(b, a);
        let z = x.abs().min(y.abs());
        let p = add(a, [x.signum() * z, y.signum() * z]);
        for (from, to) in [(a, p), (p, b)] {
            let s = Stroke::new(from, to, self.ink);
            if s.len <= EPS {
                continue;
            }
            if let Some(i) = self.markers.iter().position(|&m| m != a && m != b && s.gap(m) < self.clearance()) {
                return Some(Obstacle::Station(i));
            }
            if let Some(i) = self.signs.iter().position(|l| l.hits(s)) {
                return Some(Obstacle::Name(i));
            }
            if let Some(i) = self.tracks.iter().position(|&t| det(s.axis, t.axis).abs() < EPS && s.bad_spacing(t)) {
                return Some(Obstacle::Track(i));
            }
        }
        None
    }

    // The moving corners are p + u*t and q + w*t. Where a regular
    // sample misses a narrow channel, partition t at the obstacles'
    // projected edges. Between consecutive edges try the midpoint, so
    // round-off at a tangent does not decide whether a lane fits.
    fn channels(&self, range: Interval, corners: [(Point, Point); 2], middle: Point, mut sample: impl FnMut(f64)) {
        let mut cuts = vec![range.lo, range.hi];
        let mut edge = |t: f64| {
            if t > range.lo && t < range.hi {
                cuts.push(t)
            }
        };
        let [(p, u), (q, w)] = corners;
        let [start, end] = [range.lo, range.hi].map(|t| Area::new(add(p, scale(u, t)), add(q, scale(w, t)), 1.));
        let bounds = Area {
            min: std::array::from_fn(|i| start.min[i].min(end.min[i])),
            max: std::array::from_fn(|i| start.max[i].max(end.max[i])),
        };
        let axis = normal(middle);
        for &m in self.markers.iter().filter(|&&m| bounds.contains(m)) {
            for side in [-self.clearance(), self.clearance()] {
                edge((dot(sub(m, p), axis) + side) / dot(u, axis));
            }
            for (at, velocity) in corners {
                let speed = length(velocity);
                if speed < EPS {
                    continue;
                }
                let ray = scale(velocity, 1. / speed);
                let v = sub(m, at);
                let gap = crate::math::square(self.clearance()) - crate::math::square(det(ray, v));
                if gap >= 0. {
                    edge((dot(v, ray) - gap.sqrt()) / speed);
                    edge((dot(v, ray) + gap.sqrt()) / speed);
                }
            }
        }
        for sign in self.signs.iter().filter(|l| bounds.intersects(l.area)) {
            for dir in [axis, sign.axis, normal(sign.axis)] {
                let r = sign.extent(dir) + self.ink + 0.005;
                for (at, velocity) in corners {
                    let speed = dot(velocity, dir);
                    if speed.abs() > EPS {
                        let t = dot(sub(sign.center, at), dir);
                        edge((t - r) / speed);
                        edge((t + r) / speed);
                    }
                }
            }
            for point in [sign.sight.b, add(sign.owner, scale(sign.sight.axis, self.marker))] {
                edge(dot(sub(point, p), axis) / dot(u, axis));
            }
        }
        for track in self.tracks.iter().filter(|s| bounds.intersects(s.area)) {
            if det(middle, track.axis).abs() < EPS {
                let gap = track.radius + self.ink;
                for side in [-1., 1.] {
                    for margin in [gap + EPS, gap + 0.06, 1.] {
                        edge((dot(sub(track.a, p), axis) + side * margin) / dot(u, axis));
                    }
                }
            }
            for (at, velocity) in corners {
                let speed = det(track.axis, velocity);
                if speed.abs() > EPS {
                    let t = det(track.axis, sub(track.a, at));
                    edge(t / speed);
                    for v in [middle, scale(velocity, 1. / length(velocity).max(EPS))] {
                        let r = 0.04 * det(track.axis, v);
                        edge((t - r) / speed);
                        edge((t + r) / speed);
                    }
                }
                let along = dot(track.axis, velocity);
                if along.abs() > EPS {
                    for point in [track.a, track.b] {
                        edge(dot(sub(point, at), track.axis) / along)
                    }
                }
            }
        }
        cuts.sort_unstable_by(f64::total_cmp);
        cuts.dedup_by(|a, b| (*a - *b).abs() < EPS);
        for &[a, b] in cuts.array_windows() {
            sample((a + b) * 0.5)
        }
    }

    fn bounded(&self, a: Point, b: Point, parts: usize, factor: f64) -> Vec<Course> {
        let nearby = self.corridor(a, b, factor);
        let candidates = nearby.candidates(a, b, parts, factor, false);
        if !candidates.is_empty() || parts != 1 || distance(a, b) > 12. {
            return candidates;
        }
        nearby.candidates(a, b, parts, factor, true)
    }

    pub(super) fn enumerate(&self, a: Point, b: Point, parts: usize, factor: f64, channels: bool) -> Vec<Course> {
        self.corridor(a, b, factor).candidates(a, b, parts, factor, channels)
    }

    // Include the maximum excursion allowed by the length budget and
    // the one-cell parallel clearance. Both sampling passes share it.
    fn corridor(&self, a: Point, b: Point, factor: f64) -> Self {
        let delta = sub(b, a);
        let [x, y] = delta.map(f64::abs);
        self.nearby(Area::new(a, b, 1. + (factor * octile(delta) - x.min(y)) * 0.5))
    }

    fn candidates(&self, a: Point, b: Point, parts: usize, factor: f64, channels: bool) -> Vec<Course> {
        let delta = sub(b, a);
        let shortest = octile(delta);
        let mut result = Vec::new();
        if shortest < EPS {
            return result;
        }
        let limit = factor * shortest;
        let [x, y] = delta.map(f64::abs);
        let mut offer = |points: &[Point]| {
            if self.accepts(points) {
                result.push(Course::new(points.to_vec()));
            }
        };
        if x.min(y) < 1e-9 || (x - y).abs() < 1e-9 {
            offer(&[a, b]);
        }
        // A narrow exit can need a short lead-in before the first turn.
        let min = if self.level == 1 { 0.06 } else { 0.12 };
        let free = |p, u| {
            let s = Stroke::new(p, add(p, scale(u, min)), self.ink);
            !self.signs.iter().any(|sign| sign.hits(s))
                && !self.tracks.iter().any(|&t| s.area.intersects(t.area) && det(s.axis, t.axis).abs() < EPS && s.bad_spacing(t))
        };
        let exits = DIR.map(|u| (dot(delta, u) > EPS || (self.level == 5 && parts == 1 && dot(delta, u) >= -EPS)) && free(a, u));
        let entries = DIR.map(|w| free(b, scale(w, -1.)));
        for (i, u) in DIR.into_iter().enumerate().filter(|(i, _)| exits[*i]) {
            for (k, w) in DIR.into_iter().enumerate().filter(|(k, _)| entries[*k]) {
                let d = det(u, w);
                if d.abs() > EPS && dot(u, w) >= -EPS {
                    let (m, n) = (det(delta, w) / d, det(u, delta) / d);
                    if m >= min && n >= min && m + n <= limit + EPS {
                        offer(&[a, add(a, scale(u, m)), b]);
                    }
                }
                for (j, v) in DIR.into_iter().enumerate() {
                    if j == i || j == k || dot(u, v) < -EPS || dot(v, w) < -EPS {
                        continue;
                    }
                    let d = det(v, w);
                    let (m, dm) = (det(delta, w) / d, -det(u, w) / d);
                    let (n, dn) = (det(v, delta) / d, -det(v, u) / d);
                    let mut range = Interval { lo: min, hi: limit };
                    if !range.require(m, dm, min)
                        || !range.require(n, dn, min)
                        || !range.require(limit - m - n, -1. - dm - dn, 0.)
                    {
                        continue;
                    }
                    let mut sample = |t| {
                        let p = add(a, scale(u, t));
                        let q = sub(b, scale(w, n + dn * t));
                        offer(&[a, p, q, b])
                    };
                    if channels {
                        if range.hi - range.lo > EPS {
                            let q = sub(b, scale(w, n));
                            self.channels(range, [(a, u), (q, scale(w, -dn))], v, |t| {
                                sample(t);
                            });
                        }
                        continue;
                    }
                    // Offset measured perpendicular to the shared lane.
                    for lanes in 1..=4 {
                        let offset = (lanes as f64 * self.ink + self.ink + 0.02) / det(u, v).abs();
                        if offset >= range.lo && offset <= range.hi {
                            sample(offset);
                        }
                    }
                    let count =
                        ((range.hi - range.lo) / 0.075).ceil().clamp(2., if self.level == 0 && parts == 1 { 192. } else { 32. })
                            as usize;
                    for h in 0..=count {
                        sample(range.lo + (range.hi - range.lo) * h as f64 / count as f64);
                    }
                }
            }
        }
        result.sort_by(|a, b| a.path.len().cmp(&b.path.len()).then(a.score.total_cmp(&b.score)));
        // Keep alternatives with different approaches to a junction.
        let mut counts = [[0; 8]; 8];
        result.retain(|c| {
            let heading = |v| DIR.iter().position(|&u| det(u, v).abs() < EPS && dot(u, v) > 0.).unwrap_or(0);
            let count = &mut counts[heading(c.first())][heading(c.last())];
            *count += 1;
            *count <= if parts == 1 { 6 } else { 24 }
        });
        result
    }
}
