//! Managing of relationships: turning nested input into actions on related records.

use crate::{AshError, Atom, DomainRef, Expr, Keyword, Map, Result, Value};

/// What to do with input that has no matching related record, but can be looked up.
#[derive(Clone, Debug, Default, PartialEq)]
pub enum OnLookup {
    #[default]
    Ignore,
    Error,
    Relate,
    RelateAndUpdate,
    /// The action on the join resource (or the destination), and further options:
    /// `{:relate, action, read_action, ..}`
    RelateWith(LookupOpts),
    RelateAndUpdateWith(LookupOpts),
}
/// How [`OnLookup`] finds and relates records.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct LookupOpts {
    /// The action that relates the record: a create action of the join resource for
    /// `many_to_many`, an update action of the destination otherwise. Defaults to the primary
    /// action.
    pub action: Option<Atom>,
    /// The action to look the record up with. Defaults to the primary read action.
    pub read_action: Option<Atom>,
    /// The input that goes to the join resource. Defaults to `join_keys`.
    pub join_params: Option<JoinParams>,
    /// Applied on top of the read action.
    pub filter: Option<crate::Expr>,
}
/// What to do with input that has no matching related record.
#[derive(Clone, Debug, Default, PartialEq)]
pub enum OnNoMatch {
    #[default]
    Ignore,
    Error,
    Create,
    CreateWith(Atom),
    /// The create action, the create action of the join resource, and its params.
    CreateWithJoin {
        action: Atom,
        join_action: Atom,
        join_params: JoinParams,
    },
    Match,
}
/// What to do with input that matches a related record.
#[derive(Clone, Debug, Default, PartialEq)]
pub enum OnMatch {
    #[default]
    Ignore,
    Update,
    UpdateWith(Atom),
    UpdateWithJoin {
        action: Atom,
        join_action: Atom,
        join_params: JoinParams,
    },
    UpdateJoin,
    UpdateJoinWith {
        join_action: Atom,
        join_params: JoinParams,
    },
    Error,
    NoMatch,
    Missing,
    Unrelate,
    UnrelateWith(Atom),
    Destroy,
    DestroyWith(Atom),
    /// Many to many: the destroy action of the destination, and the one of the join resource.
    DestroyWithJoin {
        action: Atom,
        join_action: Atom,
    },
}
/// What to do with related records that are not in the input.
#[derive(Clone, Debug, Default, PartialEq)]
pub enum OnMissing {
    #[default]
    Ignore,
    Error,
    Unrelate,
    UnrelateWith(Atom),
    Destroy,
    DestroyWith(Atom),
    DestroyWithJoin {
        action: Atom,
        join_action: Atom,
    },
}
/// The input keys that go to the join resource.
#[derive(Clone, Debug, Default, PartialEq)]
pub enum JoinParams {
    #[default]
    None,
    All,
    Keys(Vec<Atom>),
}
/// Presets of [`ManageOpts`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ManageType {
    /// Looks records up and relates them: `on_lookup: :relate, on_no_match: :error`.
    Append,
    /// Relates exactly the given records:
    /// `on_lookup: :relate, on_no_match: :error, on_missing: :unrelate`.
    AppendAndRemove,
    /// Unrelates records: `on_match: :unrelate, on_no_match: :error`.
    Remove,
    /// Makes the related records look like the input:
    /// `on_no_match: :create, on_match: :update, on_missing: :destroy`.
    DirectControl,
    /// Creates related records: `on_no_match: :create`.
    Create,
}
/// The `eager_validate_with` and similar domain options, and everything else that controls
/// `manage_relationship`.
#[derive(Clone, PartialEq)]
pub struct ManageOpts {
    /// Sets the `on_*` options that were left at `Ignore`. Use [`ManageOpts::of_type`] to start
    /// from a preset, but ignore something that it does not.
    pub type_: Option<ManageType>,
    /// Authorize reading and changing related records, if the action itself is authorized.
    pub authorize: bool,
    /// Checks that the records referred to exist before the action runs, with this domain.
    pub eager_validate_with: Option<DomainRef>,
    pub on_no_match: OnNoMatch,
    /// The field to set when an input is a plain value. Defaults to the primary key.
    pub value_is_key: Option<Atom>,
    /// Set on the input: the field that holds the position in the list.
    pub order_is_key: Option<Atom>,
    pub identity_priority: Option<Vec<Atom>>,
    /// How related records are recognized. Defaults to `_primary_key`, and the identity of the
    /// field in `value_is_key`.
    pub use_identities: Option<Vec<Atom>>,
    pub on_lookup: OnLookup,
    pub on_match: OnMatch,
    pub on_missing: OnMissing,
    /// Errors are placed under this name instead of the relationship.
    pub error_path: Option<Vec<Value>>,
    pub join_keys: Vec<Atom>,
    pub meta: Map,
    pub ignore: bool,
    pub debug: bool,
    /// Create related records with bulk actions. Error paths may then not point at the exact input.
    pub bulk: bool,
    /// Like `eager_validate_with`, with the domain of the destination.
    pub eager_validate: bool,
    /// `false` leaves the position of the input out of error paths. That is for callers whose input
    /// is not a list.
    pub inputs_was_list: Option<bool>,
    /// Set once the part that has to happen before the action is done.
    #[doc(hidden)]
    pub handled: bool,
}
impl From<ManageType> for ManageOpts {
    fn from(type_: ManageType) -> Self {
        ManageOpts::of_type(type_)
    }
}
impl Default for ManageOpts {
    fn default() -> Self {
        ManageOpts {
            type_: None,
            authorize: true,
            eager_validate_with: None,
            on_no_match: OnNoMatch::Ignore,
            value_is_key: None,
            order_is_key: None,
            identity_priority: None,
            use_identities: None,
            on_lookup: OnLookup::Ignore,
            on_match: OnMatch::Ignore,
            on_missing: OnMissing::Ignore,
            error_path: None,
            join_keys: vec![],
            meta: Map::new(),
            ignore: false,
            debug: false,
            bulk: false,
            eager_validate: false,
            inputs_was_list: None,
            handled: false,
        }
    }
}

impl ManageOpts {
    const NAMES: [&str; 18] = [
        "type",
        "authorize?",
        "eager_validate_with",
        "eager_validate?",
        "on_no_match",
        "value_is_key",
        "order_is_key",
        "identity_priority",
        "use_identities",
        "on_lookup",
        "on_match",
        "on_missing",
        "error_path",
        "join_keys",
        "meta",
        "ignore?",
        "debug?",
        "bulk?",
    ];
    /// The options that a preset stands for.
    pub fn of_type(type_: ManageType) -> Self {
        let mut opts = ManageOpts::default();
        opts.apply_type(type_);
        opts
    }
    fn apply_type(&mut self, type_: ManageType) {
        let (on_lookup, on_no_match, on_match, on_missing) = match type_ {
            ManageType::Append => {
                (OnLookup::Relate, OnNoMatch::Error, OnMatch::Ignore, OnMissing::Ignore)
            }
            ManageType::AppendAndRemove => {
                (OnLookup::Relate, OnNoMatch::Error, OnMatch::Ignore, OnMissing::Unrelate)
            }
            ManageType::Remove => {
                (OnLookup::Ignore, OnNoMatch::Error, OnMatch::Unrelate, OnMissing::Ignore)
            }
            ManageType::DirectControl => {
                (OnLookup::Ignore, OnNoMatch::Create, OnMatch::Update, OnMissing::Destroy)
            }
            ManageType::Create => {
                (OnLookup::Ignore, OnNoMatch::Create, OnMatch::Ignore, OnMissing::Ignore)
            }
        };
        if self.on_lookup == OnLookup::Ignore {
            self.on_lookup = on_lookup;
        }
        if self.on_no_match == OnNoMatch::Ignore {
            self.on_no_match = on_no_match;
        }
        if self.on_match == OnMatch::Ignore {
            self.on_match = on_match;
        }
        if self.on_missing == OnMissing::Ignore {
            self.on_missing = on_missing;
        }
    }
    /// Replaces `type_` by the options that it stands for.
    pub(crate) fn expand_type(mut self) -> Self {
        if let Some(type_) = self.type_.take() {
            self.apply_type(type_);
        }
        self
    }

    /// Reads the options of the DSL, such as
    /// `type: :append, on_lookup: {:relate, :link, :find}`.
    pub fn from_keyword(options: &Keyword) -> Result<Self> {
        let mut opts = match options.get("type") {
            None | Some(Value::Nil) => ManageOpts::default(),
            Some(value) => ManageOpts::of_type(match value.as_text().unwrap_or_default() {
                "append" => ManageType::Append,
                "append_and_remove" => ManageType::AppendAndRemove,
                "remove" => ManageType::Remove,
                "direct_control" => ManageType::DirectControl,
                "create" => ManageType::Create,
                _ => {
                    return Err(invalid(
                        "type",
                        value,
                        "one of [:append_and_remove, :append, :remove, :direct_control, :create]",
                    ));
                }
            }),
        };
        for (name, value) in options {
            let bool = || value.as_bool().ok_or_else(|| invalid(name, value, "boolean"));
            let atom = || match value {
                Value::Nil => Ok(None),
                value => value.as_atom().map(Some).ok_or_else(|| invalid(name, value, "atom")),
            };
            match name.as_str() {
                "type" => {}
                "authorize?" => opts.authorize = bool()?,
                "eager_validate_with" => {
                    opts.eager_validate_with = match value {
                        Value::Nil | Value::Bool(false) => None,
                        Value::Domain(domain) => Some((*domain).into()),
                        value => {
                            let domain = match value {
                                Value::Opaque(domain) => domain.downcast_ref::<DomainRef>(),
                                _ => None,
                            };
                            Some(*domain.ok_or_else(|| invalid(name, value, "a domain"))?)
                        }
                    }
                }
                "eager_validate?" => opts.eager_validate = bool()?,
                "on_no_match" => opts.on_no_match = on_no_match(value)?,
                "on_lookup" => opts.on_lookup = on_lookup(value)?,
                "on_match" => opts.on_match = on_match(value)?,
                "on_missing" => opts.on_missing = on_missing(value)?,
                "value_is_key" => opts.value_is_key = atom()?,
                "order_is_key" => opts.order_is_key = atom()?,
                "identity_priority" => opts.identity_priority = Some(atoms(name, value)?),
                "use_identities" => opts.use_identities = Some(atoms(name, value)?),
                "join_keys" => opts.join_keys = atoms(name, value)?,
                "error_path" => opts.error_path = Some(value.clone().wrap_list()),
                "meta" => {
                    opts.meta = match value {
                        Value::Keyword(meta) => Map::from(&**meta),
                        Value::Map(meta) => (**meta).clone(),
                        value => Map::new().with("meta", value.clone()),
                    };
                    let was_list = opts.meta.get_atom("inputs_was_list?");
                    opts.inputs_was_list = was_list.and_then(Value::as_bool);
                }
                "ignore?" => opts.ignore = bool()?,
                "debug?" => opts.debug = bool()?,
                "bulk?" => opts.bulk = bool()?,
                _ => {
                    return Err(AshError::framework(format!(
                        "unknown options [{name:?}], valid options are: {:?}",
                        ManageOpts::NAMES.map(Atom::new)
                    )));
                }
            }
        }
        Ok(opts)
    }
}

fn invalid(name: impl Into<Atom>, value: &Value, expected: &str) -> AshError {
    AshError::framework(format!(
        "invalid value for {:?} option: expected {expected}, got: {value:?}",
        name.into()
    ))
}
fn atoms(name: &Atom, value: &Value) -> Result<Vec<Atom>> {
    let items = value.clone().wrap_list();
    let atoms: Option<Vec<Atom>> = items.iter().map(Value::as_atom).collect();
    atoms.ok_or_else(|| invalid(name, value, "list of atoms"))
}
/// An instruction such as `:create` or `{:create, :action, ..}`: its name and arguments.
fn instruction(value: &Value) -> Option<(&str, &[Value])> {
    match value {
        Value::Tuple(items) => {
            let (name, args) = items.split_first()?;
            Some((name.as_atom()?.as_str(), args))
        }
        value => Some((value.as_atom()?.as_str(), &[])),
    }
}
fn join_params(value: &Value) -> Option<JoinParams> {
    match value {
        Value::Nil => Some(JoinParams::None),
        Value::Atom(all) if *all == "*" => Some(JoinParams::All),
        value => {
            let keys: Option<Vec<Atom>> = value.as_list()?.iter().map(Value::as_atom).collect();
            let keys = keys?;
            let all = keys.iter().any(|key| *key == "*");
            Some(if all { JoinParams::All } else { JoinParams::Keys(keys) })
        }
    }
}
fn on_no_match(value: &Value) -> Result<OnNoMatch> {
    let parse = || {
        Some(match instruction(value)? {
            ("ignore", []) => OnNoMatch::Ignore,
            ("error", []) => OnNoMatch::Error,
            ("match", []) => OnNoMatch::Match,
            ("create", []) => OnNoMatch::Create,
            ("create", [action]) => OnNoMatch::CreateWith(action.as_atom()?),
            ("create", [action, join_action]) => OnNoMatch::CreateWithJoin {
                action: action.as_atom()?,
                join_action: join_action.as_atom()?,
                join_params: JoinParams::None,
            },
            ("create", [action, join_action, params]) => OnNoMatch::CreateWithJoin {
                action: action.as_atom()?,
                join_action: join_action.as_atom()?,
                join_params: join_params(params)?,
            },
            _ => return None,
        })
    };
    parse().ok_or_else(|| {
        let expected = "`:ignore`, `:match`, `:create`, `{:create, ..}` or `:error`";
        invalid("on_no_match", value, expected)
    })
}
fn on_match(value: &Value) -> Result<OnMatch> {
    let parse = || {
        Some(match instruction(value)? {
            ("ignore", []) => OnMatch::Ignore,
            ("error", []) => OnMatch::Error,
            ("no_match", []) => OnMatch::NoMatch,
            ("missing", []) => OnMatch::Missing,
            ("update", []) => OnMatch::Update,
            ("update", [action]) => OnMatch::UpdateWith(action.as_atom()?),
            ("update", [action, join_action]) => OnMatch::UpdateWithJoin {
                action: action.as_atom()?,
                join_action: join_action.as_atom()?,
                join_params: JoinParams::None,
            },
            ("update", [action, join_action, params]) => OnMatch::UpdateWithJoin {
                action: action.as_atom()?,
                join_action: join_action.as_atom()?,
                join_params: join_params(params)?,
            },
            ("update_join", []) => OnMatch::UpdateJoin,
            ("update_join", [join_action]) => OnMatch::UpdateJoinWith {
                join_action: join_action.as_atom()?,
                join_params: JoinParams::None,
            },
            ("update_join", [join_action, params]) => OnMatch::UpdateJoinWith {
                join_action: join_action.as_atom()?,
                join_params: join_params(params)?,
            },
            ("unrelate", []) => OnMatch::Unrelate,
            ("unrelate", [action]) => OnMatch::UnrelateWith(action.as_atom()?),
            ("destroy", []) => OnMatch::Destroy,
            ("destroy", [action]) => OnMatch::DestroyWith(action.as_atom()?),
            ("destroy", [action, join_action]) => OnMatch::DestroyWithJoin {
                action: action.as_atom()?,
                join_action: join_action.as_atom()?,
            },
            _ => return None,
        })
    };
    parse().ok_or_else(|| {
        let expected = "`:ignore`, `:update`, `:update_join`, `:destroy`, `:unrelate` (possibly in                         a tuple with action names), `:no_match`, `:missing` or `:error`";
        invalid("on_match", value, expected)
    })
}
fn on_missing(value: &Value) -> Result<OnMissing> {
    let parse = || {
        Some(match instruction(value)? {
            ("ignore", []) => OnMissing::Ignore,
            ("error", []) => OnMissing::Error,
            ("unrelate", []) => OnMissing::Unrelate,
            ("unrelate", [action]) => OnMissing::UnrelateWith(action.as_atom()?),
            ("destroy", []) => OnMissing::Destroy,
            ("destroy", [action]) => OnMissing::DestroyWith(action.as_atom()?),
            ("destroy", [action, join_action]) => OnMissing::DestroyWithJoin {
                action: action.as_atom()?,
                join_action: join_action.as_atom()?,
            },
            _ => return None,
        })
    };
    parse().ok_or_else(|| {
        let expected =
            "`:ignore`, `:destroy`, `{:destroy, ..}`, `:unrelate`, `{:unrelate, ..}` or `:error`";
        invalid("on_missing", value, expected)
    })
}
fn on_lookup(value: &Value) -> Result<OnLookup> {
    let parse = || {
        let (name, args) = instruction(value)?;
        let update = match name {
            "ignore" if args.is_empty() => return Some(OnLookup::Ignore),
            "error" if args.is_empty() => return Some(OnLookup::Error),
            "relate" => false,
            "relate_and_update" => true,
            _ => return None,
        };
        if args.is_empty() {
            return Some(if update { OnLookup::RelateAndUpdate } else { OnLookup::Relate });
        }
        let mut opts = LookupOpts { action: args[0].as_atom(), ..Default::default() };
        if opts.action.is_none() && !args[0].is_nil() {
            return None;
        }
        match args.get(1) {
            None | Some(Value::Nil) => {}
            Some(Value::Atom(read_action)) => opts.read_action = Some(*read_action),
            Some(filter) => opts.filter = Some(lookup_filter(filter)?),
        }
        if let Some(params) = args.get(2) {
            opts.join_params = Some(join_params(params)?);
        }
        if args.len() > 3 {
            return None;
        }
        Some(if update { OnLookup::RelateAndUpdateWith(opts) } else { OnLookup::RelateWith(opts) })
    };
    parse().ok_or_else(|| {
        let expected = "`:ignore`, `:relate`, `:relate_and_update`, or one of them in a tuple with action names";
        invalid("on_lookup", value, expected)
    })
}
/// The filter of a lookup: an expression, or a keyword list of fields and their values.
fn lookup_filter(value: &Value) -> Option<Expr> {
    match value {
        Value::Expr(expr) => Some((**expr).clone()),
        Value::Keyword(fields) => fields
            .iter()
            .map(|(name, value)| Expr::field(*name).eq(value))
            .reduce(|left, right| left.and(right)),
        _ => None,
    }
}

/// Input for a relationship: records, maps, or primary key values, as a list or on their own.
#[derive(Clone, Debug)]
pub struct ManagedInput(pub Value);
impl<T: Into<Value>> From<T> for ManagedInput {
    fn from(value: T) -> Self {
        ManagedInput(value.into())
    }
}
