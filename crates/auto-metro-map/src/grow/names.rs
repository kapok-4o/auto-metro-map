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

    fn place(&mut self, scene: &mut Scene, map: &Map, (i, j): (usize, usize)) -> Option<Label> {
        let p = map.stations[j].at;
        let mut candidate = map.labels[i].clone();
        let sign = scene.place_if(p, &mut candidate, &|l| self.fits(i, &self.paint.rows(j, l)))?;
        self.rows[i] = self.paint.rows(j, &candidate);
        scene.signs.push(sign);
        Some(candidate)
    }
}

impl Plan<'_> {
    pub(super) fn finish_names(&self, map: &mut Map) {
        let size = self.scene.size;
        let added: Vec<_> = map.tracks[self.map.tracks.len()..]
            .iter()
            .flat_map(|t| t.points.array_windows().map(|&[a, b]| Stroke::new(a, b, self.scene.ink)))
            .collect();
        // Existing names are immutable obstacles, even at the last preview level.
        if self.drafts.is_empty() && map.labels.len() == self.map.labels.len() {
            return;
        }
        let indices: BTreeMap<_, _> = map.stations.iter().enumerate().map(|(i, s)| (&s.id, i)).collect();
        let fresh = |i| i >= self.map.labels.len() || self.drafts.iter().any(|&(k, _)| k == i);
        let paint = EditInk::new(map, size);
        let rows = map.labels.iter().map(|l| paint.rows(indices.get(&l.station).copied().unwrap_or(usize::MAX), l)).collect();
        let mut names = Names { paint, rows };
        let mut obstacles = None;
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
            let Ok(scene) = obstacles.get_or_insert_with(|| Scene::new(map, &indices, size)) else { return };
            let mut removed = Vec::new();
            scene.signs.retain(|&s| {
                if s.owner == p {
                    removed.push(s);
                }
                s.owner != p
            });
            if let Some(candidate) = names.place(scene, map, (i, j)) {
                map.labels[i] = candidate;
            } else {
                scene.signs.extend(removed);
            }
        }
    }
}
