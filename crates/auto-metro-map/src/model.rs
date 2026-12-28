//! What goes in and what comes out. Both are plain JSON.

use crate::{graph::Graph, route::Routed};
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, fmt};

/// A point on the map, x to the right and y down, in grid cells.
pub type Point = [f64; 2];

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Network {
    pub name: String,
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

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Options {
    /// Text height in grid cells.
    pub text_size: f64,
    /// Language code of the names to print. Empty means the main name.
    pub language: String,
    /// How far dense areas are opened up, from 0 (true distances) to 1 (even spacing).
    pub spread: f64,
}

impl Default for Options {
    fn default() -> Self {
        Self { text_size: 0.3, language: String::new(), spread: 0.6 }
    }
}

/// The finished map.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Map {
    pub name: String,
    pub attribution: String,
    pub lines: Vec<MapLine>,
    pub stations: Vec<MapStation>,
    pub tracks: Vec<Track>,
    pub labels: Vec<Label>,
    /// Walking transfers, as indices into [`Map::stations`].
    #[serde(default)]
    pub links: Vec<[usize; 2]>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub water: Vec<crate::water::Water>,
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
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Error {
    /// A path names a station that is not in the list.
    UnknownStation { line: String, station: String },
    /// Two stations or two lines share an id.
    DuplicateId(String),
    /// Nothing to draw.
    Empty,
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
            Self::NoLayout => write!(f, "no layout fits this network"),
        }
    }
}

impl std::error::Error for Error {}

impl Map {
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
            name: network.name.clone(),
            attribution: network.attribution.clone(),
            lines: lines.collect(),
            stations: stations.collect(),
            tracks: tracks.collect(),
            labels,
            links,
            water: Vec::new(),
        }
    }
}
