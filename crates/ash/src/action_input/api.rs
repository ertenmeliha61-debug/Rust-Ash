//! `Ash.ActionInput.*`

use super::*;
use crate::error::{ErrorInput, HandledErrors};
use crate::types;
use crate::{ErrorKind, Keyword, Query};

impl ActionInput {
    /// An empty input without an action.
    pub fn new(resource: impl Into<Resource>) -> ActionInput {
        ActionInput {
            resource: resource.into(),
            domain: None,
            action: None,
            arguments: IndexMap::new(),
            params: Map::new(),
            context: Map::new(),
            private: Default::default(),
            tenant: None,
            to_tenant: None,
            as_of: None,
            load: LoadStatement::default(),
            errors: vec![],
            valid: true,
            invalid_keys: HashSet::new(),
            handle_errors: None,
            phase: InputPhase::Pending,
            before_action: vec![],
            after_action: vec![],
            before_transaction: vec![],
            after_transaction: vec![],
            around_transaction: vec![],
        }
    }

    // Arguments
    /// The value of an argument. `None` when it was not given and has no default.
    pub fn fetch_argument(&self, argument: impl Into<Atom>) -> Option<Value> {
        self.arguments.get(&argument.into()).cloned()
    }
    /// The value of an argument, or `nil`.
    pub fn get_argument(&self, argument: impl Into<Atom>) -> Value {
        self.fetch_argument(argument).unwrap_or(Value::Nil)
    }
    /// Casts and sets an argument. Names that the action does not know are ignored.
    pub fn set_argument(mut self, argument: impl Into<Atom>, value: impl Into<Value>) -> Self {
        let name = argument.into();
        let Some(argument) = self.action.as_ref().and_then(|a| a.argument(name)).cloned() else {
            return self;
        };
        let value = value.into();
        let constraints = types::include_source(&argument.type_, &argument.constraints, &self);
        let list = types::handle_indexed_maps(&argument.type_, value.clone());
        match types::cast(&argument.type_, list, &constraints) {
            Ok(value) => {
                self.arguments.insert(name, value);
                self
            }
            Err(error) => {
                self.arguments.insert(name, value.clone());
                self.add_invalid_errors(name, &value, error)
            }
        }
    }
    /// [`ActionInput::set_argument`] for each entry of a map.
    pub fn set_arguments(self, arguments: impl Into<Map>) -> Self {
        arguments.into().into_iter().fold(self, |input, (name, value)| match name.as_text() {
            Some(name) => input.set_argument(name, value),
            None => input,
        })
    }
    /// Sets an argument that is not public.
    pub fn set_private_argument(self, argument: impl Into<Atom>, value: impl Into<Value>) -> Self {
        let (name, value) = (argument.into(), value.into());
        match self.action.as_ref().and_then(|a| a.argument(name)).map(|a| a.public) {
            None => self,
            Some(true) => {
                let error = "can't set public arguments with set_private_argument/3";
                self.add_invalid_errors(name, &value, error.into())
            }
            Some(false) => self.set_argument(name, value),
        }
    }
    /// Removes an argument, as if it was not given.
    pub fn delete_argument(mut self, argument: impl Into<Atom>) -> Self {
        self.arguments.shift_remove(&argument.into());
        self
    }

    // Settings
    /// Loads on the records that the action returns.
    pub fn load(mut self, load: impl Into<LoadStatement>) -> Self {
        let load = load.into();
        if load.is_empty() {
            return self;
        }
        let mut query = Query::new(self.load_resource()).load(self.load.clone());
        query.errors.clear();
        let errors = query.load(load.clone()).errors;
        self.load.extend(load);
        errors.into_iter().fold(self, |input, error| input.add_error(error))
    }
    /// The resource whose records the action returns.
    fn load_resource(&self) -> Resource {
        let Some((action, returns)) =
            self.action.as_ref().and_then(|a| Some((a, a.returns.as_ref()?)))
        else {
            return self.resource;
        };
        let (type_, constraints) = match returns.array_inner() {
            Some(inner) => {
                let items = action.constraints.get_keyword("items").cloned();
                (inner, items.unwrap_or_default())
            }
            None => (returns, action.constraints.clone()),
        };
        let (_, unwrapped) = types::new_type::unwrap(type_, &constraints);
        match unwrapped.get("instance_of").and_then(Value::as_resource) {
            Some(resource) if types::can_load(type_, &constraints) => resource,
            _ => self.resource,
        }
    }
    /// Whether something is loaded on the result, by the path to it.
    pub fn loading(&self, path: &[&str]) -> bool {
        !self.load.is_empty() && Query::new(self.resource).load(self.load.clone()).loading(path)
    }
    /// Merges into the context. What is under `shared` is passed on to nested actions, and is also
    /// available at the top level.
    pub fn set_context(mut self, context: impl Into<Map>) -> Self {
        let as_of =
            crate::context::merge_context(&mut self.context, &mut self.private, context.into());
        if as_of.is_some() {
            self.as_of = as_of;
        }
        self
    }
    /// Sets one key of the context.
    pub fn put_context(self, key: impl Into<Atom>, value: impl Into<Value>) -> Self {
        self.set_context(Map::new().with(key, value))
    }
    /// Sets the tenant that the action works for.
    pub fn set_tenant(mut self, tenant: impl Into<Value>) -> Self {
        self.tenant = tenant.into().into_option();
        self.to_tenant = self.tenant.as_ref().map(|t| crate::tenant::to_tenant(t, self.resource));
        self
    }
    /// Uses [temporal](crate::temporal) resources as of a time.
    pub fn as_of(mut self, as_of: impl Into<AsOf>) -> Self {
        let Some(as_of) = as_of.into().into_option() else { return self };
        self.as_of = Some(as_of.clone());
        self.private.as_of = Some(as_of.clone());
        self.set_context(Map::new().with("shared", Map::new().with("as_of", as_of)))
    }

    // Errors
    /// Adds an error, which makes the input invalid. A text or a keyword list with `field` and
    /// `message` works as well.
    pub fn add_error(self, error: impl Into<AshError>) -> Self {
        self.add_error_at(error, &[])
    }
    /// Adds an error whose path starts with `path`. Plain messages and keyword lists become
    /// `InvalidArgument` errors.
    pub fn add_error_at(self, error: impl Into<AshError>, path: &[Value]) -> Self {
        let error = error.into();
        if !error.errors().is_empty() {
            return error
                .errors()
                .iter()
                .fold(self, |input, error| input.add_error_at(error.clone(), path));
        }
        let errors = match error.input_kind() {
            None => vec![error],
            Some(ErrorInput::Message) => {
                let message = error.get_message().unwrap_or_default().to_owned();
                vec![AshError::new(ErrorKind::InvalidActionArgument).message(message)]
            }
            Some(ErrorInput::Keyword) => errors_from_keyword(&error),
        };
        errors.into_iter().fold(self, |input, error| input.handle_error(error.at_path(path)))
    }
    /// [`ActionInput::add_error`] for many errors.
    pub fn add_errors(self, errors: Vec<AshError>) -> Self {
        errors.into_iter().fold(self, |input, error| input.add_error(error))
    }
    fn handle_error(mut self, error: AshError) -> Self {
        self.valid = false;
        match self.handle_errors.clone() {
            Some(handle) => {
                let errors = handle(&self, error);
                self.errors.extend(errors);
            }
            None => self.errors.push(error),
        }
        self
    }
    fn add_invalid_errors(
        mut self,
        name: Atom,
        value: &Value,
        error: crate::error::TypeError,
    ) -> Self {
        self.invalid_keys.insert(name);
        types::errors_for_field(error, name, ErrorKind::InvalidActionArgument, Some(value))
            .into_iter()
            .fold(self, |input, error| input.handle_error(error))
    }
    /// Sets a function that every error added from now on goes through. It returns the error or
    /// errors to use in its place, or none to ignore it.
    pub fn handle_errors<R: HandledErrors>(
        mut self,
        f: impl Fn(&ActionInput, AshError) -> R + Send + Sync + 'static,
    ) -> Self {
        self.handle_errors = Some(Arc::new(move |input, error| f(input, error).into_handled()));
        self
    }
    /// The errors as a class error, the latest one first, or `None` when the input is valid.
    pub fn to_error(&self) -> Option<AshError> {
        if self.valid && self.errors.is_empty() {
            return None;
        }
        let mut subject = self.clone();
        let mut errors = std::mem::take(&mut subject.errors);
        errors.reverse();
        Some(crate::error::to_error_class_for(errors, subject.into()))
    }

    // Hooks
    /// Runs right before the action. Hooks run in the order they were added.
    pub fn before_action<R: Into<BeforeAction<ActionInput>>>(
        mut self,
        f: impl Fn(ActionInput) -> R + Send + Sync + 'static,
    ) -> Self {
        self.before_action.push(Arc::new(move |i| f(i).into()));
        self
    }
    /// [`ActionInput::before_action`], before the hooks that were added so far.
    pub fn before_action_first<R: Into<BeforeAction<ActionInput>>>(
        mut self,
        f: impl Fn(ActionInput) -> R + Send + Sync + 'static,
    ) -> Self {
        self.before_action.insert(0, Arc::new(move |i| f(i).into()));
        self
    }
    /// Runs after the action, and can change its result.
    pub fn after_action<R: Into<AfterAction<Value>>>(
        mut self,
        f: impl Fn(&ActionInput, Value) -> Result<R> + Send + Sync + 'static,
    ) -> Self {
        self.after_action.push(Arc::new(move |i, v| f(i, v).map(Into::into)));
        self
    }
    /// [`ActionInput::after_action`], before the hooks that were added so far.
    pub fn after_action_first<R: Into<AfterAction<Value>>>(
        mut self,
        f: impl Fn(&ActionInput, Value) -> Result<R> + Send + Sync + 'static,
    ) -> Self {
        self.after_action.insert(0, Arc::new(move |i, v| f(i, v).map(Into::into)));
        self
    }
    /// Runs before the transaction starts.
    pub fn before_transaction(
        mut self,
        f: impl Fn(ActionInput) -> Result<ActionInput> + Send + Sync + 'static,
    ) -> Self {
        self.before_transaction.push(Arc::new(f));
        self
    }
    /// [`ActionInput::before_transaction`], before the hooks that were added so far.
    pub fn before_transaction_first(
        mut self,
        f: impl Fn(ActionInput) -> Result<ActionInput> + Send + Sync + 'static,
    ) -> Self {
        self.before_transaction.insert(0, Arc::new(f));
        self
    }
    /// Runs after the transaction, whether it succeeded or not, and can change the result.
    pub fn after_transaction(
        mut self,
        f: impl Fn(&ActionInput, Result<Value>) -> Result<Value> + Send + Sync + 'static,
    ) -> Self {
        self.after_transaction.push(Arc::new(f));
        self
    }
    /// [`ActionInput::after_transaction`], before the hooks that were added so far.
    pub fn after_transaction_first(
        mut self,
        f: impl Fn(&ActionInput, Result<Value>) -> Result<Value> + Send + Sync + 'static,
    ) -> Self {
        self.after_transaction.insert(0, Arc::new(f));
        self
    }
    /// Wraps the transaction.
    pub fn around_transaction(
        mut self,
        f: impl Fn(ActionInput, &mut dyn FnMut(ActionInput) -> Result<Value>) -> Result<Value>
        + Send
        + Sync
        + 'static,
    ) -> Self {
        self.around_transaction.push(Arc::new(f));
        self
    }
    /// [`ActionInput::around_transaction`], outside of the hooks that were added so far.
    pub fn around_transaction_first(
        mut self,
        f: impl Fn(ActionInput, &mut dyn FnMut(ActionInput) -> Result<Value>) -> Result<Value>
        + Send
        + Sync
        + 'static,
    ) -> Self {
        self.around_transaction.insert(0, Arc::new(f));
        self
    }

    /// The context for the preparations, validations and implementation of this input.
    pub fn build_context(&self) -> crate::Context {
        crate::Context {
            actor: self.private.actor.clone(),
            tenant: self.tenant.clone(),
            as_of: self.as_of.clone(),
            authorize: self.private.authorize,
            tracer: self.private.tracer.clone(),
            domain: self.domain,
            source_context: self.context.clone(),
            bulk: false,
            message: None,
        }
    }
}

/// One `InvalidArgument` for each of the `fields`, or one for the `field`.
fn errors_from_keyword(error: &AshError) -> Vec<AshError> {
    let given: &Keyword = &error.data().fields;
    let build = |field: Value| {
        let mut new = AshError::new(ErrorKind::InvalidActionArgument).vars(&error.data().vars);
        if !field.is_nil() {
            new = new.with("field", field);
        }
        for name in ["message", "value"] {
            if let Some(value) = given.get(name) {
                new = new.with(name, value.clone());
            }
        }
        new.at_path(error.path())
    };
    let fields = given.fetch("fields").wrap_list();
    if fields.is_empty() {
        vec![build(given.fetch("field"))]
    } else {
        fields.into_iter().map(build).collect()
    }
}
