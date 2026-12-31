use crate::{model::Point, water::Geometry, Network};
use std::{
    collections::{BTreeMap, BTreeSet},
    fmt::Display,
    ops::ControlFlow::{self, Break, Continue},
};

/// Validation stops as soon as this many errors have been found.
pub const MAX_VALIDATION_ERRORS: usize = 64;

/// A problem in the caller's original network, before any layout or sorting.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize)]
pub struct ValidationError {
    /// Stable codes shared with the web reader: `string` (blank ID or invalid XML
    /// character), `duplicate` (ID), `coordinate`, `color`, `unknown` (station
    /// reference), `water` (width or point count), and `empty` (no track).
    /// `orphan` identifies a station absent from all service paths.
    pub code: &'static str,
    /// Zero-based field path, for example `lines[0].paths[1][2]`.
    pub path: String,
}

/// Returns up to [`MAX_VALIDATION_ERRORS`] input errors, or an empty list on success.
/// Checks titles, stations, lines, walking links and water in input order, then
/// unserved stations. Translation keys follow their map's sorted order.
///
/// A single stop counts as service. At least one path in the network must
/// connect adjacent, distinct, known station IDs. Walks never supply service.
/// This does not attempt layout or guarantee that the network can be drawn.
#[must_use]
pub fn validate(network: &Network) -> Vec<ValidationError> {
    let mut checks = Checks { errors: Vec::new() };
    let _ = checks.network(network);
    checks.errors
}

struct Checks {
    errors: Vec<ValidationError>,
}

fn valid_text(value: &str) -> bool {
    value.chars().all(|c| matches!(c, '\t' | '\n' | '\r') || (c >= ' ' && !matches!(c, '\u{fffe}' | '\u{ffff}')))
}

impl Checks {
    fn error(&mut self, code: &'static str, path: impl Display) -> ControlFlow<()> {
        self.errors.push(ValidationError { code, path: path.to_string() });
        if self.errors.len() == MAX_VALIDATION_ERRORS {
            return Break(());
        }
        Continue(())
    }

    fn text(&mut self, value: &str, path: impl Display) -> ControlFlow<()> {
        if !valid_text(value) {
            self.error("string", path)?;
        }
        Continue(())
    }

    fn names(&mut self, names: &BTreeMap<String, String>, path: impl Display) -> ControlFlow<()> {
        for (key, value) in names {
            if !valid_text(key) {
                self.error("string", &path)?;
            } else if !valid_text(value) {
                // Bound the user-supplied part of a diagnostic just as the web reader does.
                self.error("string", format_args!("{path}.{key:.32}"))?;
            }
        }
        Continue(())
    }

    fn id<'a>(&mut self, id: &'a str, ids: &mut BTreeSet<&'a str>, path: impl Display) -> ControlFlow<()> {
        // JavaScript trim includes the BOM but excludes NEXT LINE.
        let blank = id.chars().all(|c| c == '\u{feff}' || (c.is_whitespace() && c != '\u{85}'));
        if blank || !valid_text(id) {
            self.error("string", path)?;
        } else if !ids.insert(id) {
            self.error("duplicate", path)?;
        }
        Continue(())
    }

    fn reference(&mut self, id: &str, stations: &BTreeSet<&str>, path: impl Display) -> ControlFlow<(), bool> {
        if !valid_text(id) {
            self.error("string", path)?;
        } else if !stations.contains(id) {
            self.error("unknown", path)?;
        } else {
            return Continue(true);
        }
        Continue(false)
    }

    fn coordinate(&mut self, value: f64, limit: f64, path: impl Display) -> ControlFlow<()> {
        if !(-limit..=limit).contains(&value) {
            self.error("coordinate", path)?;
        }
        Continue(())
    }

    fn points(&mut self, points: &[Point], minimum: usize, path: impl Display) -> ControlFlow<()> {
        if points.len() < minimum {
            self.error("water", &path)?;
        }
        for (i, &[lon, lat]) in points.iter().enumerate() {
            self.coordinate(lon, 180., format_args!("{path}[{i}][0]"))?;
            self.coordinate(lat, 90., format_args!("{path}[{i}][1]"))?;
        }
        Continue(())
    }

    fn network(&mut self, net: &Network) -> ControlFlow<()> {
        self.text(&net.name, "name")?;
        self.text(&net.attribution, "attribution")?;
        self.names(&net.names, "names")?;
        self.text(&net.data_date, "data_date")?;

        let mut stations = BTreeSet::new();
        for (i, station) in net.stations.iter().enumerate() {
            self.id(&station.id, &mut stations, format_args!("stations[{i}].id"))?;
            self.text(&station.name, format_args!("stations[{i}].name"))?;
            self.coordinate(station.lon, 180., format_args!("stations[{i}].lon"))?;
            self.coordinate(station.lat, 90., format_args!("stations[{i}].lat"))?;
            self.names(&station.names, format_args!("stations[{i}].names"))?;
        }

        let mut lines = BTreeSet::new();
        let mut unserved = stations.clone();
        let mut has_track = false;
        for (i, line) in net.lines.iter().enumerate() {
            self.id(&line.id, &mut lines, format_args!("lines[{i}].id"))?;
            self.text(&line.name, format_args!("lines[{i}].name"))?;
            self.text(&line.short, format_args!("lines[{i}].short"))?;
            if !line.color.strip_prefix('#').is_some_and(|hex| hex.len() == 6 && hex.bytes().all(|c| c.is_ascii_hexdigit())) {
                self.error("color", format_args!("lines[{i}].color"))?;
            }
            for (j, path) in line.paths.iter().enumerate() {
                let mut previous = None;
                for (k, id) in path.iter().enumerate() {
                    if self.reference(id, &stations, format_args!("lines[{i}].paths[{j}][{k}]"))? {
                        unserved.remove(id.as_str());
                        has_track |= previous.is_some_and(|prev| prev != id);
                        previous = Some(id);
                    } else {
                        previous = None;
                    }
                }
            }
        }
        if !has_track {
            self.error("empty", "lines")?;
        }
        for (i, link) in net.links.iter().enumerate() {
            for (j, id) in link.iter().enumerate() {
                self.reference(id, &stations, format_args!("links[{i}][{j}]"))?;
            }
        }
        for (i, water) in net.water.iter().enumerate() {
            self.text(&water.name, format_args!("water[{i}].name"))?;
            self.names(&water.names, format_args!("water[{i}].names"))?;
            match &water.geometry {
                Geometry::River { points, width_m } => {
                    if width_m.is_some_and(|w| !w.is_finite() || w <= 0.) {
                        self.error("water", format_args!("water[{i}].width_m"))?;
                    }
                    self.points(points, 2, format_args!("water[{i}].points"))?;
                }
                Geometry::Channel { points, .. } => {
                    self.points(points, 2, format_args!("water[{i}].points"))?;
                }
                Geometry::Area { rings } => {
                    if rings.is_empty() {
                        self.error("water", format_args!("water[{i}].rings"))?;
                    }
                    for (j, ring) in rings.iter().enumerate() {
                        self.points(ring, 3, format_args!("water[{i}].rings[{j}]"))?;
                    }
                }
            }
        }
        for (i, station) in net.stations.iter().enumerate() {
            if unserved.remove(station.id.as_str()) {
                self.error("orphan", format_args!("stations[{i}].id"))?;
            }
        }
        Continue(())
    }
}
