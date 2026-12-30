//! Code that works on changesets, queries and action inputs alike (`Ash.Subject`).

use crate::changeset::{AfterAction, BeforeAction, PrivateContext};
use crate::expr::{TemplateOpts, template};
use crate::page::{Page, Results};
use crate::resource::Action;
use crate::resource::validation::SubjectKind;
use crate::temporal::AsOf;
use crate::{
    ActionInput, AshError, Atom, Changeset, Domain, ErrorKind, Expr, Keyword, Map, Query, Record,
    Resource, Result, Value,
};
use std::sync::Arc;

/// Any subject, owned.
#[derive(Clone, Debug)]
pub enum Subject {
    Changeset(Box<Changeset>),
    Query(Box<Query>),
    ActionInput(Box<ActionInput>),
}
/// Any subject, borrowed.
#[derive(Clone, Copy, Debug)]
pub enum SubjectRef<'a> {
    Changeset(&'a Changeset),
    Query(&'a Query),
    ActionInput(&'a ActionInput),
}

impl From<Changeset> for Subject {
    fn from(value: Changeset) -> Self {
        Subject::Changeset(Box::new(value))
    }
}
impl From<Query> for Subject {
    fn from(value: Query) -> Self {
        Subject::Query(Box::new(value))
    }
}
impl From<ActionInput> for Subject {
    fn from(value: ActionInput) -> Self {
        Subject::ActionInput(Box::new(value))
    }
}
impl<'a> From<&'a Changeset> for SubjectRef<'a> {
    fn from(value: &'a Changeset) -> Self {
        SubjectRef::Changeset(value)
    }
}
impl<'a> From<&'a Query> for SubjectRef<'a> {
    fn from(value: &'a Query) -> Self {
        SubjectRef::Query(value)
    }
}
impl<'a> From<&'a ActionInput> for SubjectRef<'a> {
    fn from(value: &'a ActionInput) -> Self {
        SubjectRef::ActionInput(value)
    }
}
impl<'a> From<&'a Subject> for SubjectRef<'a> {
    fn from(value: &'a Subject) -> Self {
        value.as_ref()
    }
}

macro_rules! each {
    ($self:expr, $s:ident => $e:expr) => {
        match $self {
            SubjectRef::Changeset($s) => $e,
            SubjectRef::Query($s) => $e,
            SubjectRef::ActionInput($s) => $e,
        }
    };
}

/// Adds a hook that takes and returns the subject.
macro_rules! add_before {
    ($self:expr, $method:ident, $f:expr, $unwrap:ident) => {{
        let f = $f;
        match $self {
            Subject::Changeset(s) => {
                s.$method(move |s| $unwrap(f(s.into()), Subject::into_changeset)).into()
            }
            Subject::Query(s) => {
                s.$method(move |s| $unwrap(f(s.into()), Subject::into_query)).into()
            }
            Subject::ActionInput(s) => {
                s.$method(move |s| $unwrap(f(s.into()), Subject::into_action_input)).into()
            }
        }
    }};
}
macro_rules! add_after_action {
    ($self:expr, $f:expr, $method:ident) => {{
        let f = $f;
        match $self {
            Subject::Changeset(s) => s
                .$method(move |s, record| {
                    let AfterAction { value, notifications } = f(s.into(), record.into())?.into();
                    Ok(AfterAction { value: expect_record(value)?, notifications })
                })
                .into(),
            Subject::Query(s) => s
                .after_action(move |s, records| {
                    let AfterAction { value, notifications } = f(s.into(), records.into())?.into();
                    Ok(AfterAction { value: expect_records(value)?, notifications })
                })
                .into(),
            Subject::ActionInput(s) => {
                s.$method(move |s, value| f(s.into(), value).map(Into::into)).into()
            }
        }
    }};
}
macro_rules! add_after_transaction {
    ($self:expr, $f:expr, $method:ident) => {{
        let f = $f;
        match $self {
            Subject::Changeset(s) => s
                .$method(move |s, result| {
                    f(s.into(), result.map(Value::from)).and_then(expect_record)
                })
                .into(),
            Subject::Query(s) => s
                .$method(move |s, result| {
                    f(s.into(), result.map(Value::from)).and_then(expect_records)
                })
                .into(),
            Subject::ActionInput(s) => s.$method(move |s, result| f(s.into(), result)).into(),
        }
    }};
}
macro_rules! add_around_transaction {
    ($self:expr, $f:expr, $method:ident) => {{
        let f = $f;
        match $self {
            Subject::Changeset(s) => s
                .$method(move |s, run| {
                    let mut run =
                        |s: Subject| run(s.into_changeset().expect(SAME_KIND)).map(Value::from);
                    f(s.into(), &mut run).and_then(expect_record)
                })
                .into(),
            Subject::Query(s) => s
                .$method(move |s, run| {
                    let mut run =
                        |s: Subject| run(s.into_query().expect(SAME_KIND)).map(Value::from);
                    f(s.into(), &mut run).and_then(expect_results)
                })
                .into(),
            Subject::ActionInput(s) => s
                .$method(move |s, run| {
                    let mut run = |s: Subject| run(s.into_action_input().expect(SAME_KIND));
                    f(s.into(), &mut run)
                })
                .into(),
        }
    }};
}

impl Subject {
    pub fn as_ref(&self) -> SubjectRef<'_> {
        match self {
            Subject::Changeset(s) => SubjectRef::Changeset(s),
            Subject::Query(s) => SubjectRef::Query(s),
            Subject::ActionInput(s) => SubjectRef::ActionInput(s),
        }
    }
    pub fn add_error(self, error: impl Into<AshError>) -> Self {
        match self {
            Subject::Changeset(s) => s.add_error(error).into(),
            Subject::Query(s) => s.add_error(error).into(),
            Subject::ActionInput(s) => s.add_error(error).into(),
        }
    }
    /// [`Subject::add_error`] for many errors.
    pub fn add_errors(self, errors: impl IntoIterator<Item = AshError>) -> Self {
        errors.into_iter().fold(self, |subject, error| subject.add_error(error))
    }
    /// Merges into the context (`set_context/2`).
    pub fn set_context(self, context: impl Into<Map>) -> Self {
        match self {
            Subject::Changeset(s) => s.set_context(context).into(),
            Subject::Query(s) => s.set_context(context).into(),
            Subject::ActionInput(s) => s.set_context(context).into(),
        }
    }
    pub fn put_context(self, key: impl Into<Atom>, value: impl Into<Value>) -> Self {
        self.set_context(Map::new().with(key, value))
    }
    pub fn set_argument(self, argument: impl Into<Atom>, value: impl Into<Value>) -> Self {
        match self {
            Subject::Changeset(s) => s.set_argument(argument, value).into(),
            Subject::Query(s) => s.set_argument(argument, value).into(),
            Subject::ActionInput(s) => s.set_argument(argument, value).into(),
        }
    }
    pub fn set_arguments(self, arguments: impl Into<Map>) -> Self {
        names_and_values(arguments.into())
            .fold(self, |subject, (name, value)| subject.set_argument(name, value))
    }
    pub fn delete_argument(self, argument: impl Into<Atom>) -> Self {
        match self {
            Subject::Changeset(s) => s.delete_argument(argument).into(),
            Subject::Query(s) => s.delete_argument(argument).into(),
            Subject::ActionInput(s) => s.delete_argument(argument).into(),
        }
    }
    /// Sets an argument that is not public. Queries have no private arguments, and set it as any
    /// other.
    pub fn set_private_argument(self, argument: impl Into<Atom>, value: impl Into<Value>) -> Self {
        match self {
            Subject::Changeset(s) => s.set_private_argument(argument, value).into(),
            Subject::Query(s) => s.set_argument(argument, value).into(),
            Subject::ActionInput(s) => s.set_private_argument(argument, value).into(),
        }
    }
    pub fn set_private_arguments(self, arguments: impl Into<Map>) -> Self {
        names_and_values(arguments.into())
            .fold(self, |subject, (name, value)| subject.set_private_argument(name, value))
    }

    /// Runs before the action. The function has to return the kind of subject it was given.
    pub fn before_action<R: Into<BeforeAction<Subject>>>(
        self,
        f: impl Fn(Subject) -> R + Send + Sync + 'static,
    ) -> Self {
        add_before!(self, before_action, move |s| f(s).into(), same_kind_hook)
    }
    /// [`Subject::before_action`], before the hooks that were added so far.
    pub fn before_action_first<R: Into<BeforeAction<Subject>>>(
        self,
        f: impl Fn(Subject) -> R + Send + Sync + 'static,
    ) -> Self {
        add_before!(self, before_action_first, move |s| f(s).into(), same_kind_hook)
    }
    /// Runs after the action, with its result as a value: a record for changesets, a list of
    /// records for queries, and whatever a generic action returned.
    pub fn after_action<R: Into<AfterAction<Value>>>(
        self,
        f: impl Fn(SubjectRef<'_>, Value) -> Result<R> + Send + Sync + 'static,
    ) -> Self {
        add_after_action!(self, f, after_action)
    }
    /// [`Subject::after_action`], before the hooks that were added so far. For queries this is the
    /// same as [`Query::after_action`].
    pub fn after_action_first<R: Into<AfterAction<Value>>>(
        self,
        f: impl Fn(SubjectRef<'_>, Value) -> Result<R> + Send + Sync + 'static,
    ) -> Self {
        add_after_action!(self, f, after_action_first)
    }
    /// Runs before the transaction. The function has to return the kind of subject it was given.
    pub fn before_transaction(
        self,
        f: impl Fn(Subject) -> Result<Subject> + Send + Sync + 'static,
    ) -> Self {
        add_before!(self, before_transaction, f, same_kind_result)
    }
    /// [`Subject::before_transaction`], before the hooks that were added so far.
    pub fn before_transaction_first(
        self,
        f: impl Fn(Subject) -> Result<Subject> + Send + Sync + 'static,
    ) -> Self {
        add_before!(self, before_transaction_first, f, same_kind_result)
    }
    /// Runs after the transaction, whether it succeeded or not, and can change the result. Results
    /// look like the ones of [`Subject::after_action`].
    pub fn after_transaction(
        self,
        f: impl Fn(SubjectRef<'_>, Result<Value>) -> Result<Value> + Send + Sync + 'static,
    ) -> Self {
        add_after_transaction!(self, f, after_transaction)
    }
    /// [`Subject::after_transaction`], before the hooks that were added so far.
    pub fn after_transaction_first(
        self,
        f: impl Fn(SubjectRef<'_>, Result<Value>) -> Result<Value> + Send + Sync + 'static,
    ) -> Self {
        add_after_transaction!(self, f, after_transaction_first)
    }
    /// Wraps the transaction. The function has to pass on the kind of subject it was given.
    /// Results look like the ones of [`Subject::after_action`], except that a page of records
    /// stays a [`Page`] inside of the value.
    pub fn around_transaction(
        self,
        f: impl Fn(Subject, &mut dyn FnMut(Subject) -> Result<Value>) -> Result<Value>
        + Send
        + Sync
        + 'static,
    ) -> Self {
        add_around_transaction!(self, f, around_transaction)
    }
    /// [`Subject::around_transaction`], before the hooks that were added so far.
    pub fn around_transaction_first(
        self,
        f: impl Fn(Subject, &mut dyn FnMut(Subject) -> Result<Value>) -> Result<Value>
        + Send
        + Sync
        + 'static,
    ) -> Self {
        add_around_transaction!(self, f, around_transaction_first)
    }
    pub fn into_changeset(self) -> Option<Changeset> {
        match self {
            Subject::Changeset(s) => Some(*s),
            _ => None,
        }
    }
    pub fn into_query(self) -> Option<Query> {
        match self {
            Subject::Query(s) => Some(*s),
            _ => None,
        }
    }
    pub fn into_action_input(self) -> Option<ActionInput> {
        match self {
            Subject::ActionInput(s) => Some(*s),
            _ => None,
        }
    }
}
impl<'a> SubjectRef<'a> {
    pub fn kind(&self) -> SubjectKind {
        match self {
            SubjectRef::Changeset(_) => SubjectKind::Changeset,
            SubjectRef::Query(_) => SubjectKind::Query,
            SubjectRef::ActionInput(_) => SubjectKind::ActionInput,
        }
    }
    pub fn resource(&self) -> Resource {
        each!(self, s => s.resource)
    }
    pub fn domain(&self) -> Option<Domain> {
        each!(self, s => s.domain)
    }
    pub fn action(&self) -> Option<&'a Arc<Action>> {
        each!(self, s => s.action.as_ref())
    }
    pub fn context(&self) -> &'a Map {
        each!(self, s => &s.context)
    }
    pub fn private(&self) -> &'a PrivateContext {
        each!(self, s => &s.private)
    }
    pub fn tenant(&self) -> Option<&'a Value> {
        each!(self, s => s.tenant.as_ref())
    }
    pub fn params(&self) -> &'a Map {
        each!(self, s => &s.params)
    }
    pub fn errors(&self) -> &'a [AshError] {
        each!(self, s => &s.errors)
    }
    pub fn valid(&self) -> bool {
        each!(self, s => s.valid)
    }
    pub fn as_changeset(&self) -> Option<&'a Changeset> {
        match self {
            SubjectRef::Changeset(s) => Some(s),
            _ => None,
        }
    }
    pub fn as_query(&self) -> Option<&'a Query> {
        match self {
            SubjectRef::Query(s) => Some(s),
            _ => None,
        }
    }
    pub fn as_action_input(&self) -> Option<&'a ActionInput> {
        match self {
            SubjectRef::ActionInput(s) => Some(s),
            _ => None,
        }
    }
    /// The value of an argument, if it was given or has a default.
    pub fn fetch_argument(&self, name: impl Into<Atom>) -> Option<Value> {
        let name = name.into();
        each!(self, s => s.fetch_argument(name))
    }
    pub fn get_argument(&self, name: impl Into<Atom>) -> Value {
        self.fetch_argument(name).unwrap_or(Value::Nil)
    }
    /// The value of an argument, or of an attribute for changesets.
    pub fn fetch_argument_or_attribute(&self, name: impl Into<Atom>) -> Option<Value> {
        let name = name.into();
        self.fetch_argument(name).or_else(|| {
            self.as_changeset()
                .and_then(|c| c.resource.attribute(name).map(|_| c.get_attribute(name)))
        })
    }
    /// [`SubjectRef::fetch_argument_or_attribute`] with `nil` for missing values.
    pub fn get_argument_or_attribute(&self, name: impl Into<Atom>) -> Value {
        self.fetch_argument_or_attribute(name).unwrap_or(Value::Nil)
    }
    /// The value of an attribute for changesets, and of an argument for everything else.
    pub fn get_attribute(&self, name: impl Into<Atom>) -> Value {
        match self {
            SubjectRef::Changeset(s) => s.get_attribute(name),
            other => other.get_argument(name),
        }
    }
    pub fn to_tenant(&self) -> Option<&'a Value> {
        each!(self, s => s.to_tenant.as_ref())
    }
    pub fn as_of(&self) -> Option<&'a AsOf> {
        each!(self, s => s.as_of.as_ref())
    }
    pub fn arguments(&self) -> &'a indexmap::IndexMap<Atom, Value> {
        each!(self, s => &s.arguments)
    }
    /// The context for changes, validations and preparations.
    pub fn build_context(&self) -> crate::Context {
        each!(self, s => s.build_context())
    }
    /// Fills in the templates of an expression, such as `^actor(:id)` and `^arg(:name)`. Functions
    /// of the current time use the `as_of` of the subject.
    pub fn fill_template(&self, expr: &Expr) -> Result<Expr> {
        match expr {
            Expr::Value(value) if !template::contains_expr(value) => Ok(expr.clone()),
            _ => self.with_templates(|opts| template::fill_template(expr, opts)),
        }
    }
    /// [`SubjectRef::fill_template`] for options that usually are plain values. What still has to
    /// be evaluated is returned as an expression.
    pub fn fill_value(&self, expr: &Expr) -> Result<Value> {
        let filled = self.fill_template(expr)?;
        Ok(filled.to_value().unwrap_or_else(|| Value::expr(filled)))
    }
    /// Fills in the templates of all expressions in options, however deep they are nested.
    pub fn fill_options(&self, options: &Keyword) -> Result<Keyword> {
        self.with_templates(|opts| {
            let filled = options
                .iter()
                .map(|(name, value)| Ok((*name, template::fill_value_template(value, opts)?)));
            filled.collect::<Result<Vec<_>>>().map(Keyword)
        })
    }
    /// The sources of the values for templates.
    fn with_templates<T>(&self, f: impl FnOnce(&TemplateOpts<'_>) -> Result<T>) -> Result<T> {
        let args = Map::from(self.arguments());
        f(&TemplateOpts {
            actor: Some(self.private().actor.as_ref().unwrap_or(&Value::Nil)),
            tenant: Some(self.to_tenant().unwrap_or(&Value::Nil)),
            args: Some(&args),
            context: Some(self.context()),
            private: Some(self.private()),
            changeset: self.as_changeset(),
            as_of: None,
        })
    }
    pub fn to_owned(&self) -> Subject {
        match self {
            SubjectRef::Changeset(s) => (*s).clone().into(),
            SubjectRef::Query(s) => (*s).clone().into(),
            SubjectRef::ActionInput(s) => (*s).clone().into(),
        }
    }
}

const SAME_KIND: &str = "hooks return the kind of subject they were given";

fn names_and_values(map: Map) -> impl Iterator<Item = (Atom, Value)> {
    map.into_iter().filter_map(|(name, value)| Some((name.as_text().map(Atom::new)?, value)))
}
fn same_kind_hook<T>(
    result: BeforeAction<Subject>,
    into: fn(Subject) -> Option<T>,
) -> BeforeAction<T> {
    BeforeAction {
        subject: into(result.subject).expect(SAME_KIND),
        notifications: result.notifications,
    }
}
fn same_kind_result<T>(result: Result<Subject>, into: fn(Subject) -> Option<T>) -> Result<T> {
    result.map(|subject| into(subject).expect(SAME_KIND))
}
fn expect_record(value: Value) -> Result<Record> {
    value.into_record().ok_or_else(|| {
        AshError::new(ErrorKind::InvalidReturnType)
            .message("Invalid return value from hook. Expected a record.")
    })
}
fn expect_records(value: Value) -> Result<Vec<Record>> {
    value.wrap_list().into_iter().map(expect_record).collect()
}
fn expect_results(value: Value) -> Result<Results> {
    let page = match &value {
        Value::Opaque(opaque) => opaque.downcast_ref::<Page>().cloned(),
        _ => None,
    };
    match page {
        Some(page) => Ok(Results::Page(Box::new(page))),
        None => expect_records(value).map(Results::List),
    }
}
