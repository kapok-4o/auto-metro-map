use auto_metro_map::{lay_out_detailed, Layout, LayoutError, Network, Options};

pub(super) fn layout(network: &Network, options: &Options, code: &str) -> Result<Layout, LayoutError> {
    // Keep the main names used to merge platforms. The local language slot
    // lets spacing and wrapping see the full text and keeps the local title.
    let mut copy = network.clone();
    for station in &mut copy.stations {
        let main = station.name.trim();
        let text = match station.names.get(code).map(|s| s.trim()) {
            Some(other) if !other.is_empty() && other != main => format!("{main} {other}"),
            _ => main.to_owned(),
        };
        station.names.insert("local".into(), text);
    }
    let mut options = options.clone();
    options.language = "local".into();
    lay_out_detailed(&copy, &options)
}

#[cfg(test)]
mod tests {
    use super::*;
    use auto_metro_map::Map;

    fn checked_map(network: &Network, options: &Options, code: &str) -> Map {
        let before = serde_json::to_vec(network).unwrap();
        let result = layout(network, options, code).unwrap();
        assert_eq!(result.report.hard_violations, 0);
        assert_eq!(result.map.labels.len(), network.stations.len());
        assert!(before == serde_json::to_vec(network).unwrap());
        result.map
    }

    fn check_rows(map: &Map, id: &str, expected: &str) {
        let label = map.labels.iter().find(|label| label.station == id).unwrap();
        let mut rest = expected;
        for row in &label.text {
            // A break can consume spaces or occur within a CJK name.
            assert!(!row.trim().is_empty() && rest.starts_with(row), "{id}: {:?} vs {expected}", label.text);
            rest = rest[row.len()..].trim_start();
        }
        assert!(rest.is_empty(), "{id}: missing {rest}");
    }

    #[test]
    fn chinese_and_japanese_names_keep_the_full_english_translation_across_rows() {
        // The small Japanese fixture fits on single rows in schematic style.
        for (json, options) in [
            (include_str!("../../../../examples/chengdu.json"), Options::default()),
            (include_str!("../../tests/data/uniform_spacing.json"), Options::transit()),
        ] {
            let network: Network = serde_json::from_str(json).unwrap();
            let map = checked_map(&network, &options, "en");
            assert!(map.labels.iter().any(|label| label.text.len() > 1));
            for station in &network.stations {
                check_rows(&map, &station.id, &format!("{} {}", station.name.trim(), station.names["en"].trim()));
            }
        }
    }

    #[test]
    fn mixed_translations_use_the_main_name_once_and_keep_the_local_title() {
        let network: Network = serde_json::from_value(serde_json::json!({
            "name": "Test", "names": {"local": "本地", "en": "English"},
            "stations": [
                {"id": "a", "name": " 江湾 ", "names": {"en": "  River Bay  "}, "lon": 1, "lat": 1},
                {"id": "b", "name": "西口", "names": {"en": "  \t "}, "lon": 2, "lat": 1},
                {"id": "c", "name": " Airport ", "names": {"en": "Airport"}, "lon": 3, "lat": 1},
                {"id": "d", "name": "書院", "names": {"local": "別名"}, "lon": 4, "lat": 1},
                {"id": "e", "name": "公园", "names": {"en": ""}, "lon": 5, "lat": 1},
                {"id": "f", "name": "Gare", "names": {"en": "Station"}, "lon": 6, "lat": 1}
            ],
            "lines": [{"id": "1", "name": "Line", "color": "#112233", "paths": [["a", "b", "c", "d", "e", "f"]]}]
        }))
        .unwrap();
        let map = checked_map(&network, &Options::transit(), "en");
        assert_eq!(map.name, "本地");
        for (id, text) in
            [("a", "江湾 River Bay"), ("b", "西口"), ("c", "Airport"), ("d", "書院"), ("e", "公园"), ("f", "Gare Station")]
        {
            check_rows(&map, id, text);
        }
    }
}
