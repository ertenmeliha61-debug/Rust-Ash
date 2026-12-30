//! The options of `manage_relationship` with every shorthand replaced by concrete actions
//! (`Ash.Changeset.ManagedRelationshipHelpers`).

use crate::changeset::{
    JoinParams, LookupOpts, ManageOpts, OnLookup, OnMatch, OnMissing, OnNoMatch,
};
use crate::resource::{ActionType, Relationship, RelationshipType};
use crate::{Atom, Expr, Resource, Result};

/// How input is looked up and related.
#[derive(Clone, Debug, PartialEq)]
pub struct Lookup {
    /// Also update the record with the rest of the input.
    pub update: bool,
    /// A create action of the join resource for `many_to_many`, an update action of the destination
    /// for `has_many` and `has_one`. Optional for `belongs_to`.
    pub action: Option<Atom>,
    pub read_action: Atom,
    pub join_keys: JoinParams,
    pub filter: Option<Expr>,
}
#[derive(Clone, Debug, PartialEq)]
pub enum NoMatch {
    Ignore,
    Error,
    Match,
    Create(Atom),
    CreateWithJoin { action: Atom, join_action: Atom, join_keys: JoinParams },
}
#[derive(Clone, Debug, PartialEq)]
pub enum Match {
    Ignore,
    Error,
    NoMatch,
    Missing,
    Update(Atom),
    /// Updates the join record, and the destination when there is an action for it.
    UpdateWithJoin {
        action: Option<Atom>,
        join_action: Atom,
        join_keys: JoinParams,
    },
    /// The action is missing for `belongs_to`, where only the source changes.
    Unrelate(Option<Atom>),
    Destroy(Atom),
    DestroyWithJoin {
        action: Atom,
        join_action: Atom,
    },
}
#[derive(Clone, Debug, PartialEq)]
pub enum Missing {
    Ignore,
    Error,
    Unrelate(Option<Atom>),
    Destroy(Atom),
    DestroyWithJoin { action: Atom, join_action: Atom },
}
/// An action that managing a relationship can run.
#[derive(Clone, Debug, PartialEq)]
pub enum RelatedAction {
    /// On the related records.
    Destination(Atom),
    /// On the join records, with the part of the input that they get.
    Join(Atom, JoinParams),
}
/// [`ManageOpts`] for a specific relationship. Extensions can use it to find out what an argument
/// for `manage_relationship` does, for example to offer a nested form for it.
#[derive(Clone, Debug, PartialEq)]
pub struct Instructions {
    pub on_lookup: Option<Lookup>,
    pub on_no_match: NoMatch,
    pub on_match: Match,
    pub on_missing: Missing,
}

fn primary(resource: Resource, type_: ActionType) -> Result<Atom> {
    resource.require_primary_action(type_).map(|action| action.name)
}

impl Instructions {
    pub fn new(relationship: &Relationship, opts: &ManageOpts) -> Result<Self> {
        let many_to_many = relationship.type_ == RelationshipType::ManyToMany;
        let owns_foreign_key = relationship.type_ == RelationshipType::BelongsTo;
        let destination = |type_| primary(relationship.destination(), type_);
        let join = |type_| primary(relationship.through(), type_);
        let default_keys = JoinParams::Keys(opts.join_keys.clone());
        // The action that removes the relation: it destroys the join record, or clears the foreign
        // key of the destination.
        let unrelate = || -> Result<Option<Atom>> {
            if many_to_many {
                join(ActionType::Destroy).map(Some)
            } else if owns_foreign_key {
                Ok(None)
            } else {
                destination(ActionType::Update).map(Some)
            }
        };
        let unrelate_with = |action: Atom| (!owns_foreign_key).then_some(action);

        let on_no_match = match &opts.on_no_match {
            OnNoMatch::Ignore => NoMatch::Ignore,
            OnNoMatch::Error => NoMatch::Error,
            OnNoMatch::Match => NoMatch::Match,
            OnNoMatch::Create | OnNoMatch::CreateWith(_) => {
                let action = match &opts.on_no_match {
                    OnNoMatch::CreateWith(action) => *action,
                    _ => destination(ActionType::Create)?,
                };
                if many_to_many {
                    let join_action = join(ActionType::Create)?;
                    NoMatch::CreateWithJoin { action, join_action, join_keys: default_keys.clone() }
                } else {
                    NoMatch::Create(action)
                }
            }
            OnNoMatch::CreateWithJoin { action, join_action, join_params } => {
                NoMatch::CreateWithJoin {
                    action: *action,
                    join_action: *join_action,
                    join_keys: or_default(join_params, &default_keys),
                }
            }
        };

        let on_missing = match &opts.on_missing {
            OnMissing::Ignore => Missing::Ignore,
            OnMissing::Error => Missing::Error,
            OnMissing::Unrelate => Missing::Unrelate(unrelate()?),
            OnMissing::UnrelateWith(action) => Missing::Unrelate(unrelate_with(*action)),
            OnMissing::Destroy | OnMissing::DestroyWith(_) => {
                let action = match &opts.on_missing {
                    OnMissing::DestroyWith(action) => *action,
                    _ => destination(ActionType::Destroy)?,
                };
                if many_to_many {
                    Missing::DestroyWithJoin { action, join_action: join(ActionType::Destroy)? }
                } else {
                    Missing::Destroy(action)
                }
            }
            OnMissing::DestroyWithJoin { action, join_action } => {
                Missing::DestroyWithJoin { action: *action, join_action: *join_action }
            }
        };

        let on_match = match &opts.on_match {
            OnMatch::Ignore => Match::Ignore,
            OnMatch::Error => Match::Error,
            OnMatch::NoMatch => Match::NoMatch,
            OnMatch::Missing => Match::Missing,
            OnMatch::Update | OnMatch::UpdateWith(_) => {
                let action = match &opts.on_match {
                    OnMatch::UpdateWith(action) => *action,
                    _ => destination(ActionType::Update)?,
                };
                if many_to_many {
                    Match::UpdateWithJoin {
                        action: Some(action),
                        join_action: join(ActionType::Update)?,
                        join_keys: default_keys.clone(),
                    }
                } else {
                    Match::Update(action)
                }
            }
            OnMatch::UpdateWithJoin { action, join_action, join_params } => Match::UpdateWithJoin {
                action: Some(*action),
                join_action: *join_action,
                join_keys: or_default(join_params, &default_keys),
            },
            OnMatch::UpdateJoin => Match::UpdateWithJoin {
                action: None,
                join_action: join(ActionType::Update)?,
                join_keys: default_keys.clone(),
            },
            OnMatch::UpdateJoinWith { join_action, join_params } => Match::UpdateWithJoin {
                action: None,
                join_action: *join_action,
                join_keys: or_default(join_params, &default_keys),
            },
            OnMatch::Unrelate => Match::Unrelate(unrelate()?),
            OnMatch::UnrelateWith(action) => Match::Unrelate(unrelate_with(*action)),
            OnMatch::Destroy => {
                let action = destination(ActionType::Destroy)?;
                if many_to_many {
                    Match::DestroyWithJoin { action, join_action: join(ActionType::Destroy)? }
                } else {
                    Match::Destroy(action)
                }
            }
            OnMatch::DestroyWithJoin { action, join_action } => {
                Match::DestroyWithJoin { action: *action, join_action: *join_action }
            }
            OnMatch::DestroyWith(action) => {
                if many_to_many && crate::config::get().many_to_many_destroy_destination_on_match {
                    let join_action = join(ActionType::Destroy)?;
                    Match::DestroyWithJoin { action: *action, join_action }
                } else {
                    Match::Destroy(*action)
                }
            }
        };

        let lookup = |update: bool, given: &LookupOpts| -> Result<Option<Lookup>> {
            let action = match given.action {
                Some(action) => Some(action),
                None if many_to_many => Some(join(ActionType::Create)?),
                None if owns_foreign_key => None,
                None => Some(destination(ActionType::Update)?),
            };
            let read_action = match given.read_action {
                Some(action) => action,
                None => destination(ActionType::Read)?,
            };
            let join_keys = given.join_params.clone().unwrap_or_else(|| default_keys.clone());
            let filter = given.filter.clone();
            Ok(Some(Lookup { update, action, read_action, join_keys, filter }))
        };
        let on_lookup = match &opts.on_lookup {
            // `:error` is not a lookup of its own: missing records are handled by `on_no_match`.
            OnLookup::Ignore | OnLookup::Error => None,
            OnLookup::Relate => lookup(false, &LookupOpts::default())?,
            OnLookup::RelateAndUpdate => lookup(true, &LookupOpts::default())?,
            OnLookup::RelateWith(given) => lookup(false, given)?,
            OnLookup::RelateAndUpdateWith(given) => lookup(true, given)?,
        };
        Ok(Instructions { on_lookup, on_no_match, on_match, on_missing })
    }

    /// Whether the current related records have to be loaded to follow these instructions.
    pub fn must_load(&self, creating: bool, could_be_related_at_creation: bool) -> bool {
        if creating && !could_be_related_at_creation {
            return false;
        }
        let only_creates_or_ignores = matches!(self.on_match, Match::NoMatch | Match::Ignore)
            && matches!(
                self.on_no_match,
                NoMatch::Create(_) | NoMatch::CreateWithJoin { .. } | NoMatch::Ignore
            );
        !(only_creates_or_ignores && self.on_missing == Missing::Ignore)
    }
}

/// Introspection
impl Instructions {
    /// What can happen to records that are in the input.
    pub fn on_match_actions(&self, relationship: &Relationship) -> Vec<RelatedAction> {
        use RelatedAction::*;
        let many_to_many = relationship.type_ == RelationshipType::ManyToMany;
        match &self.on_match {
            Match::Ignore | Match::Error => vec![],
            Match::NoMatch if self.on_no_match == NoMatch::Match => vec![],
            Match::NoMatch => self.on_no_match_actions(relationship),
            Match::Missing => self.on_missing_actions(relationship),
            Match::Update(action) => vec![Destination(*action)],
            Match::UpdateWithJoin { action, join_action, join_keys } => {
                let destination = action.map(Destination);
                destination.into_iter().chain([Join(*join_action, join_keys.clone())]).collect()
            }
            Match::Unrelate(action) => match action {
                Some(action) if many_to_many => vec![Join(*action, JoinParams::All)],
                Some(action) if relationship.type_ != RelationshipType::BelongsTo => {
                    vec![Destination(*action)]
                }
                _ => vec![],
            },
            Match::Destroy(action) if many_to_many => vec![Join(*action, JoinParams::All)],
            Match::Destroy(action) => vec![Destination(*action)],
            Match::DestroyWithJoin { action, join_action } => {
                vec![Destination(*action), Join(*join_action, JoinParams::All)]
            }
        }
    }
    /// What can happen for input without a related record.
    pub fn on_no_match_actions(&self, relationship: &Relationship) -> Vec<RelatedAction> {
        match &self.on_no_match {
            NoMatch::Ignore | NoMatch::Error => vec![],
            NoMatch::Match if self.on_match == Match::NoMatch => vec![],
            NoMatch::Match => self.on_match_actions(relationship),
            NoMatch::Create(action) => vec![RelatedAction::Destination(*action)],
            NoMatch::CreateWithJoin { action, join_action, join_keys } => vec![
                RelatedAction::Destination(*action),
                RelatedAction::Join(*join_action, join_keys.clone()),
            ],
        }
    }
    /// What can happen to related records that are not in the input.
    pub fn on_missing_actions(&self, relationship: &Relationship) -> Vec<RelatedAction> {
        use RelatedAction::*;
        match &self.on_missing {
            Missing::Ignore | Missing::Error => vec![],
            Missing::Unrelate(action) => match (action, relationship.type_) {
                (Some(action), RelationshipType::ManyToMany) => {
                    vec![Join(*action, JoinParams::None)]
                }
                (Some(action), RelationshipType::HasOne | RelationshipType::HasMany) => {
                    vec![Destination(*action)]
                }
                _ => vec![],
            },
            Missing::Destroy(action) => vec![Destination(*action)],
            Missing::DestroyWithJoin { action, join_action } => {
                vec![Destination(*action), Join(*join_action, JoinParams::None)]
            }
        }
    }
    /// The action that relates a record that was looked up.
    pub fn on_lookup_update_action(&self, relationship: &Relationship) -> Option<RelatedAction> {
        let lookup = self.on_lookup.as_ref()?;
        let action = lookup.action?;
        match relationship.type_ {
            RelationshipType::ManyToMany => {
                Some(RelatedAction::Join(action, lookup.join_keys.clone()))
            }
            RelationshipType::BelongsTo => None,
            _ => Some(RelatedAction::Destination(action)),
        }
    }
    /// The action that records are looked up with.
    pub fn on_lookup_read_action(&self) -> Option<Atom> {
        self.on_lookup.as_ref().map(|lookup| lookup.read_action)
    }
    pub fn could_handle_missing(&self) -> bool {
        !matches!(self.on_missing, Missing::Ignore | Missing::Error)
    }
    pub fn could_lookup(&self) -> bool {
        self.on_lookup.is_some()
    }
    pub fn could_create(&self) -> bool {
        matches!(self.on_no_match, NoMatch::Create(_) | NoMatch::CreateWithJoin { .. })
            || self.on_match == Match::NoMatch
    }
    pub fn could_update(&self) -> bool {
        !matches!(self.on_match, Match::Ignore | Match::NoMatch | Match::Missing)
    }
}

fn or_default(given: &JoinParams, default: &JoinParams) -> JoinParams {
    if *given == JoinParams::None { default.clone() } else { given.clone() }
}
