use crate::{
    csv::Table,
    stops::{Stops, Target},
    Error, Files,
};
use std::collections::BTreeMap;

const FILE: &str = "translations.txt";

struct Choice {
    // Compare station role first, then how specifically the row matches.
    priority: (bool, bool),
    text: String,
    line: usize,
    conflict: Option<usize>,
}

impl Choice {
    fn consider(&mut self, priority: (bool, bool), text: &str, line: usize) {
        if priority > self.priority {
            *self = Self { priority, text: text.into(), line, conflict: None };
        } else if priority == self.priority && self.text != text && self.conflict.is_none() {
            self.conflict = Some(line);
        }
    }
}

pub(super) fn apply(files: &Files, stops: &mut Stops) -> Result<(), Error> {
    let mut table = Table::open(files, FILE)?;
    let table_name = table.column("table_name")?;
    let field_name = table.column("field_name")?;
    let language = table.column("language")?;
    let translation = table.column("translation")?;
    let mut names = None;
    let mut choices = BTreeMap::<(usize, String), Choice>::new();
    while table.next()? {
        if table.required(table_name)? != "stops" || table.required(field_name)? != "stop_name" {
            continue;
        }
        let language = table.required(language)?;
        let text = table.required(translation)?;
        let id = table.optional("record_id");
        let value = table.optional("field_value");
        let mut add = |target: Target| {
            let priority = (target.parent, !id.is_empty());
            choices
                .entry((target.station, language.into()))
                .and_modify(|choice| choice.consider(priority, text, table.line))
                .or_insert_with(|| Choice { priority, text: text.into(), line: table.line, conflict: None });
        };
        match (id, value) {
            ("", "") => return Err(table.error("missing record_id or field_value for stop_name")),
            ("", value) => {
                let names = names.get_or_insert_with(|| stops.translation_names());
                if let Some(targets) = names.get(value) {
                    for &target in targets {
                        add(target);
                    }
                }
            }
            (id, "") => {
                if let Some(target) = stops.translation_target(id) {
                    add(target);
                }
            }
            _ => return Err(table.error("stop_name cannot use both record_id and field_value")),
        }
    }

    // A later parent or ID can supersede conflicting fallbacks. Only report
    // ties at the winning priority, in physical record order.
    if let Some((line, first, language)) =
        choices.iter().filter_map(|((_, language), choice)| Some((choice.conflict?, choice.line, language))).min()
    {
        return Err(Error::new(FILE, line, format!("conflicting stop_name translation for {language} with line {first}")));
    }
    for ((i, language), choice) in choices {
        stops.stations[i].names.insert(language, choice.text);
    }
    Ok(())
}
