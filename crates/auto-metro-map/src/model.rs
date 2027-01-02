//! What goes in and what comes out. Both are plain JSON.

use crate::{graph::Graph, route::Routed};
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, fmt};

/// A point on the map, x to the right and y down, in grid cells.
pub type Point = [f64; 2];

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Network {
    #[serde(default)]
    pub name: String,
    /// Map titles by station language. `local` goes with the main station names.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub names: BTreeMap<String, String>,
    /// Date supplied by the data owner. An empty date is not printed.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub data_date: String,
    pub stations: Vec<Station>,
    pub lines: Vec<Line>,
    /// Pairs of station ids that passengers change between on foot.
    #[serde(default)]
    pub links: Vec<[String; 2]>,
    /// Where the data comes from. Shown next to the map.
    #[serde(default)]
    pub attribution: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub water: Vec<crate::water::Water>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Station {
    pub id: String,
    pub name: String,
    /// The name in other languages, by language code.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub names: BTreeMap<String, String>,
    pub lon: f64,
    pub lat: f64,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Line {
    pub id: String,
    pub name: String,
    /// The text on the line's badge, for example "7" or "U4".
    #[serde(default)]
    pub short: String,
    /// `#rrggbb`
    pub color: String,
    #[serde(default)]
    pub mode: Mode,
    /// Each path lists the stations that one service calls at, in order.
    /// A ring repeats its first station at the end.
    pub paths: Vec<Vec<String>>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Mode {
    #[default]
    Metro,
    Rail,
    Tram,
    Monorail,
}

/// Schematic paints the original layout with uniform lines and selectable stop markers.
/// Classic and Transit retain the two earlier drawing modes. Defaulting
/// untagged saved maps to Classic preserves their appearance.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Style {
    #[default]
    Classic,
    Transit,
    Schematic,
}

impl Style {
    fn classic(&self) -> bool {
        *self == Self::Classic
    }
}

/// Ordinary stops on schematic sheets. Other drawing styles ignore this setting.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum StopMarker {
    #[default]
    Dot,
    Tick,
}

impl StopMarker {
    fn is_dot(&self) -> bool {
        *self == Self::Dot
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Options {
    pub style: Style,
    #[serde(default, skip_serializing_if = "StopMarker::is_dot")]
    pub stop_marker: StopMarker,
    /// Place English below Chinese where a translation is available.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub bilingual: bool,
    /// Text height in grid cells.
    pub text_size: f64,
    /// Language code of the names to print. Empty means the main name.
    pub language: String,
    /// How far dense areas are opened up, from 0 (true distances) to 1 (even spacing).
    pub spread: f64,
    /// Target width divided by height, including names and the legend.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub target_aspect_ratio: Option<f64>,
    /// Permit folding long outer branches on large networks.
    #[serde(skip_serializing_if = "is_true")]
    pub fold_tails: bool,
    /// Optional width/height guide for folding. The default envelope is 4:3.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fold_aspect_ratio: Option<f64>,
    /// Optional map-wide station type multiplier. For compatibility with
    /// saved tier lists we validate every entry and use the first for all stops.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub label_scales: Vec<f64>,
    /// Trim service paths and mark the directions of the omitted termini.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub cuts: Vec<Cut>,
    /// Walking transfers to retain in the drawing by station ID.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub important_links: Vec<[String; 2]>,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            style: Style::Schematic,
            stop_marker: StopMarker::Dot,
            bilingual: false,
            text_size: 0.3,
            language: String::new(),
            spread: 0.6,
            target_aspect_ratio: None,
            fold_tails: true,
            fold_aspect_ratio: None,
            label_scales: Vec::new(),
            cuts: Vec::new(),
            important_links: Vec::new(),
        }
    }
}

fn is_true(value: &bool) -> bool {
    *value
}

/// Keep `station` on `line`, omitting calls from there to the terminus
/// `toward` on each matching path. The fields are IDs from the input network.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct Cut {
    pub line: String,
    pub station: String,
    pub toward: String,
}

impl Options {
    pub fn classic() -> Self {
        Self { style: Style::Classic, ..Self::default() }
    }

    pub fn transit() -> Self {
        Self { style: Style::Transit, ..Self::default() }
    }

    pub(crate) fn check_label_scales(&self) -> Result<(), Error> {
        let base = self.text_size * crate::svg::DEFAULT_SCALE;
        if self.label_scales.iter().any(|&scale| !(1. ..=256.).contains(&(base * scale)) || scale <= 0.)
            || self.label_scales.array_windows().any(|&[a, b]| a > b)
        {
            return Err(Error::InvalidLabelScales);
        }
        Ok(())
    }

    pub(crate) fn label_scale(&self) -> f64 {
        self.label_scales.first().copied().unwrap_or(1.)
    }
}

/// The finished map.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Map {
    #[serde(default, skip_serializing_if = "Style::classic")]
    pub style: Style,
    #[serde(default, skip_serializing_if = "StopMarker::is_dot")]
    pub stop_marker: StopMarker,
    pub name: String,
    pub attribution: String,
    #[serde(default, skip_serializing_if = "MapLegend::is_empty")]
    pub legend: MapLegend,
    pub lines: Vec<MapLine>,
    pub stations: Vec<MapStation>,
    pub tracks: Vec<Track>,
    pub labels: Vec<Label>,
    /// Scale of the station symbols, lanes and line widths on the page.
    /// Label sizes already include this factor in their individual font scales.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ink_scale: Option<f64>,
    /// Walking transfers, as indices into [`Map::stations`].
    #[serde(default)]
    pub links: Vec<[usize; 2]>,
    /// Marker indices in connector order. The first is the original station
    /// index. Each marker lists the services calling on its own tracks.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub station_groups: Vec<Vec<usize>>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub water: Vec<crate::water::Water>,
    /// The fit of the SVG at the requested text size.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub aspect: Option<AspectFit>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub continuations: Vec<Continuation>,
    /// Present when some stations could not be labelled.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label_coverage: Option<LabelCoverage>,
    /// Visible walking transfers to retain through a change of paper shape.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub protected_walks: Vec<[usize; 2]>,
    /// Paper decorations that could not be painted at the requested size.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub paper_omissions: Option<PaperOmissions>,
    /// Departure, bend and terminus station IDs for each folded arm.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub folded_arms: Vec<[String; 3]>,
}

/// City names and service termini carried from the input to the drawing.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct MapLegend {
    #[serde(skip)]
    pub(crate) routing: bool,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub local: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub english: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub date: String,
    /// Distinct open paths for each line ID. Closed rings have no termini.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub termini: BTreeMap<String, Vec<[String; 2]>>,
}

impl MapLegend {
    pub(crate) fn is_empty(&self) -> bool {
        self.local.is_empty() && self.english.is_empty() && self.date.is_empty() && self.termini.is_empty()
    }
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
pub struct LabelCoverage {
    pub labelled: usize,
    pub stations: usize,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct PaperOmissions {
    /// Station and service IDs for each missing terminal badge.
    pub termini: Vec<[String; 2]>,
    /// Station IDs for each protected walking transfer that could not be drawn.
    pub walks: Vec<[String; 2]>,
}

/// The request and the attained aspect ratio.
#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
pub struct AspectFit {
    pub target: f64,
    pub actual: f64,
    /// Difference relative to the request, positive if the map is too wide.
    pub relative_error: f64,
}

impl AspectFit {
    pub(crate) fn new(target: f64, actual: f64) -> Self {
        Self { target, actual, relative_error: (actual / target - 1.).min(f64::MAX) }
    }
}

/// An arrow and its destination at the end of a shortened service path.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Continuation {
    pub station: String,
    /// Index into the map's line table.
    pub line: usize,
    pub toward: String,
    pub text: String,
    /// Start and tip, in grid cells.
    pub shaft: [Point; 2],
    /// Centre of the destination text, in grid cells.
    pub at: Point,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct MapLine {
    pub id: String,
    pub name: String,
    pub short: String,
    pub color: String,
    pub mode: Mode,
    /// The service was drawn on a finished map without a geographic route.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub added: bool,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct MapStation {
    pub id: String,
    pub at: Point,
    /// Indices into [`Map::lines`] of the lines that stop here.
    pub lines: Vec<usize>,
}

/// One stretch of track between two neighbouring stations or crossings.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Track {
    pub points: Vec<Point>,
    /// Indices into [`Map::lines`], from left to right when looking along `points`.
    pub lines: Vec<usize>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Anchor {
    #[default]
    Start,
    Middle,
    End,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Label {
    pub station: String,
    pub text: Vec<String>,
    /// The anchor point on the base line of the first row.
    pub at: Point,
    /// Degrees, clockwise.
    pub angle: f64,
    pub anchor: Anchor,
    /// Multiplier of the layout and drawing text size. Omitted at 1.0.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub font_scale: Option<f64>,
    /// The last row is a translation in smaller type.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub bilingual: bool,
}

impl Label {
    pub(crate) fn row_size(&self, i: usize, size: f64) -> f64 {
        if self.bilingual && i == 1 {
            size * crate::text::SECONDARY
        } else {
            size
        }
    }

    pub(crate) fn size(&self, base: f64) -> f64 {
        self.font_scale.map(|scale| scale * base).filter(|s| s.is_finite() && *s > 0.).unwrap_or(base)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Error {
    /// A path names a station that is not in the list.
    UnknownStation { line: String, station: String },
    /// Two stations or two lines share an id.
    DuplicateId(String),
    /// Nothing to draw.
    Empty,
    /// A target width-to-height ratio must be positive and finite.
    InvalidAspectRatio,
    /// Font tiers must be positive, finite and nondecreasing.
    InvalidLabelScales,
    /// The retained station and omitted terminus do not define a cut.
    InvalidCut(Cut),
    /// The available marker arrangements all failed the layout checks.
    HubLayout { station: String, directions: usize },
    /// A preview cannot identify a unique marker for a stop with several.
    SplitStationEdit,
    /// No layout keeps the network's topology on this grid.
    NoLayout,
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UnknownStation { line, station } => {
                write!(f, "line {line} calls at {station}, which is not in the station list")
            }
            Self::DuplicateId(id) => write!(f, "the id {id} is used twice"),
            Self::Empty => write!(f, "the network has no line with at least two stations"),
            Self::InvalidAspectRatio => write!(f, "the target aspect ratio must be positive and finite"),
            Self::InvalidLabelScales => write!(f, "label scales must be positive, nondecreasing and yield 1 to 256 pixels"),
            Self::InvalidCut(cut) => write!(f, "line {} cannot end at {} toward {}", cut.line, cut.station, cut.toward),
            Self::HubLayout { station, directions } => write!(f, "cannot place station {station} with {directions} directions"),
            Self::SplitStationEdit => {
                write!(f, "this map contains split stations; add the line to the network and lay it out again")
            }
            Self::NoLayout => write!(f, "no layout fits this network"),
        }
    }
}

impl std::error::Error for Error {}

impl Map {
    pub(crate) fn set_legend_content(&mut self, network: &Network, options: &Options) {
        let supplied = |key| network.names.get(key).map(|value| value.trim()).filter(|value| !value.is_empty());
        let local = supplied("local");
        let heading = local.unwrap_or(network.name.trim());
        let heading = if heading.is_empty() { supplied("en").unwrap_or_default() } else { heading };
        let english = supplied("en")
            .or_else(|| local.map(|_| network.name.trim()).filter(|title| title.is_ascii()))
            .filter(|value| *value != heading)
            .unwrap_or_default();
        let language = if options.bilingual { "" } else { &options.language };
        let names: BTreeMap<_, _> =
            network.stations.iter().map(|station| (station.id.as_str(), crate::label::name(station, language).trim())).collect();
        let mut termini = BTreeMap::new();
        for line in &network.lines {
            let mut seen = std::collections::BTreeSet::new();
            let mut pairs = Vec::new();
            for path in &line.paths {
                let [from, .., to] = path.as_slice() else { continue };
                if from == to || !seen.insert((from.min(to), from.max(to))) {
                    continue;
                }
                if let [Some(&a), Some(&b)] = [from, to].map(|id| names.get(id.as_str())) {
                    if !a.is_empty() && !b.is_empty() {
                        pairs.push([a.to_owned(), b.to_owned()]);
                    }
                }
            }
            if !pairs.is_empty() {
                termini.insert(line.id.clone(), pairs);
            }
        }
        self.legend = MapLegend {
            routing: false,
            local: heading.to_owned(),
            english: english.to_owned(),
            date: network.data_date.trim().to_owned(),
            termini,
        };
    }

    /// How many station names do not read horizontally.
    pub(crate) fn slanted(&self) -> usize {
        self.labels.iter().filter(|l| l.angle != 0.).count()
    }

    pub(crate) fn pen_scale(&self) -> f64 {
        self.ink_scale.filter(|s| s.is_finite() && *s > 0.).unwrap_or(1.)
    }

    pub(crate) fn internal_link(&self, ends: [usize; 2]) -> bool {
        self.station_groups.iter().any(|group| group.array_windows().any(|&pair| pair == ends))
    }

    pub(crate) fn assemble(network: &Network, graph: &Graph, routed: &Routed, order: &[Vec<usize>], labels: Vec<Label>) -> Self {
        let lines = network.lines.iter().map(|l| MapLine {
            id: l.id.clone(),
            name: l.name.clone(),
            short: if l.short.is_empty() { l.id.clone() } else { l.short.clone() },
            color: l.color.clone(),
            mode: l.mode,
            added: false,
        });
        let stations = graph.nodes.iter().zip(&routed.at).filter_map(|(n, at)| {
            let id = network.stations[n.station?].id.clone();
            Some(MapStation { id, at: *at, lines: n.lines.clone() })
        });
        // Crossings have no entry in the station list, so positions shift past them.
        let mut place = Vec::with_capacity(graph.nodes.len());
        let mut count = 0;
        for node in &graph.nodes {
            place.push(count);
            count += usize::from(node.station.is_some());
        }
        let links = graph.links.iter().map(|&[a, b]| [place[a], place[b]]).collect();
        let tracks = routed.paths.iter().zip(order).map(|(p, o)| Track { points: p.clone(), lines: o.clone() });
        Self {
            style: Style::Classic,
            stop_marker: StopMarker::Dot,
            name: network.name.clone(),
            attribution: network.attribution.clone(),
            legend: MapLegend { routing: true, ..MapLegend::default() },
            lines: lines.collect(),
            stations: stations.collect(),
            tracks: tracks.collect(),
            labels,
            ink_scale: None,
            links,
            station_groups: graph.station_groups.clone(),
            water: Vec::new(),
            aspect: None,
            continuations: Vec::new(),
            label_coverage: None,
            protected_walks: Vec::new(),
            paper_omissions: None,
            folded_arms: Vec::new(),
        }
    }
}
