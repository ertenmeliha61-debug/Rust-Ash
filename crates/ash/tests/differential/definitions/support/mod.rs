//! What the translated definitions need: stand-ins for modules that contain code.

pub mod dump;
pub mod report;

use ash::data_layer::DlQuery;
use ash::expr::CustomExpression;
use ash::notifier::pub_sub::{Broker as PubSubBroker, Payload};
use ash::notifier::{Notification, Notifier};
use ash::policy::{Check, CheckOutcome, CheckRef, PolicyState};
use ash::query::Query;
use ash::resource::action_impl::{ActionImpl, ActionResult};
use ash::resource::calculation::Calculation;
use ash::resource::change::{AtomicChange, Change};
use ash::resource::manual::*;
use ash::resource::preparation::Preparation;
use ash::resource::validation::{SubjectKind, Validation};
use ash::resource::{CustomAggregate, change};
use ash::types::Atomic;
use ash::{
    ActionInput, Atom, CalculationContext, Changeset, Context, Expr, Keyword, Record, Result,
    SubjectRef, TypeRef, Value,
};

/// A module of the original that implements a behaviour. It has the name and the options, and
/// knows which callbacks exist, but does nothing.
#[derive(Clone)]
pub struct Stub {
    name: Atom,
    opts: Keyword,
    callbacks: &'static [&'static str],
}
pub fn stub(_kind: &str, name: &str, opts: Keyword, callbacks: &'static [&'static str]) -> Stub {
    Stub { name: Atom::new(name), opts, callbacks }
}
impl Stub {
    fn has(&self, callback: &str) -> bool {
        self.callbacks.contains(&callback)
    }
    pub fn check(self) -> CheckRef {
        CheckRef::new(self)
    }
}
impl Change for Stub {
    fn name(&self) -> Atom {
        self.name
    }
    fn opts(&self) -> Keyword {
        self.opts.clone()
    }
    fn is_atomic(&self) -> bool {
        self.has("atomic")
    }
    fn has_change(&self) -> bool {
        self.has("change")
    }
    fn has_batch_change(&self) -> bool {
        self.has("batch_change")
    }
    fn atomic(&self, _: &Changeset, _: &Context) -> Result<Atomic<AtomicChange>> {
        Ok(Atomic::Atomic(change::AtomicChange::none()))
    }
}
impl Validation for Stub {
    fn name(&self) -> Atom {
        self.name
    }
    fn opts(&self) -> Keyword {
        self.opts.clone()
    }
    fn is_atomic(&self) -> bool {
        self.has("atomic")
    }
    fn supports(&self) -> Vec<SubjectKind> {
        vec![SubjectKind::Changeset]
    }
    fn validate(&self, _: SubjectRef<'_>, _: &Context) -> Result<()> {
        Ok(())
    }
    fn describe(&self) -> (String, Keyword) {
        (self.name.to_string(), Keyword::new())
    }
}
impl Preparation for Stub {
    fn name(&self) -> Atom {
        self.name
    }
    fn opts(&self) -> Keyword {
        self.opts.clone()
    }
}
impl Calculation for Stub {
    fn name(&self) -> Atom {
        self.name
    }
    fn opts(&self) -> Keyword {
        self.opts.clone()
    }
    fn has_calculate(&self) -> bool {
        self.has("calculate")
    }
    fn has_expression(&self) -> bool {
        self.has("expression")
    }
    fn expression(&self, _: &CalculationContext) -> Expr {
        Expr::value(Value::Nil)
    }
    fn calculate(&self, records: &[Record], _: &CalculationContext) -> Result<Option<Vec<Value>>> {
        Ok(Some(vec![Value::Nil; records.len()]))
    }
}
impl ActionImpl for Stub {
    fn name(&self) -> Atom {
        self.name
    }
    fn opts(&self) -> Keyword {
        self.opts.clone()
    }
    fn run(&self, _: &ActionInput, _: &Context) -> Result<ActionResult> {
        Ok(Value::Nil.into())
    }
}
impl Check for Stub {
    fn name(&self) -> Atom {
        self.name
    }
    fn opts(&self) -> Keyword {
        self.opts.clone()
    }
    fn describe(&self) -> String {
        self.name.to_string()
    }
    fn strict_check(&self, _: &Value, _: &PolicyState) -> Result<CheckOutcome> {
        Ok(true.into())
    }
}
impl CustomAggregate for Stub {
    fn describe(&self) -> String {
        self.name.to_string()
    }
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
}
macro_rules! manual_write {
    ($($trait:ident $method:ident)*) => {$(
        impl $trait for Stub {
            fn name(&self) -> Atom {
                self.name
            }
            fn $method(&self, changeset: &Changeset, _: &ManualContext) -> Result<ManualResult> {
                Ok(Record::new(changeset.resource).into())
            }
        }
    )*};
}
manual_write! { ManualCreate create  ManualUpdate update  ManualDestroy destroy }
impl ManualRead for Stub {
    fn name(&self) -> Atom {
        self.name
    }
    fn read(&self, _: &Query, _: DlQuery, _: &Context) -> Result<ManualReadResult> {
        Ok(vec![].into())
    }
}
impl ManualRelationship for Stub {
    fn name(&self) -> Atom {
        self.name
    }
    fn load(&self, records: &[Record], _: &ManualRelationshipContext) -> Result<RelatedRecords> {
        Ok(vec![Vec::<Record>::new(); records.len()].into())
    }
}

/// A notifier that does nothing.
pub struct NamedNotifier(pub &'static str);
impl Notifier for NamedNotifier {
    fn name(&self) -> Atom {
        Atom::new(self.0)
    }
    fn notify(&self, _: &Notification) {}
}

pub struct Broker;
impl PubSubBroker for Broker {
    fn broadcast(&self, _: &str, _: &str, _: Payload, _: Option<Atom>) {}
}

pub fn decimal(text: &str) -> Value {
    Value::decimal(text.parse::<bigdecimal::BigDecimal>().unwrap())
}
pub fn ci(text: &str) -> Value {
    Value::ci_string(text)
}

/// A translated definition.
pub enum Definition {
    Resource(&'static str, fn() -> Result<ash::Resource>),
    Domain(&'static str, fn() -> Result<ash::Domain>),
}

/// The options of a stub.
pub fn keyword(value: Value) -> Keyword {
    match value {
        Value::Keyword(keyword) => (*keyword).clone(),
        Value::List(items) => Keyword(
            (items.iter())
                .map(|item| match item {
                    Value::Tuple(pair) => (pair[0].as_atom().unwrap(), pair[1].clone()),
                    other => panic!("not an option: {other:?}"),
                })
                .collect(),
        ),
        other => panic!("not a keyword list: {other:?}"),
    }
}
/// A function in the options of a stub.
pub fn function() -> Value {
    Value::Str("function".into())
}
impl Definition {
    pub fn name(&self) -> &'static str {
        match self {
            Definition::Resource(name, _) | Definition::Domain(name, _) => name,
        }
    }
}

/// The custom expressions that are configured where the original runs. Manifests list them.
pub struct JaroDistance;
impl CustomExpression for JaroDistance {
    fn name(&self) -> Atom {
        Atom::new("jaro_distance")
    }
    fn module(&self) -> &'static str {
        "Ash.Test.Expressions.JaroDistance"
    }
    fn arguments(&self) -> Vec<Vec<(TypeRef, Keyword)>> {
        vec![vec![("string".into(), Keyword::new()), ("string".into(), Keyword::new())]]
    }
    fn expression(&self, _: Atom, _: &[Expr]) -> Option<Expr> {
        None
    }
}
pub struct AtZone;
impl CustomExpression for AtZone {
    fn name(&self) -> Atom {
        Atom::new("at_zone")
    }
    fn module(&self) -> &'static str {
        "Ash.Test.Expressions.AtZone"
    }
    fn arguments(&self) -> Vec<Vec<(TypeRef, Keyword)>> {
        let precision = Keyword::new().with("precision", Value::atom("microsecond"));
        vec![vec![("datetime".into(), precision), ("string".into(), Keyword::new())]]
    }
    fn expression(&self, _: Atom, _: &[Expr]) -> Option<Expr> {
        None
    }
}

/// Settings that the results depend on.
pub fn configure() {
    ash::config::update(|config| {
        config.validate_domain_config_inclusion = false;
        config.validate_domain_resource_inclusion = false;
        config.custom_expressions = vec![&JaroDistance, &AtZone];
        config.compatible_foreign_key_types = vec![("ci_string".into(), "uuid".into())];
    });
}

/// A type that keeps values as they are.
#[allow(unused_macros)]
macro_rules! custom_type {
    ($name:ident, $module:literal, $storage:ident) => {
        support::custom_type!($name, $module, $storage, []);
    };
    ($name:ident, $module:literal, $storage:ident, [$($spec:expr),*]) => {
        pub struct $name;
        impl ::ash::Type for $name {
            fn name(&self) -> ::ash::Atom {
                ::ash::Atom::new($module)
            }
            fn storage_type(&self, _: &::ash::Keyword) -> ::ash::types::StorageType {
                ::ash::types::StorageType::$storage
            }
            fn constraints(&self) -> ::std::vec::Vec<::ash::types::ConstraintSpec> {
                ::std::vec![$($spec),*]
            }
            fn cast_input(
                &self,
                value: ::ash::Value,
                _: &::ash::Keyword,
            ) -> ::ash::types::TypeResult {
                Ok(value)
            }
            fn cast_stored(
                &self,
                value: ::ash::Value,
                _: &::ash::Keyword,
            ) -> ::ash::types::TypeResult {
                Ok(value)
            }
            fn dump_to_native(
                &self,
                value: ::ash::Value,
                _: &::ash::Keyword,
            ) -> ::ash::types::TypeResult {
                Ok(value)
            }
        }
        impl ::ash::types::AsType for $name {
            fn type_ref() -> ::ash::TypeRef {
                ::ash::TypeRef::new(&$name)
            }
        }
    };
}
#[allow(unused_imports)]
pub(super) use custom_type;

/// A data layer that can do what the clauses say: names of features, and whether they are supported.
/// `None` asks the ETS data layer, and a clause without names is about everything.
#[allow(unused_macros)]
macro_rules! data_layer {
    ($name:ident, $module:literal, [$(($features:expr, $supported:expr)),* $(,)?]) => {
        pub struct $name;
        impl ::ash::data_layer::DataLayer for $name {
            fn name(&self) -> ::ash::Atom {
                ::ash::Atom::new($module)
            }
            fn can(&self, resource: ::ash::Resource, feature: ::ash::data_layer::Feature<'_>) -> bool {
                let clauses: &[(&[&str], Option<bool>)] = &[$(($features, $supported)),*];
                support::supports(clauses, resource, feature)
            }
            fn section_specs(&self) -> ::std::vec::Vec<::ash::resource::SectionSpec> {
                ::ash::data_layer::DataLayer::section_specs(&::ash::data_layer::ets::Ets)
            }
            fn resource_to_query(
                &self,
                _: ::ash::Resource,
                _: Option<::ash::Domain>,
            ) -> ::ash::data_layer::DlQuery {
                unreachable!("nothing is read")
            }
        }
    };
}
#[allow(unused_imports)]
pub(super) use data_layer;

pub fn supports(
    clauses: &[(&[&str], Option<bool>)],
    resource: ash::Resource,
    feature: ash::data_layer::Feature<'_>,
) -> bool {
    let name = format!("{feature:?}");
    let name = name.split(['(', ' ']).next().unwrap();
    // Upstream asks for expressions in filters in one way
    let general = match name {
        "FilterFunction" | "FilterOperator" | "FilterExists" | "FilterCustomExpression" => {
            "FilterExpr"
        }
        name => name,
    };
    let clause = clauses
        .iter()
        .find(|(names, _)| names.is_empty() || names.contains(&name) || names.contains(&general));
    match clause {
        Some((_, Some(supported))) => *supported,
        _ => ash::data_layer::DataLayer::can(&ash::data_layer::ets::Ets, resource, feature),
    }
}

/// An authorizer that allows everything.
#[allow(unused_macros)]
macro_rules! authorizer {
    ($name:ident, $module:literal) => {
        pub struct $name;
        impl ::ash::authorizer::Authorizer for $name {
            fn name(&self) -> ::ash::Atom {
                ::ash::Atom::new($module)
            }
            fn initial_state(
                &self,
                _: &::ash::Value,
                _: ::ash::Resource,
                _: &::std::sync::Arc<::ash::resource::Action>,
                _: Option<::ash::Domain>,
            ) -> ::ash::authorizer::AuthorizerState {
                ::std::sync::Arc::new(())
            }
            fn strict_check(
                &self,
                state: ::ash::authorizer::AuthorizerState,
                _: &::ash::authorizer::AuthorizerContext,
            ) -> ::ash::authorizer::StrictCheckResult {
                ::ash::authorizer::StrictCheckResult::Authorized(state)
            }
            fn check(
                &self,
                _: &::ash::authorizer::AuthorizerState,
                _: &::ash::authorizer::AuthorizerContext,
            ) -> ::ash::authorizer::CheckResult {
                ::ash::authorizer::CheckResult::Authorized
            }
        }
    };
}
#[allow(unused_imports)]
pub(super) use authorizer;

/// A function that returns the keys of `:encrypted` or `:hmac`.
pub fn keys(name: &str, many: bool) -> Value {
    use ash::types::builtin::{EncryptionKey, HmacKey, encryption_keys, hmac_key};
    match many {
        true => encryption_keys(name, || vec![EncryptionKey::aes_256("v1", [1; 32])]),
        false => hmac_key(name, || HmacKey::sha256([7; 32])),
    }
}
pub fn datetime(text: &str) -> Value {
    ash::value::iso8601::parse_datetime(&text.replace(' ', "T")).unwrap().into()
}
/// The day on which the original wrote its files. It has read the clock while it compiled the definitions, so the
/// day is a part of what it reports.
pub fn today() -> Value {
    Value::Date(ash::value::iso8601::parse_date("2026-12-30").unwrap())
}
