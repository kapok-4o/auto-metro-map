use super::*;
use crate::{label::Rect, svg::EditInk};

// The logical rectangles must stay clear for map clients as well as the
// adjusted rows in the finished artwork.
struct Names {
    paint: EditInk,
    rows: Vec<Vec<Rect>>,
}

impl Names {
    fn fits(&self, i: usize, candidate: &[Rect]) -> bool {
        candidate.iter().all(|&r| {
            !self.paint.occupied.iter().any(|&o| r.overlaps(o))
                && !self.paint.walks.iter().any(|&(edge, radius)| r.intersects_track(edge, radius))
                && !self.rows.iter().enumerate().any(|(k, other)| k != i && other.iter().any(|&b| r.overlaps(b)))
        })
    }

    // Stage the replacement. In a two-name trial neither change is
    // published unless both names fit.
    fn place(&mut self, scene: &mut Scene, map: &Map, (i, j): (usize, usize), old: bool) -> Option<Label> {
        let p = map.stations[j].at;
        let original = &map.labels[i];
        let side = sub(Sign::new(p, original, scene.size).center, p);
        let mut candidate = original.clone();
        let accept = |l: &Label| {
            (!old || (l.text == original.text && dot(side, sub(Sign::new(p, l, scene.size).center, p)) < 0.))
                && self.fits(i, &self.paint.rows(j, l))
        };
        let sign = scene.place_if(p, &mut candidate, &accept)?;
        self.rows[i] = self.paint.rows(j, &candidate);
        scene.signs.push(sign);
        Some(candidate)
    }
}

impl Plan<'_> {
    pub(super) fn finish_names(&self, map: &mut Map) -> Option<String> {
        let size = self.scene.size;
        let added: Vec<_> = map.tracks[self.map.tracks.len()..]
            .iter()
            .flat_map(|t| t.points.array_windows().map(|&[a, b]| Stroke::new(a, b, self.scene.ink)))
            .collect();
        // A wider transfer marker, heavier type or a crossing of the
        // sight line alone does not count as track ink on an old name.
        let hit = self.scene.signs.iter().any(|s| added.iter().any(|&t| s.area.intersects(t.area) && s.ink_hits(t, 0.)));
        if !hit && self.drafts.is_empty() && map.labels.len() == self.map.labels.len() {
            return None;
        }
        let indices: BTreeMap<_, _> = map.stations.iter().enumerate().map(|(i, s)| (&s.id, i)).collect();
        let fresh = |i| i >= self.map.labels.len() || self.drafts.iter().any(|&(k, _)| k == i);
        let paint = EditInk::new(map, size);
        let rows = map.labels.iter().map(|l| paint.rows(indices.get(&l.station).copied().unwrap_or(usize::MAX), l)).collect();
        let mut names = Names { paint, rows };
        let mut obstacles = None;
        let mut blocked = Vec::new();
        for i in (0..map.labels.len()).filter(|&i| fresh(i)) {
            let label = &map.labels[i];
            let Some(&j) = indices.get(&label.station) else { continue };
            if label.text.iter().all(|s| s.trim().is_empty()) {
                continue;
            }
            let p = map.stations[j].at;
            let sign = Sign::new(p, label, size);
            if !self.scene.tracks.iter().chain(&added).any(|&t| sign.hits(t)) && names.fits(i, &names.rows[i]) {
                continue;
            }
            let scene = obstacles.get_or_insert_with(|| Scene::new(map, &indices, size)).as_mut().ok()?;
            let mut removed = Vec::new();
            scene.signs.retain(|&s| {
                if s.owner == p {
                    removed.push(s);
                }
                s.owner != p
            });
            if let Some(candidate) = names.place(scene, map, (i, j), false) {
                map.labels[i] = candidate;
            } else {
                scene.signs.extend(removed);
                blocked.push((i, j));
            }
        }
        if !hit && blocked.is_empty() {
            return None;
        }

        // Rank only real conflicts. Among equally close stations preserve
        // input order. Never move a second old name to help the first.
        // Only a name within reach of a blocked label can free a slot.
        let reach: Vec<_> = blocked
            .iter()
            .map(|&(i, j)| {
                let p = map.stations[j].at;
                let sign = Sign::new(p, &map.labels[i], size);
                Area::new(p, p, 2. * (sign.half[0] + sign.half[1]) + 3.)
            })
            .collect();
        let mut old = Vec::new();
        for (i, label) in self.map.labels.iter().enumerate() {
            if fresh(i) || label.text.iter().all(|s| s.trim().is_empty()) {
                continue;
            }
            let Some(&j) = indices.get(&label.station) else { continue };
            let p = map.stations[j].at;
            let struck = hit
                && crate::label::row_ink(label, size).iter().any(|r| {
                    let row = Sign::at(p, r.center, r.axis, r.half);
                    added.iter().any(|&t| row.area.intersects(t.area) && row.ink_hits(t, 0.))
                });
            if struck || reach.iter().any(|area| area.intersects(Sign::new(p, label, size).area)) {
                let gap = added.iter().map(|s| s.gap(p)).fold(f64::INFINITY, f64::min);
                old.push((!struck, gap, (i, j)));
            }
        }
        old.sort_by(|a, b| a.0.cmp(&b.0).then(a.1.total_cmp(&b.1)));
        for (needs_pair, _, (i, j)) in old {
            let scene = obstacles.get_or_insert_with(|| Scene::new(map, &indices, size)).as_mut().ok()?;
            let mut trial = scene.clone();
            trial.signs.retain(|s| s.owner != map.stations[j].at);
            if !needs_pair {
                if let Some(candidate) = names.place(&mut trial, map, (i, j), true) {
                    map.labels[i] = candidate;
                    return Some(map.labels[i].station.clone());
                }
                return None;
            }
            let saved = std::mem::take(&mut names.rows[i]);
            for &(k, n) in &blocked {
                let mut pair = trial.clone();
                pair.signs.retain(|s| s.owner != map.stations[n].at);
                if let Some(new) = names.place(&mut pair, map, (k, n), false) {
                    if let Some(candidate) = names.place(&mut pair, map, (i, j), true) {
                        map.labels[i] = candidate;
                        map.labels[k] = new;
                        return Some(map.labels[i].station.clone());
                    }
                    return None;
                }
            }
            names.rows[i] = saved;
        }
        None
    }
}
