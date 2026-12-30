# Writing extensions

An extension adds something to the definitions of resources and domains: a section with options of
its own, attributes and actions that every resource needs, checks, an authorizer or a notifier. API
layers, job queues and data layers are extensions.

This guide builds `Audit`, which logs changes of some attributes. It is a complete program that lives
in `crates/ash/tests/suite/extension_guide.rs`. This is how it is used:

```rust
resource! {
    pub Article, domain: Newspaper, data_layer: Ets, extensions: [Audit];

    audit {
        track :title
        track :body, as: :text
    }
    attributes {
        uuid_primary_key :id
        attribute :title, :string, public?: true
        attribute :body, :string, public?: true
    }
    actions { defaults [:read, create: :*, update: :*] }
}
```

An extension is a unit struct that implements `Extension`. Only `name` is required, everything else is
one of the parts below:

```rust
/// Logs changes, and can freeze a resource.
pub struct Audit;
impl Extension for Audit {
    fn name(&self) -> Atom {
        atom!("MyApp.Audit")
    }
    // ...
    fn transformers(&self) -> Vec<&'static dyn Transformer> {
        vec![&AddTimestamps]
    }
    fn verifiers(&self) -> Vec<&'static dyn Verifier> {
        vec![&TrackedFieldsExist]
    }
    fn authorizer(&self) -> Option<&'static dyn Authorizer> {
        Some(&Freezer)
    }
    fn notifier(&self) -> Option<&'static dyn Notifier> {
        Some(&Logger)
    }
    // ...
}
```

## Sections

`section_specs` describes the sections that an extension adds to the DSL, with their options and
entities:

```rust
    fn section_specs(&self) -> Vec<SectionSpec> {
        let option = ConstraintSpec::new;
        let track = EntitySpec::new("track", &["field"])
            .option(option("field", ConstraintKind::Atom, "The field to log").required())
            .option(option("as", ConstraintKind::Atom, "Its name in the log"));
        vec![
            SectionSpec::new("audit")
                .option(option("timestamps?", ConstraintKind::Bool, "Add timestamps").default(true))
                .option(option("frozen?", ConstraintKind::Bool, "Forbid changes").default(false))
                .entity(track),
        ]
    }
```

The macros do not know extensions, so they accept anything in an unknown section, by its shape:

* `name value` is an option.
* `name { .. }` is a nested section.
* `name a, b`, `name a, option: b` and `name a { option b }` are entities. The arguments without a name
  are the `args` of the `EntitySpec`, in this order.
* `name value` is an entity, too, when the `SectionSpec` says so, or when the name is used several
  times.

When the definition is built, the sections are checked against their descriptions: unknown options and
entities, missing required options and values of the wrong kind are errors that say where they are.
Options that were not given have their default afterwards, even if the whole section is missing.

The result is a `DslSection` with `DslEntity`s. Write functions that read it, so that nobody else has
to know the names of the options:

```rust
/// The fields to log, with their name in the log.
pub fn tracked_fields(resource: Resource) -> Vec<(Atom, Atom)> {
    let track = |track: &DslEntity| {
        let field = track.options.get_atom("field")?;
        Some((field, track.options.get_atom("as").unwrap_or(field)))
    };
    let audit = resource.section("audit");
    audit.into_iter().flat_map(|audit| audit.entities("track")).filter_map(track).collect()
}
pub fn is_frozen(resource: Resource) -> bool {
    resource.section_option("audit", "frozen?") == Some(&Value::Bool(true))
}
```

## Transformers

A transformer changes a definition before it is finished. It gets the `ResourceDsl`, whose fields are
everything that was written in `resource!`. Add entities with `push`, or with `push_new` to leave the
ones that exist alone, or change the fields directly:

```rust
struct AddTimestamps;
impl Transformer for AddTimestamps {
    fn transform(&self, dsl: &mut ResourceDsl) -> Result<()> {
        if dsl.section_option("audit", "timestamps?") == Some(&Value::Bool(true)) {
            dsl.push_new(Attribute::create_timestamp("inserted_at"))
                .push_new(Attribute::update_timestamp("updated_at"));
        }
        Ok(())
    }
}
```

* Transformers run in the order of the extensions, after the ones of Ash: `belongs_to` attributes and
  default actions exist already. Implement `early` to run before them, for example to add relationships
  or default actions.
* Definitions can refer to each other in circles, so a transformer must not touch any other resource:
  no `ResourceRef::get`, and no `Relationship::destination`. That is what verifiers are for.
* Keep results for later in `dsl.persisted`, and read them with `Resource::persisted`.
* Return `dsl.error(&["section", "option"], "message")` for mistakes in the definition.

## Verifiers

A verifier checks the finished definition, and may look at other resources. `Resource::verify` and
`Domain::verify` run all of them, and an application should have a test that calls these. Otherwise the
problems are logged when the resource is first used.

```rust
struct TrackedFieldsExist;
impl Verifier for TrackedFieldsExist {
    fn verify(&self, resource: Resource) -> Result<()> {
        for (field, _) in tracked_fields(resource) {
            if resource.attribute(field).is_none() {
                let message = format!("there is no attribute `{field}`");
                return Err(resource.error(&["audit", "track"], message));
            }
        }
        Ok(())
    }
}
```

`Verifier::warnings` is for things that work, but look like a mistake.

## Notifiers

A notifier hears about every create, update and destroy, once the transaction is committed. It runs in
the thread of the action, so hand off anything that is slow:

```rust
struct Logger;
impl Notifier for Logger {
    fn notify(&self, notification: &Notification) {
        let (Some(resource), Some(record)) = (notification.resource, &notification.data) else {
            return;
        };
        let action = notification.action_name().unwrap_or(atom!("unknown"));
        for (field, name) in tracked_fields(resource) {
            let entry = format!("{action} {} {name}: {}", resource.short_name(), record[&field]);
            LOG.lock().unwrap().push(entry);
        }
    }
}
```

## Authorizers

An authorizer decides about every request for a resource, together with the other authorizers of the
resource. Most of the time, the [policy authorizer](../crates/ash/src/policy/mod.rs) and a custom check
are all that is needed. One of its own looks like this:

```rust
struct Freezer;
impl Authorizer for Freezer {
    fn name(&self) -> Atom {
        atom!("MyApp.Audit.Freezer")
    }
    // ...
    fn strict_check(
        &self,
        state: AuthorizerState,
        context: &AuthorizerContext,
    ) -> StrictCheckResult {
        let subject = context.subject.as_deref().expect("there is always something to authorize");
        match subject {
            Subject::Changeset(changeset) if is_frozen(changeset.resource) => {
                StrictCheckResult::Error(self.exception(ForbiddenReason::Forbidden, &state))
            }
            _ => StrictCheckResult::Authorized(state),
        }
    }
    // ...
}
```

`initial_state` creates the state of one request, which can be of any type. `strict_check` decides
without looking at data. It can also answer with a filter, or ask to `Continue`, and then `check` gets the
records. The `alter_*` functions hide fields.

## Extensions of domains

Domains take the same extensions, with their own sections. `transform_domain` changes the definition,
without touching the resources, and `verify_domain` checks the finished domain. That is a good place to
make sure that all resources use an extension:

```rust
domain! {
    pub Newspaper, extensions: [Audit];
    resources { resource Article  resource Edition }
}
```

```rust
    fn verify_domain(&self, domain: Domain) -> Result<()> {
        let uses_audit = |r: &&Resource| r.extensions().iter().any(|e| e.name() == self.name());
        match domain.resources().iter().find(|resource| !uses_audit(resource)) {
            Some(resource) => Err(resource.error(&["audit"], "has to use the extension Audit")),
            None => Ok(()),
        }
    }
```

What an extension does should be visible in the definition. When several resources only have to share some
attributes, changes or policies, a fragment is simpler than an extension: `resource_fragment!`, see
[the DSL](dsl.md#notes-on-resource-and-domain).

## Data layers

A data layer is a unit struct that implements `DataLayer`. It has `section_specs`, `transformers` and
`verifiers` as well, and is given with `data_layer: MyStore`. Ash asks `can` before it uses a feature,
and does without it where that is possible.

1. Start with `resource_to_query`, `filter`, `sort`, `limit`, `offset` and `run_query`, and the features
   `Read`, `Filter`, `BooleanFilter`, `FilterOperator`, `FilterFunction`, `NestedExpressions`, `Sort`,
   `SortType`, `Limit` and `Offset`. A query is collected in a type of your own, wrapped in a `DlQuery`.
2. Add `create`, `update` and `destroy`, and the features with these names. The values come from the
   changeset: `Changeset::apply_attributes` is the record to store, and the atomics are expressions.
3. Everything else is an optimization, or a feature such as `Transact`, `Upsert`, `Aggregate` or
   `Multitenancy`.

`data_layer::simple` is the smallest example. `data_layer::memory` has functions that filter, calculate and
aggregate records in memory, for whatever the storage can not do itself. Functions of the storage, such as a
full text search, become available in expressions with `DataLayer::functions`.

## Looking at definitions

API layers are built from what resources say about themselves:

| Question | Answer |
| --- | --- |
| What is there? | `ash::info::domains_and_resources()` |
| Fields, relationships and actions | methods of `Resource`: `public_fields`, `public_actions`, `action_inputs`, .. |
| Options without a method | the definition as written: `resource.dsl`, `domain.dsl` |
| Everything that clients can use, with resolved types and filters | [`ash::manifest`](../crates/ash/src/manifest/mod.rs), also as JSON |
| Who may do what | `ash::policy::info`, `ash::can` |
| Actor, tenant and context of an HTTP request | `ash::http`, with the feature `http` |

Extensions can take part in the project tasks `codegen`, `setup`, `migrate`, `rollback`, `reset` and
`tear_down`, by implementing the methods of `Extension` with these names.
