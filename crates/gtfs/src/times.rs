use crate::{
    csv::{Column, Table},
    paths::Patterns,
    stops::Stops,
    Error, Files, Routes,
};
use std::collections::HashMap;

#[derive(Default)]
struct Trips {
    index: HashMap<String, Option<usize>>,
    route: Vec<usize>,
}

impl Trips {
    fn read(files: &Files, routes: &Routes) -> Result<Self, Error> {
        let mut table = Table::open(files, "trips.txt")?;
        let trip = table.column("trip_id")?;
        let route = table.column("route_id")?;
        let mut trips = Self::default();
        while table.next()? {
            let id = table.required(trip)?;
            let route = table.required(route)?;
            let route = routes.index.get(route).ok_or_else(|| table.error(format!("unknown route_id {route}")))?;
            let index = route.map(|r| {
                trips.route.push(r);
                trips.route.len() - 1
            });
            if trips.index.insert(id.into(), index).is_some() {
                return Err(table.error(format!("duplicate trip_id {id}")));
            }
        }
        Ok(trips)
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
}

impl<'a> Times<'a> {
    fn open(files: &'a Files) -> Result<Self, Error> {
        let table = Table::open(files, "stop_times.txt")?;
        Ok(Self {
            trip: table.column("trip_id")?,
            stop: table.column("stop_id")?,
            sequence: table.column("stop_sequence")?,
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
            let id = row.required(self.stop)?;
            let station = stops.resolve(id).ok_or_else(|| row.error(format!("unknown stop_id {id}")))?;
            let sequence = row.required(self.sequence)?.parse().map_err(|_| row.error("invalid stop_sequence"))?;
            return Ok(Some((trip, Call { sequence, station, line: row.line })));
        }
        Ok(None)
    }
}

pub(crate) fn read(files: &Files, routes: &Routes, stops: &mut Stops) -> Result<Vec<Patterns>, Error> {
    let trips = Trips::read(files, routes)?;
    let mut times = Times::open(files)?;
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
                return interleaved(files, routes, stops, &trips);
            }
            if let Some(last) = current {
                record(&mut patterns[trips.route[last]], &mut calls)?;
                calls.clear();
            }
            current = Some(trip);
            seen[trip] = true;
        }
        calls.push(call);
    }
    if let Some(last) = current {
        record(&mut patterns[trips.route[last]], &mut calls)?;
    }
    Ok(patterns)
}

fn interleaved(files: &Files, routes: &Routes, stops: &mut Stops, trips: &Trips) -> Result<Vec<Patterns>, Error> {
    let mut times = Times::open(files)?;
    let mut groups: Vec<Vec<_>> = trips.route.iter().map(|_| Vec::new()).collect();
    while let Some((trip, call)) = times.next(trips, stops)? {
        groups[trip].push(call);
    }
    let mut patterns: Vec<_> = routes.selected.iter().map(|_| Patterns::default()).collect();
    for (&route, mut calls) in trips.route.iter().zip(groups) {
        record(&mut patterns[route], &mut calls)?;
    }
    Ok(patterns)
}

fn record(patterns: &mut Patterns, calls: &mut [Call]) -> Result<(), Error> {
    calls.sort_unstable_by_key(|c| (c.sequence, c.line));
    if let Some(pair) = calls.windows(2).find(|w| w[0].sequence == w[1].sequence) {
        return Err(Error::new("stop_times.txt", pair[1].line, format!("duplicate stop_sequence {}", pair[1].sequence)));
    }
    let mut path: Vec<_> = calls.iter().map(|c| c.station).collect();
    path.dedup();
    patterns.add(path);
    Ok(())
}
