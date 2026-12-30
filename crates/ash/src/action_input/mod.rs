//! Action inputs: the input and hooks of a generic action.
//!
//! [`ActionInput::for_action`] casts the arguments, and runs the preparations and validations of the
//! action. [`crate::run_action`] runs it:
//! ```
//! use ash::prelude::*;
//! # resource! {
//! #     pub Post, domain: Blog, data_layer: Ets;
//! #     attributes {
//! #         uuid_primary_key :id
//! #         attribute :title, :string, public?: true, allow_nil?: false
//! #         attribute :score, :integer, public?: true, default: 0
//! #     }
//! #     relationships { has_many :comments, Comment, public?: true }
//! #     actions {
//! #         defaults [:read, :destroy, create: :*, update: :*]
//! #         read :search {
//! #             argument :text, :string
//! #             filter expr(contains(title, ^arg(:text)))
//! #         }
//! #         action :publish_all, :integer {
//! #             argument :limit, :integer, constraints: [min: 1]
//! #             run |input, _| Ok(input.get_argument("limit"))
//! #         }
//! #     }
//! # }
//! # resource! {
//! #     pub Comment, domain: Blog, data_layer: Ets;
//! #     attributes { uuid_primary_key :id  attribute :body, :string, public?: true }
//! #     relationships { belongs_to :post, Post, public?: true }
//! #     actions { defaults [:read, create: :*] }
//! # }
//! # domain! { pub Blog; resources { resource Post  resource Comment } }
//!
//! # fn main() -> ash::Result<()> {
//! let input = ActionInput::for_action(Post, "publish_all", map! { limit: 0 }, ());
//! assert!(!input.valid);
//!
//! let input = ActionInput::for_action(Post, "publish_all", map! { limit: "20" }, ());
//! assert_eq!(ash::run_action(input, ())?, 20.into());
//! # Ok(())
//! # }
//! ```

mod api;
mod build;
mod hooks;

use crate::changeset::{AfterAction, BeforeAction, PrivateContext, redact};
use crate::error::AshError;
use crate::load::LoadStatement;
use crate::resource::Action;
use crate::temporal::AsOf;
use crate::{Atom, Domain, Map, Resource, Result, Value};
use indexmap::IndexMap;
use std::collections::HashSet;
use std::sync::Arc;

/// Which hooks of an action input run at the moment.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub enum InputPhase {
    #[default]
    Pending,
    BeforeAction,
    AfterAction,
    AfterTransaction,
}

/// See [`ActionInput::before_action`].
pub type InputBeforeActionFn = Arc<dyn Fn(ActionInput) -> BeforeAction<ActionInput> + Send + Sync>;
/// See [`ActionInput::after_action`].
pub type InputAfterActionFn =
    Arc<dyn Fn(&ActionInput, Value) -> Result<AfterAction<Value>> + Send + Sync>;
/// See [`ActionInput::before_transaction`].
pub type InputBeforeTransactionFn = Arc<dyn Fn(ActionInput) -> Result<ActionInput> + Send + Sync>;
/// See [`ActionInput::after_transaction`].
pub type InputAfterTransactionFn =
    Arc<dyn Fn(&ActionInput, Result<Value>) -> Result<Value> + Send + Sync>;
/// See [`ActionInput::around_transaction`].
pub type InputAroundTransactionFn = Arc<
    dyn Fn(ActionInput, &mut dyn FnMut(ActionInput) -> Result<Value>) -> Result<Value>
        + Send
        + Sync,
>;
/// See [`ActionInput::handle_errors`].
pub type InputHandleErrorsFn = Arc<dyn Fn(&ActionInput, AshError) -> Vec<AshError> + Send + Sync>;

/// See the [module documentation](self).
#[derive(Clone)]
pub struct ActionInput {
    pub resource: Resource,
    pub domain: Option<Domain>,
    /// The action that the input is for, once it was built for one.
    pub action: Option<Arc<Action>>,
    /// Cast arguments.
    pub arguments: IndexMap<Atom, Value>,
    /// The raw input.
    pub params: Map,
    /// Information for preparations, checks and so on. See [`ActionInput::set_context`].
    pub context: Map,
    /// The part of the context that Ash manages: the actor, and whether to authorize, for example.
    pub private: Box<PrivateContext>,
    /// The tenant as it was given.
    pub tenant: Option<Value>,
    /// The tenant after [`crate::tenant::to_tenant`].
    pub to_tenant: Option<Value>,
    /// The time that [temporal](crate::temporal) resources are used at.
    pub as_of: Option<AsOf>,
    /// Loaded on the result, when it is a record or records.
    pub load: LoadStatement,
    /// Everything that is wrong so far.
    pub errors: Vec<AshError>,
    /// Whether there are no errors.
    pub valid: bool,
    /// The input that has an error.
    pub invalid_keys: HashSet<Atom>,
    /// See [`ActionInput::handle_errors`].
    pub handle_errors: Option<InputHandleErrorsFn>,
    /// Which hooks run at the moment.
    pub phase: InputPhase,
    /// The hooks that run right before the action, in order.
    pub before_action: Vec<InputBeforeActionFn>,
    /// The hooks that run on the result, in order.
    pub after_action: Vec<InputAfterActionFn>,
    /// The hooks that run before the transaction starts, in order.
    pub before_transaction: Vec<InputBeforeTransactionFn>,
    /// The hooks that run after the transaction, whether it succeeded or not, in order.
    pub after_transaction: Vec<InputAfterTransactionFn>,
    /// The hooks that run around the transaction.
    pub around_transaction: Vec<InputAroundTransactionFn>,
}
/// Like queries and changesets: without the values of sensitive arguments.
impl std::fmt::Debug for ActionInput {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let mut parts = vec![format!("resource: {:?}", self.resource)];
        if let Some(action) = &self.action {
            parts.push(format!("action: {:?}", action.name));
        }
        if let Some(tenant) = &self.to_tenant {
            parts.push(format!("tenant: {tenant:?}"));
        }
        let arguments = self.action.iter().flat_map(|action| &action.arguments);
        let arguments: Map = arguments
            .filter_map(|argument| {
                let value = self.arguments.get(&argument.name)?.clone();
                let is_sensitive = argument.sensitive;
                Some((argument.name, if is_sensitive { redact(value) } else { value }))
            })
            .collect();
        if !arguments.is_empty() {
            parts.push(format!("arguments: {arguments:?}"));
        }
        if !self.errors.is_empty() {
            parts.push(format!("errors: {:?}", self.errors));
        }
        parts.push(format!("valid?: {}", self.valid));
        write!(f, "#Ash.ActionInput<{}>", parts.join(", "))
    }
}
