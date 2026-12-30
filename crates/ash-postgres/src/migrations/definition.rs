//! The tables that the resources need.
//!
//! They have to be the same ones that [`CreateTable`](crate::CreateTable) makes, apart from foreign
//! keys and defaults, which it does not know. The names of indexes and constraints are the ones that
//! [errors](crate::error) are recognized by.

use super::literal;
use super::snapshot::{
    Column, ForeignKey, Identity, PrimaryKey, Reference, ReferentialAction, Table, TableName,
    Tables,
};
use crate::error::unsupported;
use crate::expr::{Translator, can_join};
use crate::param::Param;
use crate::table::{
    identity_filter, identity_index, identity_keys, not_storable, object_name, primary_key_index,
    real_name, with_literals,
};
use crate::types::SqlType;
use crate::{Postgres, VerifyTable};
use ash::data_layer::{DataLayer, memory};
use ash::error::Result;
use ash::resource::verifiers::Verifier;
use ash::resource::{
    ActionType, Attribute, DefaultValue, MultitenancyStrategy, Relationship, RelationshipType,
};
use ash::types::{self, ConstraintKind, ConstraintSpec, StorageStability, StorageType};
use ash::{AshError, Atom, Domain, Expr, Keyword, Resource, Value};
use indexmap::{IndexMap, IndexSet};
use std::collections::{BTreeMap, BTreeSet};

/// The tables of one repo.
#[derive(Debug, Default)]
pub(crate) struct Definition {
    pub tables: Tables,
    /// The tables of resources with `migrate? false`.
    pub left_out: BTreeSet<TableName>,
    /// The columns with `generated? true` that nothing here generates.
    pub generated_elsewhere: BTreeSet<(TableName, String)>,
}

/// The option `migrate?` of the section `postgres`.
pub(crate) fn migrate_option() -> ConstraintSpec {
    let doc = "Whether migrations are generated for the table.";
    ConstraintSpec::new("migrate?", ConstraintKind::Bool, doc).default(true)
}
/// The option `references` of the section `postgres`.
pub(crate) fn references_option() -> ConstraintSpec {
    let option = ConstraintSpec::new;
    let one_of = |names: &[&str]| {
        ConstraintKind::OneOf(names.iter().map(|name| Value::atom(*name)).collect())
    };
    let on_delete = one_of(&["nothing", "restrict", "delete", "nilify"]);
    let on_update = one_of(&["nothing", "restrict", "update", "nilify"]);
    let reference = vec![
        option("on_delete", on_delete, "What happens when the related record is destroyed."),
        option("on_update", on_update, "What happens when the key of the related record changes."),
        option("ignore?", ConstraintKind::Bool, "Whether to leave the foreign key out."),
    ];
    let doc = "The foreign keys of `belongs_to` relationships, by their names, as in \
               `[author: [on_delete: :delete]]`.";
    option("references", ConstraintKind::EachKeys(reference), doc)
}
pub(crate) fn is_migrated(resource: Resource) -> bool {
    resource.section_option("postgres", "migrate?").and_then(Value::as_bool).unwrap_or(true)
}
fn reference_options(resource: Resource) -> Option<&'static Keyword> {
    resource.section_option("postgres", "references")?.as_keyword()
}
fn belongs_to(resource: Resource) -> impl Iterator<Item = &'static Relationship> {
    resource
        .relationships()
        .iter()
        .filter(|relationship| relationship.type_ == RelationshipType::BelongsTo)
}
pub(crate) struct VerifyReferences;
impl Verifier for VerifyReferences {
    fn name(&self) -> Atom {
        Atom::new("AshPostgres.Verifiers.ValidateReferences")
    }
    fn verify(&self, resource: Resource) -> Result<()> {
        let unknown = reference_options(resource)
            .into_iter()
            .flatten()
            .find(|(name, _)| belongs_to(resource).all(|relationship| relationship.name != *name));
        match unknown {
            Some((name, _)) => Err(resource.error(
                &["postgres", "references", name],
                format!("`{name}` is not a `belongs_to` relationship"),
            )),
            None => Ok(()),
        }
    }
}

/// The resources of all domains that this data layer stores.
pub(crate) fn resources(domains: &[Domain]) -> IndexSet<Resource> {
    let resources = domains.iter().flat_map(|domain| domain.resources()).copied();
    resources.filter(|resource| resource.data_layer().name() == Postgres.name()).collect()
}
/// The tables of every repo. Everything that is wrong is reported at once.
pub(crate) fn read(domains: &[Domain]) -> Result<IndexMap<Atom, Definition>> {
    let resources = resources(domains);
    let mut problems = vec![];
    let mut repos: IndexMap<Atom, Definition> = IndexMap::new();
    let mut parts: IndexMap<(Atom, TableName), Vec<Part>> = IndexMap::new();
    for resource in &resources {
        let repo = Postgres::repo(*resource);
        let definition = repos.entry(repo).or_default();
        let name = match table_name(*resource) {
            Ok(name) => name,
            Err(error) => {
                problems.push(error.to_string());
                continue;
            }
        };
        if !is_migrated(*resource) {
            definition.left_out.insert(name);
            continue;
        }
        match Part::new(*resource) {
            Ok(part) => parts.entry((repo, name)).or_default().push(part),
            Err(error) => problems.push(error.to_string()),
        }
    }
    for ((repo, name), parts) in &parts {
        let table = merge(name, parts, &mut problems);
        let definition = repos.entry(*repo).or_default();
        definition.left_out.remove(name);
        for column in parts.iter().flat_map(|part| &part.generated_elsewhere) {
            let is_empty = |known: &Column| known.name == *column && known.default.is_none();
            if table.columns.iter().any(|known| is_empty(known) && !known.generated) {
                definition.generated_elsewhere.insert((name.clone(), column.clone()));
            }
        }
        definition.tables.insert(name.clone(), table);
    }
    // Without all tables, they would report what is not wrong.
    if problems.is_empty() {
        for definition in repos.values() {
            check_names(definition, &mut problems);
            check_foreign_keys(definition, &mut problems);
        }
    }
    if problems.is_empty() {
        return Ok(repos);
    }
    let problems: Vec<String> = problems.iter().map(|problem| format!("  * {problem}")).collect();
    Err(AshError::framework(format!(
        "the tables of the resources can not be determined:\n\n{}",
        problems.join("\n")
    )))
}

fn table_name(resource: Resource) -> Result<TableName> {
    let table = real_name(&Postgres::table(resource)?).to_owned();
    let schema = Postgres::schema(resource).map(|schema| real_name(&schema).to_owned());
    Ok(TableName { schema, table })
}

/// What one resource says about its table.
struct Part {
    resource: Resource,
    /// Whether it adds rows, in which the columns that it does not know are empty.
    creates: bool,
    columns: Vec<Column>,
    primary_key: Option<PrimaryKey>,
    identities: Vec<Identity>,
    foreign_keys: Vec<PartialForeignKey>,
    generated_elsewhere: Vec<String>,
}
/// A foreign key, with only the actions that were given.
#[derive(Clone)]
struct PartialForeignKey {
    column: String,
    references: Reference,
    on_delete: Option<ReferentialAction>,
    on_update: Option<ReferentialAction>,
    is_ignored: bool,
}
impl Part {
    fn new(resource: Resource) -> Result<Self> {
        VerifyTable.verify(resource)?;
        VerifyReferences.verify(resource)?;
        if resource.multitenancy_strategy() == Some(MultitenancyStrategy::Context) {
            let reason = "Migrations do not support multitenancy with the strategy `:context`";
            return Err(resource.error(&["multitenancy"], reason));
        }
        let mut columns: Vec<Column> = vec![];
        for attribute in resource.attributes() {
            let column = column(resource, attribute)?;
            if columns.iter().any(|other| other.name == column.name) {
                let reason = format!("Another attribute has the column {} as well", column.name);
                return Err(resource.error(&["attributes", &attribute.name], reason));
            }
            columns.push(column);
        }
        let primary_key = match resource.primary_key() {
            [] => None,
            keys => primary_key_index(resource)
                .map(|name| PrimaryKey { name, columns: columns_of(resource, keys) }),
        };
        let identities = resource.identities().iter().map(|identity| {
            Ok(Identity {
                index: identity_index(resource, identity).unwrap_or_default(),
                columns: columns_of(resource, &identity_keys(resource, identity)),
                nils_distinct: identity.nils_distinct,
                condition: condition(resource, identity)?,
            })
        });
        let identities = identities.collect::<Result<_>>()?;
        let foreign_keys = belongs_to(resource).filter_map(|r| foreign_key(resource, r)).collect();
        let generated = resource.attributes().iter().filter(|attribute| attribute.generated);
        let generated_elsewhere = generated.map(column_of).collect();
        let creates = resource.actions().iter().any(|action| action.type_ == ActionType::Create);
        Ok(Part {
            resource,
            creates,
            columns,
            primary_key,
            identities,
            foreign_keys,
            generated_elsewhere,
        })
    }
}
fn column_of(attribute: &Attribute) -> String {
    real_name(&attribute.source).to_owned()
}
fn columns_of(resource: Resource, names: &[Atom]) -> Vec<String> {
    let attributes = names.iter().filter_map(|name| resource.attribute(*name));
    attributes.map(|attribute| column_of(attribute)).collect()
}
fn column(resource: Resource, attribute: &Attribute) -> Result<Column> {
    let type_ = SqlType::of(attribute).ok_or_else(|| not_storable(resource, attribute))?;
    // The same as in `CreateTable`.
    let precision = match types::storage_type(&attribute.type_, &attribute.constraints) {
        StorageType::UtcDatetime | StorageType::NaiveDatetime | StorageType::Time => "(0)",
        _ => "",
    };
    let generated = attribute.generated && type_ == SqlType::Int;
    Ok(Column {
        name: column_of(attribute),
        type_: format!("{}{precision}", type_.name()),
        // PostgreSQL makes columns that it counts `NOT NULL`.
        nullable: attribute.allow_nil && !attribute.primary_key && !generated,
        default: if generated { None } else { default(resource, attribute, &type_)? },
        generated,
    })
}
/// The default of a column. Ash fills in all defaults itself. The ones that the database can have as
/// well fill new columns of existing rows, and are for other programs, such as the last version of
/// the application while the next one is deployed.
fn default(resource: Resource, attribute: &Attribute, type_: &SqlType) -> Result<Option<String>> {
    let value = match &attribute.default {
        Some(DefaultValue::Lazy(function)) => {
            let sql = match (&*function.name, type_) {
                ("DateTime.utc_now", SqlType::Utc | SqlType::Naive) => "(now() AT TIME ZONE 'utc')",
                ("Ash.UUID.generate", SqlType::Uuid) => "gen_random_uuid()",
                _ => return Ok(None),
            };
            return Ok(Some(sql.to_owned()));
        }
        Some(DefaultValue::Value(value)) => value.clone(),
        None => return Ok(None),
    };
    // Something that is encrypted anew each time would never stay the same.
    let stability = types::storage_stability(&attribute.type_, &attribute.constraints);
    if value.is_nil() || stability != StorageStability::Stable {
        return Ok(None);
    }
    let invalid = |reason: String| {
        let path = ["attributes", &attribute.name, "default"];
        resource.error(&path, format!("The default can not be a default of the column: {reason}"))
    };
    // Defaults of embedded types are not cast while the definition is built.
    let value = match types::embedded(&attribute.type_) {
        true => types::cast_input(&attribute.type_, value, &attribute.constraints)
            .map_err(|error| invalid(AshError::from(error).to_string()))?,
        false => value,
    };
    let row = memory::dump_row(&IndexMap::from([(attribute.name, value)]), resource)?;
    let stored = row.get(&attribute.name).cloned().unwrap_or_default();
    if stored.is_nil() {
        return Ok(None);
    }
    let param = Param::new(&stored, type_).map_err(invalid)?;
    literal::of(&param).map(Some).map_err(invalid)
}
/// The condition of the index of an identity, as in `CreateTable`.
fn condition(resource: Resource, identity: &ash::resource::Identity) -> Result<Option<String>> {
    let Some(filter) = identity_filter(resource, identity)? else { return Ok(None) };
    let depends_on_time = |expr: &Expr| {
        let name = match expr {
            Expr::Call(call) => call.name,
            Expr::Function(function) => function.func.name(),
            _ => return false,
        };
        ["now", "today", "ago", "from_now"].contains(&name.as_str())
    };
    let given = [resource.base_filter(), identity.where_.as_ref()];
    if given.into_iter().flatten().any(|expr| expr.any(&mut |expr| depends_on_time(expr))) {
        return Err(resource.error(
            &["identities", &identity.name],
            "The condition of an index can not depend on the current time",
        ));
    }
    let mut params = vec![];
    let condition = Translator::for_index(resource, &mut params).filter(&filter);
    let condition = condition.map_err(|reason| unsupported(resource, &reason))?;
    let Some((condition, _)) = condition else { return Ok(None) };
    let literals = params.iter().map(literal::of).collect::<Result<Vec<_>, _>>();
    let literals = literals.map_err(|reason| unsupported(resource, &reason))?;
    Ok(Some(with_literals(&condition, &literals)))
}
/// The foreign key of a `belongs_to`, unless the other table is somewhere else.
fn foreign_key(resource: Resource, relationship: &Relationship) -> Option<PartialForeignKey> {
    let destination = relationship.try_destination()?;
    if !can_join(resource, destination) {
        return None;
    }
    let TableName { schema, table } = table_name(destination).ok()?;
    let referenced = destination.attribute(relationship.destination_attribute())?;
    let options = reference_options(resource)
        .and_then(|references| references.get(relationship.name))
        .and_then(Value::as_keyword);
    let option = |name: &str| options.and_then(|options| options.get(name));
    let action = |name: &str| {
        let action = option(name).and_then(Value::as_atom)?;
        Some(match action.as_str() {
            "restrict" => ReferentialAction::Restrict,
            "delete" | "update" => ReferentialAction::Cascade,
            "nilify" => ReferentialAction::SetNull,
            _ => ReferentialAction::Nothing,
        })
    };
    Some(PartialForeignKey {
        column: column_of(resource.attribute(relationship.source_attribute())?),
        references: Reference { schema, table, column: column_of(referenced) },
        on_delete: action("on_delete"),
        on_update: action("on_update"),
        is_ignored: option("ignore?").and_then(Value::as_bool).unwrap_or(false),
    })
}

/// The table that is right for all resources that share it.
fn merge(name: &TableName, parts: &[Part], problems: &mut Vec<String>) -> Table {
    let contradiction = |a: &Part, b: &Part, what: String| match a.resource == b.resource {
        true => format!("{:?} contradicts itself: {what}", a.resource),
        false => {
            format!("{:?} and {:?} share the table {name}, but {what}", a.resource, b.resource)
        }
    };
    let mut columns: Vec<Column> = vec![];
    for part in parts {
        for column in &part.columns {
            if columns.iter().any(|known| known.name == column.name) {
                continue;
            }
            let same: Vec<(&Part, Option<&Column>)> = parts
                .iter()
                .map(|part| (part, part.columns.iter().find(|other| other.name == column.name)))
                .collect();
            let all = || same.iter().filter_map(|(_, column)| *column);
            for (other_part, other) in &same {
                if let Some(other) = other
                    && other.type_ != column.type_
                {
                    problems.push(contradiction(
                        part,
                        other_part,
                        format!(
                            "the type of the column {} is {} in one and {} in the other",
                            column.name, column.type_, other.type_
                        ),
                    ));
                }
            }
            let generated = all().any(|column| column.generated);
            // The defaults of a record depend on its resource when they differ.
            let default = column.default.clone().filter(|default| {
                !generated && all().all(|other| other.default.as_ref() == Some(default))
            });
            let is_left_empty = same.iter().any(|(part, column)| part.creates && column.is_none());
            let nullable = all().any(|column| column.nullable)
                || (is_left_empty && default.is_none() && !generated);
            columns.push(Column {
                nullable: nullable && !generated,
                default,
                generated,
                ..column.clone()
            });
        }
    }

    let mut primary_key: Option<(&Part, &PrimaryKey)> = None;
    let mut identities: BTreeMap<String, (&Part, &Identity)> = BTreeMap::new();
    let mut foreign_keys: BTreeMap<&str, (&Part, PartialForeignKey)> = BTreeMap::new();
    let mut ignored: BTreeMap<&str, &Part> = BTreeMap::new();
    for part in parts {
        match (primary_key, &part.primary_key) {
            (Some((other, known)), Some(own)) if known.columns != own.columns => {
                let what = "their primary keys differ".to_owned();
                problems.push(contradiction(other, part, what));
            }
            (None, Some(own)) => primary_key = Some((part, own)),
            _ => {}
        }
        for identity in &part.identities {
            let (other, known) =
                identities.entry(identity.index.clone()).or_insert((part, identity));
            if *known != identity {
                let what = format!(
                    "there are two different identities with the index {}. Give one of them another \
                     name with the option `identity_index_names`",
                    identity.index
                );
                problems.push(contradiction(other, part, what));
            }
        }
        for key in &part.foreign_keys {
            if key.is_ignored {
                ignored.insert(&key.column, part);
                continue;
            }
            let Some((other, known)) = foreign_keys.get_mut(key.column.as_str()) else {
                foreign_keys.insert(&key.column, (part, key.clone()));
                continue;
            };
            let agrees = known.references == key.references
                && agree(&mut known.on_delete, key.on_delete)
                && agree(&mut known.on_update, key.on_update);
            if !agrees {
                let what =
                    format!("there are two different foreign keys of the column {}", key.column);
                problems.push(contradiction(other, part, what));
            }
        }
    }
    for (column, part) in ignored {
        if let Some((other, _)) = foreign_keys.get(column) {
            let what = format!("the foreign key of the column {column} is not ignored everywhere");
            problems.push(contradiction(other, part, what));
        }
    }
    let foreign_key = |(_, key): (&Part, PartialForeignKey)| ForeignKey {
        name: object_name(&name.table, &key.column, "fkey"),
        column: key.column,
        references: key.references,
        on_delete: key.on_delete.unwrap_or_default(),
        on_update: key.on_update.unwrap_or_default(),
    };
    let mut foreign_keys: Vec<ForeignKey> = foreign_keys.into_values().map(foreign_key).collect();
    foreign_keys.sort_by(|a, b| a.name.cmp(&b.name));
    for key in &foreign_keys {
        let sets_null = [key.on_delete, key.on_update].contains(&ReferentialAction::SetNull);
        if sets_null && columns.iter().any(|column| column.name == key.column && !column.nullable) {
            problems.push(format!(
                "the foreign key of the column {} of {name} can not use `:nilify`, because the \
                 column can not be empty",
                key.column
            ));
        }
    }
    Table {
        columns,
        primary_key: primary_key.map(|(_, key)| key.clone()),
        identities: identities.into_values().map(|(_, identity)| identity.clone()).collect(),
        foreign_keys,
    }
}

/// Combines what was given in two places, or tells that it differs.
fn agree<T: Copy + PartialEq>(known: &mut Option<T>, other: Option<T>) -> bool {
    let is_same = known.is_none_or(|known| other.is_none_or(|other| known == other));
    *known = known.or(other);
    is_same
}

/// Tables and indexes of a schema share their names, and so do the constraints of a table.
fn check_names(definition: &Definition, problems: &mut Vec<String>) {
    let mut used: BTreeMap<(Option<&str>, &str), String> = BTreeMap::new();
    for (name, table) in &definition.tables {
        let indexes = table.identities.iter().map(|identity| &identity.index);
        let indexes = indexes.chain(table.primary_key.iter().map(|key| &key.name));
        let own = indexes.map(|index| (index, format!("an index of {name}")));
        for (own, what) in [(&name.table, format!("the table {name}"))].into_iter().chain(own) {
            if let Some(other) = used.insert((name.schema.as_deref(), own), what.clone()) {
                problems.push(format!(
                    "{other} and {what} have the same name, {own}. Names are cut off after 63 bytes. \
                     The option `identity_index_names` changes those of identities"
                ));
            }
        }
        let mut constraints: BTreeSet<&str> =
            table.primary_key.iter().map(|key| key.name.as_str()).collect();
        for key in &table.foreign_keys {
            if !constraints.insert(&key.name) {
                problems.push(format!(
                    "two constraints of {name} have the same name, {}, because it is cut off after \
                     63 bytes. Leave one out with `references [relationship: [ignore?: true]]`, and \
                     write it yourself",
                    key.name
                ));
            }
        }
    }
}
/// What PostgreSQL would refuse when the migration runs.
fn check_foreign_keys(definition: &Definition, problems: &mut Vec<String>) {
    const ADVICE: &str = "or leave the foreign key out with \
                          `references [relationship: [ignore?: true]]`";
    let base_type = |type_: &str| type_.trim_end_matches("(0)").to_owned();
    for (name, table) in &definition.tables {
        for key in &table.foreign_keys {
            let (referenced, column) = (key.references.table_name(), &key.references.column);
            let what = format!("{name}.{} refers to {referenced}.{column}", key.column);
            let Some(other) = definition.tables.get(&referenced) else {
                if !definition.left_out.contains(&referenced) {
                    problems.push(format!(
                        "{what}, but the resource of this table is in none of the domains. Add it \
                         to one, {ADVICE}"
                    ));
                }
                continue;
            };
            let is_key = |columns: &[String]| columns == std::slice::from_ref(column);
            let is_unique = other.primary_key.as_ref().is_some_and(|key| is_key(&key.columns))
                || other.identities.iter().any(|i| i.condition.is_none() && is_key(&i.columns));
            if !is_unique {
                problems.push(format!(
                    "{what}, which is neither the whole primary key nor an identity of its own \
                     without conditions, so a foreign key can not use it. Add an identity, {ADVICE}"
                ));
            }
            let types = [table.column(&key.column), other.column(column)];
            if let [Some(own), Some(other)] = types.map(|c| c.map(|c| base_type(&c.type_)))
                && own != other
            {
                problems.push(format!(
                    "{what}, but one is a {own} and the other a {other}. Change one of them, {ADVICE}"
                ));
            }
        }
    }
}
