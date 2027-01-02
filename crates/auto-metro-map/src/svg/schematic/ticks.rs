//! Place the stop and its name together, after rounding and merging lanes.
//! All coordinates in this pass are in SVG units.
use super::*;
use crate::label::Rect as Row;

pub(super) const LENGTH: f64 = 1.5;
pub(super) const HALF: f64 = 0.3;

pub(super) fn paint(out: &mut Markup, at: Point, tip: Point, color: &str, u: f64) {
    let [x, y] = at.map(Num);
    let [a, b] = tip.map(Num);
    let _ = write!(
        out,
        r#"<path class="tick" d="M{x} {y}L{a} {b}" stroke="{color}" stroke-width="{}" fill="none"/>"#,
        Num(2. * HALF * u)
    );
}

fn bounds(row: Row) -> Rect {
    Rect::centered(row.center, [2. * row.extent([1., 0.]), 2. * row.extent([0., 1.])])
}

// The two headings point away from the vertex. Their negative sum
// bisects the outside of a bend, even on a rounded parallel course.
fn normals(arms: &[&Arm], toward: Point) -> Vec<Point> {
    let [a, b] = arms else { return vec![] };
    let sum = along(a.heading, b.heading, 1.);
    if dot(sum, sum) > 1e-8 {
        return vec![direction(sum, [0.; 2])];
    }
    let n = right(a.heading);
    let other = n.map(|x| -x);
    if dot(n, toward) >= 0. {
        vec![n, other]
    } else {
        vec![other, n]
    }
}

struct Scene<'a> {
    faces: &'a [Marker],
    face_bounds: &'a [Rect],
    name_bounds: &'a [Rect],
    rails: &'a [Rail],
    rows: &'a [Vec<Row>],
    draw_ticks: bool,
    ticks: &'a [Rail],
    u: f64,
}

impl Scene<'_> {
    fn free_tick(&self, i: usize, j: usize, tick: &Rail, shared: &[usize]) -> bool {
        let area = tick.bounds().grow(0.02);
        let hits =
            |r: &Rail| r.bounds().overlaps(area) && segment_distance(tick.a, tick.b, r.a, r.b) <= r.radius + tick.radius + 0.02;
        // Only the actual serving strand may meet the root. A passing
        // lane on either side automatically rules that side out.
        !self.rails.iter().any(|r| hits(r) && !(shared.contains(&r.line) && point_distance(tick.a, r.a, r.b) < self.u))
            && !self.ticks.iter().any(hits)
            && !self.faces.iter().enumerate().any(|(k, m)| {
                k != i
                    && self.face_bounds[k].overlaps(area)
                    && point_distance(m.center(), tick.a, tick.b) <= m.radius(self.u) + tick.radius
            })
            && !self.rows.iter().enumerate().any(|(k, rows)| {
                j != k
                    && self.name_bounds[k].overlaps(area)
                    && rows.iter().any(|&r| r.intersects_track([tick.a, tick.b], tick.radius + 0.28 * self.u))
            })
    }

    fn free_name(&self, i: usize, j: usize, tick: &Rail, shift: Point) -> bool {
        let u = self.u;
        let halo = 0.28 * u;
        let moved = || self.rows[j].iter().map(|r| Row { center: along(r.center, shift, 1.), ..*r });
        let nearest = moved().map(|r| r.distance2(tick.a)).fold(f64::INFINITY, f64::min);
        for row in moved() {
            // The tick has a flat cap. Check its full width up to the
            // tip without adding a round end under the station name.
            let axis = direction(tick.a, tick.b);
            let mark = Row { axis, center: along(tick.a, axis, LENGTH * u / 2.), half: [LENGTH * u / 2., tick.radius] };
            let padded = Row { half: row.half.map(|h| h + halo), ..row };
            if self.draw_ticks && padded.overlaps(mark) {
                return false;
            }
            if shift == [0.; 2] {
                continue;
            }
            let area = bounds(padded);
            let nearby = area.grow(nearest.sqrt() + 0.02);
            if self
                .rails
                .iter()
                .chain(self.ticks)
                .any(|r| r.bounds().overlaps(area) && padded.intersects_track([r.a, r.b], r.radius))
            {
                return false;
            }
            if self.faces.iter().enumerate().any(|(k, m)| {
                k != i
                    && self.face_bounds[k].overlaps(nearby)
                    && (row.distance2(m.center()) <= nearest + 1e-5
                        || (self.face_bounds[k].overlaps(area) && padded.distance2(m.center()) <= m.radius(u) * m.radius(u)))
            }) {
                return false;
            }
            let clear = Row { half: row.half.map(|h| h + 2. * halo), ..row };
            let band = area.grow(row.half[1].max(halo) + 0.02);
            if self.rows.iter().enumerate().any(|(k, rows)| {
                k != j && self.name_bounds[k].overlaps(band) && rows.iter().any(|&b| clear.overlaps(b) || row.stacked(b))
            }) {
                return false;
            }
        }
        true
    }

    fn fit(
        &self,
        i: usize,
        j: usize,
        arms: &[&Arm],
        shared: &[usize],
        radius: f64,
        exact_only: bool,
    ) -> Result<(Rail, Point), &'static str> {
        let p = self.faces[i].center();
        let rect = self.rows[j].iter().copied().map(bounds).reduce(Rect::union).ok_or("no label")?;
        let toward = delta(rect.center(), p);
        let u = self.u;
        let mut sides = vec![];
        for n in normals(arms, toward) {
            // Dots need no projecting stroke. Keep the sight line clear
            // while allowing a closer row on a crowded straight.
            let length = if self.draw_ticks { LENGTH } else { self.faces[i].radius(u) / u };
            let tip = along(p, n, length * u);
            let tick = Rail { a: p, b: tip, radius, line: shared[0] };
            if !self.free_tick(i, j, &tick, shared) {
                continue;
            }
            // On an oblique line, start the name just beside the tip.
            // On an axis, centre the union of all printed rows.
            let side = if n[0].abs() < 1e-6 { [0., n[1].signum()] } else { [n[0].signum(), 0.] };
            let inner = along(rect.center(), side, -rect.reach(side));
            let align = delta(tip, inner);

            for gap in [0.5 * u, 0.8 * u, 1.2 * u, 0.4 * u, dot(delta(inner, tip), side)] {
                if gap < 0.4 * u {
                    continue;
                }
                let shift = along(align, side, gap);
                if self.free_name(i, j, &tick, shift) {
                    return Ok((tick, shift));
                }
            }
            sides.push((tick, side, align, n));
        }
        if sides.is_empty() {
            return Err("blocked tick");
        }
        if exact_only {
            return Err("blocked name");
        }
        // Both exact positions are occupied. Try small displacements
        // along the line before falling back to the existing baseline.
        for step in [0.25, 0.5, 0.75, 1.] {
            for &(tick, side, align, _) in &sides {
                let shift = along(align, side, 0.5 * u);
                for sign in [-1., 1.] {
                    let offset = along(shift, right(side), sign * step * u);
                    if self.free_name(i, j, &tick, offset) {
                        return Ok((tick, offset));
                    }
                }
            }
        }
        for (tick, _, _, n) in sides {
            if dot(n, toward) > 0. {
                for step in [0., 0.25, 0.5, 0.75, 1.] {
                    let shift = n.map(|x| x * step * u);
                    if self.free_name(i, j, &tick, shift) {
                        return Ok((tick, shift));
                    }
                }
            }
        }
        Err("blocked name")
    }
}

pub(super) fn place(map: &Map, sheet: &mut Prepared, colors: &[LinePaint], rails: &[Rail], ink: Ink) {
    let u = ink.width / 1.25;
    let draw_ticks = map.stop_marker == crate::StopMarker::Tick;
    let mut obstacles = rails.to_vec();
    for r in &mut obstacles {
        if colors[r.line].edge.is_some() {
            r.radius += 0.14 * u;
        }
    }
    for link in &sheet.links {
        obstacles.extend(link.points.array_windows().map(|&[a, b]| Rail { a, b, radius: link.radius(u), line: usize::MAX }));
    }
    let by_id: BTreeMap<_, _> = map.stations.iter().enumerate().rev().map(|(i, s)| (&s.id, i)).collect();
    let mut rows: Vec<_> = sheet
        .names
        .iter()
        .map(|label| {
            let mut l = label.clone();
            if let Some(&i) = by_id.get(&label.station) {
                sheet.markers[i].move_name(&mut l, ink);
            }
            l.at = pixels(l.at, ink.scale);
            crate::label::row_ink(&l, ink.size)
        })
        .collect();
    // Cheap bounds reject distant objects before any per-row projections
    // or arc tests. Keep the bounds in sync with each accepted move.
    let envelope = |rows: &Vec<Row>| {
        rows.iter()
            .map(|&r| bounds(r).grow(r.half[1].max(0.28 * u) + 0.02))
            .reduce(Rect::union)
            .unwrap_or(Rect::between([0.; 2], [0.; 2]))
    };
    let mut name_bounds: Vec<_> = rows.iter().map(envelope).collect();
    let face_bounds: Vec<_> = sheet.markers.iter().map(|m| m.bounds(u)).collect();
    let mut ticks = vec![];
    // Later names can vacate a slot that was blocked on the first
    // pass. Reserve exact positions before accepting any compromises.
    for exact_only in [true, false] {
        for (j, name) in sheet.names.iter().enumerate() {
            let Some(&i) = by_id.get(&name.station) else { continue };
            if sheet.markers[i].strong() || sheet.markers[i].name_anchor.is_some() {
                continue;
            }
            let station = &map.stations[i];
            let &[line] = station.lines.as_slice() else { continue };
            let Some(arms) = sheet.ends.get(&key(pixels(station.at, ink.scale))) else { continue };
            let arms: Vec<_> = arms.iter().filter(|a| a.lines.contains(&line)).collect();
            let mut shared = vec![line];
            let mut inside = false;
            for arm in &arms {
                if arm.lines.len() > 1 {
                    let lanes = tracks::strands::groups(&arm.lines, colors);
                    for (lane, &group) in lanes.iter().enumerate() {
                        if group.contains(&line) {
                            inside |= lane > 0 && lane + 1 < lanes.len();
                            shared.extend(group);
                        }
                    }
                }
            }
            let radius = if !draw_ticks {
                0.
            } else if colors.get(line).is_some_and(|c| c.edge.is_some()) {
                0.44 * u
            } else {
                HALF * u
            };
            if draw_ticks && inside {
                if !exact_only {
                    sheet.dots.push((i, "middle lane"));
                }
                continue;
            }
            let scene = Scene {
                draw_ticks,
                face_bounds: &face_bounds,
                name_bounds: &name_bounds,
                faces: &sheet.markers,
                rails: &obstacles,
                rows: &rows,
                ticks: &ticks,
                u,
            };
            match scene.fit(i, j, &arms, &shared, radius, exact_only) {
                Ok((tick, shift)) => {
                    let marker = &mut sheet.markers[i];
                    let x = tick.b[0] - tick.a[0];
                    marker.name_anchor = Some(if x.abs() < 1e-6 {
                        Anchor::Middle
                    } else if x > 0. {
                        Anchor::Start
                    } else {
                        Anchor::End
                    });
                    marker.drift = along(marker.drift, shift, 1.);
                    for r in &mut rows[j] {
                        r.center = along(r.center, shift, 1.);
                    }
                    name_bounds[j] = envelope(&rows[j]);
                    if draw_ticks {
                        marker.tick = Some(tick.b);
                        ticks.push(tick);
                    }
                }
                Err(_) if exact_only || !draw_ticks => (),
                Err(reason) => sheet.dots.push((i, if arms.len() != 2 { "no through heading" } else { reason })),
            }
        }
    }
}
