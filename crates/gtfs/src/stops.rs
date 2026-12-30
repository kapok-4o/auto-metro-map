use crate::{csv::Table, Error, Files};
use auto_metro_map::{math, model::Station};
use std::collections::{BTreeMap, HashMap, HashSet};

#[derive(Default)]
pub(crate) struct Stops {
    pub stations: Vec<Station>,
    index: HashMap<String, usize>,
    representative: Vec<Option<usize>>,
    by_name: HashMap<String, Vec<usize>>,
    // Retained only for translations. A platform's original name may differ
    // from its parent's, even though both IDs already point to the same stop.
    parents: HashSet<String>,
    platform_names: Vec<(usize, String)>,
}

#[derive(Clone, Copy)]
pub(super) struct Target {
    pub station: usize,
    pub parent: bool,
}

impl Stops {
    // Resolve unparented platforms on first use so a nearby bus stop from
    // an excluded route cannot supply a rail station's ID or coordinates.
    pub fn resolve(&mut self, id: &str) -> Option<usize> {
        let i = *self.index.get(id)?;
        if let Some(station) = self.representative[i] {
            return Some(station);
        }
        let stop = &self.stations[i];
        let name = stop.name.split_whitespace().collect::<Vec<_>>().join(" ").to_lowercase();
        let group = self.by_name.entry(name).or_default();
        let station = if let Some(&other) = group.iter().find(|&&j| nearby(stop, &self.stations[j])) {
            other
        } else {
            group.push(i);
            i
        };
        self.representative[i] = Some(station);
        Some(station)
    }

    // Only selected trips can establish a group. Keep unused stops distinct
    // from unknown IDs so transfers can filter them without changing groups.
    pub fn transfer_target(&self, id: &str) -> Option<usize> {
        let i = *self.index.get(id)?;
        Some(self.representative[i].unwrap_or(i))
    }

    // Look up only groups established by selected trips. Resolving an unused
    // platform here could pull in a nearby stop on an excluded route.
    pub fn translation_target(&self, id: &str) -> Option<Target> {
        let i = *self.index.get(id)?;
        Some(Target { station: self.representative[i]?, parent: self.parents.contains(id) })
    }

    pub fn translation_names(&self) -> HashMap<&str, Vec<Target>> {
        let mut names = HashMap::<&str, Vec<Target>>::new();
        for stop in &self.stations {
            if let Some(target) = self.translation_target(&stop.id) {
                names.entry(&stop.name).or_default().push(target);
            }
        }
        for &(station, ref name) in &self.platform_names {
            names.entry(name).or_default().push(Target { station, parent: false });
        }
        names
    }
}

struct Stop {
    station: Station,
    parent: String,
    line: usize,
}

pub(crate) fn read(files: &Files, translate: bool) -> Result<Stops, Error> {
    let mut table = Table::open(files, "stops.txt")?;
    let id = table.column("stop_id")?;
    let name = table.column("stop_name")?;
    let lon = table.column("stop_lon")?;
    let lat = table.column("stop_lat")?;
    let mut records = BTreeMap::new();
    let mut parents = HashSet::new();
    while table.next()? {
        let id = table.required(id)?;
        let kind = table.optional("location_type");
        match kind {
            "" | "0" | "1" => {}
            // Entrances, generic nodes and boarding areas are not stops.
            "2" | "3" | "4" => continue,
            _ => return Err(table.error("invalid location_type")),
        }
        let parent = table.optional("parent_station");
        if kind == "1" {
            if !parent.is_empty() {
                return Err(table.error("a station cannot have a parent_station"));
            }
            parents.insert(id.to_owned());
        } else if !parent.is_empty() {
            parents.insert(parent.to_owned());
        }
        let coordinate = |column, limit: f64, field| {
            table
                .required(column)?
                .parse::<f64>()
                .ok()
                .filter(|v| v.abs() <= limit)
                .ok_or_else(|| table.error(format!("invalid {field} for stop {id}")))
        };
        let station = Station {
            id: id.into(),
            name: table.required(name)?.into(),
            lon: coordinate(lon, 180.0, "stop_lon")?,
            lat: coordinate(lat, 90.0, "stop_lat")?,
            ..Station::default()
        };
        let stop = Stop { station, parent: parent.into(), line: table.line };
        if records.insert(id.to_owned(), stop).is_some() {
            return Err(table.error(format!("duplicate stop_id {id}")));
        }
    }

    // Resolve references after reading the whole table: platforms may precede
    // their station. Explicit stations never coalesce, even with identical names.
    let mut stops = Stops::default();
    let mut platforms = Vec::new();
    for (id, stop) in records {
        if !stop.parent.is_empty() {
            platforms.push((id, stop.parent, stop.line, stop.station.name));
            continue;
        }
        let i = stops.stations.len();
        stops.representative.push(parents.contains(&id).then_some(i));
        stops.index.insert(id, i);
        stops.stations.push(stop.station);
    }
    for (id, parent, line, name) in platforms {
        if !parents.contains(&id) {
            if let Some(&i) = stops.index.get(&parent) {
                stops.index.insert(id, i);
                if translate {
                    stops.platform_names.push((i, name));
                }
                continue;
            }
        }
        return Err(Error::new("stops.txt", line, format!("invalid parent_station {parent} for stop {id}")));
    }
    if translate {
        stops.parents = parents;
    }
    Ok(stops)
}

// A platform pair can span a city block. Compare to the representative,
// never a chain of neighbours that could extend well beyond the station.
const MERGE_METRES: f64 = 150.0;

fn nearby(a: &Station, b: &Station) -> bool {
    let dy = (a.lat - b.lat) * 110_574.0;
    if dy.abs() > MERGE_METRES {
        return false;
    }
    let dl = (a.lon - b.lon).abs();
    let dx = dl.min(360.0 - dl) * 111_320.0 * math::cos(((a.lat + b.lat) / 2.0).to_radians());
    math::hypot(dx, dy) <= MERGE_METRES
}
