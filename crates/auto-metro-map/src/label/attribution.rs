//! Ownership of a printed name. Distances are to the ink, not the anchor.
use super::*;

pub(crate) struct Attribution {
    centers: Vec<Point>,
    related: Vec<Vec<usize>>,
}

pub(crate) struct Reading {
    pub owner: f64,
    pub nearest: Option<(f64, usize)>,
    pub along: Option<usize>,
}

impl Reading {
    pub fn ratio(&self) -> f64 {
        match self.nearest {
            None => 0.,
            Some((0., _)) => f64::INFINITY,
            Some((b, _)) => self.owner / b,
        }
    }

    pub fn ambiguous(&self) -> bool {
        self.ratio() > 0.62 || self.along.is_some()
    }
}

impl Attribution {
    pub fn new(map: &Map, centers: Vec<Point>) -> Self {
        let mut related = vec![vec![]; centers.len()];
        let mut groups = std::collections::BTreeMap::new();
        for (i, station) in map.stations.iter().enumerate() {
            groups.entry(&station.id).or_insert_with(Vec::new).push(i);
        }
        for group in map.station_groups.iter().chain(groups.values()).filter(|g| g.len() > 1) {
            for &i in group {
                related[i].extend(group);
            }
        }
        for &[a, b] in &map.links {
            related[a].push(b);
            related[b].push(a);
        }
        Self { centers, related }
    }

    pub fn measure(&self, i: usize, rows: &[Rect]) -> Reading {
        let distance = |p| rows.iter().map(|r| r.distance2(p)).fold(f64::INFINITY, f64::min);
        let p = self.centers[i];
        let owner = distance(p).sqrt();
        let mut nearest = None;
        let mut along = None;
        // The middle of the full block, including an uneven second row.
        // On the line joining two dots it passes the bisector exactly
        // when its squared distance to the other dot is smaller.
        let middle = rows.first().filter(|r| r.axis == EAST).map(|first| {
            let mut left = f64::INFINITY;
            let mut right = f64::NEG_INFINITY;
            for r in rows {
                left = left.min(r.center[0] - r.half[0]);
                right = right.max(r.center[0] + r.half[0]);
            }
            [(left + right) * 0.5, (first.center[1] + rows.last().unwrap().center[1]) * 0.5]
        });
        let dist2 = |a, b| {
            let v = sub(a, b);
            dot(v, v)
        };
        let mut best = middle.map_or(0., |m| dist2(m, p));
        for (j, &q) in self.centers.iter().enumerate() {
            if j == i || self.related[i].contains(&j) {
                continue;
            }
            let d = distance(q);
            if nearest.is_none_or(|(b, _)| d < b) {
                nearest = Some((d, j));
            }
            if let Some(m) = middle {
                let d = dist2(m, q);
                if d < best {
                    best = d;
                    along = Some(j);
                }
            }
        }
        Reading { owner, nearest: nearest.map(|(d, j)| (d.sqrt(), j)), along }
    }
}
