//! The statements that make one set of tables out of another.
//!
//! The way back is the same with the two sets swapped, so everything has to work in both directions:
//!
//! 1. Foreign keys, tables, indexes and primary keys that are not needed any more go first. Foreign
//!    keys need the unique index that they refer to, so they also go when that is replaced.
//! 2. What stays gets its new name.
//! 3. Tables are created, and columns removed, added and changed.
//! 4. Primary keys and indexes are added, and foreign keys at the very end, when all tables exist.

use super::literal::quoted;
use super::snapshot::{
    Column, ForeignKey, Identity, PrimaryKey, ReferentialAction, Table, TableName, Tables,
};
use crate::types::quote;
use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;

/// What was renamed. Everything else that has another name is something else.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Renames {
    /// From and to.
    pub tables: Vec<(TableName, TableName)>,
    /// The new name of the table, and the names of its column before and after.
    pub columns: Vec<(TableName, String, String)>,
}
impl Renames {
    /// For the way back.
    pub fn inverse(&self) -> Renames {
        let before = |table: &TableName| {
            let renamed = self.tables.iter().find(|(_, to)| to == table);
            renamed.map_or(table, |(from, _)| from).clone()
        };
        let tables = self.tables.iter().map(|(from, to)| (to.clone(), from.clone())).collect();
        let columns = self.columns.iter();
        let columns = columns.map(|(table, from, to)| (before(table), to.clone(), from.clone()));
        Renames { tables, columns: columns.collect() }
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Plan {
    steps: Vec<Step>,
    /// What stays, although it may not be needed any more.
    remarks: Vec<String>,
    /// What to look at before the migration runs, because it loses or changes data.
    pub warnings: Vec<String>,
}
#[derive(Clone, Debug, PartialEq)]
struct Step {
    comments: Vec<String>,
    /// Without the semicolon.
    sql: String,
}
impl Plan {
    pub fn is_empty(&self) -> bool {
        self.steps.is_empty()
    }
    /// Adds a comment at the end.
    pub fn remark(&mut self, text: String) {
        self.remarks.push(text);
    }
    fn add(&mut self, sql: String) {
        self.explain(&[], sql);
    }
    fn explain(&mut self, comments: &[&str], sql: String) {
        let comments = comments.iter().map(|comment| (*comment).to_owned()).collect();
        self.steps.push(Step { comments, sql });
    }
    /// The content of a file.
    pub fn to_sql(&self) -> String {
        let mut out = String::new();
        for step in &self.steps {
            step.comments.iter().for_each(|text| comment(&mut out, text));
            _ = writeln!(out, "{};\n", step.sql);
        }
        self.remarks.iter().for_each(|text| comment(&mut out, text));
        format!("{}\n", out.trim_end())
    }
}
/// Names can contain anything, but a comment ends with its line.
pub(super) fn comment(out: &mut String, text: &str) {
    let text = text.replace(['\r', '\n'], " ");
    _ = writeln!(out, "-- {}", text.trim_end());
}

/// What becomes of an index or constraint.
#[derive(Clone, Debug, PartialEq)]
enum Fate {
    Stays,
    IsRenamed(String),
    IsDropped,
    /// Is dropped and made again.
    IsReplaced,
}
impl Fate {
    fn goes(&self) -> bool {
        matches!(self, Fate::IsDropped | Fate::IsReplaced)
    }
}
/// A table that exists before and after.
struct Changed<'a> {
    /// The name before.
    was: &'a TableName,
    name: &'a TableName,
    /// With the new names of tables and columns, but the old ones of indexes and constraints.
    old: Table,
    new: &'a Table,
    primary_key: Fate,
    /// One for each of the old ones.
    identities: Vec<Fate>,
    foreign_keys: Vec<Fate>,
}
impl Changed<'_> {
    fn has_new_type(&self, column: &str) -> bool {
        let types = [&self.old, self.new].map(|table| table.column(column).map(|c| &c.type_));
        matches!(types, [Some(old), Some(new)] if old != new)
    }
    /// Whether a foreign key that refers to a column loses its unique index.
    fn loses_index(&self, column: &str) -> bool {
        let is_key = |columns: &[String]| columns.len() == 1 && columns[0] == column;
        let primary_key = self.old.primary_key.as_ref().filter(|_| self.primary_key.goes());
        let identities = self.old.identities.iter().zip(&self.identities);
        primary_key.is_some_and(|key| is_key(&key.columns))
            || identities
                .into_iter()
                .any(|(identity, fate)| fate.goes() && is_key(&identity.columns))
    }
}

pub(crate) fn plan(old: &Tables, new: &Tables, renames: &Renames) -> Plan {
    let mut plan = Plan::default();
    let before: BTreeMap<&TableName, &TableName> =
        renames.tables.iter().map(|(from, to)| (to, from)).collect();
    let mut changed: BTreeMap<&TableName, Changed> = BTreeMap::new();
    for (name, table) in new {
        let was = before.get(name).copied().unwrap_or(name);
        let Some((was, old)) = old.get_key_value(was) else { continue };
        let old = with_new_names(name, old, renames);
        let primary_key = Fate::Stays;
        let (identities, foreign_keys) = (vec![], vec![]);
        let table = Changed { was, name, old, new: table, primary_key, identities, foreign_keys };
        changed.insert(name, table);
    }
    for table in changed.values_mut() {
        table.primary_key = fate_of_primary_key(table);
        table.identities = fates_of_identities(table);
    }
    let fates: Vec<Vec<Fate>> =
        changed.values().map(|table| fates_of_foreign_keys(table, &changed)).collect();
    for (table, fates) in changed.values_mut().zip(fates) {
        table.foreign_keys = fates;
    }
    let stays: BTreeSet<&TableName> = changed.values().map(|table| table.was).collect();
    let dropped: Vec<(&TableName, &Table)> =
        old.iter().filter(|(name, _)| !stays.contains(name)).collect();
    let created: Vec<(&TableName, &Table)> =
        new.iter().filter(|(name, _)| !changed.contains_key(name)).collect();

    create_surroundings(&mut plan, old, new);
    drop_foreign_keys(&mut plan, &changed, &dropped);
    for (name, _) in &dropped {
        let text = "Deletes the table with everything that is in it.";
        plan.explain(&[text], format!("DROP TABLE {}", name.sql()));
        plan.warnings.push(format!("deletes the table {name}"));
    }
    for table in changed.values() {
        let identities = table.old.identities.iter().zip(&table.identities);
        for (identity, _) in identities.filter(|(_, fate)| fate.goes()) {
            plan.add(format!("DROP INDEX {}", table.was.in_schema(&identity.index)));
        }
        if let Some(key) = table.old.primary_key.as_ref().filter(|_| table.primary_key.goes()) {
            let (table, name) = (table.was.sql(), quote(&key.name));
            plan.add(format!("ALTER TABLE {table} DROP CONSTRAINT {name}"));
        }
    }
    rename_relations(&mut plan, &changed);
    for table in changed.values() {
        rename_parts(&mut plan, table, renames);
    }
    for (name, table) in &created {
        create_table(&mut plan, name, table);
        for identity in &table.identities {
            plan.add(create_index(name, identity));
        }
    }
    for table in changed.values() {
        change_columns(&mut plan, table);
    }
    for table in changed.values() {
        add_indexes(&mut plan, table);
    }
    for (name, table) in &created {
        table.foreign_keys.iter().for_each(|key| plan.add(add_foreign_key(name, key)));
    }
    for table in changed.values() {
        add_foreign_keys(&mut plan, table);
    }
    plan
}

/// The new definitions with their columns in the order that the database has them in after the
/// migration.
pub(crate) fn as_migrated(old: &Tables, new: &Tables, renames: &Renames) -> Tables {
    let ordered = |(name, table): (&TableName, &Table)| {
        let mut renamed = renames.tables.iter();
        let was = renamed.find(|(_, to)| to == name).map_or(name, |(from, _)| from);
        let table = match old.get(was) {
            Some(old) => table.in_order_of(&with_new_names(name, old, renames)),
            None => table.clone(),
        };
        (name.clone(), table)
    };
    new.iter().map(ordered).collect()
}
/// The old definition of a table after everything in it was renamed, apart from indexes and
/// constraints.
fn with_new_names(name: &TableName, old: &Table, renames: &Renames) -> Table {
    let in_table = |table: &TableName, column: &str| {
        let mut renamed = renames.columns.iter();
        let renamed = renamed.find(|(renamed, from, _)| renamed == table && from == column);
        renamed.map_or(column, |(_, _, to)| to).to_owned()
    };
    let own = |column: &str| in_table(name, column);
    let all = |columns: &[String]| columns.iter().map(|column| own(column)).collect();
    let mut table = old.clone();
    table.columns.iter_mut().for_each(|column| column.name = own(&column.name));
    if let Some(key) = &mut table.primary_key {
        key.columns = all(&key.columns);
    }
    for identity in &mut table.identities {
        identity.columns = all(&identity.columns);
        identity.condition = identity.condition.as_ref().map(|sql| map_names(sql, own));
    }
    for key in &mut table.foreign_keys {
        key.column = own(&key.column);
        let before = key.references.table_name();
        let renamed = renames.tables.iter().find(|(from, _)| *from == before);
        let after = renamed.map_or(before, |(_, to)| to.clone());
        key.references.column = in_table(&after, &key.references.column);
        (key.references.schema, key.references.table) = (after.schema, after.table);
    }
    table
}
/// Replaces the names in double quotes in an expression, but not what looks like one in a text.
fn map_names(sql: &str, f: impl Fn(&str) -> String) -> String {
    let mut out = String::with_capacity(sql.len());
    let mut chars = sql.chars().peekable();
    let mut last = ' ';
    while let Some(char) = chars.next() {
        if char != '"' && char != '\'' {
            out.push(char);
            last = char;
            continue;
        }
        // Up to the end, where two quotes stand for one. Only texts after an `E` know backslashes.
        let has_escapes = char == '\'' && last == 'E';
        let mut content = String::new();
        while let Some(next) = chars.next() {
            if next == '\\' && has_escapes {
                content.push(next);
                content.extend(chars.next());
            } else if next != char {
                content.push(next);
            } else if chars.next_if_eq(&char).is_some() {
                content.push(char);
            } else {
                break;
            }
        }
        match char {
            '"' => out.push_str(&quote(&f(&content))),
            _ => _ = write!(out, "'{}'", content.replace('\'', "''")),
        }
        last = char;
    }
    out
}

fn fate_of_primary_key(table: &Changed<'_>) -> Fate {
    match (&table.old.primary_key, &table.new.primary_key) {
        (Some(old), Some(new)) if old.columns != new.columns => Fate::IsReplaced,
        (Some(old), Some(new)) if old.name != new.name => Fate::IsRenamed(new.name.clone()),
        (Some(_), None) => Fate::IsDropped,
        _ => Fate::Stays,
    }
}
fn fates_of_identities(table: &Changed<'_>) -> Vec<Fate> {
    // PostgreSQL adapts the columns of an index to a new type, but not always its condition.
    let is_affected = |identity: &Identity| {
        let condition = identity.condition.iter();
        let mut columns = table.new.columns.iter().filter(|c| table.has_new_type(&c.name));
        columns.any(|c| condition.clone().any(|text| text.contains(&quote(&c.name))))
    };
    let of_name = |name: &str| table.new.identities.iter().find(|identity| identity.index == name);
    let mut taken: BTreeSet<&str> = BTreeSet::new();
    let fate = |old: &Identity| {
        if let Some(new) = of_name(&old.index) {
            let stays = new == old && !is_affected(old);
            return if stays { Fate::Stays } else { Fate::IsReplaced };
        }
        let is_same = |new: &&Identity| {
            let is_new = table.old.identities.iter().all(|other| other.index != new.index);
            is_new
                && !taken.contains(new.index.as_str())
                && Identity { index: old.index.clone(), ..(*new).clone() } == *old
        };
        let same = table.new.identities.iter().find(is_same).filter(|_| !is_affected(old));
        let Some(new) = same else { return Fate::IsDropped };
        taken.insert(&new.index);
        Fate::IsRenamed(new.index.clone())
    };
    table.old.identities.iter().map(fate).collect()
}
fn fates_of_foreign_keys(
    table: &Changed<'_>,
    all: &BTreeMap<&TableName, Changed<'_>>,
) -> Vec<Fate> {
    let is_affected = |key: &ForeignKey| {
        let column = &key.references.column;
        let other = all.get(&key.references.table_name());
        table.has_new_type(&key.column)
            || other.is_some_and(|other| other.has_new_type(column) || other.loses_index(column))
    };
    let fate = |old: &ForeignKey| {
        // There is one for each column.
        let Some(new) = table.new.foreign_keys.iter().find(|new| new.column == old.column) else {
            return Fate::IsDropped;
        };
        let is_same = ForeignKey { name: old.name.clone(), ..new.clone() } == *old;
        if !is_same || is_affected(old) {
            return Fate::IsReplaced;
        }
        let constraints = table.old.foreign_keys.iter().map(|key| &key.name);
        let mut constraints = constraints.chain(table.old.primary_key.iter().map(|key| &key.name));
        match new.name == old.name {
            true => Fate::Stays,
            false if constraints.any(|name| *name == new.name) => Fate::IsReplaced,
            false => Fate::IsRenamed(new.name.clone()),
        }
    };
    table.old.foreign_keys.iter().map(fate).collect()
}

/// Schemas and extensions are created when something needs them, but stay, because others can use
/// them as well.
fn create_surroundings(plan: &mut Plan, old: &Tables, new: &Tables) {
    let schemas = |tables: &Tables| -> BTreeSet<String> {
        tables.keys().filter_map(|name| name.schema.clone()).collect()
    };
    let uses_citext = |tables: &Tables| {
        let mut columns = tables.values().flat_map(|table| &table.columns);
        columns.any(|column| ["citext", "citext[]"].contains(&column.type_.as_str()))
    };
    let (old_schemas, new_schemas) = (schemas(old), schemas(new));
    for schema in new_schemas.difference(&old_schemas) {
        plan.add(format!("CREATE SCHEMA IF NOT EXISTS {}", quote(schema)));
    }
    for schema in old_schemas.difference(&new_schemas) {
        plan.remarks.push(format!(
            "The schema {} stays, because there may be something else in it.",
            quote(schema)
        ));
    }
    match (uses_citext(old), uses_citext(new)) {
        (false, true) => plan.add("CREATE EXTENSION IF NOT EXISTS citext".to_owned()),
        (true, false) => plan
            .remarks
            .push("The extension citext stays, because something else may use it.".to_owned()),
        _ => {}
    }
}
fn drop_foreign_keys(
    plan: &mut Plan,
    changed: &BTreeMap<&TableName, Changed<'_>>,
    dropped: &[(&TableName, &Table)],
) {
    let drop = |name: &TableName, key: &ForeignKey| {
        format!("ALTER TABLE {} DROP CONSTRAINT {}", name.sql(), quote(&key.name))
    };
    for table in changed.values() {
        let keys = table.old.foreign_keys.iter().zip(&table.foreign_keys);
        for (key, _) in keys.filter(|(_, fate)| fate.goes()) {
            plan.add(drop(table.was, key));
        }
    }
    // The other ones go together with their table.
    let refers_to_dropped = |name: &TableName, key: &ForeignKey| {
        let other = key.references.table_name();
        other != *name && dropped.iter().any(|(dropped, _)| **dropped == other)
    };
    for (name, table) in dropped {
        for key in table.foreign_keys.iter().filter(|key| refers_to_dropped(name, key)) {
            plan.add(drop(name, key));
        }
    }
}

/// A table or index that stays, with its schema and name before and after. PostgreSQL has only one
/// of a name in a schema.
#[derive(Clone, Copy, PartialEq)]
struct Relation<'a> {
    is_table: bool,
    from: (Option<&'a str>, &'a str),
    to: (Option<&'a str>, &'a str),
}
impl<'a> Relation<'a> {
    fn of(table: &'a Changed<'_>) -> Vec<Self> {
        let schemas = (table.was.schema.as_deref(), table.name.schema.as_deref());
        let relation = |is_table, from: &'a str, to: &'a str| Relation {
            is_table,
            from: (schemas.0, from),
            to: (schemas.1, to),
        };
        let index = |(name, fate): (&'a String, &'a Fate)| match fate {
            Fate::Stays => Some(relation(false, name, name)),
            Fate::IsRenamed(to) => Some(relation(false, name, to)),
            Fate::IsDropped | Fate::IsReplaced => None,
        };
        let key = table.old.primary_key.iter().map(|key| (&key.name, &table.primary_key));
        let identities = table.old.identities.iter().map(|identity| &identity.index);
        let indexes = key.chain(identities.zip(&table.identities)).filter_map(index);
        [relation(true, &table.was.table, &table.name.table)].into_iter().chain(indexes).collect()
    }
    /// Whether another one has a name that this one needs, if only for a moment. The indexes of a
    /// table move with it, so they have their old names in the new schema at first.
    fn collides(&self, all: &[Relation<'_>]) -> bool {
        let in_between = (self.to.0, self.from.1);
        let mut others = all.iter().filter(|other| *other != self);
        self.from != self.to
            && others
                .any(|other| [self.to, in_between].contains(&other.from) || in_between == other.to)
    }
}
/// Gives tables and their indexes the new names. What is in the way of others gets a temporary one
/// first.
fn rename_relations(plan: &mut Plan, changed: &BTreeMap<&TableName, Changed<'_>>) {
    let tables: Vec<Vec<Relation>> = changed.values().map(Relation::of).collect();
    let all = tables.concat();
    let sql = |(schema, name): (Option<&str>, &str)| match schema {
        Some(schema) => format!("{}.{}", quote(schema), quote(name)),
        None => quote(name),
    };
    let rename = |relation: &Relation, from: (Option<&str>, &str), to: &str| {
        let kind = if relation.is_table { "TABLE" } else { "INDEX" };
        format!("ALTER {kind} {} RENAME TO {}", sql(from), quote(to))
    };
    let mut names = (1..).map(|number| format!("ash_renamed_{number}"));
    let mut current: Vec<Vec<String>> = vec![];
    for relations in &tables {
        let mut names_now = vec![];
        for relation in relations {
            let is_free =
                |name: &String| all.iter().all(|other| other.from.1 != name && other.to.1 != name);
            let temporary = relation.collides(&all).then(|| names.find(is_free)).flatten();
            if let Some(name) = &temporary {
                plan.add(rename(relation, relation.from, name));
            }
            names_now.push(temporary.unwrap_or_else(|| relation.from.1.to_owned()));
        }
        current.push(names_now);
    }
    for (relations, names) in tables.iter().zip(&current) {
        if let (Some(table), Some(name)) = (relations.first(), names.first())
            && table.from.0 != table.to.0
        {
            plan.add(set_schema(&sql((table.from.0, name)), table.to.0));
        }
    }
    for (relation, name) in tables.iter().flatten().zip(current.iter().flatten()) {
        if name != relation.to.1 {
            plan.add(rename(relation, (relation.to.0, name), relation.to.1));
        }
    }
}
fn set_schema(table: &str, schema: Option<&str>) -> String {
    let alter = format!("ALTER TABLE {table} SET SCHEMA");
    match schema {
        Some(schema) => format!("{alter} {}", quote(schema)),
        // The one that a new table would be created in.
        None => {
            let format = quoted(&format!("{} %I", alter.replace('%', "%%")));
            dollar_quoted(&format!("BEGIN EXECUTE format({format}, current_schema()); END"))
        }
    }
}
/// A `DO` block, with quotes that do not end inside of it.
fn dollar_quoted(body: &str) -> String {
    let mut tag = "$ash$".to_owned();
    while body.contains(&tag) {
        tag.insert(1, '_');
    }
    format!("DO {tag} {body} {tag}")
}
fn rename_parts(plan: &mut Plan, table: &Changed<'_>, renames: &Renames) {
    let name = table.name.sql();
    let columns = renames.columns.iter().filter(|(renamed, ..)| renamed == table.name);
    for (_, from, to) in columns {
        plan.add(format!("ALTER TABLE {name} RENAME COLUMN {} TO {}", quote(from), quote(to)));
    }
    for (key, fate) in table.old.foreign_keys.iter().zip(&table.foreign_keys) {
        if let Fate::IsRenamed(to) = fate {
            let (from, to) = (quote(&key.name), quote(to));
            plan.add(format!("ALTER TABLE {name} RENAME CONSTRAINT {from} TO {to}"));
        }
    }
}

fn definition(column: &Column) -> String {
    let mut out = format!("{} {}", quote(&column.name), column.type_);
    if column.generated {
        out.push_str(" GENERATED BY DEFAULT AS IDENTITY");
    }
    if let Some(default) = &column.default {
        _ = write!(out, " DEFAULT {default}");
    }
    if !column.nullable {
        out.push_str(" NOT NULL");
    }
    out
}
fn list(columns: &[String]) -> String {
    columns.iter().map(|column| quote(column)).collect::<Vec<_>>().join(", ")
}
fn constraint(key: &PrimaryKey) -> String {
    format!("CONSTRAINT {} PRIMARY KEY ({})", quote(&key.name), list(&key.columns))
}
fn create_table(plan: &mut Plan, name: &TableName, table: &Table) {
    let lines = table.columns.iter().map(definition);
    let lines: Vec<String> = lines.chain(table.primary_key.as_ref().map(constraint)).collect();
    plan.add(format!("CREATE TABLE {} (\n  {}\n)", name.sql(), lines.join(",\n  ")));
}
fn create_index(name: &TableName, identity: &Identity) -> String {
    let (index, columns) = (quote(&identity.index), list(&identity.columns));
    let mut out = format!("CREATE UNIQUE INDEX {index} ON {} ({columns})", name.sql());
    if !identity.nils_distinct {
        out.push_str(" NULLS NOT DISTINCT");
    }
    if let Some(condition) = &identity.condition {
        _ = write!(out, " WHERE {condition}");
    }
    out
}
fn add_foreign_key(name: &TableName, key: &ForeignKey) -> String {
    let mut out = format!(
        "ALTER TABLE {} ADD CONSTRAINT {} FOREIGN KEY ({}) REFERENCES {} ({})",
        name.sql(),
        quote(&key.name),
        quote(&key.column),
        key.references.table_name().sql(),
        quote(&key.references.column)
    );
    for (event, action) in [("DELETE", key.on_delete), ("UPDATE", key.on_update)] {
        if action != ReferentialAction::Nothing {
            _ = write!(out, " ON {event} {}", action.sql());
        }
    }
    out
}

fn change_columns(plan: &mut Plan, table: &Changed<'_>) {
    let name = table.name.sql();
    for old in table.old.columns.iter().filter(|old| table.new.column(&old.name).is_none()) {
        let text = "Deletes everything that is in the column.";
        plan.explain(&[text], format!("ALTER TABLE {name} DROP COLUMN {}", quote(&old.name)));
        plan.warnings.push(format!("deletes the column {}.{}", table.name, old.name));
    }
    for new in &table.new.columns {
        match table.old.column(&new.name) {
            Some(old) => change_column(plan, table, old, new),
            None => add_column(plan, &name, new),
        }
    }
}
fn add_column(plan: &mut Plan, table: &str, new: &Column) {
    let sql = format!("ALTER TABLE {table} ADD COLUMN {}", definition(new));
    if new.nullable || new.default.is_some() || new.generated {
        return plan.add(sql);
    }
    let fill = format!("  UPDATE {table} SET {} = ..;", quote(&new.name));
    let then = format!("  ALTER TABLE {table} ALTER COLUMN {} SET NOT NULL;", quote(&new.name));
    let comments = [
        "This fails when there are rows, because nothing says what they have in the new column.",
        "In that case, remove the NOT NULL here, and add:",
        &fill,
        &then,
    ];
    plan.explain(&comments, sql);
}
fn change_column(plan: &mut Plan, table: &Changed<'_>, old: &Column, new: &Column) {
    let name = table.name.sql();
    let column = quote(&new.name);
    let alter = format!("ALTER TABLE {name} ALTER COLUMN {column}");
    let has_new_type = old.type_ != new.type_;
    if old.generated && !new.generated {
        plan.add(format!("{alter} DROP IDENTITY"));
    }
    // PostgreSQL can not always convert the default together with the type.
    let is_replaced = old.default != new.default || has_new_type;
    if old.default.is_some() && is_replaced && (has_new_type || new.default.is_none()) {
        plan.add(format!("{alter} DROP DEFAULT"));
    }
    if has_new_type {
        let (from, to) = (&old.type_, &new.type_);
        let comments = [
            format!(
                "Converts all values from {from} to {to}, which locks the table meanwhile, and"
            ),
            "fails for values that can not be converted. Change what is behind USING if they need"
                .to_owned(),
            "something else.".to_owned(),
        ];
        let using = converted(&column, from, to);
        plan.explain(
            &comments.each_ref().map(String::as_str),
            format!("{alter} TYPE {to} USING {using}"),
        );
        plan.warnings.push(format!(
            "changes the type of the column {}.{} from {from} to {to}",
            table.name, new.name
        ));
    }
    if let Some(default) = new.default.as_ref().filter(|_| is_replaced) {
        plan.add(format!("{alter} SET DEFAULT {default}"));
    }
    if old.nullable && !new.nullable {
        let value = new.default.as_deref().unwrap_or("..");
        let fill = format!("  UPDATE {name} SET {column} = {value} WHERE {column} IS NULL;");
        let text = "This fails when there are rows without a value. In that case, add before it:";
        plan.explain(&[text, &fill], format!("{alter} SET NOT NULL"));
    } else if !old.nullable && new.nullable {
        plan.add(format!("{alter} DROP NOT NULL"));
    }
    if new.generated && !old.generated {
        plan.add(format!("{alter} ADD GENERATED BY DEFAULT AS IDENTITY"));
        let sequence = format!("pg_get_serial_sequence({}, {})", quoted(&name), quoted(&new.name));
        let text = "Counts on from the highest number that there is.";
        plan.explain(
            &[text],
            format!("SELECT setval({sequence}, greatest(max({column}), 0) + 1, false) FROM {name}"),
        );
    }
}
/// An expression that converts a column. Not all types have a cast between them, but all of them have
/// one from and to a text.
fn converted(column: &str, from: &str, to: &str) -> String {
    let kind = |type_: &str| match type_.trim_end_matches("(0)") {
        "bigint" | "numeric" | "double precision" => "number",
        "text" | "citext" => "text",
        "date" | "timestamp" => "date",
        "time" => "time",
        _ => "",
    };
    let (from_kind, to_kind) = (kind(from), kind(to));
    let has_cast = from_kind == to_kind && !from_kind.is_empty()
        || from_kind == "text"
        || to_kind == "text"
        || (from.starts_with("timestamp") && to_kind == "time");
    match has_cast {
        true => format!("{column}::{to}"),
        false => format!("{column}::text::{to}"),
    }
}

fn add_indexes(plan: &mut Plan, table: &Changed<'_>) {
    let had_none = table.old.primary_key.is_none();
    if let Some(key) = &table.new.primary_key
        && (had_none || table.primary_key == Fate::IsReplaced)
    {
        let text = "This fails when rows have the same key, or none.";
        plan.explain(&[text], format!("ALTER TABLE {} ADD {}", table.name.sql(), constraint(key)));
    }
    for identity in &table.new.identities {
        let mut fates = table.old.identities.iter().zip(&table.identities);
        let exists = fates.any(|(old, fate)| match fate {
            Fate::Stays => old.index == identity.index,
            Fate::IsRenamed(to) => *to == identity.index,
            Fate::IsDropped | Fate::IsReplaced => false,
        });
        if !exists {
            let text = "This fails when there are duplicates.";
            plan.explain(&[text], create_index(table.name, identity));
        }
    }
}
fn add_foreign_keys(plan: &mut Plan, table: &Changed<'_>) {
    for new in &table.new.foreign_keys {
        let mut fates = table.old.foreign_keys.iter().zip(&table.foreign_keys);
        if fates.any(|(old, fate)| old.column == new.column && !fate.goes()) {
            continue;
        }
        let text = "This fails when rows refer to something that does not exist.";
        plan.explain(&[text], add_foreign_key(table.name, new));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_names_are_renamed_in_conditions() {
        let renamed = |sql: &str| {
            map_names(sql, |name| if name == "a\"b" { "c\"d".to_owned() } else { name.to_owned() })
        };
        for (sql, expected) in [
            (r#"("a""b" <> 'x'::text)"#, r#"("c""d" <> 'x'::text)"#),
            (r#""a""b" = '"a""b"' AND "other""#, r#""c""d" = '"a""b"' AND "other""#),
            (r#"'it''s "a""b"' <> "a""b""#, r#"'it''s "a""b"' <> "c""d""#),
            (r#"E'\\''"a""b"' <> "a""b""#, r#"E'\\''"a""b"' <> "c""d""#),
        ] {
            assert_eq!(renamed(sql), expected);
        }
    }

    #[test]
    fn names_do_not_leave_their_place() {
        let mut out = String::new();
        comment(&mut out, "a\r\nDROP TABLE x;\n");
        assert_eq!(out, "-- a  DROP TABLE x;\n");
        assert_eq!(dollar_quoted("BEGIN END"), "DO $ash$ BEGIN END $ash$");
        assert_eq!(dollar_quoted("'$ash$ $_ash$'"), "DO $__ash$ '$ash$ $_ash$' $__ash$");
    }

    #[test]
    fn every_pair_of_types_has_a_conversion() {
        for (from, to, expected) in [
            ("bigint", "numeric", "c::numeric"),
            ("text", "citext", "c::citext"),
            ("text", "text[]", "c::text[]"),
            ("timestamp(0)", "timestamp", "c::timestamp"),
            ("timestamp", "time(0)", "c::time(0)"),
            ("time", "timestamp", "c::text::timestamp"),
            ("bigint", "uuid", "c::text::uuid"),
            ("text[]", "citext[]", "c::text::citext[]"),
        ] {
            assert_eq!(converted("c", from, to), expected);
        }
    }
}
