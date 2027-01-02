//! One request at a time per worker. Write UTF-8 into the buffer returned by
//! alloc, then read result_len bytes from the address returned by the operation.
//! Both buffers belong to the instance. The next call can reuse their storage.

use auto_metro_map::{
    grow::{self, NewLine, Stop},
    lay_out_detailed, lay_out_with_route,
    model::{Label, MapStation, Point},
    svg, Error, LayoutError, Map, Network, Options, RouteSkeleton,
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::cell::RefCell;

thread_local! {
    static INPUT: RefCell<Vec<u8>> = const { RefCell::new(Vec::new()) };
    static RESULT: RefCell<Vec<u8>> = const { RefCell::new(Vec::new()) };
}

#[no_mangle]
pub extern "C" fn alloc(len: usize) -> *mut u8 {
    INPUT.with_borrow_mut(|bytes| {
        bytes.clear();
        if bytes.try_reserve(len).is_err() {
            return std::ptr::null_mut();
        }
        bytes.resize(len, 0);
        bytes.as_mut_ptr()
    })
}

#[no_mangle]
pub extern "C" fn result_len() -> usize {
    RESULT.with_borrow(Vec::len)
}

fn message(error: impl ToString) -> Value {
    json!({ "error": error.to_string() })
}

fn call<T: for<'de> Deserialize<'de>>(input: *mut u8, len: usize, run: impl FnOnce(T) -> Result<Vec<u8>, Value>) -> *const u8 {
    // Compare the handle instead of reconstructing a Vec from a caller's pointer.
    let result = INPUT.with_borrow(|bytes| {
        if input.cast_const() != bytes.as_ptr() || len != bytes.len() {
            return Err(message("Invalid input buffer"));
        }
        serde_json::from_slice(bytes).map_err(message).and_then(run)
    });
    RESULT.with_borrow_mut(|bytes| {
        *bytes = result.unwrap_or_else(|error| error.to_string().into_bytes());
        bytes.as_ptr()
    })
}

fn layout_error(error: LayoutError) -> Value {
    match error {
        LayoutError::Input(error) => {
            let code = match error {
                Error::UnknownStation { .. } => "unknown_station",
                Error::DuplicateId(_) => "duplicate_id",
                Error::Empty => "empty_network",
                Error::InvalidAspectRatio => "invalid_aspect_ratio",
                Error::InvalidLabelScales => "invalid_label_scales",
                Error::InvalidCut(_) => "invalid_cut",
                Error::HubLayout { ref station, directions } => {
                    return json!({ "error": error.to_string(), "code": "hub_layout", "station": station, "directions": directions });
                }
                Error::SplitStationEdit => "split_station_edit",
                Error::NoLayout => "no_layout",
            };
            json!({ "error": error.to_string(), "code": code })
        }
        LayoutError::Invalid(report) => {
            // Keep the original lay_out message without exposing the full report.
            let hard_errors: Value = report.hard_errors().collect();
            json!({ "error": Error::NoLayout.to_string(), "code": "invalid_layout", "hard_errors": hard_errors })
        }
    }
}

/// Layout failures include a stable code alongside the human-readable error.
/// Only rejected drawings include nonzero counts by rule in hard_errors.
#[no_mangle]
pub extern "C" fn layout(input: *mut u8, len: usize) -> *const u8 {
    #[derive(Deserialize)]
    struct Request {
        network: Network,
        #[serde(default)]
        options: Options,
        /// A route prepared for this network. A fixed paper shape needs its
        /// own route, and one that does not match falls back to the search.
        #[serde(default)]
        route: Option<RouteSkeleton>,
    }
    call(input, len, |r: Request| {
        let prepared = r.route.filter(|_| r.options.target_aspect_ratio.is_none());
        let layout = match prepared.and_then(|route| lay_out_with_route(&r.network, &route, &r.options).ok()) {
            Some(layout) => layout,
            None => lay_out_detailed(&r.network, &r.options).map_err(layout_error)?,
        };
        serde_json::to_vec(&layout.map).map_err(message)
    })
}

#[derive(Deserialize)]
struct Addition {
    map: Map,
    line: Line,
    #[serde(default)]
    options: Options,
}

#[derive(Deserialize)]
struct Line {
    id: String,
    name: String,
    short: String,
    color: String,
    stops: Vec<Waypoint>,
}

#[derive(Deserialize)]
struct Waypoint {
    id: String,
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    at: Option<Point>,
}

// Keep map fields at the top level so older editors can still render
// the response. The extra fields describe this addition alone.
#[derive(Serialize)]
struct Preview {
    #[serde(flatten)]
    map: Map,
    level: u8,
    compromised: bool,
    blockages: Vec<grow::Blockage>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pending_label_tiers: Vec<String>,
}

fn grow_map(request: Addition) -> Result<Vec<u8>, String> {
    let Addition { mut map, line, options } = request;
    let mut stops = Vec::new();
    for stop in line.stops {
        let id = stop.id;
        stops.push(match (stop.name, stop.at) {
            (None, None) => Stop::Existing(id),
            (Some(name), None) => Stop::New { id, name },
            (Some(name), Some(at)) => {
                // Stop::New is spaced by the router. A click is a fixed waypoint
                // instead, so pin it on the private input map before routing.
                map.stations.push(MapStation { id: id.clone(), at, lines: Vec::new() });
                let gap = options.text_size.max(0.35);
                map.labels.push(Label {
                    station: id.clone(),
                    at: [at[0] + gap, at[1] - gap * 0.6],
                    text: vec![name],
                    ..Label::default()
                });
                Stop::Existing(id)
            }
            _ => return Err("A new station needs a name".into()),
        });
    }
    let new = NewLine { id: line.id, name: line.name, short: line.short, color: line.color, stops };
    match grow::preview_line(&map, &new, &options) {
        Ok(grow::Addition { map, level, blockages, pending_label_tiers, .. }) => {
            serde_json::to_vec(&Preview { map, level, compromised: level == 5, blockages, pending_label_tiers })
                .map_err(|e| e.to_string())
        }
        Err(grow::PreviewError::Input(e @ Error::SplitStationEdit)) => Ok(layout_error(e.into()).to_string().into_bytes()),
        Err(grow::PreviewError::Input(e)) => Err(e.to_string()),
        Err(grow::PreviewError::InvisibleHop { from }) => Ok(serde_json::json!({
            "error": "No visible track between stops", "from": from, "to": from + 1
        })
        .to_string()
        .into_bytes()),
    }
}

/// A stop with only an id reuses a station. Supply a name for a new stop
/// and optionally an exact grid position for one placed by hand.
#[no_mangle]
pub extern "C" fn add_line(input: *mut u8, len: usize) -> *const u8 {
    call(input, len, |request| grow_map(request).map_err(message))
}

/// Accept a plain map as before, with optional theme and text size fields.
#[no_mangle]
pub extern "C" fn render(input: *mut u8, len: usize) -> *const u8 {
    #[derive(Deserialize)]
    struct Request {
        #[serde(flatten)]
        map: Map,
        #[serde(default)]
        dark: bool,
        text_size: Option<f64>,
        midline_badges: Option<bool>,
    }
    call(input, len, |r: Request| {
        let mut theme = if r.dark { svg::Theme::dark() } else { svg::Theme::light() };
        if let Some(size) = r.text_size {
            theme.text_size = size;
        }
        let options = svg::RenderOptions::default().with_midline_badges(r.midline_badges.unwrap_or(true));
        Ok(svg::render_with(&r.map, &theme, &options).into_bytes())
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tiny() -> Network {
        serde_json::from_str(include_str!("../../../examples/tiny.json")).unwrap()
    }

    fn with_unserved_stations(ids: &[&str]) -> Network {
        let mut network = tiny();
        for &id in ids {
            network.stations.push(auto_metro_map::model::Station { id: id.into(), ..Default::default() });
        }
        network
    }

    fn draw(request: &Value) -> Vec<u8> {
        let bytes = serde_json::to_vec(request).unwrap();
        let input = alloc(bytes.len());
        INPUT.with_borrow_mut(|buf| buf.copy_from_slice(&bytes));
        let output = layout(input, bytes.len());
        RESULT.with_borrow(|buf| {
            assert_eq!(output, buf.as_ptr());
            assert_eq!(result_len(), buf.len());
            buf.clone()
        })
    }

    fn failure(request: Value) -> Value {
        serde_json::from_slice(&draw(&request)).unwrap()
    }

    #[test]
    fn duplicate_id_keeps_the_message_and_identifies_the_error() {
        let mut network = tiny();
        network.stations.push(network.stations[0].clone());
        let reply = failure(json!({ "network": network }));
        assert_eq!(reply, json!({ "error": "the id a is used twice", "code": "duplicate_id" }));
    }

    #[test]
    fn unknown_station_identifies_the_line_and_station() {
        let mut network = tiny();
        network.lines[0].paths[0][0] = "unknown".into();
        let reply = failure(json!({ "network": network }));
        assert_eq!(
            reply,
            json!({
                "error": "line 1 calls at unknown, which is not in the station list",
                "code": "unknown_station"
            })
        );
    }

    #[test]
    fn invalid_aspect_ratio_is_an_input_error() {
        let reply = failure(json!({ "network": tiny(), "options": { "target_aspect_ratio": 0 } }));
        assert_eq!(
            reply,
            json!({
                "error": "the target aspect ratio must be positive and finite",
                "code": "invalid_aspect_ratio"
            })
        );
    }

    #[test]
    fn rejected_candidate_only_reports_nonzero_hard_errors() {
        let reply = failure(json!({ "network": with_unserved_stations(&["unserved"]) }));
        assert_eq!(
            reply,
            json!({
                "error": "no layout fits this network",
                "code": "invalid_layout",
                "hard_errors": { "missing_stations": 1 }
            })
        );
    }

    #[test]
    fn tiny_matches_the_original_map_bytes_after_a_failure() {
        let network = tiny();
        let original = auto_metro_map::lay_out(&network, &Options::default()).unwrap();
        let expected = serde_json::to_vec(&original).unwrap();
        let request = json!({ "network": network });
        assert_eq!(draw(&request), expected);
        let invalid = with_unserved_stations(&["unserved", "isolated"]);
        let reply = failure(json!({ "network": invalid }));
        assert_eq!(reply["hard_errors"], json!({ "missing_stations": 2 }));
        assert_eq!(draw(&request), expected);
    }
}
