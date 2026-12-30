use crate::{csv::Table, Error, Files};
use std::collections::{BTreeMap, HashMap};

fn number(value: &str) -> Option<u32> {
    if !value.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    value.parse().ok()
}

// GTFS hours continue past midnight on the same service day.
fn seconds(time: &str) -> Option<u32> {
    let (hours, rest) = time.split_once(':')?;
    let (minutes, seconds) = rest.split_once(':')?;
    if minutes.len() != 2 || seconds.len() != 2 {
        return None;
    }
    let minutes = number(minutes).filter(|&n| n < 60)?;
    let seconds = number(seconds).filter(|&n| n < 60)?;
    number(hours)?.checked_mul(3600)?.checked_add(minutes * 60 + seconds)
}

pub(super) fn read(files: &Files, trips: &HashMap<String, Option<usize>>) -> Result<HashMap<usize, u32>, Error> {
    let mut weights = HashMap::new();
    if !files.contains_key("frequencies.txt") {
        return Ok(weights);
    }
    let mut table = Table::open(files, "frequencies.txt")?;
    let trip = table.column("trip_id")?;
    let start = table.column("start_time")?;
    let end = table.column("end_time")?;
    let headway = table.column("headway_secs")?;
    let mut periods = BTreeMap::new();
    while table.next()? {
        let id = table.required(trip)?;
        let Some(&index) = trips.get(id) else {
            return Err(table.error(format!("unknown trip_id {id}")));
        };
        let Some(index) = index else { continue };
        let start = seconds(table.required(start)?).ok_or_else(|| table.error("invalid or overflowing start_time"))?;
        let end = seconds(table.required(end)?).ok_or_else(|| table.error("invalid or overflowing end_time"))?;
        if end <= start {
            return Err(table.error("end_time must be later than start_time"));
        }
        let headway = number(table.required(headway)?).filter(|&n| n > 0).ok_or_else(|| table.error("invalid headway_secs"))?;

        // Existing periods are disjoint, so checking the last one starting
        // before this end detects any overlap, even for out-of-order rows.
        let mut earlier = periods.range((index, 0)..(index, end));
        if earlier.next_back().is_some_and(|(_, &previous_end)| previous_end > start) {
            return Err(table.error(format!("overlapping periods for trip_id {id}")));
        }
        periods.insert((index, start), end);
        // Disjoint periods contribute at most one departure per second.
        *weights.entry(index).or_default() += (end - start).div_ceil(headway);
    }
    Ok(weights)
}
