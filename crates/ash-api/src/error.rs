//! Errors in the words of an API: what went wrong with the request, and nothing about the program.

use ash::config::{LogLevel, log};
use ash::error::{ErrorClass, ErrorKind};
use ash::{AshError, Keyword, Value};
use serde_json::{Value as Json, json};
use std::fmt;

/// What kind of problem a request had. The most severe one of its errors decides.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Status {
    /// The input is wrong.
    Invalid,
    /// Somebody else has changed the record in the meantime.
    Conflict,
    NotFound,
    Forbidden,
    /// Nobody is signed in, and that is why it is forbidden.
    Unauthenticated,
    /// Somebody asks too often, see [`ClientError::retry_after`].
    TooManyRequests,
    Timeout,
    /// Something that is needed does not work right now. The reason is in the log.
    Unavailable,
    /// The client can not do anything about it. The reason is in the log.
    Internal,
}
impl Status {
    pub fn http_code(self) -> u16 {
        match self {
            Status::Invalid => 422,
            Status::Conflict => 409,
            Status::NotFound => 404,
            Status::Forbidden => 403,
            Status::Unauthenticated => 401,
            Status::TooManyRequests => 429,
            Status::Timeout => 504,
            Status::Unavailable => 503,
            Status::Internal => 500,
        }
    }
}

/// One problem.
#[derive(Clone, Debug, PartialEq)]
pub struct Problem {
    /// For programs: `invalid`, `required`, `unknown_input`, `unknown_field`, `not_found`, `forbidden`
    /// and the like.
    pub code: &'static str,
    /// For people.
    pub message: String,
    /// The input or field that it is about.
    pub field: Option<String>,
    /// Those that it is about when only all of them together are wrong, such as a combination that somebody else
    /// already has. There is no `field` then.
    pub fields: Vec<String>,
    /// Where the field is, when it is inside of something else.
    pub path: Vec<Json>,
}
impl Problem {
    pub fn new(code: &'static str, message: impl Into<String>) -> Self {
        Problem { code, message: message.into(), field: None, fields: vec![], path: vec![] }
    }
    pub fn field(mut self, field: impl Into<String>) -> Self {
        self.field = Some(field.into());
        self
    }
    /// One name is the `field`, and several are the `fields`.
    fn about(&mut self, mut names: Vec<String>) {
        self.field = if names.len() == 1 { names.pop() } else { None };
        self.fields = names;
    }
    /// Forgets the names that clients are not to know.
    pub(crate) fn keep_names(&mut self, is_known: impl Fn(&str) -> bool) {
        let names = self.field.take().into_iter().chain(std::mem::take(&mut self.fields));
        self.about(names.filter(|name| is_known(name)).collect());
    }
    /// `{"code", "message"}`, and `field` or `fields`, and `path`, when they are known.
    pub fn to_json(&self) -> Json {
        let mut json = json!({"code": self.code, "message": self.message});
        if let Some(field) = &self.field {
            json["field"] = field.as_str().into();
        }
        if !self.fields.is_empty() {
            json["fields"] = self.fields.clone().into();
        }
        if !self.path.is_empty() {
            json["path"] = self.path.clone().into();
        }
        json
    }
}

/// Why a request failed, as clients may see it.
///
/// An [`AshError`] is written for developers. It names private fields, shows the values that were given,
/// and explains policies. This only has the messages that validations and types have for users, and
/// messages of its own for everything else. What is not the fault of the client is logged instead.
#[derive(Clone, Debug, PartialEq)]
pub struct ClientError {
    pub status: Status,
    pub problems: Vec<Problem>,
    /// The number of seconds after which another try can work.
    pub retry_after: Option<u64>,
}
impl ClientError {
    pub fn new(status: Status, problem: Problem) -> Self {
        ClientError { status, problems: vec![problem], retry_after: None }
    }
    pub fn invalid(problem: Problem) -> Self {
        ClientError::new(Status::Invalid, problem)
    }
    pub fn not_found() -> Self {
        ClientError::new(Status::NotFound, Problem::new("not_found", "not found"))
    }
    pub(crate) fn unknown_field(name: &str) -> Self {
        ClientError::invalid(Problem::new("unknown_field", "there is no such field").field(name))
    }
    /// Logs the reason, and tells the client nothing about it.
    pub fn internal(reason: impl fmt::Display) -> Self {
        log(LogLevel::Error, &format!("a request to the API failed: {reason}"));
        ClientError::new(Status::Internal, Problem::new("internal", "something went wrong"))
    }
    /// `{"errors": [..]}`
    pub fn to_json(&self) -> Json {
        json!({"errors": self.problems.iter().map(Problem::to_json).collect::<Vec<_>>()})
    }
}
impl fmt::Display for ClientError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (index, problem) in self.problems.iter().enumerate() {
            let separator = if index > 0 { "; " } else { "" };
            let names: Vec<&str> =
                problem.field.iter().chain(&problem.fields).map(String::as_str).collect();
            let place = if names.is_empty() { String::new() } else { names.join(", ") + ": " };
            write!(f, "{separator}{place}{}", problem.message)?;
        }
        Ok(())
    }
}
impl std::error::Error for ClientError {}

impl From<AshError> for ClientError {
    fn from(error: AshError) -> Self {
        let found: Vec<_> = causes(&error).into_iter().map(translate).collect();
        let Some(status) = found.iter().map(|(status, _)| *status).max() else {
            return ClientError::internal(error);
        };
        if status == Status::Internal {
            return ClientError::internal(error);
        }
        if status == Status::Unavailable {
            log(LogLevel::Error, &format!("a request to the API failed: {error}"));
        }
        // What is less severe can tell something about what is forbidden.
        let mut problems: Vec<Problem> = vec![];
        for (_, problem) in found.into_iter().filter(|(other, _)| *other == status) {
            if !problems.contains(&problem) {
                problems.push(problem);
            }
        }
        let retry_after =
            causes(&error).into_iter().find_map(|error| error.get("retry_after")?.as_int());
        ClientError {
            status,
            problems,
            retry_after: retry_after.and_then(|after| after.try_into().ok()),
        }
    }
}
/// What has gone wrong itself. A reactor puts the error of a step into another one, which tells developers
/// about the step.
fn causes(error: &AshError) -> Vec<&AshError> {
    match error.errors() {
        errors if error.is_class() || (is_about_step(error) && !errors.is_empty()) => {
            errors.iter().flat_map(causes).collect()
        }
        _ => vec![error],
    }
}
/// All errors of reactors but the one of `flunk`, whose message is written for whoever called it.
fn is_about_step(error: &AshError) -> bool {
    let name = error.name();
    name.starts_with("Reactor.") && name != "Reactor.Error.Invalid.ForcedFailureError"
}
fn translate(error: &AshError) -> (Status, Problem) {
    use ErrorKind::*;
    let own = |code, otherwise: &str| {
        let message = message(error).unwrap_or_else(|| otherwise.to_owned());
        (Status::Invalid, Problem::new(code, message))
    };
    let fixed = |status, code, message: &str| (status, Problem::new(code, message));
    let invalid = |code, message| fixed(Status::Invalid, code, message);
    let (status, mut problem) = match error.kind() {
        NotFound => fixed(Status::NotFound, "not_found", "not found"),
        StaleRecord => fixed(Status::Conflict, "conflict", "it was changed in the meantime"),
        Timeout => fixed(Status::Timeout, "timeout", "it took too long"),
        ActionRequiresActor | ReadActionRequiresActor | DomainRequiresActor => {
            fixed(Status::Unauthenticated, "unauthenticated", "sign in first")
        }
        kind if kind == ErrorKind::TOO_MANY_REQUESTS => fixed(
            Status::TooManyRequests,
            "too_many_requests",
            "too many requests, try again later",
        ),
        kind if kind == ErrorKind::UNAVAILABLE => fixed(
            Status::Unavailable,
            "unavailable",
            "this does not work right now, try again later",
        ),
        _ if error.class() == ErrorClass::Forbidden => {
            fixed(Status::Forbidden, "forbidden", "you are not allowed to do that")
        }
        InvalidAttribute
        | InvalidArgument
        | InvalidActionArgument
        | InvalidChanges
        | InvalidQueryArgument
        | InvalidCalculationArgument
        | InvalidCustomInput
        | InvalidRelationship
        | InvalidPrimaryKey => own("invalid", "is invalid"),
        Required | QueryRequired => invalid("required", "is required"),
        NoSuchInput => invalid("unknown_input", "there is no such input"),
        NoSuchField
        | NoSuchAttribute
        | NoSuchQueryAttribute
        | NoSuchQueryRelationship
        | NoSuchRelationship
        | NoSuchRelationshipLoad => invalid("unknown_field", "there is no such field"),
        InvalidFilterValue
        | InvalidFilterReference
        | InvalidExpression
        | NoSuchFilterPredicate
        | NoSuchFunction
        | NoSuchOperator
        | UnsupportedPredicate => invalid("invalid_filter", "the filter is invalid"),
        InvalidSort | InvalidSortOrder | UnsortableField => {
            invalid("invalid_sort", "the sort is invalid")
        }
        InvalidKeyset
        | InvalidPage
        | InvalidLimit
        | InvalidOffset
        | LimitRequired
        | PaginationRequired
        | ActionRequiresPagination
        | NonCountableAction => invalid("invalid_page", "the page is invalid"),
        TenantRequired => invalid("tenant_required", "a tenant is required"),
        // An error of the application, which has said that it is about the input.
        UnknownError if error.class() == ErrorClass::Invalid => own("invalid", "is invalid"),
        Custom(..) if error.class() == ErrorClass::Invalid && !is_about_step(error) => {
            own("invalid", "is invalid")
        }
        _ => fixed(Status::Internal, "internal", "something went wrong"),
    };
    let text = |name: &Value| name.as_text().map(str::to_owned);
    let named = |name: &str| error.get(name).and_then(text);
    problem.field = named("field").or_else(|| named("input"));
    if problem.field.is_none() {
        let names = error.get("fields").cloned().unwrap_or_default().wrap_list();
        problem.about(names.iter().filter_map(text).collect());
    }
    problem.path = error.path().iter().map(Value::to_json).collect();
    (status, problem)
}
/// The message for users, with the values that belong into it.
fn message(error: &AshError) -> Option<String> {
    let message = error.get_message().filter(|message| !message.is_empty())?;
    Some(interpolate(message, &error.data().vars))
}
fn interpolate(message: &str, vars: &Keyword) -> String {
    let mut out = message.to_owned();
    for (name, value) in vars.iter() {
        let pattern = format!("%{{{name}}}");
        if out.contains(&pattern) {
            out = out.replace(&pattern, &value.to_string());
        }
    }
    out
}
