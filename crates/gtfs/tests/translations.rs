use auto_metro_map::{lay_out, Network, Options};
use auto_metro_map_gtfs::{read, read_with, Error, ImportOptions, Pick};
use std::collections::BTreeMap;

type Files = BTreeMap<String, String>;

fn feed() -> Files {
    [
        ("agency.txt", include_str!("feed/agency.txt")),
        ("routes.txt", include_str!("feed/routes.txt")),
        ("trips.txt", include_str!("feed/trips.txt")),
        ("stops.txt", include_str!("feed/stops.txt")),
        ("stop_times.txt", include_str!("feed/stop_times.txt")),
    ]
    .into_iter()
    .map(|(name, data)| (name.into(), data.into()))
    .collect()
}

fn translations(files: &mut Files, rows: &str) {
    files.insert("translations.txt".into(), format!("table_name,field_name,language,translation,record_id,field_value\n{rows}"));
}

fn translated(files: &Files) -> Result<Network, Error> {
    read_with(files, &Pick::default(), &ImportOptions::default().with_translations())
}

#[test]
fn merged_stations_keep_translations_and_layout_uses_the_requested_language() {
    let mut files = feed();
    let original = read(&files, &Pick::default()).unwrap();
    let rows = [
        "stops,stop_name,ja,一番線,a1,",
        "stops,stop_name,ja,中心街,,\"Town, Centre\"",
        "stops,stop_name,ar,وسط,,Platform 1",
        "stops,stop_name,ar,المركز,a2,",
        "stops,stop_name,ja,北口,c,",
        "stops,stop_name,ja,北,,North",
        "stops,stop_name,ar,الشمال,b,",
        "stops,stop_name,ar,الشمال,c,",
        "stops,stop_name,ar,بعيد,,north",
        "routes,route_long_name,ja,路線,A,",
        "stops,stop_desc,ja,説明,A,",
    ];
    for order in [rows.join("\n"), rows.into_iter().rev().collect::<Vec<_>>().join("\n")] {
        translations(&mut files, &order);
        let mut network = translated(&files).unwrap();
        for (id, ja, ar) in [("A", "中心街", Some("المركز")), ("b", "北口", Some("الشمال")), ("d", "北", None)]
        {
            let station = network.stations.iter().find(|s| s.id == id).unwrap();
            assert_eq!(station.names["ja"], ja);
            assert_eq!(station.names.get("ar").map(String::as_str), ar);
        }
        for (language, expected) in
            [("ja", ["中心街", "北口", "北"]), ("ar", ["المركز", "الشمال", "North"]), ("", ["Town, Centre", "North", "North"])]
        {
            let map = lay_out(&network, &Options { language: language.into(), ..Options::default() }).unwrap();
            for (id, name) in ["A", "b", "d"].into_iter().zip(expected) {
                let label = map.labels.iter().find(|label| label.station == id).unwrap();
                assert_eq!(label.text, [name]);
            }
        }
        for station in &mut network.stations {
            station.names.clear();
        }
        assert_eq!(serde_json::to_vec(&network).unwrap(), serde_json::to_vec(&original).unwrap());
    }
}

#[test]
fn conflicts_report_the_later_physical_line_even_for_merged_platforms() {
    let mut files = feed();
    for (first, second) in [("A,", "A,"), ("a2,", "a1,"), ("c,", "b,"), (",Platform 1", ",Platform 2"), (",North", ",North")] {
        translations(&mut files, &format!("stops,stop_name,ja,\"北\n口\",{first}\r\n\r\nstops,stop_name,ja,駅,{second}"));
        let err = translated(&files).unwrap_err();
        assert_eq!((err.file, err.line), ("translations.txt", 5), "{err}");
        assert!(err.message.contains("ja"), "{err}");
    }
}

#[test]
fn disabled_or_missing_table_preserves_network_and_map_bytes() {
    let mut files = feed();
    let original = read(&files, &Pick::default()).unwrap();
    let options = Options { language: "ja".into(), ..Options::default() };
    let map = serde_json::to_vec(&lay_out(&original, &options).unwrap()).unwrap();
    let check = |network: Network| {
        assert_eq!(serde_json::to_vec(&network).unwrap(), serde_json::to_vec(&original).unwrap());
        assert_eq!(serde_json::to_vec(&lay_out(&network, &options).unwrap()).unwrap(), map);
    };
    check(translated(&files).unwrap());
    for row in ["stops,stop_name,ja,駅,A,", "\"broken"] {
        translations(&mut files, row);
        check(read(&files, &Pick::default()).unwrap());
        check(read_with(&files, &Pick::default(), &ImportOptions::default()).unwrap());
    }
}
