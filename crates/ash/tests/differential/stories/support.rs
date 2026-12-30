//! What the worlds are made of. The counterpart of `tools/differential/stories/support.exs`.

use ash::error::TypeError;
use ash::load::LoadedOpts;
use ash::prelude::*;
use ash::resource::MultitenancyStrategy;
use ash::resource::action_impl::{ActionImpl, ActionResult};
use ash::resource::calculation::Calculation;
use ash::resource::change::{AtomicChange, Change};
use ash::resource::preparation::Preparation;
use ash::resource::validation::{SubjectKind, Validation};
use ash::types::{AsType, Atomic, StorageType, Type, TypeLoadContext, TypeResult};
use ash::{ActionInput, AsOf, CalculationContext, SubjectRef, callbacks};
use std::cell::RefCell;

pub fn after_hook(_: &Changeset, record: Record, _: &Context) -> ash::Result<Record> {
    Ok(record)
}

/// What a record of `Org` stands for.
pub fn org_to_tenant(org: &Record, resource: Resource) -> Value {
    let by_context = resource.multitenancy_strategy() == Some(MultitenancyStrategy::Context);
    if by_context { format!("t{}", org["id"]).into() } else { org["id"].clone() }
}
pub fn parse_owner(tenant: &Value) -> Value {
    format!("o{tenant}").into()
}
pub fn owner_to_tenant(owner: &Value) -> Value {
    let tenant = owner.as_str().and_then(|owner| owner.strip_prefix('o'));
    tenant.map_or(Value::Nil, |tenant| match tenant.parse::<i64>() {
        Ok(id) => id.into(),
        Err(_) => tenant.into(),
    })
}
fn tenant_name(tenant: &Option<Value>) -> Value {
    match tenant {
        None | Some(Value::Nil) => Value::Nil,
        Some(Value::Record(org)) => format!("org {}", org["id"]).into(),
        Some(tenant) => tenant.to_string().into(),
    }
}

/// What is under the key `shared` in a context.
fn shared(context: &Map, name: &str) -> Value {
    let shared = context.get_atom("shared").and_then(Value::as_map);
    shared.and_then(|shared| shared.get_atom(name)).cloned().unwrap_or(Value::Nil)
}

/// What time a calculation in Rust is asked for.
pub struct SeenAsOf;
impl Calculation for SeenAsOf {
    fn calculate(
        &self,
        records: &[Record],
        context: &CalculationContext,
    ) -> ash::Result<Option<Vec<Value>>> {
        Ok(Some(vec![shared(&context.source_context, "as_of"); records.len()]))
    }
}

pub struct Touch {
    pub safe: bool,
}
#[callbacks]
impl Change for Touch {
    fn temporal_safe(&self) -> bool {
        self.safe
    }
    fn change(&self, changeset: Changeset, _: &Context) -> Changeset {
        changeset
    }
    fn atomic(&self, _: &Changeset, _: &Context) -> ash::Result<Atomic<AtomicChange>> {
        Ok(Atomic::Atomic(AtomicChange::none()))
    }
}

pub struct Check {
    pub safe: bool,
}
#[callbacks]
impl Validation for Check {
    fn temporal_safe(&self) -> bool {
        self.safe
    }
    fn validate(&self, _: SubjectRef<'_>, _: &Context) -> ash::Result<()> {
        Ok(())
    }
}

thread_local! {
    static SEEN: RefCell<Vec<Value>> = const { RefCell::new(vec![]) };
}
pub fn take_seen() -> Vec<Value> {
    SEEN.take()
}
/// Notes what time a query or action is about.
pub struct Seen {
    pub safe: bool,
}
impl Seen {
    fn see(as_of: &Option<AsOf>, context: &Map) {
        let as_of = as_of.clone().map_or(Value::Nil, Value::from);
        SEEN.with_borrow_mut(|seen| seen.push(Value::list([as_of, shared(context, "as_of")])));
    }
}
impl Preparation for Seen {
    fn supports(&self) -> Vec<SubjectKind> {
        vec![SubjectKind::Query, SubjectKind::ActionInput]
    }
    fn temporal_safe(&self) -> bool {
        self.safe
    }
    fn prepare(&self, query: Query, _: &Context) -> Query {
        Seen::see(&query.as_of, &query.context);
        query
    }
    fn prepare_input(&self, input: ActionInput, _: &Context) -> ActionInput {
        Seen::see(&input.as_of, &input.context);
        input
    }
}

/// What an action knows of the time.
pub struct Reveal;
impl ActionImpl for Reveal {
    fn run(&self, input: &ActionInput, context: &Context) -> ash::Result<ActionResult> {
        let value = |as_of: &Option<AsOf>| as_of.clone().map_or(Value::Nil, Value::from);
        let known = [value(&input.as_of), value(&context.as_of), shared(&input.context, "as_of")];
        Ok(Value::list(known).into())
    }
}

/// What tenant a calculation in Rust is asked for.
pub struct SeenTenant;
impl Calculation for SeenTenant {
    fn calculate(
        &self,
        records: &[Record],
        context: &CalculationContext,
    ) -> ash::Result<Option<Vec<Value>>> {
        Ok(Some(vec![tenant_name(&context.tenant); records.len()]))
    }
}
pub struct RevealTenant;
impl ActionImpl for RevealTenant {
    fn run(&self, input: &ActionInput, context: &Context) -> ash::Result<ActionResult> {
        let known = [&input.tenant, &input.to_tenant, &context.tenant];
        Ok(Value::list(known.map(tenant_name)).into())
    }
}

/// Loads a field, and writes it in capitals.
pub struct Upper {
    pub field: Atom,
}
impl Calculation for Upper {
    fn load(&self, _: &Query, _: &CalculationContext) -> LoadStatement {
        self.field.into()
    }
    fn calculate(
        &self,
        records: &[Record],
        _: &CalculationContext,
    ) -> ash::Result<Option<Vec<Value>>> {
        let upper = |record: &Record| match record.value(self.field) {
            Value::Str(text) => text.to_uppercase().into(),
            _ => Value::Nil,
        };
        Ok(Some(records.iter().map(upper).collect()))
    }
}

/// Loads something on a value, and returns it.
pub struct Path {
    pub path: Vec<Atom>,
}
impl Path {
    fn get(value: &Value, path: &[Atom]) -> Value {
        let [name, rest @ ..] = path else { return value.clone() };
        match value {
            Value::Nil => Value::Nil,
            Value::List(items) => Value::list(items.iter().map(|item| Path::get(item, path))),
            Value::Union(union) if union.type_name == *name => Path::get(&union.value, rest),
            Value::Union(_) => Value::Nil,
            value => Path::get(value.get_field(name).unwrap_or(&Value::Nil), rest),
        }
    }
}
impl Calculation for Path {
    fn load(&self, _: &Query, _: &CalculationContext) -> LoadStatement {
        LoadStatement::at_path(&self.path, LoadStatement::new())
    }
    fn calculate(
        &self,
        records: &[Record],
        _: &CalculationContext,
    ) -> ash::Result<Option<Vec<Value>>> {
        let get = |record: &Record| Path::get(&record.clone().into(), &self.path);
        Ok(Some(records.iter().map(get).collect()))
    }
}

/// Returns records, and values that contain them.
pub struct Find {
    pub kind: Atom,
}
fn owner(id: Value) -> ash::Result<Value> {
    if id.is_nil() {
        return Ok(Value::Nil);
    }
    let owners = super::worlds::loads::Owner::resource();
    let owner = ash::get_optional(owners, id, opts! { authorize: false })?;
    Ok(owner.map_or(Value::Nil, Value::from))
}
impl Calculation for Find {
    fn load(&self, _: &Query, _: &CalculationContext) -> LoadStatement {
        if self.kind == "boss" { "boss_id".into() } else { ["owner_id", "part"].into() }
    }
    fn calculate(
        &self,
        records: &[Record],
        _: &CalculationContext,
    ) -> ash::Result<Option<Vec<Value>>> {
        // Without what others have loaded on it
        let part = |record: &Record| match record.value("part") {
            Value::Record(part) => {
                let names = part.resource.attribute_names();
                let fields = names.into_iter().map(|name| (Value::from(name), part.value(name)));
                Record::build(part.resource, fields.collect::<Map>()).into()
            }
            _ => Value::Nil,
        };
        let find = |record: &Record| {
            Ok(match self.kind.as_str() {
                "boss" => owner(record.value("boss_id"))?,
                "one" => owner(record.value("owner_id"))?,
                "many" => {
                    let found = [owner(record.value("owner_id"))?, owner(1.into())?];
                    Value::list(found.into_iter().filter(|owner| !owner.is_nil()))
                }
                "map" => {
                    map! { owner: owner(record.value("owner_id"))?, part: part(record) }.into()
                }
                _ => match (record["id"].as_int().unwrap_or_default() % 3, part(record)) {
                    (0, _) => Value::union("owner", owner(record.value("owner_id"))?),
                    (1, Value::Nil) => Value::Nil,
                    (1, part) => Value::union("part", part),
                    _ => Value::union("number", record.value("id")),
                },
            })
        };
        records.iter().map(find).collect::<ash::Result<Vec<Value>>>().map(Some)
    }
}
pub struct FindOne;
impl ActionImpl for FindOne {
    fn run(&self, input: &ActionInput, _: &Context) -> ash::Result<ActionResult> {
        Ok(owner(input.get_argument("id"))?.into())
    }
}

/// A type of our own that can load. A value knows who has loaded what.
pub struct Wrap;
impl AsType for Wrap {
    fn type_ref() -> TypeRef {
        TypeRef::new(&Wrap)
    }
}
#[callbacks]
impl Type for Wrap {
    fn name(&self) -> Atom {
        atom!("Wrap")
    }
    fn storage_type(&self, _: &Keyword) -> StorageType {
        StorageType::Map
    }
    fn cast_input(&self, value: Value, _: &Keyword) -> TypeResult {
        match value {
            Value::Nil => Ok(Value::Nil),
            Value::Int(value) => Ok(map! { value: value }.into()),
            Value::Map(map) if map.get_atom("value").is_some() => Ok(Value::Map(map)),
            _ => Err(TypeError::Invalid),
        }
    }
    fn cast_stored(&self, value: Value, constraints: &Keyword) -> TypeResult {
        self.cast_input(value, constraints)
    }
    fn dump_to_native(&self, value: Value, _: &Keyword) -> TypeResult {
        Ok(value)
    }
    fn can_load(&self, _: &Keyword) -> bool {
        true
    }
    fn load(
        &self,
        values: Vec<Value>,
        load: &LoadStatement,
        _: &Keyword,
        context: &TypeLoadContext,
    ) -> ash::Result<Vec<Value>> {
        if load.names().contains(&atom!("fail")) {
            return Err(AshError::new(ErrorKind::InvalidLoad).with("load", atom!("fail")));
        }
        let actor = context.actor.as_ref().and_then(|actor| actor.get_field("id"));
        let actor = actor.cloned().unwrap_or(Value::Nil);
        let load = |value: Value| {
            let Value::Map(map) = value else { return value };
            let of = map.get_atom("value").cloned().unwrap_or(Value::Nil);
            let mut map = (*map).clone();
            for name in load.names() {
                map.put(name, format!("{name} of {of} for {actor}"));
            }
            map.into()
        };
        Ok(values.into_iter().map(load).collect())
    }
    fn loaded(&self, value: &Value, path: &[Atom], _: &Keyword, _: &LoadedOpts) -> bool {
        matches!(path, [name] if value.get_field(name).is_some())
    }
}
