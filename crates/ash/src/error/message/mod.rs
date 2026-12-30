//! Rendering of errors.

mod explanations;

use super::{AshError, ErrorClass, ErrorKind};
use crate::resource::Action;
use crate::{Atom, Keyword, Resource, Value};
use explanations::{
    cannot_filter_creates, invalid_dsl, invalid_load_query, no_such_input, non_streamable_action,
    not_temporal_safe, pending_codegen,
};
use std::fmt::{self, Write as _};

/// Replaces `%{name}` with the variable of that name, as `inspect/1` shows it: strings are quoted.
pub(crate) fn interpolate(message: &str, vars: &Keyword) -> String {
    if !message.contains("%{") {
        return message.to_owned();
    }
    let mut out = message.to_owned();
    for (key, value) in vars {
        let pattern = format!("%{{{key}}}");
        if out.contains(&pattern) {
            out = out.replace(&pattern, &format!("{value:?}"));
        }
    }
    out
}

/// Access to the fields of an error, by how they are shown.
struct Fields<'a>(&'a AshError);
impl Fields<'_> {
    /// The field, unless it is `nil`.
    fn get(&self, name: &str) -> Option<&Value> {
        self.0.get(name).filter(|value| !value.is_nil())
    }
    /// `to_string(value)`
    fn text(&self, name: &str) -> String {
        self.get(name).map(Value::to_string).unwrap_or_default()
    }
    /// `inspect(value)`
    fn inspect(&self, name: &str) -> String {
        format!("{:?}", self.0.get(name).unwrap_or(&Value::Nil))
    }
    fn is_true(&self, name: &str) -> bool {
        self.get(name).is_some_and(Value::is_truthy)
    }
    fn message(&self) -> Option<String> {
        self.get("message").map(Value::to_string)
    }
    /// The resource, when the field holds one.
    fn resource(&self) -> Option<Resource> {
        match self.get("resource") {
            Some(Value::Resource(resource)) => Some(*resource),
            _ => None,
        }
    }
    fn action(&self) -> Option<&'static Action> {
        let action = self.get("action")?.as_text().and_then(Atom::existing)?;
        self.resource()?.action(action).map(|action| &**action)
    }
    /// `Invalid value provided for field: message.`
    fn invalid_value(&self) -> String {
        let field = self.get("field").map(|field| format!(" for {field}")).unwrap_or_default();
        format!("Invalid value provided{field}{}", self.explanation())
    }
    fn explanation(&self) -> String {
        match self.message().filter(|message| !message.is_empty()) {
            Some(message) => format!(": {message}."),
            None => ".".into(),
        }
    }
}

/// The text of a single error, without breadcrumbs.
pub(super) fn message(error: &AshError) -> String {
    if error.is_class() {
        return full_message(error);
    }
    let template = message_template(error);
    let text = interpolate(template.trim_end(), &error.data().vars);
    match error.get("field") {
        Some(field) if text.contains("%{field}") => {
            interpolate(&text, &Keyword::new().with("field", field.clone()))
        }
        _ => text,
    }
}

fn message_template(error: &AshError) -> String {
    let fields = Fields(error);
    let text = |name: &str| fields.text(name);
    let inspect = |name: &str| fields.inspect(name);
    let or_message = |default: String| match fields.message() {
        Some(message) if !message.is_empty() => message,
        _ => default,
    };
    match error.kind() {
        ErrorKind::Class => String::new(),
        ErrorKind::Custom(name, _) => or_message(name.to_string()),

        ErrorKind::ActionRequiresActor | ErrorKind::ReadActionRequiresActor => {
            "actor is required".into()
        }
        ErrorKind::InvalidArgument
        | ErrorKind::InvalidActionArgument
        | ErrorKind::InvalidCustomInput
        | ErrorKind::InvalidQueryArgument => {
            format!("{}\n\n{}", fields.invalid_value(), inspect("value"))
        }
        ErrorKind::InvalidAttribute => match error.get("value") {
            Some(value) => format!("{}\n\nValue: {value:?}", fields.invalid_value()),
            None => fields.invalid_value(),
        },
        ErrorKind::InvalidChanges => {
            let names = match error.get("fields") {
                Some(Value::List(names)) => {
                    names.iter().map(Value::to_string).collect::<Vec<_>>().join(", ")
                }
                Some(name) => name.to_string(),
                None => String::new(),
            };
            match (names.is_empty(), text("message")) {
                (true, message) if message.is_empty() => "something went wrong".into(),
                (true, message) => message,
                (false, message) if message.is_empty() => format!("{names}: invalid"),
                (false, message) => format!("{names}: {message}"),
            }
        }
        ErrorKind::InvalidRelationship => {
            let relationship = fields
                .get("relationship")
                .map(|relationship| format!(" for {relationship}"))
                .unwrap_or_default();
            format!("Invalid value provided{relationship}{}", fields.explanation())
        }
        ErrorKind::InvalidAsOf => format!(
            "Cannot write {} as of {}: {}",
            inspect("resource"),
            inspect("as_of"),
            text("message")
        ),
        ErrorKind::NoSuchAttribute | ErrorKind::NoSuchQueryAttribute => format!(
            "No such attribute {} for resource {}",
            fields
                .get("attribute")
                .or(fields.get("name"))
                .map(Value::to_string)
                .unwrap_or_default(),
            inspect("resource")
        ),
        ErrorKind::NoSuchRelationship | ErrorKind::NoSuchQueryRelationship => format!(
            "No such relationship {} for resource {}",
            text("relationship"),
            inspect("resource")
        ),
        ErrorKind::PeriodOutOfBounds => format!(
            "Cannot write {} over {} on {}: it reaches beyond {}, the version it supersedes",
            inspect("field"),
            inspect("period"),
            inspect("resource"),
            inspect("within")
        ),
        ErrorKind::Required | ErrorKind::QueryRequired => {
            format!("{} {} is required", text("type"), text("field"))
        }
        ErrorKind::StaleRecord => {
            let filter = fields
                .get("filter")
                .map(|filter| format!(" with filter: {filter:?}"))
                .unwrap_or_default();
            let field = fields
                .get("field")
                .map(|field| format!(" with field: {field:?}"))
                .unwrap_or_default();
            format!("Attempted to update stale record of {}{filter}{field}", inspect("resource"))
        }

        ErrorKind::CannotFilterCreates => cannot_filter_creates(&fields),
        ErrorKind::DomainRequiresActor => format!(
            "The domain {} requires that an actor is provided at all times and none was provided.",
            inspect("domain")
        ),
        ErrorKind::DomainRequiresAuthorization => format!(
            "The domain {} requires that authorization is run, but `authorize?: false` was given.",
            inspect("domain")
        ),
        ErrorKind::ForbiddenFieldAccess => {
            format!("Forbidden: cannot access {} on {}", text("field"), inspect("resource"))
        }
        ErrorKind::InitialDataRequired => {
            format!("initial data is required for authorization for `{}`", text("source"))
        }
        ErrorKind::MustPassStrictCheck => {
            "The request was required to pass strict check, but it did not".into()
        }
        ErrorKind::Placeholder => format!(
            "This is a placeholder error that should be replaced for authorizer `{}` \
             automatically. If you get it, please report a bug.",
            fields.get("authorizer").map_or("nil".into(), Value::to_string)
        ),
        ErrorKind::Policy => crate::policy::report::message(error),

        ErrorKind::AssumptionFailed => format!(
            "Assumption failed: {}\n\nThis should not be possible, please report a detailed bug.",
            text("message")
        ),
        ErrorKind::InvalidUsage | ErrorKind::InvalidReturnType | ErrorKind::InvalidQuery => {
            text("message")
        }
        ErrorKind::CanNotBeAtomic => format!(
            "{} {} only has an atomic/3 callback, but cannot be performed atomically\n\n\
             Reason: {}",
            inspect("resource"),
            inspect("change"),
            text("reason")
        ),
        ErrorKind::FlagAssertionFailed => {
            let flag = text("flag");
            format!(
                "{}\n\nIf you are trying to develop or test against a flagged feature either set \
                 the flag to the appropriate value in the configuration or set the `FLAG_{}` \
                 environment variable.",
                text("heading"),
                flag.trim_end_matches('?').to_uppercase()
            )
        }
        ErrorKind::LoadOverRange => format!(
            "Cannot load {} when writing {} over {}.\n\n\
             A write over a range spans every version it overlaps, so there is no single instant \
             for\ncalculations, aggregates or relationships (or `now()`) to be answered at. Load \
             them with\na separate read as of an instant instead.",
            inspect("load"),
            inspect("resource"),
            inspect("as_of")
        ),
        ErrorKind::MustBeAtomic => format!(
            "{}.{} must be performed atomically, but it could not be\n\n\
             Reason: {}\n\n\
             See https://hexdocs.pm/ash/update-actions.html#fully-atomic-updates for more on \
             atomics.",
            inspect("resource"),
            text("action"),
            text("reason")
        ),
        ErrorKind::NotAtomicOverRange => format!(
            "Cannot run {}.{} over {} without writing atomically.\n\n\
             A write over a range spans every version it overlaps, and only an atomic write \
             updates each\nof them from its own values. Use the `:atomic` or `:atomic_batches` \
             strategy, and an action\nthat can be performed atomically.",
            inspect("resource"),
            text("action"),
            inspect("as_of")
        ),
        ErrorKind::NotTemporalSafe => not_temporal_safe(&fields),
        ErrorKind::OptionAlreadySet => format!(
            "{}.{} was given {} {}, but the changeset was validated for the action with {}",
            inspect("resource"),
            text("action"),
            text("option"),
            inspect("given"),
            inspect("set")
        ),
        ErrorKind::PendingCodegen => pending_codegen(&fields),
        ErrorKind::SynchronousEngineStuck => {
            "Synchronous Engine Stuck\n\nThis should not be possible, please report a detailed bug."
                .into()
        }
        ErrorKind::UnsupportedSubject => format!(
            "Attempted to supply an {} to {}, but it does not support that subject.",
            inspect("subject"),
            inspect("module")
        ),
        ErrorKind::InvalidDsl => invalid_dsl(&fields),

        ErrorKind::ActionRequiresPagination => format!(
            "Pagination is not enabled on resource {} for the action {}. Check that you've\n\
             enabled pagination in your action. For example:\n\n\n\
             read :{} do\n  pagination offset?: true, keyset?: true, required?: false\nend",
            inspect("resource"),
            inspect("action"),
            text("action")
        ),
        ErrorKind::AtomicsNotSupported => format!(
            "The data layer for {} does not support atomics on {} actions",
            inspect("resource"),
            text("action_type")
        ),
        ErrorKind::InvalidActionType => {
            let (expected, got) = (inspect("expectation"), inspect("type"));
            if fields.get("resource").is_some() && fields.get("action").is_some() {
                format!(
                    "Expected action of type for {}.{}: {expected} got {got}",
                    inspect("resource"),
                    inspect("action")
                )
            } else {
                format!("Expected action of type: {expected} got {got}")
            }
        }
        ErrorKind::InvalidPrimaryKey => {
            format!("invalid primary key {} provided", inspect("value"))
        }
        ErrorKind::InvalidStoredData => match fields.get("resource") {
            Some(resource) => {
                format!("Could not load {resource:?}: invalid stored data for {}", text("field"))
            }
            None => format!("Invalid stored data for {}", text("field")),
        },
        ErrorKind::LimitRequired => "Limit is required".into(),
        ErrorKind::MultipleResults => {
            let at_least = if fields.is_true("at_least?") { "at least " } else { "" };
            let count = text("count");
            match fields.get("query") {
                None => format!(
                    "expected at most one result but got {at_least}{count}.\n\n    \
                     Please ensure your action is configured with an appropriate filter to ensure \
                     a single result is returned."
                ),
                Some(query) => format!(
                    "expected at most one result but got {at_least}{count} in query:\n\n{}",
                    query.as_str().map(str::to_owned).unwrap_or_else(|| format!("{query:?}"))
                ),
            }
        }
        ErrorKind::NoIdentityFound => {
            let identities: Vec<String> = (fields.resource().into_iter())
                .flat_map(|resource| resource.identities())
                .map(|identity| format!("* {:?} - {:?}", identity.name, identity.keys))
                .collect();
            format!(
                "Identity {} does not exist on resource {}.\n\n\
                 Available identities are:\n\n{}",
                inspect("identity"),
                inspect("resource"),
                identities.join("\n")
            )
        }
        ErrorKind::NoMatchingBulkStrategy => {
            let reason = |name: &str| {
                fields
                    .get(name)
                    .map(Value::to_string)
                    .unwrap_or_else(|| "Not in requested strategies".into())
            };
            let footer = text("footer");
            format!(
                "{}.{} had no matching bulk strategy that could be used.\n\n\
                 Requested strategies: {}\n\n\
                 Could not use `:stream`: {}\n\
                 Could not use `:atomic_batches`: {}\n\
                 Could not use `:atomic`: {}\n\n\n\n{footer}",
                inspect("resource"),
                text("action"),
                inspect("requested_strategies"),
                reason("not_stream_reason"),
                reason("not_atomic_batches_reason"),
                reason("not_atomic_reason"),
            )
        }
        ErrorKind::NoPrimaryAction => format!(
            "No primary action of type {} for resource {}, and no action specified",
            inspect("type"),
            inspect("resource")
        ),
        ErrorKind::NoSuchAction => format!(
            "No such action {} of type {} for resource {}",
            inspect("action"),
            inspect("type"),
            inspect("resource")
        ),
        ErrorKind::NoSuchInput => no_such_input(&fields),
        ErrorKind::NoSuchResource => {
            or_message(format!("No such resource {}", inspect("resource")))
        }
        ErrorKind::NonCountableAction => format!(
            "Action {}.{} cannot be counted while paginating but a count was requested.",
            inspect("resource"),
            text("action")
        ),
        ErrorKind::NonStreamableAction => non_streamable_action(&fields),
        ErrorKind::PaginationRequired => "Pagination is required".into(),
        ErrorKind::ResourceNotAllowed => {
            format!("Resource `{}` is not accepted by {}", inspect("resource"), inspect("domain"))
        }
        ErrorKind::TenantRequired => format!(
            "Queries against the {} resource require a tenant to be specified",
            inspect("resource")
        ),
        ErrorKind::Timeout => format!(
            "{} timed out after {}ms.\n\n\
             The default timeout can be configured on the domain,\n\n    \
             execution do\n      timeout 60_000\n    end\n\n\
             Each request can be configured with a timeout via `Ash.Changeset.timeout/2` or \
             `Ash.Query.timeout/2`.",
            text("name"),
            text("timeout")
        ),
        ErrorKind::TimeoutNotSupported => {
            format!("The data layer for {} does not support timeouts", inspect("resource"))
        }
        ErrorKind::Unavailable => {
            let reason =
                fields.get("reason").map(|reason| format!(": {reason}")).unwrap_or_default();
            let text = format!("{} - the resource is not available{reason}", inspect("resource"));
            match fields.get("source") {
                None => text,
                Some(source) => format!("{text}.\n\nIn:\n\n{source}"),
            }
        }

        ErrorKind::InvalidLoadQuery => invalid_load_query(error),
        ErrorKind::NoSuchRelationshipLoad => {
            let text =
                format!("No such relationship {}.{}", inspect("resource"), text("relationship"));
            match fields.get("load_path").and_then(Value::as_list) {
                Some(path) if !path.is_empty() => {
                    let path: Vec<String> = path.iter().map(Value::to_string).collect();
                    format!("{text} at {}", path.join("."))
                }
                _ => text,
            }
        }
        ErrorKind::InvalidKeyset => {
            let key = fields.get("key").map(|key| format!(" for {key}")).unwrap_or_default();
            format!("Invalid value provided as a keyset{key}: {}", inspect("value"))
        }

        ErrorKind::AggregatesNotSupported => {
            let kind = match text("type").as_str() {
                "query_aggregate" => "query aggregates",
                _ => "aggregates",
            };
            format!(
                "Data layer for {} does not support {} {kind}",
                inspect("resource"),
                text("feature")
            )
        }
        ErrorKind::AsOfNotAnInstant => format!(
            "Cannot read {} as of {}, which names no instant",
            inspect("resource"),
            inspect("as_of")
        ),
        ErrorKind::CalculationRequiresPrimaryKey => format!(
            "Primary key is required for {}.{}, as it uses aggregates or `exists` \
             expressions.\n\nIn practice, this means accepting a record, or adding arguments for \
             each key in the primary key.",
            inspect("resource"),
            text("calculation")
        ),
        ErrorKind::CalculationsNotSupported => format!(
            "Data layer for {} does not support {} calculations",
            inspect("resource"),
            text("feature")
        ),
        ErrorKind::InvalidCalculationArgument => format!(
            "Invalid value provided for calculation argument {} in {}{}\n\n{}",
            text("field"),
            text("calculation"),
            fields.explanation(),
            inspect("value")
        ),
        ErrorKind::InvalidExpression => {
            format!("invalid expression: {}: {}", inspect("expression"), text("message"))
        }
        ErrorKind::InvalidFilterReference => {
            let except = if fields.is_true("simple_equality?") {
                ", except by simple equality"
            } else if fields.is_true("nil_check?") {
                ", except in is_nil checks"
            } else {
                ""
            };
            format!("{} cannot be referenced in filters{except}", text("field"))
        }
        ErrorKind::InvalidFilterValue => {
            let value = inspect("value");
            let context = fields
                .get("context")
                .map(|context| format!(" supplied in `{context:?}`"))
                .unwrap_or_default();
            match fields.message() {
                // The value is left out when it is too large to be of any help.
                Some(message) if fields.0.get("value").is_none() => {
                    format!("Invalid filter value{context}: {message}")
                }
                Some(message) => format!("Invalid filter value `{value}`{context}: {message}"),
                None if context.is_empty() => format!("Invalid filter value `{value}`."),
                None => format!("Invalid filter value `{value}`{context}"),
            }
        }
        ErrorKind::InvalidLimit => format!("{} is not a valid limit", inspect("limit")),
        ErrorKind::InvalidLoad => format!("{} is not a valid load", inspect("load")),
        ErrorKind::InvalidOffset => format!("{} is not a valid offset", inspect("offset")),
        ErrorKind::InvalidPage => format!("{} is not a valid page option", inspect("page")),
        ErrorKind::InvalidSort => format!("{} is not a valid sort", inspect("sort")),
        ErrorKind::InvalidSortOrder => format!("No such sort order {}", inspect("order")),
        ErrorKind::LockNotSupported => format!(
            "Data layer for {} does not support lock: {}",
            inspect("resource"),
            inspect("lock_type")
        ),
        ErrorKind::NoComplexSortsWithKeysetPagination => format!(
            "Attempted to sort by a calculation or aggregate while using keyset pagination with \
             {}\n\nThis is not currently supported.\n\nSort: {}",
            inspect("resource"),
            inspect("sort")
        ),
        ErrorKind::NoReadAction => {
            let when = fields.get("when").map(|when| format!(" when: {when}")).unwrap_or_default();
            format!("No read action exists for  {}{when}", inspect("resource"))
        }
        ErrorKind::NoSuchField => {
            format!("No such field {} for resource {}", text("field"), inspect("resource"))
        }
        ErrorKind::NoSuchFilterPredicate => {
            format!("No such filter predicate for {}: {}", inspect("resource"), inspect("key"))
        }
        ErrorKind::NoSuchFunction => {
            let mut out = format!("No such function {}", text("function"));
            if let Some(arity) = fields.get("arity") {
                _ = write!(out, "/{arity}");
            }
            if let Some(resource) = fields.get("resource") {
                _ = write!(out, " for resource {resource:?}");
            }
            if fields.is_true("could_be_calculation?") {
                out.push_str(
                    "\n\n There is a calculation with the same name on the resource, did you mean \
                     to pass a keyword list instead of an arguments list?",
                );
            }
            out
        }
        ErrorKind::NoSuchOperator => format!("No such operator {}", text("operator")),
        ErrorKind::NotFound => match fields.get("primary_key") {
            None => "record not found".into(),
            Some(Value::Map(key)) => {
                let parts: Vec<String> =
                    key.iter().map(|(name, value)| format!("{name}: {value:?}")).collect();
                format!("record with {} not found", parts.join(" | "))
            }
            Some(key) => format!("record with {key:?} not found"),
        },
        ErrorKind::ReadActionRequired => format!(
            "A default read action is required on the destination in order to filter\n\
             on a relationship. Destination: {}",
            inspect("resource")
        ),
        ErrorKind::UnsortableField => {
            let reason = match text("reason").as_str() {
                "type" => ", as its type is not sortable by the data layer",
                "to_many" => {
                    ", as it is a to-many relationship. Use an aggregate, like `first`, to sort on \
                     related data through a to-many relationship"
                }
                "unstable_storage" => ", as it refers to a value whose storage is unstable",
                "reference" => ", as it refers to a field or relationship that is not sortable",
                "too_deep" => ", as the path of relationships is too long",
                _ => "",
            };
            format!("{} is not sortable on {}{reason}", inspect("field"), inspect("resource"))
        }
        ErrorKind::UnsupportedPredicate => format!(
            "Data layer for {} does not support {} for {}",
            inspect("resource"),
            inspect("predicate"),
            inspect("type")
        ),
        ErrorKind::NoDataProvided => {
            or_message(format!("No data provided in resource {}", inspect("resource")))
        }

        ErrorKind::InvalidCastedValue | ErrorKind::InvalidStoredValue => {
            let verb = if error.kind() == ErrorKind::InvalidCastedValue { "dump" } else { "load" };
            let reason = fields.message().unwrap_or_else(|| inspect("error"));
            format!("Failed to {verb} {} value {}: {reason}", inspect("type"), inspect("value"))
        }
        ErrorKind::UnknownError => or_message(match fields.get("error") {
            Some(Value::Str(text)) => text.to_string(),
            _ => inspect("error"),
        }),
    }
}

fn bread_crumbs(crumbs: &[String]) -> String {
    if crumbs.is_empty() {
        return String::new();
    }
    let lines: Vec<String> = crumbs.iter().map(|crumb| format!("  > {crumb}")).collect();
    format!("Bread Crumbs:\n{}\n\n", lines.join("\n"))
}

/// The breadcrumbs that all errors have in front, unless there are no errors.
fn shared_crumbs<'a>(errors: &[&'a AshError]) -> Option<&'a [String]> {
    let mut crumbs = errors.iter().map(|error| &error.data().bread_crumbs[..]);
    let first = crumbs.next()?;
    Some(crumbs.fold(first, |shared, crumbs| {
        let count = shared.iter().zip(crumbs).take_while(|(a, b)| a == b).count();
        &shared[..count]
    }))
}

/// The message of an error with its breadcrumbs, and of every error it groups with their paths.
pub(super) fn full_message(error: &AshError) -> String {
    if !error.is_class() {
        return format!("{}{}", bread_crumbs(&error.data().bread_crumbs), message(error));
    }
    let leaves = error.leaves();
    let crumbs = shared_crumbs(&leaves).unwrap_or(&error.data().bread_crumbs);
    let mut out = bread_crumbs(crumbs);
    let classes = [
        ErrorClass::Forbidden,
        ErrorClass::Invalid,
        ErrorClass::Framework,
        ErrorClass::Unknown,
        ErrorClass::Special,
    ];
    let mut first = true;
    for class in classes {
        let mut errors = leaves.iter().filter(|e| e.class() == class).peekable();
        if errors.peek().is_none() {
            continue;
        }
        if !std::mem::take(&mut first) {
            out.push_str("\n\n");
        }
        _ = writeln!(out, "{}", class.header());
        for error in errors {
            let own = &error.data().bread_crumbs[crumbs.len()..];
            _ = write!(out, "\n* {}{}", bread_crumbs(own), message(error));
            if !error.path().is_empty() {
                _ = write!(out, "\n    at {}", format_path(error.path()));
            }
        }
    }
    out
}

fn format_path(path: &[Value]) -> String {
    let parts: Vec<String> = (path.iter())
        .map(|item| match item {
            Value::List(items) => format!("[{}]", format_path(items)),
            Value::Str(_) | Value::Atom(_) | Value::Int(_) | Value::Float(_) => item.to_string(),
            other => format!("{other:?}"),
        })
        .collect();
    parts.join(", ")
}

/// The errors as a list grouped by their class (`Ash.Error.error_descriptions/1`).
pub(super) fn descriptions(error: &AshError) -> String {
    let leaves = error.leaves();
    let sections = [
        (ErrorClass::Forbidden, "Forbidden"),
        (ErrorClass::Invalid, "Input Invalid"),
        (ErrorClass::Framework, "Framework Error"),
        (ErrorClass::Unknown, "Unknown Error"),
        (ErrorClass::Special, "Special Error"),
    ];
    let sections: Vec<String> = (sections.into_iter())
        .filter_map(|(class, header)| {
            let lines: Vec<String> = (leaves.iter())
                .filter(|error| error.class() == class)
                .map(|error| format!("* {}", full_message(error)))
                .collect();
            (!lines.is_empty()).then(|| format!("{header}\n\n{}", lines.join("\n")))
        })
        .collect();
    sections.join("\n\n")
}

pub(super) fn debug(error: &AshError, f: &mut fmt::Formatter<'_>) -> fmt::Result {
    let data = error.data();
    let mut parts: Vec<String> = vec![];
    if !error.is_class() {
        parts.extend(data.fields.iter().map(|(name, value)| format!("{name}: {value:?}")));
    }
    if !data.bread_crumbs.is_empty() {
        parts.push(format!("bread_crumbs: {:?}", data.bread_crumbs));
    }
    if !data.path.is_empty() {
        parts.push(format!("path: {:?}", data.path));
    }
    if !data.vars.is_empty() {
        parts.push(format!("vars: {:?}", data.vars));
    }
    match data.subject.as_deref() {
        Some(crate::Subject::Changeset(_)) => parts.push("changeset: \"#Changeset<>\"".into()),
        Some(crate::Subject::Query(_)) => parts.push("query: \"#Query<>\"".into()),
        Some(crate::Subject::ActionInput(_)) => {
            parts.push("action_input: \"#ActionInput<>\"".into());
        }
        None => {}
    }
    if !data.errors.is_empty() {
        parts.push(format!("errors: {:?}", data.errors));
    }
    write!(f, "%{}{{{}}}", error.name(), parts.join(", "))
}
