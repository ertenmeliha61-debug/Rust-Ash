//! Finding out what was renamed.
//!
//! A table or column that is gone and one that is new may be the same one with another name. The
//! definitions do not tell, and a wrong guess loses data, so somebody has to say it.

use super::plan::Renames;
use super::snapshot::{Table, TableName, Tables};
use ash::AshError;
use ash::error::Result;
use std::collections::BTreeSet;
use std::fmt::Display;

/// What the options of the command line say.
#[derive(Clone, Debug, Default)]
pub(crate) struct Decisions {
    /// `{table}.{column}:{new column}`
    pub columns: Vec<String>,
    /// `{table}:{new table}`
    pub tables: Vec<String>,
    /// Everything that was not mentioned is not a rename.
    pub no_others: bool,
}

/// What is gone and what is new in one place, which can be the same.
struct Candidates<T> {
    /// What comes before the names in the option.
    place: String,
    gone: Vec<T>,
    new: Vec<T>,
}
impl<T: Clone + Display> Candidates<T> {
    /// Takes out the pairs that the options are about.
    fn take(&mut self, given: &[String], used: &mut BTreeSet<String>) -> Vec<(T, T)> {
        let find = |candidates: &Self, given: &String| {
            (0..candidates.gone.len())
                .flat_map(|gone| (0..candidates.new.len()).map(move |new| (gone, new)))
                .find(|(gone, new)| *given == candidates.option(*gone, *new))
        };
        let mut taken = vec![];
        for given in given {
            if let Some((gone, new)) = find(self, given) {
                taken.push((self.gone.remove(gone), self.new.remove(new)));
                used.insert(given.clone());
            }
        }
        taken
    }
    fn option(&self, gone: usize, new: usize) -> String {
        format!("{}{}:{}", self.place, self.gone[gone], self.new[new])
    }
    fn is_unclear(&self) -> bool {
        !self.gone.is_empty() && !self.new.is_empty()
    }
    /// All options that would decide something.
    fn options(&self, name: &str, out: &mut Vec<String>) {
        for gone in 0..self.gone.len() {
            for new in 0..self.new.len() {
                out.push(format!("  --{name} {}", shell_word(&self.option(gone, new))));
            }
        }
    }
}
/// An argument as it has to be written in a shell.
fn shell_word(text: &str) -> String {
    let is_plain = |char: char| char.is_ascii_alphanumeric() || "._-:".contains(char);
    match text.chars().all(is_plain) {
        true => text.to_owned(),
        false => format!("'{}'", text.replace('\'', r"'\''")),
    }
}

/// Finds out what was renamed, for one repo after the other.
pub(crate) struct Resolver<'a> {
    decisions: &'a Decisions,
    used: BTreeSet<String>,
    /// The options that could have been given.
    possible: Vec<String>,
    /// The ones of which some are necessary.
    undecided: Vec<String>,
}
impl<'a> Resolver<'a> {
    pub fn new(decisions: &'a Decisions) -> Self {
        Resolver { decisions, used: BTreeSet::new(), possible: vec![], undecided: vec![] }
    }
    fn note<T: Clone + Display>(&mut self, name: &str, candidates: &Candidates<T>) {
        candidates.options(name, &mut self.possible);
        if candidates.is_unclear() && !self.decisions.no_others {
            candidates.options(name, &mut self.undecided);
        }
    }
    /// Only counts when [`Resolver::finish`] has nothing to say.
    pub fn resolve(&mut self, old: &Tables, new: &Tables) -> Renames {
        let without = |tables: &Tables, others: &Tables| -> Vec<TableName> {
            tables.keys().filter(|name| !others.contains_key(name)).cloned().collect()
        };
        let mut names =
            Candidates { place: String::new(), gone: without(old, new), new: without(new, old) };
        let tables = names.take(&self.decisions.tables, &mut self.used);
        self.note("rename-table", &names);
        let mut renames = Renames { tables, columns: vec![] };

        for (name, table) in new {
            let mut renamed = renames.tables.iter();
            let was = renamed.find(|(_, to)| to == name).map_or(name, |(from, _)| from);
            let Some(before) = old.get(was) else { continue };
            let without = |table: &Table, other: &Table| {
                let columns = table.columns.iter().map(|column| column.name.clone());
                columns.filter(|name| other.column(name).is_none()).collect()
            };
            let mut names = Candidates {
                place: format!("{name}."),
                gone: without(before, table),
                new: without(table, before),
            };
            let taken = names.take(&self.decisions.columns, &mut self.used).into_iter();
            renames.columns.extend(taken.map(|(from, to)| (name.clone(), from, to)));
            self.note("rename", &names);
        }
        renames
    }
    /// Fails when an option made no sense, or one is missing.
    pub fn finish(self) -> Result<()> {
        let Decisions { columns, tables, .. } = self.decisions;
        let given = tables.iter().map(|given| ("rename-table", given));
        let given = given.chain(columns.iter().map(|given| ("rename", given)));
        let unknown = given.filter(|(_, given)| !self.used.contains(*given));
        let unknown: Vec<String> =
            unknown.map(|(name, given)| format!("`--{name} {given}`")).collect();
        if !unknown.is_empty() {
            let possible = match self.possible.is_empty() {
                true => "There is nothing that could have been renamed.".to_owned(),
                false => format!("What could have been renamed:\n\n{}", self.possible.join("\n")),
            };
            return Err(AshError::framework(format!(
                "{} does not match a name that is gone and one that is new. {possible}",
                unknown.join(", ")
            )));
        }
        if !self.undecided.is_empty() {
            return Err(AshError::framework(format!(
                "some names are gone, and others are new. Only you know whether they were renamed. \
                 Say it with these options, as far as they are true:\n\n{}\n\n`--no-renames` says \
                 that nothing else was renamed, so that what is gone is deleted with its data.",
                self.undecided.join("\n")
            )));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::super::snapshot::Column;
    use super::*;

    fn tables(tables: &[(&str, &[&str])]) -> Tables {
        let column = |name: &&str| Column {
            name: (*name).to_owned(),
            type_: "text".into(),
            nullable: true,
            default: None,
            generated: false,
        };
        let table = |(name, columns): &(&str, &[&str])| {
            let columns = columns.iter().map(column).collect();
            let table =
                Table { columns, primary_key: None, identities: vec![], foreign_keys: vec![] };
            (TableName { schema: None, table: (*name).to_owned() }, table)
        };
        tables.iter().map(table).collect()
    }
    fn resolve(old: &Tables, new: &Tables, decisions: &Decisions) -> Result<Renames> {
        let mut resolver = Resolver::new(decisions);
        let renames = resolver.resolve(old, new);
        resolver.finish().map(|()| renames)
    }
    fn decide(columns: &[&str], tables: &[&str], no_others: bool) -> Decisions {
        let owned = |names: &[&str]| names.iter().map(|name| (*name).to_owned()).collect();
        Decisions { columns: owned(columns), tables: owned(tables), no_others }
    }
    #[track_caller]
    fn fails(result: Result<Renames>, texts: &[&str]) {
        let error = result.unwrap_err().to_string();
        assert!(texts.iter().all(|text| error.contains(text)), "{error}");
    }

    #[test]
    fn what_is_only_gone_or_only_new_is_clear() {
        let (small, large) =
            (tables(&[("a", &["x"])]), tables(&[("a", &["x", "y"]), ("b", &["z"])]));
        assert_eq!(resolve(&small, &large, &Decisions::default()).unwrap(), Renames::default());
        assert_eq!(resolve(&large, &small, &Decisions::default()).unwrap(), Renames::default());
    }

    #[test]
    fn columns_have_to_be_decided() {
        let old = tables(&[("a", &["id", "x", "y"])]);
        let new = tables(&[("a", &["id", "u", "it's"])]);
        let undecided = resolve(&old, &new, &Decisions::default());
        fails(undecided, &["--rename a.x:u\n", "--rename a.y:u", r"--rename 'a.x:it'\''s'"]);
        // What is left is still unclear.
        fails(resolve(&old, &new, &decide(&["a.x:u"], &[], false)), &[r"--rename 'a.y:it'\''s'"]);
        let renamed = resolve(&old, &new, &decide(&["a.x:u"], &[], true)).unwrap();
        let name = TableName { schema: None, table: "a".into() };
        assert_eq!(renamed.columns, [(name.clone(), "x".into(), "u".into())]);
        assert_eq!(renamed.inverse().columns, [(name, "u".into(), "x".into())]);
        assert_eq!(resolve(&old, &new, &decide(&[], &[], true)).unwrap(), Renames::default());
        for wrong in ["a.x:nope", "a.id:u", "b.x:u"] {
            fails(resolve(&old, &new, &decide(&[wrong], &[], true)), &["does not match", "a.y:u"]);
        }
        // Two columns can not become the same one.
        fails(resolve(&old, &new, &decide(&["a.x:u", "a.y:u"], &[], true)), &["--rename a.y:u"]);
    }

    #[test]
    fn tables_have_to_be_decided() {
        let (old, new) = (tables(&[("a", &["x"])]), tables(&[("b", &["y"])]));
        fails(resolve(&old, &new, &Decisions::default()), &["--rename-table a:b", "--no-renames"]);
        // Then, its columns are unclear.
        fails(resolve(&old, &new, &decide(&[], &["a:b"], false)), &["--rename b.x:y"]);
        let renames = resolve(&old, &new, &decide(&["b.x:y"], &["a:b"], false)).unwrap();
        let inverse = renames.inverse();
        assert_eq!((renames.tables.len(), &inverse.columns[0].0.table), (1, &"a".to_owned()));
        assert_eq!(inverse.inverse(), renames);
        assert_eq!(resolve(&old, &new, &decide(&[], &[], true)).unwrap(), Renames::default());
    }
}
