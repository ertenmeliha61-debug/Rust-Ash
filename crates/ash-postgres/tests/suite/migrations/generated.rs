//! Random definitions before and after a change.
//!
//! Whatever changes, running the migration has to lead to the tables of a new database, and undoing
//! it to the ones before. `ASH_POSTGRES_SEED` looks for other changes.

use super::*;
use ash::resource::{ActionType, ResourceDsl};
use ash::resource::{Attribute, DefaultAction, DefaultValue, DslSection, Identity, Relationship};
use ash::{Keyword, TypeRef};
use ash_postgres::Postgres;
use rand::rngs::StdRng;
use rand::seq::{IndexedRandom, SliceRandom};
use rand::{Rng, SeedableRng};

const REPO: &str = "mig_generated";
const ROUNDS: usize = 4;

/// A definition with a table and nothing else.
pub fn resource_dsl(name: &str, table: &str, repo: &str) -> ResourceDsl {
    let mut dsl = ResourceDsl::new(name);
    dsl.domain = Some(Shapes::domain().into());
    dsl.data_layer = Some(&Postgres);
    dsl.default_actions = vec![DefaultAction::new(ActionType::Read)];
    let options = kw! { table: table, repo: Value::atom(repo) };
    dsl.sections.insert(atom!("postgres"), DslSection { options, ..Default::default() });
    dsl
}

/// Types with a default, which is not always there.
fn types() -> Vec<(&'static str, bool, Value)> {
    let date = jiff::civil::date(2024, 2, 29);
    let at = date.at(1, 2, 3, 0);
    vec![
        ("string", false, "it's \"a\"".into()),
        ("ci_string", false, "Ab".into()),
        ("integer", false, 5.into()),
        ("decimal", false, ash::value::decimal::parse("1.50").unwrap().into()),
        ("float", false, 0.5.into()),
        ("boolean", false, true.into()),
        ("uuid", false, "6b2f5a0e-93c3-4a6f-8a52-000000000001".into()),
        ("date", false, date.into()),
        ("time", false, at.time().into()),
        ("utc_datetime", false, ash::UtcDateTime::from_civil(at).into()),
        ("utc_datetime_usec", false, ash::UtcDateTime::from_civil(at).into()),
        ("map", false, map! { ("a"): 1 }.into()),
        ("binary", false, Value::binary([1, 2])),
        ("string", true, list!["a", "b"]),
        ("map", true, list![]),
    ]
}
const COLUMNS: &[&str] = &["a", "b", "c", "D d", "select", "f\"g"];

#[derive(Clone, Debug, PartialEq)]
struct Table {
    name: &'static str,
    schema: Option<&'static str>,
    key: &'static str,
    has_integer_key: bool,
    /// A second column of the primary key. Then, an identity makes the first one unique.
    has_other_key: bool,
    columns: Vec<(&'static str, Column)>,
    /// The name, the keys, and the column that has to be there.
    identities: Vec<(&'static str, Vec<&'static str>, Option<&'static str>)>,
    /// The name, the other table, and what happens when its rows are deleted.
    references: Vec<(&'static str, &'static str, Option<&'static str>)>,
}
#[derive(Clone, Debug, PartialEq)]
struct Column {
    type_: usize,
    allow_nil: bool,
    has_default: bool,
    generated: bool,
}

struct Generator(StdRng);
impl Generator {
    fn chance(&mut self, percent: u32) -> bool {
        self.0.random_ratio(percent, 100)
    }
    fn pick<T: Clone>(&mut self, from: &[T]) -> T {
        from.choose(&mut self.0).unwrap().clone()
    }
    fn some<T: Clone>(&mut self, from: &[T], percent: u32) -> Vec<T> {
        let mut some: Vec<T> = from.iter().filter(|_| self.chance(percent)).cloned().collect();
        some.shuffle(&mut self.0);
        some
    }
    fn column(&mut self) -> Column {
        let type_ = self.0.random_range(0..types().len());
        let generated = types()[type_].0 == "integer" && self.chance(30);
        Column { type_, allow_nil: self.chance(60), has_default: self.chance(40), generated }
    }
    fn identities(
        &mut self,
        columns: &[(&'static str, Column)],
    ) -> Vec<(&'static str, Vec<&'static str>, Option<&'static str>)> {
        let names: Vec<&'static str> = columns.iter().map(|(name, _)| *name).collect();
        let mut identities = vec![];
        for name in self.some(&["one", "two", "three"], 60) {
            let mut keys = self.some(&names, 50);
            keys.truncate(3);
            if !keys.is_empty() {
                let condition = self.chance(40).then(|| self.pick(&names));
                identities.push((name, keys, condition));
            }
        }
        identities
    }
    fn table(&mut self, name: &'static str) -> Table {
        let names = self.some(COLUMNS, 50);
        let columns: Vec<_> = names.into_iter().map(|name| (name, self.column())).collect();
        Table {
            name,
            schema: self.chance(20).then_some("ash_migrations_generated"),
            key: self.pick(&["id", "id", "id", "key"]),
            has_integer_key: self.chance(40),
            has_other_key: self.chance(20),
            identities: self.identities(&columns),
            columns,
            references: vec![],
        }
    }
    fn references(&mut self, tables: &mut [Table]) {
        let names: Vec<&'static str> = tables.iter().map(|table| table.name).collect();
        for table in tables {
            table.references.retain(|(_, other, _)| names.contains(other));
            for name in self.some(&["first", "second"], 40) {
                table.references.retain(|(known, ..)| *known != name);
                let on_delete =
                    self.pick(&[None, Some("delete"), Some("nilify"), Some("restrict")]);
                table.references.push((name, self.pick(&names), on_delete));
            }
        }
    }
    fn tables(&mut self) -> Vec<Table> {
        let names = self.some(&["t", "u", "v w", "x\"y"], 60);
        let mut tables: Vec<Table> = names.into_iter().map(|name| self.table(name)).collect();
        self.references(&mut tables);
        tables
    }
    /// A few changes, such as a developer makes between two migrations.
    fn change(&mut self, before: &[Table]) -> Vec<Table> {
        let mut tables = before.to_vec();
        for _ in 0..self.0.random_range(1..=4) {
            let Some(index) = (0..tables.len()).collect::<Vec<_>>().choose(&mut self.0).copied()
            else {
                return self.tables();
            };
            let table = &mut tables[index];
            match self.0.random_range(0..10) {
                0 => _ = tables.remove(index),
                1 => {
                    let new = ["t", "u", "v w", "x\"y"].into_iter();
                    let new = new.filter(|name| tables.iter().all(|table| table.name != *name));
                    if let Some(name) = new.collect::<Vec<_>>().choose(&mut self.0) {
                        let table = self.table(name);
                        tables.push(table);
                    }
                }
                2 => table.key = if table.key == "id" { "key" } else { "id" },
                3 => table.has_integer_key = !table.has_integer_key,
                4 => table.has_other_key = !table.has_other_key,
                5 => {
                    table.schema = match table.schema {
                        Some(_) => None,
                        None => Some("ash_migrations_generated"),
                    }
                }
                6 => table.identities = self.identities(&table.columns.clone()),
                _ => {
                    let name = self.pick(COLUMNS);
                    match table.columns.iter().position(|(known, _)| *known == name) {
                        Some(position) if self.chance(50) => {
                            table.columns.remove(position);
                            table.identities.retain(|(_, keys, condition)| {
                                !keys.contains(&name) && *condition != Some(name)
                            });
                        }
                        Some(position) => table.columns[position].1 = self.column(),
                        None => table.columns.push((name, self.column())),
                    }
                }
            }
        }
        self.references(&mut tables);
        tables
    }
}

fn build(tables: &[Table]) -> Vec<Resource> {
    static COUNT: AtomicUsize = AtomicUsize::new(0);
    let round = COUNT.fetch_add(1, Ordering::Relaxed);
    let name_of = |table: &str| {
        let index = tables.iter().position(|other| other.name == table).unwrap();
        format!("migrations::generated::R{round}T{index}")
    };
    let build = |table: &Table| {
        let mut dsl = resource_dsl(&name_of(table.name), table.name, REPO);
        let key_type = |table: &Table| if table.has_integer_key { "integer" } else { "uuid" };
        let mut key = match table.has_integer_key {
            true => Attribute::integer_primary_key(table.key),
            false => Attribute::uuid_primary_key(table.key),
        };
        key.primary_key = true;
        dsl.push(key);
        if table.has_other_key {
            let mut other = Attribute::new("other key", "string");
            (other.primary_key, other.allow_nil) = (true, false);
            dsl.push(other);
            dsl.push(Identity::new("the_key", &[table.key]));
        }
        for (name, column) in &table.columns {
            let (type_, is_list, default) = types()[column.type_].clone();
            let type_ = TypeRef::from(type_);
            let type_ = if is_list { TypeRef::array(type_) } else { type_ };
            let mut attribute = Attribute::new(*name, type_);
            attribute.allow_nil = column.allow_nil;
            attribute.generated = column.generated;
            attribute.default = column.has_default.then_some(DefaultValue::Value(default));
            dsl.push(attribute);
        }
        for (name, keys, condition) in &table.identities {
            let mut identity = Identity::new(*name, keys);
            identity.where_ =
                condition.map(|column| Expr::call("is_nil", vec![Expr::field(column)]).not());
            dsl.push(identity);
        }
        let mut references = Keyword::new();
        for (name, other, on_delete) in &table.references {
            let destination = tables.iter().find(|table| table.name == *other).unwrap();
            let mut relationship = Relationship::belongs_to(*name, name_of(other).as_str());
            relationship.destination_attribute = Some(Atom::new(destination.key));
            relationship.attribute_type = key_type(destination).into();
            dsl.push(relationship);
            if let Some(on_delete) = on_delete {
                references.put(*name, Value::from(kw! { on_delete: Value::atom(*on_delete) }));
            }
        }
        let options = &mut dsl.sections.get_mut(&atom!("postgres")).unwrap().options;
        options.put("references", Value::from(references));
        if let Some(schema) = table.schema {
            options.put("schema", Value::from(schema));
        }
        dsl.build().unwrap_or_else(|error| panic!("{error}\n{table:#?}"))
    };
    // Without any resource, nobody would look at the database.
    let last = resource_dsl(&format!("migrations::generated::R{round}Last"), "last", REPO);
    let last = last.add(Attribute::uuid_primary_key("id")).build().unwrap();
    tables.iter().map(build).chain([last]).collect()
}

/// The arguments that an error suggests, as a shell reads them.
fn suggested(error: &str) -> Vec<(String, String)> {
    let options = error.lines().filter_map(|line| line.strip_prefix("  --")?.split_once(' '));
    let unquoted = |word: &str| match word.strip_prefix('\'').and_then(|w| w.strip_suffix('\'')) {
        Some(word) => word.replace(r"'\''", "'"),
        None => word.to_owned(),
    };
    options.map(|(name, word)| (name.to_owned(), unquoted(word))).collect()
}
/// Answers the questions of the generator until it has no more.
fn decide(generator: &mut Generator, codegen: Codegen, domain: &[Domain]) -> Codegen {
    let mut codegen = codegen;
    loop {
        let error = match codegen.generate(domain) {
            Ok(_) => return codegen,
            Err(error) => error.to_string(),
        };
        let options = suggested(&error);
        assert!(!options.is_empty(), "{error}");
        codegen = match generator.pick(&options) {
            _ if generator.chance(25) => codegen.no_renames(),
            (name, given) if name == "rename" => codegen.rename(given),
            (_, given) => codegen.rename_table(given),
        };
    }
}

#[test]
fn generated_changes_work_in_both_directions() {
    let Some(place) = Place::new(REPO) else { return };
    support::client()
        .batch_execute("DROP SCHEMA IF EXISTS ash_migrations_generated CASCADE")
        .unwrap();
    let schemas = [&*place.schema, "ash_migrations_generated"];
    let seed = std::env::var("ASH_POSTGRES_SEED").ok().and_then(|seed| seed.parse().ok());
    let mut generator = Generator(StdRng::seed_from_u64(seed.unwrap_or(20_261_230)));
    let mut changed = 0;
    for round in 0..ROUNDS {
        let before = generator.tables();
        let after = match generator.chance(30) {
            true => generator.tables(),
            false => generator.change(&before),
        };
        let (old, new) = (build(&before), build(&after));
        let context =
            |what: &str| format!("{what} in round {round}, from {before:#?} to {after:#?}");
        let migrate = |codegen: &Codegen, resources: &[Resource]| -> usize {
            let changes = codegen.generate(&[domain(resources)]).unwrap();
            changes.write().unwrap();
            let sql: String = changes.files().map(|(_, text)| text).collect();
            let ran = match std::fs::exists(place.directory.join(REPO)).unwrap() {
                true => place.migrator().run(),
                false => Ok(vec![]),
            };
            let ran = ran.unwrap_or_else(|error| panic!("{error}\n{}\n{sql}", context("up")));
            let again = place.codegen().generate(&[domain(resources)]).unwrap();
            assert!(again.is_empty(), "{}\n{sql}", context("not done"));
            ran.len()
        };
        let named = || place.codegen().name("change");
        migrate(&named(), &old);
        let first = place.catalog_of(&schemas);
        let codegen = decide(&mut generator, named(), &[domain(&new)]);
        let count = migrate(&codegen, &new);
        let second = place.catalog_of(&schemas);
        if count > 0 {
            changed += 1;
            let back = place.migrator().rollback(Rollback::Steps(1));
            back.unwrap_or_else(|error| panic!("{error}\n{}", context("down")));
            assert_same(&place.catalog_of(&schemas), &first, &context("after the way back"));
            place
                .migrator()
                .run()
                .unwrap_or_else(|error| panic!("{error}\n{}", context("up again")));
            assert_same(
                &place.catalog_of(&schemas),
                &second,
                &context("after the second way there"),
            );
        }
        for resources in [None, Some(&new)] {
            if place.directory.exists() && place.directory.join(REPO).exists() {
                let undone = place.migrator().tear_down(&place.database());
                undone.unwrap_or_else(|error| panic!("{error}\n{}", context("tear down")));
            }
            assert_eq!(place.catalog_of(&schemas), Vec::<String>::new());
            _ = std::fs::remove_dir_all(&place.directory);
            if let Some(resources) = resources {
                migrate(&named(), resources);
                assert_same(
                    &second,
                    &place.catalog_of(&schemas),
                    &context("compared with a new database"),
                );
                if place.directory.join(REPO).exists() {
                    place.migrator().tear_down(&place.database()).unwrap();
                    std::fs::remove_dir_all(&place.directory).unwrap();
                }
            }
        }
    }
    assert!(changed > ROUNDS / 2, "{changed}");
    support::client()
        .batch_execute("DROP SCHEMA IF EXISTS ash_migrations_generated CASCADE")
        .unwrap();
}

/// The same without a database: when the files are written, nothing is left to do.
#[test]
fn nothing_is_left_to_generate_after_a_change() {
    let directory = Path::new(env!("CARGO_TARGET_TMPDIR")).join("migrations/mig_complete");
    let mut generator = Generator(StdRng::seed_from_u64(20_261_231));
    let mut before = generator.tables();
    _ = std::fs::remove_dir_all(&directory);
    for round in 0..100 {
        let resources = build(&before);
        let domain = [domain(&resources)];
        let named = Codegen::new(&directory).name("change");
        let codegen = decide(&mut generator, named, &domain);
        let changes = codegen.generate(&domain).unwrap();
        changes.write().unwrap();
        let again = Codegen::new(&directory).generate(&domain).unwrap();
        assert!(again.is_empty(), "round {round}: {:?}", again.files().collect::<Vec<_>>());
        before = generator.change(&before);
    }
}
