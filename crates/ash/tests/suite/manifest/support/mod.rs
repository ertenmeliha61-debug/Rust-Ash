//! The application that the manifest is generated for, with all kinds of fields and types.

mod aggregates;
mod blog;
mod content;
pub mod input_parsing;
mod misc;
mod task;
mod todo;
mod todo_types;
mod user;

pub use self::input_parsing as parsing;
pub use aggregates::*;
pub use blog::*;
pub use content::*;
pub use misc::*;
pub use task::*;
pub use todo::*;
pub use todo_types::*;
pub use user::*;

use ash::context::CalculationContext;
use ash::data_layer::{DataLayer, DlQuery, Feature};
use ash::expr::{CustomExpression, Function, FunctionRef};
use ash::manifest::{Manifest, ManifestOpts};
use ash::prelude::*;
use ash::resource::calculation::Calculation;
use ash::signatures;
use std::sync::Once;

domain! {
    pub Application, name: "App.Domain";
    resources {
        resource Todo
        resource TodoComment
        resource User
        resource UserSettings
        resource OrgTodo
        resource Task
        resource NotExposed
        resource Post
        resource PostComment
        resource NoRelationshipsResource
        resource EmptyResource
        resource MapFieldResource
        resource Content
        resource Article
        resource Subscription
        resource TenantSetting
        resource parsing::Resource
        resource NestedMapResource
        resource AggregateHolder
        resource AggregateSource
        resource AggregateChild
    }
}

/// Options for the manifest of the whole application.
pub fn opts() -> ManifestOpts {
    ManifestOpts::new().domains([Application::domain()])
}
/// The manifest of the whole application, with [`JaroDistance`].
pub fn manifest() -> Manifest {
    register_jaro_distance();
    Manifest::generate(&opts())
}
pub fn register_jaro_distance() {
    static REGISTER: Once = Once::new();
    REGISTER
        .call_once(|| ash::config::update(|config| config.custom_expressions.push(&JaroDistance)));
}

/// Manifests only look at the definition of calculations, so this one computes nothing.
pub struct Nothing;
impl Calculation for Nothing {
    fn calculate(
        &self,
        records: &[Record],
        _context: &CalculationContext,
    ) -> Result<Option<Vec<Value>>> {
        Ok(Some(vec![Value::Nil; records.len()]))
    }
}

pub struct JaroDistance;
impl CustomExpression for JaroDistance {
    fn name(&self) -> Atom {
        atom!("jaro_distance")
    }
    fn arguments(&self) -> Vec<Vec<(TypeRef, Keyword)>> {
        vec![vec![("string".into(), kw! {}), ("string".into(), kw! {})]]
    }
    fn expression(&self, _data_layer: Atom, _arguments: &[Expr]) -> Option<Expr> {
        None
    }
}

/// A data layer that brings its own function.
pub struct FakeDataLayer;
impl DataLayer for FakeDataLayer {
    fn name(&self) -> Atom {
        atom!("App.FakeDataLayer")
    }
    fn can(&self, _resource: Resource, _feature: Feature<'_>) -> bool {
        false
    }
    fn functions(&self, _resource: Resource) -> Vec<FunctionRef> {
        vec![&FakeIlike]
    }
    fn resource_to_query(&self, _resource: Resource, _domain: Option<Domain>) -> DlQuery {
        DlQuery::new(())
    }
}
pub struct FakeIlike;
impl Function for FakeIlike {
    signatures! { ["string", "string"] => "boolean" }
    fn name(&self) -> Atom {
        atom!("fake_ilike")
    }
    fn predicate(&self) -> bool {
        true
    }
    fn description(&self) -> Option<&'static str> {
        Some("Like `contains`, but ignores case")
    }
}
