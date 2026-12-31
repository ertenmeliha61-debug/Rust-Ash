use super::Type;
use crate::resource::ActionType;
use crate::{Atom, Labels, Map};

/// An action that clients can call.
#[derive(Clone, Debug, PartialEq)]
pub struct Entrypoint {
    pub resource: crate::Resource,
    pub action: Action,
    /// From [`ActionEntrypoint::config`](super::ActionEntrypoint::config). Not part of the JSON.
    pub config: Map,
    pub custom: Map,
}

/// The signature of an action.
#[derive(Clone, Debug, PartialEq)]
pub struct Action {
    pub name: Atom,
    pub type_: ActionType,
    pub description: Option<String>,
    /// What it is called in the languages of people.
    pub labels: Labels,
    pub primary: bool,
    /// Whether a read action returns at most one record.
    pub get: bool,
    /// The accepted attributes, and then the arguments. They already reflect the options of the
    /// action, such as `require_attributes` and `allow_nil_input`.
    pub inputs: Vec<Argument>,
    pub metadata: Vec<Metadata>,
    /// The result of a generic action. Other actions return their resource.
    pub returns: Option<Type>,
    pub pagination: Option<Pagination>,
    pub custom: Map,
}
impl Action {
    pub fn input(&self, name: impl Into<Atom>) -> Option<&Argument> {
        let name = name.into();
        self.inputs.iter().find(|input| input.name == name)
    }
}

/// An input of an action, or an argument of a calculation.
///
/// Use `required` to find out whether a value has to be given at all. It does not follow from
/// `allow_nil` and `has_default`: updates usually do not require attributes that can not be `nil`.
#[derive(Clone, Debug, PartialEq)]
pub struct Argument {
    pub name: Atom,
    pub type_: Type,
    pub allow_nil: bool,
    pub has_default: bool,
    /// `None` for arguments of calculations.
    pub required: Option<bool>,
    pub description: Option<String>,
    /// What it is called in the languages of people.
    pub labels: Labels,
    pub sensitive: bool,
    pub custom: Map,
}

/// Something that an action returns in addition to its result.
#[derive(Clone, Debug, PartialEq)]
pub struct Metadata {
    pub name: Atom,
    pub type_: Type,
    pub allow_nil: bool,
    pub description: Option<String>,
    pub custom: Map,
}

/// How the results of a read action can be paginated.
#[derive(Clone, Debug, PartialEq)]
pub struct Pagination {
    pub offset: bool,
    pub keyset: bool,
    pub required: bool,
    pub countable: bool,
    pub default_limit: Option<usize>,
    pub max_page_size: Option<usize>,
    pub custom: Map,
}
