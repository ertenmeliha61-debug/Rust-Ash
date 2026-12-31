//! The `Debug` output.

use super::*;
use crate::Keyword;
use std::fmt;

/// Options of the DSL as they are written there: `:relate`, or `{:relate, :link}` with details.
fn option(name: &str, details: &[Value]) -> Value {
    let name = Value::atom(name);
    if details.is_empty() { name } else { Value::tuple([name].iter().chain(details).cloned()) }
}
impl From<&JoinParams> for Value {
    fn from(params: &JoinParams) -> Self {
        match params {
            JoinParams::None => Value::list([Value::Nil; 0]),
            JoinParams::All => Value::atom("all"),
            JoinParams::Keys(keys) => Value::list(keys.iter().copied()),
        }
    }
}
impl From<&OnLookup> for Value {
    fn from(on_lookup: &OnLookup) -> Self {
        let details = |opts: &LookupOpts| -> Vec<Value> {
            let filter = opts.filter.clone().map(Value::expr);
            let mut details = vec![
                opts.action.into(),
                opts.read_action.map(Value::from).or(filter).into(),
                opts.join_params.as_ref().map(Value::from).into(),
            ];
            while details.last().is_some_and(Value::is_nil) {
                details.pop();
            }
            details
        };
        match on_lookup {
            OnLookup::Ignore => option("ignore", &[]),
            OnLookup::Error => option("error", &[]),
            OnLookup::Relate => option("relate", &[]),
            OnLookup::RelateAndUpdate => option("relate_and_update", &[]),
            OnLookup::RelateWith(opts) => option("relate", &details(opts)),
            OnLookup::RelateAndUpdateWith(opts) => option("relate_and_update", &details(opts)),
        }
    }
}
impl From<&OnNoMatch> for Value {
    fn from(on_no_match: &OnNoMatch) -> Self {
        match on_no_match {
            OnNoMatch::Ignore => option("ignore", &[]),
            OnNoMatch::Error => option("error", &[]),
            OnNoMatch::Match => option("match", &[]),
            OnNoMatch::Create => option("create", &[]),
            OnNoMatch::CreateWith(action) => option("create", &[(*action).into()]),
            OnNoMatch::CreateWithJoin { action, join_action, join_params } => {
                option("create", &[(*action).into(), (*join_action).into(), join_params.into()])
            }
        }
    }
}
impl From<&OnMatch> for Value {
    fn from(on_match: &OnMatch) -> Self {
        match on_match {
            OnMatch::Ignore => option("ignore", &[]),
            OnMatch::Error => option("error", &[]),
            OnMatch::NoMatch => option("no_match", &[]),
            OnMatch::Missing => option("missing", &[]),
            OnMatch::Update => option("update", &[]),
            OnMatch::UpdateWith(action) => option("update", &[(*action).into()]),
            OnMatch::UpdateWithJoin { action, join_action, join_params } => {
                option("update", &[(*action).into(), (*join_action).into(), join_params.into()])
            }
            OnMatch::UpdateJoin => option("update_join", &[]),
            OnMatch::UpdateJoinWith { join_action, join_params } => {
                option("update_join", &[(*join_action).into(), join_params.into()])
            }
            OnMatch::Unrelate => option("unrelate", &[]),
            OnMatch::UnrelateWith(action) => option("unrelate", &[(*action).into()]),
            OnMatch::Destroy => option("destroy", &[]),
            OnMatch::DestroyWith(action) => option("destroy", &[(*action).into()]),
            OnMatch::DestroyWithJoin { action, join_action } => {
                option("destroy", &[(*action).into(), (*join_action).into()])
            }
        }
    }
}
impl From<&OnMissing> for Value {
    fn from(on_missing: &OnMissing) -> Self {
        match on_missing {
            OnMissing::Ignore => option("ignore", &[]),
            OnMissing::Error => option("error", &[]),
            OnMissing::Unrelate => option("unrelate", &[]),
            OnMissing::UnrelateWith(action) => option("unrelate", &[(*action).into()]),
            OnMissing::Destroy => option("destroy", &[]),
            OnMissing::DestroyWith(action) => option("destroy", &[(*action).into()]),
            OnMissing::DestroyWithJoin { action, join_action } => {
                option("destroy", &[(*action).into(), (*join_action).into()])
            }
        }
    }
}
/// The options as a keyword list, without those that are not set.
impl fmt::Debug for ManageOpts {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let atoms = |names: &Vec<Atom>| Value::list(names.iter().copied());
        let mut options = Keyword::new();
        let mut set = |name: &str, value: Option<Value>| {
            if let Some(value) = value {
                options.put(name, value);
            }
        };
        set("authorize?", Some(self.authorize.into()));
        set("eager_validate?", Some(self.eager_validate.into()));
        let domain =
            self.eager_validate_with.as_ref().map(|domain| Atom::new(&format!("{domain:?}")));
        set("eager_validate_with", Some(domain.map_or(false.into(), Value::from)));
        set("on_no_match", Some((&self.on_no_match).into()));
        set("value_is_key", self.value_is_key.map(Value::from));
        set("order_is_key", self.order_is_key.map(Value::from));
        set("identity_priority", self.identity_priority.as_ref().map(atoms));
        set("use_identities", self.use_identities.as_ref().map(atoms));
        set("on_lookup", Some((&self.on_lookup).into()));
        set("on_match", Some((&self.on_match).into()));
        set("on_missing", Some((&self.on_missing).into()));
        set("error_path", self.error_path.clone().map(Value::list));
        set("join_keys", Some(&self.join_keys).filter(|keys| !keys.is_empty()).map(atoms));
        let meta = self.meta.iter().map(|(name, value)| Value::tuple([name, value]));
        set("meta", (!self.meta.is_empty()).then(|| Value::list(meta)));
        set("ignore?", Some(self.ignore.into()));
        set("debug?", Some(self.debug.into()));
        set("bulk?", Some(self.bulk.into()));
        write!(f, "{options:?}")
    }
}

struct Pairs<'a>(&'a [(Atom, String)]);
impl fmt::Display for Pairs<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("[")?;
        for (i, (name, value)) in self.0.iter().enumerate() {
            if i > 0 {
                f.write_str(", ")?;
            }
            write!(f, "{name}: {value}")?;
        }
        f.write_str("]")
    }
}
struct Managed<'a>(&'a [(Vec<Value>, ManageOpts)]);
impl fmt::Debug for Managed<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let inputs = self.0.iter().map(|(input, opts)| format!("{{{input:?}, {opts:?}}}"));
        write!(f, "[{}]", inputs.collect::<Vec<_>>().join(", "))
    }
}
struct Named<'a, V>(&'a IndexMap<Atom, V>);
impl<V: fmt::Debug> fmt::Debug for Named<'_, V> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut entries: Vec<_> = self.0.iter().collect();
        entries.sort_by_key(|(name, _)| **name);
        f.write_str("%{")?;
        for (i, (name, value)) in entries.into_iter().enumerate() {
            if i > 0 {
                f.write_str(", ")?;
            }
            write!(f, "{name}: {value:?}")?;
        }
        f.write_str("}")
    }
}

impl fmt::Debug for Changeset {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut parts: Vec<String> = vec![];
        if let Some(domain) = self.domain {
            parts.push(format!("domain: {domain:?}"));
        }
        parts.push(format!("action_type: {:?}", self.action_type.as_atom()));
        if let Some(action) = &self.action {
            parts.push(format!("action: {:?}", action.name));
        }
        if self.tenant.is_some() {
            parts.push(format!("tenant: {:?}", self.to_tenant.clone().unwrap_or_default()));
        }
        let sensitive = self.resource.sensitive_fields();
        let shown = |(name, value): (&Atom, &Value)| {
            let is_sensitive = sensitive.contains(name) && !value.is_nil();
            (*name, if is_sensitive { redact(value.clone()) } else { value.clone() })
        };
        let attributes: IndexMap<Atom, Value> = self.attributes.iter().map(shown).collect();
        parts.push(format!("attributes: {:?}", Named(&attributes)));
        if !self.atomics.is_empty() {
            let shown = |(name, expr): &(Atom, Expr)| match sensitive.contains(name) {
                true if !crate::config::show_sensitive() => (*name, REDACTED.to_owned()),
                _ => (*name, format!("{expr:?}")),
            };
            let atomics: Vec<_> = self.atomics.iter().map(shown).collect();
            parts.push(format!("atomics: {}", Pairs(&atomics)));
        }
        let relationships: IndexMap<Atom, Managed> =
            self.relationships.iter().map(|(name, inputs)| (*name, Managed(inputs))).collect();
        parts.push(format!("relationships: {:?}", Named(&relationships)));
        if let Some(action) = self.action.as_ref().filter(|a| !a.arguments.is_empty()) {
            let mut arguments = Map::new();
            for argument in &action.arguments {
                if let Some(value) = self.fetch_argument(argument.name) {
                    let value = if argument.sensitive { redact(value) } else { value };
                    arguments.put(argument.name, value);
                }
            }
            parts.push(format!("arguments: {arguments:?}"));
        }
        parts.push(format!("errors: {:?}", self.errors));
        if let Some(filter) = self.filter.as_ref().filter(|filter| !filter.is_empty()) {
            parts.push(format!("filter: {filter:?}"));
        }
        parts.push(match &self.data {
            ChangesetData::Record(record) => format!("data: {record:?}"),
            ChangesetData::NotAvailable => {
                "data: %Ash.Changeset.OriginalDataNotAvailable{reason: :atomic_query_update}".into()
            }
        });
        if !self.context.is_empty() {
            parts.push(format!("context: {:?}", self.context));
        }
        parts.push(format!("valid?: {}", self.valid));
        if let Some(select) = &self.select {
            parts.push(format!("select: {select:?}"));
        }
        if !self.load.is_empty() {
            parts.push(format!("load: {:?}", self.load.to_value()));
        }
        write!(f, "#Ash.Changeset<{}>", parts.join(", "))
    }
}

const REDACTED: &str = "**redacted**";
/// Hides a sensitive value, unless the configuration says otherwise.
pub(crate) fn redact(value: Value) -> Value {
    if crate::config::show_sensitive() { value } else { Value::str(REDACTED) }
}
