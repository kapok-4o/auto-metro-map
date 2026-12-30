use crate::{csv::Table, stops::Stops, Error, Files};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Default)]
struct Permissions {
    forward: bool,
    reverse: bool,
    forbidden: bool,
}

pub(super) fn read(files: &Files, stops: &Stops, used: &BTreeSet<usize>) -> Result<Vec<[String; 2]>, Error> {
    if !files.contains_key("transfers.txt") {
        return Ok(Vec::new());
    }
    let mut table = Table::open(files, "transfers.txt")?;
    let from = table.column("from_stop_id")?;
    let to = table.column("to_stop_id")?;
    let kind = table.column("transfer_type")?;
    let mut pairs = BTreeMap::<_, Permissions>::new();
    while table.next()? {
        if ["from_route_id", "to_route_id", "from_trip_id", "to_trip_id"].iter().any(|field| !table.optional(field).is_empty()) {
            continue;
        }
        let forbidden = match table.required(kind)? {
            "0" | "1" | "2" => false,
            "3" => true,
            // Linked trips describe whether passengers stay on board.
            "4" | "5" => continue,
            _ => return Err(table.error("invalid transfer_type")),
        };
        let station = |column| {
            let id = table.required(column)?;
            stops.transfer_target(id).ok_or_else(|| table.error(format!("unknown stop_id {id}")))
        };
        let (a, b) = (station(from)?, station(to)?);
        if a == b || !used.contains(&a) || !used.contains(&b) {
            continue;
        }

        // Network links are undirected. Accumulate all platform rules before
        // deciding whether the station pair can be walked in both directions.
        let a = stops.stations[a].id.as_str();
        let b = stops.stations[b].id.as_str();
        let pair = pairs.entry([a.min(b), a.max(b)]).or_default();
        if forbidden {
            pair.forbidden = true;
        } else if a < b {
            pair.forward = true;
        } else {
            pair.reverse = true;
        }
    }
    let walks = pairs.into_iter().filter(|(_, p)| p.forward && p.reverse && !p.forbidden);
    Ok(walks.map(|(ids, _)| ids.map(str::to_owned)).collect())
}
