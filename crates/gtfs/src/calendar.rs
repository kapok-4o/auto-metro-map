use crate::{csv::Table, Error, Files};
use std::{collections::HashMap, str::FromStr};

const WEEKDAYS: [&str; 7] = ["monday", "tuesday", "wednesday", "thursday", "friday", "saturday", "sunday"];

/// A Gregorian GTFS service day parsed from exactly eight digits (YYYYMMDD).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct ServiceDate {
    year: u32,
    month: usize,
    day: u32,
}

fn month_lengths(year: u32) -> [u32; 12] {
    let leap = year.is_multiple_of(4) && (!year.is_multiple_of(100) || year.is_multiple_of(400));
    [31, if leap { 29 } else { 28 }, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31]
}

impl FromStr for ServiceDate {
    type Err = &'static str;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        const INVALID: &str = "expected a valid date in YYYYMMDD format";
        if value.len() != 8 || !value.bytes().all(|b| b.is_ascii_digit()) {
            return Err(INVALID);
        }
        let date: u32 = value.parse().map_err(|_| INVALID)?;
        let year = date / 10000;
        let month = (date / 100 % 100) as usize;
        let day = date % 100;
        if year == 0 || !(1..=12).contains(&month) || !(1..=month_lengths(year)[month - 1]).contains(&day) {
            return Err(INVALID);
        }
        Ok(Self { year, month, day })
    }
}

impl ServiceDate {
    fn weekday(self) -> usize {
        // 0001-01-01 was a Monday. Count complete years, months and days since then.
        let years = self.year - 1;
        let days = 365 * years + years / 4 - years / 100 + years / 400;
        let months: u32 = month_lengths(self.year)[..self.month - 1].iter().sum();
        ((days + months + self.day - 1) % 7) as usize
    }
}

fn date_field(table: &Table<'_>, value: &str, name: &str) -> Result<ServiceDate, Error> {
    value.parse().map_err(|_| table.error(format!("invalid {name} {value}")))
}

#[derive(Default)]
struct Service {
    active: bool,
    exception_line: Option<usize>,
}

#[derive(Default)]
pub(super) struct Calendar {
    services: HashMap<String, Service>,
}

impl Calendar {
    pub fn read(files: &Files, date: ServiceDate) -> Result<Self, Error> {
        let mut calendar = Self::default();
        if files.contains_key("calendar.txt") {
            calendar.weekly(files, date)?;
        } else if !files.contains_key("calendar_dates.txt") {
            return Err(Error::new("calendar.txt", 1, "date selection requires calendar.txt or calendar_dates.txt"));
        }
        if files.contains_key("calendar_dates.txt") {
            calendar.exceptions(files, date)?;
        }
        Ok(calendar)
    }

    pub fn runs(&self, id: &str) -> bool {
        self.services.get(id).is_some_and(|service| service.active)
    }

    fn weekly(&mut self, files: &Files, date: ServiceDate) -> Result<(), Error> {
        let mut table = Table::open(files, "calendar.txt")?;
        let service = table.column("service_id")?;
        let start = table.column("start_date")?;
        let end = table.column("end_date")?;
        let days = WEEKDAYS.iter().map(|name| table.column(name)).collect::<Result<Vec<_>, _>>()?;
        let weekday = date.weekday();
        while table.next()? {
            let id = table.required(service)?;
            let start = date_field(&table, table.required(start)?, "start_date")?;
            let end = date_field(&table, table.required(end)?, "end_date")?;
            if start > end {
                return Err(table.error("end_date precedes start_date"));
            }
            let mut flags = [false; 7];
            for (i, &column) in days.iter().enumerate() {
                flags[i] = match table.required(column)? {
                    "0" => false,
                    "1" => true,
                    _ => return Err(table.error(format!("invalid {} flag", WEEKDAYS[i]))),
                };
            }
            let active = flags[weekday] && (start..=end).contains(&date);
            if self.services.insert(id.into(), Service { active, exception_line: None }).is_some() {
                return Err(table.error(format!("duplicate service_id {id}")));
            }
        }
        Ok(())
    }

    fn exceptions(&mut self, files: &Files, date: ServiceDate) -> Result<(), Error> {
        let mut table = Table::open(files, "calendar_dates.txt")?;
        let service = table.column("service_id")?;
        let day = table.column("date")?;
        let kind = table.column("exception_type")?;
        while table.next()? {
            let id = table.required(service)?;
            let value = table.required(day)?;
            let active = match table.required(kind)? {
                "1" => true,
                "2" => false,
                _ => return Err(table.error("invalid exception_type")),
            };
            if date_field(&table, value, "date")? != date {
                continue;
            }
            let entry = self.services.entry(id.into()).or_default();
            if let Some(first) = entry.exception_line {
                if active != entry.active {
                    return Err(
                        table.error(format!("conflicting exception_type for service_id {id} on {value} with line {first}"))
                    );
                }
            } else {
                entry.active = active;
                entry.exception_line = Some(table.line);
            }
        }
        Ok(())
    }
}
