//! A record borrows the input except where doubled quotes need unescaping.
//! Reuse the field vector and resolve column numbers once per table.

use crate::{Error, Files};
use std::{borrow::Cow, collections::BTreeMap};

fn plain_len(input: &str) -> usize {
    let bytes = input.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes.len() - i > 8 {
            // All delimiters are below ASCII '0'. Subtract '0' in each byte
            // and mask out non-ASCII bytes. Only the first hit matters since
            // a borrow can affect later bytes in little-endian order.
            let word = u64::from_le_bytes(bytes[i..i + 8].try_into().unwrap());
            let low = word.wrapping_sub(0x3030_3030_3030_3030) & !word & 0x8080_8080_8080_8080;
            // No hit advances by eight, leaving the next byte for the exact check.
            i += (low.trailing_zeros() / 8) as usize;
        }
        if matches!(bytes[i], b',' | b'\r' | b'\n' | b'"') {
            break;
        }
        i += 1;
    }
    i
}

#[derive(Clone, Copy)]
pub(crate) struct Column {
    name: &'static str,
    index: usize,
}

pub(crate) struct Table<'a> {
    file: &'static str,
    input: &'a str,
    columns: BTreeMap<String, usize>,
    fields: Vec<Cow<'a, str>>,
    pub line: usize,
    next_line: usize,
}

impl<'a> Table<'a> {
    pub fn open(files: &'a Files, file: &'static str) -> Result<Self, Error> {
        let input = files.get(file).ok_or_else(|| Error::new(file, 1, "missing file"))?;
        let mut table = Self {
            file,
            input: input.strip_prefix('\u{feff}').unwrap_or(input),
            columns: BTreeMap::new(),
            fields: Vec::new(),
            line: 1,
            next_line: 1,
        };
        if !table.next()? {
            return Err(table.error("missing header"));
        }
        for (index, field) in table.fields.iter().enumerate() {
            let name = field.trim();
            if name.is_empty() || table.columns.insert(name.into(), index).is_some() {
                return Err(table.error(format!("empty or duplicate column {name:?}")));
            }
        }
        Ok(table)
    }

    pub fn error(&self, message: impl Into<String>) -> Error {
        Error::new(self.file, self.line, message)
    }

    pub fn column(&self, name: &'static str) -> Result<Column, Error> {
        let index = *self.columns.get(name).ok_or_else(|| self.error(format!("missing column {name}")))?;
        Ok(Column { name, index })
    }

    pub fn required(&self, col: Column) -> Result<&str, Error> {
        let value = self.fields[col.index].trim();
        if value.is_empty() {
            return Err(self.error(format!("empty {}", col.name)));
        }
        Ok(value)
    }

    pub fn optional(&self, name: &str) -> &str {
        self.columns.get(name).map_or("", |&index| self.fields[index].trim())
    }

    pub fn next(&mut self) -> Result<bool, Error> {
        self.fields.clear();
        while self.input.starts_with(['\r', '\n']) {
            self.newline();
        }
        self.line = self.next_line;
        if self.input.is_empty() {
            return Ok(false);
        }

        // A retry must start at the same record, even after a quoted newline.
        let start = self.input;
        if let Err(error) = self.read_record() {
            self.input = start;
            self.next_line = self.line;
            return Err(error);
        }
        Ok(true)
    }

    fn read_record(&mut self) -> Result<(), Error> {
        loop {
            let field = if self.input.starts_with('"') {
                self.quoted()?
            } else {
                let (field, rest) = self.input.split_at(plain_len(self.input));
                self.input = rest;
                Cow::Borrowed(field)
            };
            self.fields.push(field);
            match self.input.as_bytes().first() {
                Some(b',') => self.input = &self.input[1..],
                Some(b'\r' | b'\n') => {
                    self.newline();
                    break;
                }
                None => break,
                _ => return Err(self.error("unexpected quote or text after closing quote")),
            }
        }
        if !self.columns.is_empty() && self.fields.len() != self.columns.len() {
            return Err(self.error(format!("expected {} fields, found {}", self.columns.len(), self.fields.len())));
        }
        Ok(())
    }

    fn newline(&mut self) {
        self.input = &self.input[if self.input.starts_with("\r\n") { 2 } else { 1 }..];
        self.next_line += 1;
    }

    fn quoted(&mut self) -> Result<Cow<'a, str>, Error> {
        let start = &self.input[1..];
        self.input = start;
        let mut escaped = false;
        loop {
            let n = self.input.find(['"', '\r', '\n']).ok_or_else(|| self.error("unterminated quoted field"))?;
            self.input = &self.input[n..];
            if self.input.starts_with("\"\"") {
                escaped = true;
                self.input = &self.input[2..];
            } else if self.input.starts_with('"') {
                let value = &start[..start.len() - self.input.len()];
                self.input = &self.input[1..];
                return Ok(if escaped { Cow::Owned(value.replace("\"\"", "\"")) } else { Cow::Borrowed(value) });
            } else {
                self.newline();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FILE: &str = "routes.txt";

    fn routes(rows: &str) -> Files {
        Files::from([(FILE.into(), format!("\u{feff}route_id,route_type\r\n{rows}"))])
    }

    fn open(files: &Files) -> Table<'_> {
        let table = Table::open(files, FILE).unwrap();
        assert_eq!((table.line, table.next_line), (1, 2));
        assert_eq!(table.fields, ["route_id", "route_type"]);
        table
    }

    fn assert_record(table: &mut Table<'_>, line: usize, fields: [&str; 2]) {
        assert!(table.next().unwrap());
        assert_eq!(table.line, line);
        assert_eq!(table.fields, fields);
    }

    #[test]
    fn plain_field_stops_at_the_first_csv_delimiter() {
        for n in 0..32 {
            for prefix in ["", "東京🚇", " -./+\t\0"] {
                let field = format!("{prefix}{}", "0".repeat(n));
                for tail in ["", ",", ",0,\nmore", "\r\nnext,0", "\n0,1", "\r0,1", "\"0,1\n"] {
                    let input = format!("{field}{tail}");
                    assert_eq!(plain_len(&input), field.len(), "{input:?}");
                }
            }
        }
    }

    #[test]
    fn only_doubled_quotes_need_owned_fields() {
        let files = routes("東-🚇,12345678\r,\"南\n北\"\n\"a\"\"b\",");
        let mut table = open(&files);
        assert_record(&mut table, 2, ["東-🚇", "12345678"]);
        assert!(table.fields.iter().all(|field| matches!(field, Cow::Borrowed(_))));
        assert_record(&mut table, 3, ["", "南\n北"]);
        assert!(table.fields.iter().all(|field| matches!(field, Cow::Borrowed(_))));
        assert_record(&mut table, 5, ["a\"b", ""]);
        assert!(matches!(table.fields[..], [Cow::Owned(_), Cow::Borrowed("")]));
    }

    #[test]
    fn mixed_newlines_preserve_record_starts_and_field_contents() {
        let files = routes(concat!(
            "\n",
            "\"東京,\"\"東\"\"\r南\n北\r\n西\",1\r",
            "\r\n",
            "\"Київ\n中央\",\r\n",
            "\"M\"\"2\"\"\",2\n",
            "R,",
        ));
        for _ in 0..2 {
            let mut table = open(&files);
            let kind = table.column("route_type").unwrap();
            assert_record(&mut table, 3, ["東京,\"東\"\r南\n北\r\n西", "1"]);
            assert_record(&mut table, 8, ["Київ\n中央", ""]);
            assert_eq!(table.required(kind), Err(Error::new(FILE, 8, "empty route_type")));
            assert_record(&mut table, 10, ["M\"2\"", "2"]);
            assert_record(&mut table, 11, ["R", ""]);
            assert!(!table.next().unwrap());
        }
    }

    #[test]
    fn retrying_a_malformed_record_reports_its_first_line() {
        for (bad, message) in [
            ("M\r\nR,2", "expected 2 fields, found 1"),
            ("\"南\r北\"\nR,2", "expected 2 fields, found 1"),
            ("\"南\r北\"tail", "unexpected quote or text after closing quote"),
            ("\"南\n\"\"北\r\n西", "unterminated quoted field"),
        ] {
            let files = routes(&format!("\r\"東\r\n西\",1\n\n{bad}"));
            for _ in 0..2 {
                let mut table = open(&files);
                assert_record(&mut table, 3, ["東\r\n西", "1"]);

                let expected = Error::new(FILE, 6, message);
                assert_eq!(table.next(), Err(expected.clone()));
                assert_eq!(table.next(), Err(expected));
            }
        }
    }
}
