//! One request at a time per worker. Write UTF-8 into the buffer returned by
//! alloc, then read result_len bytes from the address returned by the operation.
//! Both buffers belong to the instance. The next call can reuse their storage.

use auto_metro_map::{
    grow::{self, NewLine, Stop},
    lay_out,
    model::{Label, MapStation, Point},
    svg, Map, Network, Options,
};
use serde::{Deserialize, Serialize};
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

fn call<T: for<'de> Deserialize<'de>>(input: *mut u8, len: usize, run: impl FnOnce(T) -> Result<Vec<u8>, String>) -> *const u8 {
    // Compare the handle instead of reconstructing a Vec from a caller's pointer.
    let result = INPUT.with_borrow(|bytes| {
        if input.cast_const() != bytes.as_ptr() || len != bytes.len() {
            return Err("Invalid input buffer".into());
        }
        serde_json::from_slice(bytes).map_err(|e| e.to_string()).and_then(run)
    });
    RESULT.with_borrow_mut(|bytes| {
        *bytes = result.unwrap_or_else(|error| serde_json::json!({ "error": error }).to_string().into_bytes());
        bytes.as_ptr()
    })
}

fn encode(map: Map) -> Result<Vec<u8>, String> {
    serde_json::to_vec(&map).map_err(|e| e.to_string())
}

#[no_mangle]
pub extern "C" fn layout(input: *mut u8, len: usize) -> *const u8 {
    #[derive(Deserialize)]
    struct Request {
        network: Network,
        #[serde(default)]
        options: Options,
    }
    call(input, len, |r: Request| encode(lay_out(&r.network, &r.options).map_err(|e| e.to_string())?))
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
    call(input, len, grow_map)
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
    }
    call(input, len, |r: Request| {
        let mut theme = if r.dark { svg::Theme::dark() } else { svg::Theme::light() };
        if let Some(size) = r.text_size {
            theme.text_size = size;
        }
        Ok(svg::render(&r.map, &theme).into_bytes())
    })
}
