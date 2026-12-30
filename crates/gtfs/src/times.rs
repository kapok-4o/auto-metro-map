use crate::{
    calendar::Calendar,
    csv::{Column, Table},
    frequencies,
    paths::Patterns,
    stops::Stops,
    Error, Files, ReadOptions, Routes,
};
use std::collections::HashMap;

#[derive(Default)]
struct Trips {
    index: HashMap<String, Option<usize>>,
    route: Vec<usize>,
    weights: HashMap<usize, u32>,
}

impl Trips {
    fn read(files: &Files, routes: &Routes, options: &ReadOptions) -> Result<Self, Error> {
        let mut table = Table::open(files, "trips.txt")?;
        let trip = table.column("trip_id")?;
        let route = table.column("route_id")?;
        let calendar = match options.date {
            Some(date) => Some((table.column("service_id")?, Calendar::read(files, date)?)),
            None => None,
        };
        let mut trips = Self::default();
        while table.next()? {
            let id = table.required(trip)?;
            let route = table.required(route)?;
            let mut route = *routes.index.get(route).ok_or_else(|| table.error(format!("unknown route_id {route}")))?;
            // Keep inactive IDs known to frequencies and stop_times, just like excluded routes.
            if let Some((service, calendar)) = &calendar {
                if !calendar.runs(table.required(*service)?) {
                    route = None;
                }
            }
            let index = route.map(|r| {
                trips.route.push(r);
                trips.route.len() - 1
            });
            if trips.index.insert(id.into(), index).is_some() {
                return Err(table.error(format!("duplicate trip_id {id}")));
            }
        }
        if options.frequencies {
            trips.weights = frequencies::read(files, &trips.index)?;
        }
        Ok(trips)
    }

    fn record(&self, patterns: &mut [Patterns], trip: usize, calls: &mut [Call]) -> Result<(), Error> {
        calls.sort_unstable_by_key(|c| (c.sequence, c.line));
        if let Some(pair) = calls.windows(2).find(|w| w[0].sequence == w[1].sequence) {
            return Err(Error::new("stop_times.txt", pair[1].line, format!("duplicate stop_sequence {}", pair[1].sequence)));
        }
        let mut path: Vec<_> = calls.iter().map(|c| c.station).collect();
        path.dedup();
        let weight = self.weights.get(&trip).copied().unwrap_or(1);
        patterns[self.route[trip]].add(path, weight);
        Ok(())
    }
}

struct Call {
    sequence: u32,
    station: usize,
    line: usize,
}

struct Times<'a> {
    table: Table<'a>,
    trip: Column,
    stop: Column,
    sequence: Column,
    passenger_only: bool,
}

fn pass_through(row: &Table<'_>) -> Result<bool, Error> {
    let prohibited = |field| match row.optional(field) {
        "" | "0" | "2" | "3" => Ok(false),
        "1" => Ok(true),
        _ => Err(row.error(format!("invalid {field}"))),
    };
    // Validate both fields even when pickup is allowed.
    let no_pickup = prohibited("pickup_type")?;
    let no_drop_off = prohibited("drop_off_type")?;
    Ok(no_pickup && no_drop_off)
}

impl<'a> Times<'a> {
    fn open(files: &'a Files, passenger_only: bool) -> Result<Self, Error> {
        let table = Table::open(files, "stop_times.txt")?;
        Ok(Self {
            trip: table.column("trip_id")?,
            stop: table.column("stop_id")?,
            sequence: table.column("stop_sequence")?,
            passenger_only,
            table,
        })
    }

    fn next(&mut self, trips: &Trips, stops: &mut Stops) -> Result<Option<(usize, Call)>, Error> {
        let row = &mut self.table;
        while row.next()? {
            let id = row.required(self.trip)?;
            let Some(&trip) = trips.index.get(id) else {
                return Err(row.error(format!("unknown trip_id {id}")));
            };
            let Some(trip) = trip else { continue };
            // Resolving a platform can make it the representative of a station.
            if self.passenger_only && pass_through(row)? {
                continue;
            }
            let id = row.required(self.stop)?;
            let station = stops.resolve(id).ok_or_else(|| row.error(format!("unknown stop_id {id}")))?;
            let sequence = row.required(self.sequence)?.parse().map_err(|_| row.error("invalid stop_sequence"))?;
            return Ok(Some((trip, Call { sequence, station, line: row.line })));
        }
        Ok(None)
    }
}

pub(crate) fn read(files: &Files, routes: &Routes, stops: &mut Stops, options: &ReadOptions) -> Result<Vec<Patterns>, Error> {
    let trips = Trips::read(files, routes, options)?;
    let open_times = || Times::open(files, options.passenger_only);
    let mut times = open_times()?;
    let mut patterns: Vec<_> = routes.selected.iter().map(|_| Patterns::default()).collect();
    let mut seen = vec![false; trips.route.len()];
    let mut current = None;
    let mut calls = Vec::new();
    while let Some((trip, call)) = times.next(&trips, stops)? {
        if current != Some(trip) {
            if seen[trip] {
                // GTFS permits interleaved trips. Only those feeds need a
                // second pass and a numeric record for every selected call.
                drop(patterns);
                return interleaved(open_times()?, routes, stops, &trips);
            }
            if let Some(last) = current {
                trips.record(&mut patterns, last, &mut calls)?;
                calls.clear();
            }
            current = Some(trip);
            seen[trip] = true;
        }
        calls.push(call);
    }
    if let Some(last) = current {
        trips.record(&mut patterns, last, &mut calls)?;
    }
    Ok(patterns)
}

fn interleaved(mut times: Times<'_>, routes: &Routes, stops: &mut Stops, trips: &Trips) -> Result<Vec<Patterns>, Error> {
    let mut groups: Vec<Vec<_>> = trips.route.iter().map(|_| Vec::new()).collect();
    while let Some((trip, call)) = times.next(trips, stops)? {
        groups[trip].push(call);
    }
    let mut patterns: Vec<_> = routes.selected.iter().map(|_| Patterns::default()).collect();
    for (trip, mut calls) in groups.into_iter().enumerate() {
        trips.record(&mut patterns, trip, &mut calls)?;
    }
    Ok(patterns)
}
