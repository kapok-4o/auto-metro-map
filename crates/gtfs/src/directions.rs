use crate::{Line, Mode, Route};
use std::{
    collections::HashMap,
    mem::{discriminant, Discriminant},
};

#[derive(PartialEq, Eq, Hash)]
struct Service<'a> {
    agency: &'a str,
    mode: Discriminant<Mode>,
    color: &'a str,
    paths: Vec<&'a [usize]>,
}

pub(super) struct Group<'a> {
    pub agency: &'a str,
    pub paths: &'a [Vec<usize>],
    first: &'a Line,
    others: Vec<&'a Line>,
}

impl Group<'_> {
    pub fn line(&self) -> Line {
        let mut line = self.first.clone();
        if !self.others.is_empty() {
            line.short = common(&line.short, self.others.iter().map(|l| l.short.as_str()));
            line.name = common(&line.name, self.others.iter().map(|l| l.name.as_str()));
        }
        line
    }
}

pub(super) fn groups<'a>(routes: &'a [Route], paths: &'a [Vec<Vec<usize>>]) -> Vec<Group<'a>> {
    let mut groups: Vec<Group<'a>> = Vec::new();
    let mut index = HashMap::new();
    for (route, paths) in routes.iter().zip(paths) {
        if paths.is_empty() {
            continue;
        }
        if !route.line.color.is_empty() {
            // The path stage already normalises direction and loop rotation.
            // Frequency can still rank identical branches in a different order.
            let mut sorted: Vec<_> = paths.iter().map(Vec::as_slice).collect();
            sorted.sort_unstable();
            let key =
                Service { agency: &route.agency, mode: discriminant(&route.line.mode), color: &route.line.color, paths: sorted };
            let group = *index.entry(key).or_insert(groups.len());
            if let Some(existing) = groups.get_mut(group) {
                existing.others.push(&route.line);
                continue;
            }
        }
        groups.push(Group { agency: &route.agency, paths, first: &route.line, others: Vec::new() });
    }
    groups
}

fn common<'a>(first: &str, names: impl Iterator<Item = &'a str>) -> String {
    let mut prefix = stem(first);
    for name in names {
        let other = stem(name);
        let length = prefix.chars().zip(other.chars()).take_while(|(a, b)| a == b).map(|(a, _)| a.len_utf8()).sum::<usize>();
        // Opposite destinations may share only the first few letters. Keep
        // whole words in that case, without requiring spaces in all scripts.
        let splits_word = prefix.as_bytes().get(length).is_some_and(u8::is_ascii_alphabetic)
            && other.as_bytes().get(length).is_some_and(u8::is_ascii_alphabetic);
        prefix = &prefix[..length];
        if splits_word && prefix.as_bytes().last().is_some_and(u8::is_ascii_alphabetic) {
            prefix = prefix.rsplit_once(separator).map_or("", |(base, _)| base);
        }
    }
    let prefix = prefix.trim_end_matches(separator);
    if prefix.is_empty() {
        first.into()
    } else {
        prefix.into()
    }
}

fn separator(c: char) -> bool {
    c.is_whitespace() || "-_–—/:|([（".contains(c)
}

// Strip complete direction tokens before comparing NE and NW, for example.
// Letters inside a name such as Queens are never treated as suffixes.
fn stem(name: &str) -> &str {
    let bare = name.trim_end_matches([')', ']', '）']);
    let Some((base, suffix)) = bare.rsplit_once(separator) else { return name };
    let suffix = suffix.to_ascii_lowercase();
    match suffix.strip_suffix("bound").unwrap_or(&suffix) {
        "n" | "s" | "e" | "w" | "ne" | "nw" | "se" | "sw" | "nb" | "sb" | "eb" | "wb" | "north" | "south" | "east" | "west"
        | "northeast" | "northwest" | "southeast" | "southwest" | "in" | "out" | "cw" | "ccw" => base.trim_end_matches(separator),
        _ => name,
    }
}
