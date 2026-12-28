//! A record borrows the input except where doubled quotes need unescaping.
//! Reuse the field vector and resolve column numbers once per table.

use crate::{Error, Files};
use std::{borrow::Cow, collections::BTreeMap};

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

        loop {
            let field = if self.input.starts_with('"') {
                self.quoted()?
            } else {
                let n = self.input.bytes().position(|b| matches!(b, b',' | b'\r' | b'\n' | b'"')).unwrap_or(self.input.len());
                let (field, rest) = self.input.split_at(n);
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
        Ok(true)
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
