//! Imports the topology of a GTFS schedule. Trips count once by default,
//! independent of their service calendars. Set [`ReadOptions::date`] to
//! import a single service day. The caller supplies UTF-8 text from the archive.
//!
//! Platforms with a parent use that station. For other platforms the first
//! selected stop with the same name within 150 metres represents the group.
//! Directions and starting points on loops count together. By default a
//! pattern must serve at least 5% of a route's trips to appear on the map.
//! If none do, the most frequent pattern represents the route. Among minimum
//! covers of the remaining hops, longer paths take precedence. Set
//! [`ReadOptions::keep_branches`] to include rare patterns serving other hops.
//!
//! Routes with the same agency, mode, published colour and complete set of
//! paths share one line. The first route supplies its ID. Missing or invalid
//! colours cannot establish a match. White is a valid colour for matching,
//! but needs a visible substitute on the default white map.

#![forbid(unsafe_code)]

mod calendar;
mod csv;
mod directions;
mod frequencies;
mod paths;
mod stops;
mod times;
mod transfers;
mod translations;

pub use auto_metro_map::model::Mode;
use auto_metro_map::model::{Line, Network};
pub use calendar::ServiceDate;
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

#[derive(Clone, Copy, Debug, Default)]
pub struct ImportOptions {
    /// Weight trip templates by their departures in frequencies.txt, if present.
    pub frequencies: bool,
}

impl ImportOptions {
    /// Also import station names from translations.txt when available.
    pub fn with_translations(self) -> ReadOptions {
        ReadOptions { translations: true, ..self.into() }
    }

    /// Also import two-way walking transfers from transfers.txt when available.
    pub fn with_transfers(self) -> ReadOptions {
        ReadOptions { transfers: true, ..self.into() }
    }
}

/// Options for [`read_with`]. Existing [`ImportOptions`] literals still work.
#[derive(Clone, Copy, Debug, Default)]
pub struct ReadOptions {
    /// Restrict trips to a GTFS service day, e.g. `Some("20240229".parse()?)`.
    pub date: Option<ServiceDate>,
    /// Count departures from frequencies.txt.
    pub frequencies: bool,
    /// Skip calls where both pickup_type and drop_off_type are 1.
    pub passenger_only: bool,
    /// Keep rare paths that add a previously uncovered station-to-station hop.
    pub keep_branches: bool,
    /// Import stops.stop_name translations, keyed by language.
    pub translations: bool,
    /// Import unrestricted, two-way station links from transfers.txt.
    pub transfers: bool,
}

impl From<ImportOptions> for ReadOptions {
    fn from(options: ImportOptions) -> Self {
        Self { frequencies: options.frequencies, ..Self::default() }
    }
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
pub fn read(files: &BTreeMap<String, String>, pick: &Pick) -> Result<Network, Error> {
    read_with(files, pick, &ImportOptions::default())
}

/// Like [`read`], optionally counting departures from frequencies.txt in place
/// of each listed template. Each period includes its start and excludes its
/// end. Use hours above 23 after midnight, e.g. 25:00:00. Unlisted trips count once.
///
/// With [`ReadOptions::date`], only trips whose service_id runs on that day
/// count towards frequencies and the 5% threshold. calendar.txt uses inclusive
/// dates. calendar_dates.txt can add or remove service, or supply the entire
/// schedule on its own. Without a date, neither calendar nor service_id is required.
///
/// With [`ReadOptions::passenger_only`], skip pass-through stops before
/// grouping platforms. Missing or empty pickup_type and drop_off_type fields
/// mean regular service. Request stops (2 or 3) still count. By default both
/// fields are ignored.
///
/// With [`ReadOptions::keep_branches`], each route keeps its usual cover, then
/// adds paths below 5% if they serve an uncovered hop in either direction.
/// More frequent paths come first, then longer paths, then station order.
///
/// Use [`ImportOptions::with_translations`] or [`ReadOptions`] to populate
/// station names by language. Parent names take precedence over platform
/// names. Within either level, record_id takes precedence over an exact
/// field_value match. The main name and the station grouping stay unchanged.
///
/// With [`ReadOptions::transfers`], a walk requires types 0, 1 or 2 in both
/// directions after grouping stops. Type 3 in either direction vetoes the
/// pair. Route- and trip-specific rules do not apply to station links.
pub fn read_with(
    files: &BTreeMap<String, String>,
    pick: &Pick,
    options: &(impl Copy + Into<ReadOptions>),
) -> Result<Network, Error> {
    let options = (*options).into();
    let agencies = agencies(files)?;
    let routes = routes(files, pick, &agencies)?;
    let translate = options.translations && files.contains_key("translations.txt");
    let mut stops = stops::read(files, translate)?;
    let patterns = times::read(files, &routes, &mut stops, &options)?;
    if translate {
        translations::apply(files, &mut stops)?;
    }
    let paths: Vec<_> = patterns.into_iter().map(|p| paths::cover(p, options.keep_branches)).collect();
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
    let links = if options.transfers { transfers::read(files, &stops, &used)? } else { Vec::new() };
    let stations = stops.stations.into_iter().enumerate().filter_map(|(i, s)| used.contains(&i).then_some(s)).collect();
    Ok(Network { name, stations, lines, links, attribution, ..Network::default() })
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
