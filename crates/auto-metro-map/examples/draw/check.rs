use auto_metro_map::{validate, Network, ValidationError};
use serde::Serialize;
use serde_json::{Map, Value};

#[derive(Debug, Serialize, PartialEq, Eq)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Diagnostic {
    Syntax { line: usize, column: usize },
    Type { path: String, message: String },
    Semantic { code: &'static str, path: String },
}

#[derive(Debug, Serialize, PartialEq, Eq)]
pub struct Report {
    pub ok: bool,
    pub errors: Vec<Diagnostic>,
}

pub fn check(input: &[u8]) -> Report {
    let input = input.strip_prefix(&[0xef, 0xbb, 0xbf]).unwrap_or(input);
    let value = match serde_json::from_slice::<Value>(input) {
        Ok(value) => value,
        Err(error) => {
            return Report { ok: false, errors: vec![Diagnostic::Syntax { line: error.line(), column: error.column() }] }
        }
    };

    let network = match network(&value) {
        Ok(network) => network,
        Err(error) => return Report { ok: false, errors: vec![error] },
    };
    let errors = validate(&network).into_iter().map(semantic).collect::<Vec<_>>();
    Report { ok: errors.is_empty(), errors }
}

fn semantic(error: ValidationError) -> Diagnostic {
    Diagnostic::Semantic { code: error.code, path: error.path }
}

fn type_error(path: impl Into<String>, expected: &str) -> Diagnostic {
    Diagnostic::Type { path: path.into(), message: format!("expected {expected}") }
}

fn path_field(path: &str, field: &str) -> String {
    if path.is_empty() {
        field.to_owned()
    } else {
        format!("{path}.{field}")
    }
}

fn path_index(path: &str, index: usize) -> String {
    format!("{path}[{index}]")
}

fn object<'a>(value: &'a Value, path: &str) -> Result<&'a Map<String, Value>, Diagnostic> {
    value.as_object().ok_or_else(|| type_error(path, "object"))
}

fn array<'a>(value: &'a Value, path: &str) -> Result<&'a [Value], Diagnostic> {
    value.as_array().map(Vec::as_slice).ok_or_else(|| type_error(path, "array"))
}

fn required<'a>(value: &'a Map<String, Value>, field: &str, path: &str) -> Result<&'a Value, Diagnostic> {
    value.get(field).ok_or_else(|| type_error(path_field(path, field), "value"))
}

fn string(value: &Value, path: impl Into<String>) -> Result<(), Diagnostic> {
    value.as_str().map(|_| ()).ok_or_else(|| type_error(path, "string"))
}

fn number(value: &Value, path: impl Into<String>) -> Result<(), Diagnostic> {
    value.as_number().map(|_| ()).ok_or_else(|| type_error(path, "number"))
}

fn string_map(value: &Value, path: &str) -> Result<(), Diagnostic> {
    let map = object(value, path)?;
    for (key, value) in map {
        let short_key = key.chars().take(32).collect::<String>();
        string(value, path_field(path, &short_key))?;
    }
    Ok(())
}

fn optional_string(value: &Map<String, Value>, field: &str, path: &str) -> Result<(), Diagnostic> {
    if let Some(value) = value.get(field) {
        string(value, path_field(path, field))?;
    }
    Ok(())
}

fn point(value: &Value, path: &str) -> Result<(), Diagnostic> {
    let point = array(value, path)?;
    if point.len() != 2 {
        return Err(type_error(path, "an array of two numbers"));
    }
    for (i, value) in point.iter().enumerate() {
        number(value, path_index(path, i))?;
    }
    Ok(())
}

fn points(value: &Value, path: &str) -> Result<(), Diagnostic> {
    for (i, value) in array(value, path)?.iter().enumerate() {
        point(value, &path_index(path, i))?;
    }
    Ok(())
}

fn station(value: &Value, path: &str) -> Result<(), Diagnostic> {
    let station = object(value, path)?;
    for field in ["id", "name"] {
        string(required(station, field, path)?, path_field(path, field))?;
    }
    for field in ["lon", "lat"] {
        number(required(station, field, path)?, path_field(path, field))?;
    }
    if let Some(names) = station.get("names") {
        string_map(names, &path_field(path, "names"))?;
    }
    Ok(())
}

fn line(value: &Value, path: &str) -> Result<(), Diagnostic> {
    let line = object(value, path)?;
    for field in ["id", "name", "color"] {
        string(required(line, field, path)?, path_field(path, field))?;
    }
    optional_string(line, "short", path)?;
    if let Some(mode) = line.get("mode") {
        let mode_path = path_field(path, "mode");
        match mode.as_str() {
            Some("metro" | "rail" | "tram" | "monorail") => {}
            Some(_) => return Err(type_error(mode_path, "metro, rail, tram or monorail")),
            None => return Err(type_error(mode_path, "string")),
        }
    }
    for (i, service_path) in array(required(line, "paths", path)?, &path_field(path, "paths"))?.iter().enumerate() {
        for (j, station_id) in array(service_path, &path_index(&path_field(path, "paths"), i))?.iter().enumerate() {
            string(station_id, path_index(&path_index(&path_field(path, "paths"), i), j))?;
        }
    }
    Ok(())
}

fn link(value: &Value, path: &str) -> Result<(), Diagnostic> {
    let link = array(value, path)?;
    if link.len() != 2 {
        return Err(type_error(path, "an array of two station IDs"));
    }
    for (i, station_id) in link.iter().enumerate() {
        string(station_id, path_index(path, i))?;
    }
    Ok(())
}

fn water(value: &Value, path: &str) -> Result<(), Diagnostic> {
    let water = object(value, path)?;
    string(required(water, "name", path)?, path_field(path, "name"))?;
    if let Some(names) = water.get("names") {
        string_map(names, &path_field(path, "names"))?;
    }
    let kind_path = path_field(path, "kind");
    let kind = required(water, "kind", path)?.as_str().ok_or_else(|| type_error(kind_path.clone(), "string"))?;
    match kind {
        "channel" => {
            if !matches!(required(water, "width", path)?.as_str(), Some("narrow" | "wide")) {
                return Err(type_error(path_field(path, "width"), "narrow or wide"));
            }
            points(required(water, "points", path)?, &path_field(path, "points"))?;
        }
        "river" => {
            if let Some(width) = water.get("width_m") {
                if !width.is_null() {
                    number(width, path_field(path, "width_m"))?;
                }
            }
            points(required(water, "points", path)?, &path_field(path, "points"))?;
        }
        "area" => {
            let rings_path = path_field(path, "rings");
            for (i, ring) in array(required(water, "rings", path)?, &rings_path)?.iter().enumerate() {
                points(ring, &path_index(&rings_path, i))?;
            }
        }
        _ => return Err(type_error(kind_path, "river, channel or area")),
    }
    Ok(())
}

fn network(value: &Value) -> Result<Network, Diagnostic> {
    let network = object(value, "$")?;
    optional_string(network, "name", "")?;
    if let Some(names) = network.get("names") {
        string_map(names, "names")?;
    }
    optional_string(network, "attribution", "")?;
    optional_string(network, "data_date", "")?;

    let stations_path = "stations";
    for (i, station_value) in array(required(network, "stations", "")?, stations_path)?.iter().enumerate() {
        station(station_value, &path_index(stations_path, i))?;
    }
    let lines_path = "lines";
    for (i, line_value) in array(required(network, "lines", "")?, lines_path)?.iter().enumerate() {
        line(line_value, &path_index(lines_path, i))?;
    }
    if let Some(links) = network.get("links") {
        for (i, link_value) in array(links, "links")?.iter().enumerate() {
            link(link_value, &path_index("links", i))?;
        }
    }
    if let Some(waters) = network.get("water") {
        for (i, water_value) in array(waters, "water")?.iter().enumerate() {
            water(water_value, &path_index("water", i))?;
        }
    }

    serde_json::from_value(value.clone()).map_err(|_| type_error("$", "a network object"))
}

#[cfg(test)]
mod tests {
    use super::*;

    const TINY: &str = include_str!("../../../../examples/tiny.json");

    #[test]
    fn accepts_a_utf8_bom() {
        let mut input = vec![0xef, 0xbb, 0xbf];
        input.extend_from_slice(TINY.as_bytes());
        assert_eq!(check(&input), Report { ok: true, errors: vec![] });
    }

    #[test]
    fn reports_syntax_location_without_echoing_input() {
        let report = check(
            br##"{
  "name": "broken",
}"##,
        );
        assert_eq!(report.errors, [Diagnostic::Syntax { line: 3, column: 1 }]);
    }

    #[test]
    fn reports_a_missing_line_name_as_a_type_path() {
        let report = check(
            br##"{
            "name": "x",
            "stations": [],
            "lines": [{"id": "1", "color": "#123456", "paths": []}]
        }"##,
        );
        assert_eq!(report.errors[0], Diagnostic::Type { path: "lines[0].name".into(), message: "expected value".into() });
    }

    #[test]
    fn reports_bad_water_as_a_type_path() {
        let report = check(
            br##"{
            "name": "x",
            "stations": [],
            "lines": [],
            "water": [{"name": "bay", "kind": "river", "points": [[0, 0]], "width_m": "wide"}]
        }"##,
        );
        assert_eq!(report.errors[0], Diagnostic::Type { path: "water[0].width_m".into(), message: "expected number".into() });
    }

    #[test]
    fn returns_library_errors_for_bad_references() {
        let report = check(
            br##"{
            "name": "x",
            "stations": [{"id": "a", "name": "A", "lon": 0, "lat": 0}, {"id": "b", "name": "B", "lon": 1, "lat": 0}],
            "lines": [{"id": "1", "name": "One", "color": "#123456", "paths": [["a", "b", "missing"]]}]
        }"##,
        );
        assert_eq!(report.errors, [Diagnostic::Semantic { code: "unknown", path: "lines[0].paths[0][2]".into() }]);
    }

    #[test]
    fn accepts_the_large_vienna_sample() {
        let report = check(include_bytes!("../../../../examples/vienna.json"));
        assert!(report.ok, "{report:?}");
    }
}
