//! Imports the topology of a GTFS schedule. All trips count once, independent
//! of their service calendars. The caller supplies UTF-8 text from the archive.
//!
//! Platforms with a parent use that station. For other platforms the first
//! selected stop with the same name within 150 metres represents the group.
//! Directions and starting points on loops count together. A pattern must
//! serve at least 5% of a route's trips to appear on the map. If none do, the
//! most frequent pattern represents the route. Among minimum covers of the
//! remaining hops, longer paths take precedence.
//!
//! Routes with the same agency, mode, published colour and complete set of
//! paths share one line. The first route supplies its ID. Missing or invalid
//! colours cannot establish a match. White is a valid colour for matching,
//! but needs a visible substitute on the default white map.

#![forbid(unsafe_code)]

mod csv;
mod directions;
mod paths;
mod stops;
mod times;

pub use auto_metro_map::model::Mode;
use auto_metro_map::model::{Line, Network};
use csv::Table;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fmt;

type Files = BTreeMap<String, String>;

/// Both filters apply. An empty agency list includes every operator.
#[derive(Clone, Debug, Default)]
pub struct Pick {
    /// Defaults to metro, tram (including light rail) and monorail.
    pub modes: Vec<Mode>,
    /// Values of agency_id, not display names.
    pub agencies: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Error {
    pub file: &'static str,
    /// First physical line of the record, counting from one.
    pub line: usize,
    pub message: String,
}

impl Error {
    fn new(file: &'static str, line: usize, message: impl Into<String>) -> Self {
        Self { file, line, message: message.into() }
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}:{}: {}", self.file, self.line, self.message)
    }
}

impl std::error::Error for Error {}

/// Read routes, trips, stops and stop_times from files keyed by their GTFS
/// basenames. If agency.txt is present, credit the operators of retained lines.
/// A selection without drawable trips yields an empty network.
pub fn read(files: &BTreeMap<String, String>, options: &Pick) -> Result<Network, Error> {
    let agencies = agencies(files)?;
    let routes = routes(files, options, &agencies)?;
    let mut stops = stops::read(files)?;
    let patterns = times::read(files, &routes, &mut stops)?;
    let paths: Vec<_> = patterns.into_iter().map(paths::cover).collect();
    let mut used = BTreeSet::new();
    let mut credits = BTreeSet::new();
    let mut lines = Vec::new();
    for group in directions::groups(&routes.selected, &paths) {
        let mut line = group.line();
        if line.color.is_empty() || line.color == "#ffffff" {
            line.color = fallback_color(&line.id);
        }
        for path in group.paths {
            line.paths.push(
                path.iter()
                    .map(|&i| {
                        used.insert(i);
                        stops.stations[i].id.clone()
                    })
                    .collect(),
            );
        }
        if let Some(name) = agencies.get(group.agency) {
            credits.insert(name.as_str());
        }
        lines.push(line);
    }
    let attribution = credits.into_iter().collect::<Vec<_>>().join(", ");
    let name = if attribution.is_empty() { "GTFS".into() } else { attribution.clone() };
    let stations = stops.stations.into_iter().enumerate().filter_map(|(i, s)| used.contains(&i).then_some(s)).collect();
    Ok(Network { name, stations, lines, attribution, ..Network::default() })
}

fn agencies(files: &Files) -> Result<BTreeMap<String, String>, Error> {
    let mut names = BTreeMap::new();
    if files.contains_key("agency.txt") {
        let mut table = Table::open(files, "agency.txt")?;
        let name = table.column("agency_name")?;
        while table.next()? {
            let id = table.optional("agency_id");
            if !names.is_empty() && (id.is_empty() || names.contains_key("")) {
                return Err(table.error("multiple agencies require agency_id"));
            }
            if names.insert(id.to_owned(), table.required(name)?.to_owned()).is_some() {
                return Err(table.error(format!("duplicate agency_id {id}")));
            }
        }
    }
    Ok(names)
}

struct Route {
    agency: String,
    line: Line,
}

#[derive(Default)]
struct Routes {
    selected: Vec<Route>,
    // Keeping excluded IDs distinguishes a bus trip from a broken reference.
    index: HashMap<String, Option<usize>>,
}

fn routes(files: &Files, options: &Pick, agencies: &BTreeMap<String, String>) -> Result<Routes, Error> {
    let mut table = Table::open(files, "routes.txt")?;
    let id = table.column("route_id")?;
    let kind = table.column("route_type")?;
    let mut routes = Routes::default();
    while table.next()? {
        let id = table.required(id)?;
        let entry = routes.index.entry(id.into());
        let std::collections::hash_map::Entry::Vacant(entry) = entry else {
            return Err(table.error(format!("duplicate route_id {id}")));
        };
        let selection = entry.insert(None);
        let kind = table.required(kind)?.parse::<u32>().map_err(|_| table.error("invalid route_type"))?;
        let mode = match kind {
            0 | 900..=906 => Mode::Tram,
            1 | 400..=404 => Mode::Metro,
            2 | 100..=117 => Mode::Rail,
            12 | 405 => Mode::Monorail,
            _ => continue,
        };
        let mut agency = table.optional("agency_id");
        if agency.is_empty() && agencies.len() == 1 {
            agency = agencies.keys().next().map_or("", String::as_str);
        }
        if !agencies.is_empty() && !agencies.contains_key(agency) {
            return Err(table.error(format!("missing or unknown agency_id {agency}")));
        }
        let include = if options.modes.is_empty() { mode != Mode::Rail } else { options.modes.contains(&mode) };
        if !include || (!options.agencies.is_empty() && !options.agencies.iter().any(|a| a == agency)) {
            continue;
        }

        let short = table.optional("route_short_name");
        let long = table.optional("route_long_name");
        let short = if short.is_empty() { id } else { short };
        let name = if long.is_empty() { short } else { long };
        let color = table.optional("route_color");
        let hex = color.strip_prefix('#').unwrap_or(color);
        let color = if hex.len() == 6 && hex.bytes().all(|b| b.is_ascii_hexdigit()) {
            format!("#{}", hex.to_ascii_lowercase())
        } else {
            String::new()
        };
        let line = Line { id: id.into(), short: short.into(), name: name.into(), color, mode, paths: Vec::new() };
        *selection = Some(routes.selected.len());
        routes.selected.push(Route { line, agency: agency.into() });
    }
    Ok(routes)
}

// A white default would disappear on the map. Key the palette by route ID so
// filtering or adding a neighbouring line never changes an existing colour.
fn fallback_color(id: &str) -> String {
    const PALETTE: [&str; 8] = ["#b33643", "#1169a8", "#00805b", "#cc6600", "#7452ad", "#008293", "#a73878", "#80633e"];
    let hash = id.bytes().fold(0usize, |h, b| h.wrapping_mul(31).wrapping_add(b as usize));
    PALETTE[hash % PALETTE.len()].into()
}
