//! Generators for the input of actions, changesets and records.

use super::Gen;
use crate::changeset::{AfterAction, AfterActionFn, Initial};
use crate::resource::{Action, ActionType, Argument, Attribute, Resource, UpsertFields};
use crate::value::RecordState;
use crate::{
    AshError, Atom, Changeset, Keyword, Map, Opts, Query, Record, ResourceModule, Result, TypeRef,
    Value, atom,
};
use rand::rngs::StdRng;
use std::sync::Arc;

/// How many records [`generate_many`] creates at once.
const BATCH_SIZE: usize = 500;

type FromUses<T> = Arc<dyn Fn(&Map) -> T + Send + Sync>;
/// Changes a generated record, for example to add related records.
pub type AfterGenerate = Arc<dyn Fn(Record) -> Result<Record> + Send + Sync>;

/// Options of [`changeset_generator`] and [`seed_generator`]. All maps can contain generators,
/// which generate a new value every time.
///
/// ```
/// use ash::generator::{GeneratorOpts, changeset_generator, generate, sequence};
/// use ash::prelude::*;
/// # resource! {
/// #     pub Post, domain: Blog, data_layer: Ets;
/// #     attributes {
/// #         uuid_primary_key :id
/// #         attribute :title, :string, public?: true
/// #         attribute :slug, :string, public?: true
/// #     }
/// #     actions { defaults [create: :*] }
/// # }
/// # domain! { pub Blog; resources { resource Post } }
///
/// # fn main() -> ash::Result<()> {
/// let opts = GeneratorOpts::new()
///     .uses(map! { name: sequence("title", |i| format!("post-{i}")) })
///     .defaults_with(|uses| map! { title: &uses["name"], slug: &uses["name"] });
/// let post = generate(changeset_generator(Post, "create", opts))?;
/// assert_eq!(post["title"], post["slug"]);
/// # Ok(())
/// # }
/// ```
#[derive(Clone, Default)]
pub struct GeneratorOpts {
    defaults: Map,
    defaults_with: Option<FromUses<Map>>,
    overrides: Map,
    uses: Map,
    private_arguments: Map,
    private_arguments_with: Option<FromUses<Map>>,
    generate_rest: Option<bool>,
    after_action: Option<AfterGenerate>,
    opts: Opts,
}
impl GeneratorOpts {
    pub fn new() -> Self {
        GeneratorOpts::default()
    }
    /// Values for some of the inputs. The rest is generated, following the types and constraints.
    pub fn defaults(mut self, defaults: impl Into<Map>) -> Self {
        self.defaults = defaults.into();
        self
    }
    /// [`GeneratorOpts::defaults`] computed from the values of [`GeneratorOpts::uses`].
    pub fn defaults_with(mut self, f: impl Fn(&Map) -> Map + Send + Sync + 'static) -> Self {
        self.defaults_with = Some(Arc::new(f));
        self
    }
    /// Values that replace the defaults. Meant for the caller of a function that returns a
    /// generator.
    pub fn overrides(mut self, overrides: impl Into<Map>) -> Self {
        self.overrides = overrides.into();
        self
    }
    /// Values that are generated first, to be used in more than one place.
    pub fn uses(mut self, uses: impl Into<Map>) -> Self {
        self.uses = uses.into();
        self
    }
    /// Values for arguments that are not public.
    pub fn private_arguments(mut self, arguments: impl Into<Map>) -> Self {
        self.private_arguments = arguments.into();
        self
    }
    /// [`GeneratorOpts::private_arguments`] computed from the values of [`GeneratorOpts::uses`].
    pub fn private_arguments_with(
        mut self,
        f: impl Fn(&Map) -> Map + Send + Sync + 'static,
    ) -> Self {
        self.private_arguments_with = Some(Arc::new(f));
        self
    }
    /// Seeds only: whether to generate values for attributes that were not given. Without it, the
    /// attributes that are required must be given.
    pub fn generate_rest(mut self, generate_rest: bool) -> Self {
        self.generate_rest = Some(generate_rest);
        self
    }
    /// Runs on every record that is generated.
    pub fn after_action(
        mut self,
        f: impl Fn(Record) -> Result<Record> + Send + Sync + 'static,
    ) -> Self {
        self.after_action = Some(Arc::new(f));
        self
    }
    /// The options for building the changeset. For seeds, only `tenant` and `as_of` are used. The
    /// actor, tenant and context can be generators.
    pub fn opts(mut self, opts: impl Into<Opts>) -> Self {
        self.opts = opts.into();
        self
    }

    fn generators(&self, uses: &Map) -> Map {
        let defaults = match &self.defaults_with {
            Some(f) => by_atom(&self.defaults).merge(by_atom(&f(uses))),
            None => by_atom(&self.defaults),
        };
        defaults.merge(by_atom(&self.overrides))
    }
    fn generated_opts(&self, uses: &Map, rng: &mut StdRng) -> Opts {
        let mut opts = self.opts.clone();
        for value in [&mut opts.actor, &mut opts.tenant].into_iter().flatten() {
            *value = generated(value.clone(), rng);
        }
        if let Some(context) = &mut opts.context {
            *context = generated_map(std::mem::take(context), rng);
        }
        let mut private = opts.private_arguments.take().unwrap_or_default();
        private = private.merge(self.private_arguments.clone());
        if let Some(f) = &self.private_arguments_with {
            private = private.merge(f(uses));
        }
        opts.private_arguments = Some(generated_map(private, rng));
        opts
    }
}

fn generated(value: Value, rng: &mut StdRng) -> Value {
    Gen::from(value).generate(rng)
}
fn generated_map(map: Map, rng: &mut StdRng) -> Map {
    map.into_iter().map(|(key, value)| (key, generated(value, rng))).collect()
}
/// Names can be given as strings, but have to be compared with those of attributes.
fn by_atom(map: &Map) -> Map {
    map.iter()
        .map(|(key, value)| match key {
            Value::Str(name) => (Value::atom(&**name), value.clone()),
            key => (key.clone(), value.clone()),
        })
        .collect()
}

// ------------------------------------------------------------------------------------ Changesets

const CONTEXT: &str = "generator_context";
const AFTER_ACTION: &str = "generator_after_action";

/// Generates changesets for an action. Turn them into records with [`generate`] and
/// [`generate_many`]. Panics when there is no such action.
pub fn changeset_generator(
    initial: impl Into<Initial>,
    action: impl Into<Atom>,
    opts: GeneratorOpts,
) -> Gen<Changeset> {
    let (initial, action) = (initial.into(), action.into());
    let resource = initial_resource(&initial);
    find_action(resource, action);
    Gen::new(move |rng| {
        let uses = generated_map(opts.uses.clone(), rng);
        let input = action_input(resource, action, opts.generators(&uses)).generate(rng);
        let changeset_opts = opts.generated_opts(&uses, rng);
        let context = changeset_opts.context.clone().unwrap_or_default();
        let mut changeset = Changeset::for_action(initial.clone(), action, input, changeset_opts);
        changeset.private.extra.put(CONTEXT, context);
        if let Some(after_action) = opts.after_action.clone() {
            changeset.private.extra.put(AFTER_ACTION, Value::opaque(after_action.clone()));
            changeset = changeset.after_action(move |_, record| after_action(record));
        }
        changeset
    })
}
fn initial_resource(initial: &Initial) -> Resource {
    match initial {
        Initial::Resource(resource) => *resource,
        Initial::Record(record) => record.resource,
        Initial::Changeset(changeset) => changeset.resource,
    }
}
fn find_action(resource: Resource, name: Atom) -> &'static Arc<Action> {
    resource.action(name).unwrap_or_else(|| panic!("Invalid action {resource:?}.{name}"))
}

/// Generates valid input for an action: the accepted attributes, and public arguments that are not
/// used to manage a relationship. `generators` replaces what is generated for some of them. Panics
/// when there is no such action.
pub fn action_input(
    resource: impl Into<Resource>,
    action: impl Into<Atom>,
    generators: impl Into<Map>,
) -> Gen<Map> {
    let resource = resource.into();
    let action = find_action(resource, action.into());
    let attributes = resource
        .attributes()
        .iter()
        .filter(|attribute| action.accepted().contains(&attribute.name))
        .map(|attribute| {
            let mut input = Input::from_attribute(attribute, action.type_);
            if action.allow_nil_input.contains(&attribute.name) {
                input.allow_nil = true;
            } else if action.require_attributes.contains(&attribute.name) {
                input.allow_nil = false;
            }
            input
        });
    let arguments = action
        .arguments
        .iter()
        .filter(|argument| argument.public && !is_managed(argument, resource, action))
        .map(|argument| Input::from_argument(argument, action.type_));
    let other: Vec<Atom> = action.arguments.iter().map(|argument| argument.name).collect();
    generate_inputs(attributes.chain(arguments).collect(), generators.into(), false, &other)
}
/// Whether an argument is the input of `manage_relationship`.
fn is_managed(argument: &Argument, resource: Resource, action: &'static Action) -> bool {
    let manages = atom!("Ash.Resource.Change.ManageRelationship");
    resource.action_changes(action).iter().any(|definition| {
        definition.change.name() == manages
            && definition.change.opts().get_atom("argument") == Some(argument.name)
    })
}

/// A single generated changeset. See [`action_input`] for `generators`.
pub fn changeset(
    initial: impl Into<Initial>,
    action: impl Into<Atom>,
    generators: impl Into<Map>,
    opts: impl Into<Opts>,
) -> Changeset {
    changesets(initial.into(), action.into(), generators.into(), opts.into()).sample()
}
pub fn many_changesets(
    initial: impl Into<Initial>,
    action: impl Into<Atom>,
    count: usize,
    generators: impl Into<Map>,
    opts: impl Into<Opts>,
) -> Vec<Changeset> {
    changesets(initial.into(), action.into(), generators.into(), opts.into()).sample_many(count)
}
fn changesets(initial: Initial, action: Atom, generators: Map, opts: Opts) -> Gen<Changeset> {
    action_input(initial_resource(&initial), action, generators)
        .map(move |input| Changeset::for_action(initial.clone(), action, input, opts.clone()))
}
/// A single generated query for a read action.
pub fn query(
    resource: impl Into<Resource>,
    action: impl Into<Atom>,
    generators: impl Into<Map>,
    opts: impl Into<Opts>,
) -> Query {
    queries(resource.into(), action.into(), generators.into(), opts.into()).sample()
}
pub fn many_queries(
    resource: impl Into<Resource>,
    action: impl Into<Atom>,
    count: usize,
    generators: impl Into<Map>,
    opts: impl Into<Opts>,
) -> Vec<Query> {
    queries(resource.into(), action.into(), generators.into(), opts.into()).sample_many(count)
}
fn queries(resource: Resource, action: Atom, generators: Map, opts: Opts) -> Gen<Query> {
    action_input(resource, action, generators)
        .map(move |input| Query::new(resource).for_read(action, input, opts.clone()))
}

// ----------------------------------------------------------------------------------------- Seeds

/// What [`seed_generator`] starts from.
#[derive(Clone)]
pub enum SeedInput {
    /// Only the attributes of this record are used.
    Record(Record),
    /// The other attributes are generated, see [`GeneratorOpts::generate_rest`].
    Attributes(Resource, Map),
    /// Computed from the values of [`GeneratorOpts::uses`].
    With(FromUses<SeedInput>),
}
impl SeedInput {
    pub fn with(f: impl Fn(&Map) -> SeedInput + Send + Sync + 'static) -> Self {
        SeedInput::With(Arc::new(f))
    }
}
impl From<Record> for SeedInput {
    fn from(value: Record) -> Self {
        SeedInput::Record(value)
    }
}
impl From<(Resource, Map)> for SeedInput {
    fn from((resource, attributes): (Resource, Map)) -> Self {
        SeedInput::Attributes(resource, attributes)
    }
}
impl<T: ResourceModule> From<(T, Map)> for SeedInput {
    fn from((_, attributes): (T, Map)) -> Self {
        SeedInput::Attributes(T::resource(), attributes)
    }
}

/// Generates records that are not stored yet. [`generate`] and [`generate_many`] store them
/// directly through the data layer, see [`crate::seed`].
pub fn seed_generator(input: impl Into<SeedInput>, opts: GeneratorOpts) -> Gen<Record> {
    let input = input.into();
    Gen::new(move |rng| {
        let uses = generated_map(opts.uses.clone(), rng);
        let mut input = input.clone();
        while let SeedInput::With(f) = &input {
            input = f(&uses);
        }
        let overrides = opts.generators(&uses);
        let (resource, fields) = match input {
            SeedInput::Record(record) => {
                let resource = record.resource;
                let fields = resource
                    .attributes()
                    .iter()
                    .filter(|attribute| is_generated_by_ash(attribute))
                    .map(|attribute| (attribute.name, record.value(attribute.name)))
                    .collect::<Map>();
                (resource, generated_map(fields.merge(overrides), rng))
            }
            SeedInput::Attributes(resource, attributes) => {
                let given = by_atom(&attributes).merge(overrides);
                let fields = if opts.generate_rest.unwrap_or(true) {
                    let attributes = seedable_attributes(resource)
                        .map(|attribute| Input::from_attribute(attribute, ActionType::Create));
                    let relationships: Vec<Atom> =
                        resource.relationships().iter().map(|r| r.name).collect();
                    generate_inputs(attributes.collect(), given, false, &relationships)
                        .generate(rng)
                } else {
                    require_attributes(resource, &given);
                    generated_map(given, rng)
                };
                (resource, fields)
            }
            SeedInput::With(_) => unreachable!("it was resolved before"),
        };
        let mut record = Record::build(resource, fields);
        if let Some(tenant) = opts.opts.tenant.clone() {
            record.put_metadata("tenant", generated(tenant, rng));
        }
        if let Some(as_of) = opts.opts.as_of.clone() {
            record.put_metadata("as_of", Value::from(as_of));
        }
        if let Some(after_action) = &opts.after_action {
            record.put_metadata(AFTER_ACTION, Value::opaque(after_action.clone()));
        }
        record
    })
}
/// The data layer generates the others.
fn is_generated_by_ash(attribute: &Attribute) -> bool {
    attribute.writable || !attribute.generated
}
/// The period of a temporal resource is derived from `as_of`, never generated.
fn seedable_attributes(resource: Resource) -> impl Iterator<Item = &'static Attribute> {
    let period = resource.temporal_attribute();
    resource
        .attributes()
        .iter()
        .filter(move |attribute| Some(attribute.name) != period && is_generated_by_ash(attribute))
}
fn require_attributes(resource: Resource, given: &Map) {
    let action = resource.primary_action(ActionType::Create);
    let lists = |names: fn(&Action) -> &Vec<Atom>, name: Atom| {
        action.is_some_and(|action| names(action).contains(&name))
    };
    for attribute in seedable_attributes(resource) {
        let name = attribute.name;
        let required = !lists(|action| &action.allow_nil_input, name)
            && (lists(|action| &action.require_attributes, name)
                || (!attribute.allow_nil && attribute.default.is_none()));
        assert!(
            !required || given.get_atom(name).is_some(),
            "Attribute {name:?} on {resource:?} is required and has no default, but no generator \
             was provided. Add a generator for this attribute or set generate_rest?: true."
        );
    }
}

/// Generates input for [`crate::seed::seed`]. Foreign keys are not generated; give the
/// relationships in `generators` instead.
pub fn seed_input(resource: impl Into<Resource>, generators: impl Into<Map>) -> Gen<Map> {
    let resource = resource.into();
    let relationships = resource.relationships();
    let period = resource.temporal_attribute();
    let attributes = resource
        .attributes()
        .iter()
        .filter(|attribute| {
            Some(attribute.name) != period
                && !relationships.iter().any(|r| r.source_attribute == Some(attribute.name))
        })
        .map(|attribute| Input::from_attribute(attribute, ActionType::Create))
        .collect();
    let other: Vec<Atom> = relationships.iter().map(|r| r.name).collect();
    generate_inputs(attributes, generators.into(), true, &other)
}
/// Seeds a record with generated attributes.
pub fn seed(resource: impl Into<Resource>, generators: impl Into<Map>) -> Result<Record> {
    let resource = resource.into();
    crate::seed::seed(resource, seed_input(resource, generators).sample(), ())
}
pub fn seed_many(
    resource: impl Into<Resource>,
    count: usize,
    generators: impl Into<Map>,
) -> Result<Vec<Record>> {
    let resource = resource.into();
    crate::seed::seed_many(resource, seed_input(resource, generators).sample_many(count), ())
}

// ------------------------------------------------------------------------------------ Attributes

/// An attribute or argument to generate a value for.
struct Input {
    name: Atom,
    type_: TypeRef,
    constraints: Keyword,
    allow_nil: bool,
    has_default: bool,
}
impl Input {
    fn from_attribute(attribute: &Attribute, action_type: ActionType) -> Self {
        Input {
            name: attribute.name,
            type_: attribute.type_.clone(),
            constraints: attribute.constraints.clone(),
            allow_nil: attribute.allow_nil,
            has_default: match action_type {
                ActionType::Create => attribute.default.is_some(),
                ActionType::Update | ActionType::Destroy => attribute.update_default.is_some(),
                ActionType::Read | ActionType::Action => false,
            },
        }
    }
    fn from_argument(argument: &Argument, action_type: ActionType) -> Self {
        Input {
            name: argument.name,
            type_: argument.type_.clone(),
            constraints: argument.constraints.clone(),
            allow_nil: argument.allow_nil,
            has_default: action_type == ActionType::Create && argument.default.is_some(),
        }
    }
    /// `None` when values of the type can not be generated.
    fn generator(&self) -> Option<Gen> {
        let generator = crate::types::generator(&self.type_, &self.constraints)?;
        if self.allow_nil {
            return Some(generator);
        }
        let (type_, constraints) = (self.type_.clone(), self.constraints.clone());
        Some(generator.filter(move |value| {
            // Some constraints turn values into `nil`, such as the ones for empty strings.
            !matches!(crate::types::cast(&type_, value.clone(), &constraints), Ok(Value::Nil))
        }))
    }
}
/// `other` are names that can be given in addition to the inputs.
fn generate_inputs(
    inputs: Vec<Input>,
    generators: Map,
    keep_nil: bool,
    other: &[Atom],
) -> Gen<Map> {
    let mut required = Map::new();
    let mut optional = Map::new();
    let generators = by_atom(&generators);
    for input in &inputs {
        if generators.get_atom(input.name).is_some() {
            continue;
        }
        let generator = input.generator();
        if !input.allow_nil && !input.has_default {
            let generator = generator.unwrap_or_else(|| {
                panic!(
                    "no generator is implemented for the type {:?} of the required input {:?}",
                    input.type_, input.name
                )
            });
            required.put(input.name, generator);
            continue;
        }
        let mut options: Vec<Gen> = generator.into_iter().collect();
        if input.allow_nil {
            let nil = if keep_nil { crate::seed::keep_nil() } else { Value::Nil };
            options.push(Gen::constant(nil));
            if !input.has_default {
                options.push(Gen::constant(Value::Nil));
            }
        }
        if !options.is_empty() {
            optional.put(input.name, Gen::one_of(options));
        }
    }
    let is_input = |name: &Value| {
        name.as_atom().is_some_and(|name| {
            other.contains(&name) || inputs.iter().any(|input| input.name == name)
        })
    };
    let given = generators.into_iter().filter(|(name, _)| is_input(name)).collect();
    Gen::map_of(required.merge(given), optional)
}

// ------------------------------------------------------------------------------------ Generating

/// What [`generate`] turns into a record.
pub trait Generate: Sized {
    fn generate_record(self) -> Result<Record>;
    fn generate_records(batch: Vec<Self>) -> Result<Vec<Record>> {
        batch.into_iter().map(Generate::generate_record).collect()
    }
}
impl<T: Generate + 'static> Generate for Gen<T> {
    fn generate_record(self) -> Result<Record> {
        self.sample().generate_record()
    }
}
/// Runs the action.
impl Generate for Changeset {
    fn generate_record(self) -> Result<Record> {
        match self.action_type {
            ActionType::Create => crate::create(self, ()),
            ActionType::Update => crate::update(self, ()),
            other => Err(AshError::framework(format!(
                "can not generate a record with a {} action",
                other.as_str()
            ))),
        }
    }
    fn generate_records(batch: Vec<Self>) -> Result<Vec<Record>> {
        let Some(first) = batch.first() else { return Ok(vec![]) };
        let (Some(action), ActionType::Create) = (first.action.clone(), first.action_type) else {
            return batch.into_iter().map(Generate::generate_record).collect();
        };
        let private = &first.private;
        let after_action = after_action(private.extra.get_atom(AFTER_ACTION));
        let opts = Opts {
            domain: first.domain,
            return_records: Some(true),
            return_errors: Some(true),
            notify: Some(true),
            sorted: Some(true),
            max_concurrency: Some(0),
            stop_on_error: Some(true),
            actor: private.actor.clone(),
            authorize: private.authorize,
            tenant: first.tenant.clone(),
            as_of: first.as_of.clone(),
            tracer: private.tracer.clone(),
            // Not the one of the changeset, which changes of the action may have added to.
            context: private.extra.get_atom(CONTEXT).and_then(Value::as_map).cloned(),
            upsert: private.upsert.then_some(true),
            upsert_identity: private.upsert_identity,
            upsert_fields: private.upsert_fields.clone().map(UpsertFields::Fields),
            after_action: after_action.map(|f| -> AfterActionFn {
                Arc::new(move |_, record| f(record).map(AfterAction::from))
            }),
            ..Default::default()
        };
        let resource = first.resource;
        let inputs: Vec<Map> = batch.into_iter().map(|changeset| changeset.params).collect();
        let result = crate::bulk_create(inputs, resource, action.name, opts);
        if !result.is_success() {
            return Err(crate::error::to_error_class(result.errors.unwrap_or_default()));
        }
        Ok(result.records.unwrap_or_default())
    }
}
/// Seeds the record, unless it was stored before.
impl Generate for Record {
    fn generate_record(self) -> Result<Record> {
        if self.state != RecordState::Built {
            return Ok(self);
        }
        let after_action = after_action(self.get_metadata(AFTER_ACTION));
        let record = crate::seed::seed_record(self, ())?;
        match after_action {
            Some(after_action) => after_action(record),
            None => Ok(record),
        }
    }
}
fn after_action(value: Option<&Value>) -> Option<AfterGenerate> {
    match value? {
        Value::Opaque(opaque) => opaque.downcast_ref::<AfterGenerate>().cloned(),
        _ => None,
    }
}

/// Creates a record from a generator, a changeset, or a record that is not stored yet.
pub fn generate(generator: impl Generate) -> Result<Record> {
    generator.generate_record()
}
/// Creates many records. Changesets are created with a bulk action.
pub fn generate_many<T: Generate + 'static>(
    generator: impl std::borrow::Borrow<Gen<T>>,
    count: usize,
) -> Result<Vec<Record>> {
    let mut remaining = generator.borrow().sample_many(count).into_iter().peekable();
    let mut records = Vec::with_capacity(count);
    while remaining.peek().is_some() {
        records.extend(T::generate_records(remaining.by_ref().take(BATCH_SIZE).collect())?);
    }
    Ok(records)
}
