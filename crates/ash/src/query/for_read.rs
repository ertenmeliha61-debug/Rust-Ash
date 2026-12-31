//! Building a query for a read action.

use super::*;
use crate::actions::helpers::{maybe_embedded_domain, try_set_context_and_get_opts};
use crate::changeset::{SpanInfo, is_ignored_input, no_such_input, override_validation_message};
use crate::config::LogLevel;
use crate::error::{ErrorInput, TypeError};
use crate::expr::{TemplateOpts, fill_placeholders, template::references_actor};
use crate::resource::validation::{self, Validation};
use crate::resource::{
    ActionStep, ActionType, Argument, PreparationDef, ValidationDef, preparation,
};
use crate::tracer::{self, SpanType, telemetry};
use crate::{Context, ErrorKind, Opts, atom};

impl Query {
    /// Builds a query for a read action: casts and validates the arguments, and runs the
    /// preparations.
    pub fn for_read(
        self,
        action: impl Into<Atom>,
        args: impl Into<Map>,
        opts: impl Into<Opts>,
    ) -> Query {
        let (name, args, opts) = (action.into(), args.into(), opts.into());
        let resource = self.resource;
        let domain = self
            .domain
            .or(opts.domain)
            .or_else(|| resource.domain())
            .or_else(|| maybe_embedded_domain(resource));
        if domain.is_none() {
            return self.add_error(AshError::framework(
                "Could not determine domain for query. Provide the `domain` option or configure a \
                 domain in the resource directly.",
            ));
        }
        let (mut query, opts) = try_set_context_and_get_opts(domain, self, opts);
        let opts = match opts {
            Ok(opts) => opts,
            Err(error) => return query.add_error(error),
        };
        query.params = std::mem::take(&mut query.params).merge(args.clone());

        let Some(action) = resource.action_of_type(name, ActionType::Read) else {
            return query.add_error(no_such_action(resource, name));
        };
        if let Some(load) = &opts.load {
            query = query.load(load.clone());
        }

        let title = || format!("query:{}:{name}", resource.trace_name());
        let metadata = || SpanInfo::of((&query).into()).metadata().with("action", action.name);
        let short_name = || Map::new().with("resource_short_name", resource.short_name());
        let metadata = metadata();
        tracer::span(
            &opts.tracer,
            SpanType::Query,
            title,
            || metadata,
            || {
                telemetry::span(&["ash", "query"], short_name, || {
                    let build = || query.build_for_action(action, args, &opts);
                    crate::writes::while_building(resource, action.name, build)
                })
            },
        )
    }
    fn build_for_action(mut self, action: &Arc<Action>, args: Map, opts: &Opts) -> Query {
        self.action = Some(action.clone());
        self.validated_for_action = None;
        // Arguments that were set before the action was known are cast now.
        for (name, value) in self.arguments.clone() {
            self = self.set_argument(name, value);
        }
        let timeout = self.timeout.or(opts.timeout);
        self = self.timeout(timeout);
        if let Some(tenant) = opts.tenant.as_ref().filter(|tenant| !tenant.is_nil()) {
            self = self.set_tenant(tenant.clone());
        }
        if let Some(as_of) = &opts.as_of {
            self = self.as_of(as_of.clone());
        }
        self = self.cast_params(action, args, opts);
        for argument in &action.arguments {
            if let Some(default) = &argument.default
                && self.fetch_argument(argument.name).is_none()
            {
                self.arguments.insert(argument.name, default.resolve());
            }
        }
        self = self
            .require_arguments(action)
            .run_preparations(action)
            .add_action_filter(action, opts.actor.as_ref());
        self.validated_for_action = Some(action.name);
        self
    }

    fn cast_params(mut self, action: &Action, args: Map, opts: &Opts) -> Self {
        let skipped = opts.skip_unknown_inputs.as_ref().unwrap_or(&action.skip_unknown_inputs);
        for (key, value) in args {
            let name = key.as_text().unwrap_or_default();
            let argument = action.arguments.iter().find(|a| a.public && a.name.as_str() == name);
            self = match argument {
                Some(argument) => self.set_argument(argument.name, value),
                None if is_ignored_input(Some(skipped), &key) => self,
                None => {
                    let inputs: Vec<Atom> = action.arguments.iter().map(|a| a.name).collect();
                    let error = no_such_input(self.resource, action, &key, &inputs);
                    self.add_error_at(error, &[key])
                }
            };
        }
        for (name, value) in opts.private_arguments.iter().flatten() {
            if let Some(argument) = name.as_text().and_then(|name| action.argument(name)) {
                self = self.set_argument(argument.name, value.clone());
            }
        }
        self
    }
    fn require_arguments(self, action: &Action) -> Self {
        action.arguments.iter().filter(|argument| !argument.allow_nil).fold(
            self,
            |query, argument| {
                let present = query.arguments.get(&argument.name).is_some_and(|v| !v.is_nil());
                if present || query.invalid_keys.contains(&argument.name) {
                    return query;
                }
                let error = AshError::new(ErrorKind::QueryRequired)
                    .resource(query.resource)
                    .field(argument.name)
                    .with("type", atom!("argument"));
                query.add_error(error)
            },
        )
    }

    fn run_preparations(self, action: &Action) -> Self {
        let resource = self.resource;
        let query = resource
            .preparations(ActionType::Read)
            .fold(self, |query, preparation| query.run_preparation(preparation));
        let query = action.steps.iter().fold(query, |query, step| match step {
            ActionStep::Preparation(preparation) => query.run_preparation(preparation),
            ActionStep::Validation(validation) => query.run_validation(validation),
            ActionStep::Change(_) | ActionStep::PipeThrough(_) | ActionStep::Emit(_) => query,
        });
        if action.skip_global_validations {
            return query;
        }
        resource
            .validations(ActionType::Read)
            .fold(query, |query, validation| query.run_validation(validation))
    }
    /// Whether all conditions of a `where` hold.
    fn conditions_hold(
        &self,
        conditions: &[Arc<dyn Validation>],
        context: &Context,
    ) -> Result<bool> {
        for condition in conditions {
            if !validation::holds(&**condition, self.into(), context)? {
                return Ok(false);
            }
        }
        Ok(true)
    }
    fn run_preparation(self, def: &PreparationDef) -> Self {
        if def.only_when_valid && !self.valid {
            return self;
        }
        let name = def.preparation.name();
        let context = self.build_context();
        let usable = preparation::assert_usable(&*def.preparation, (&self).into())
            .and_then(|()| self.conditions_hold(&def.where_, &context));
        match usable {
            Ok(true) => {}
            Ok(false) => return self,
            Err(error) => return self.add_error(error),
        }
        let title = || format!("prepare: {name}");
        SpanInfo::of((&self).into()).step(SpanType::Preparation, "preparation", title, name, || {
            def.preparation.prepare(self, &context)
        })
    }
    fn run_validation(self, def: &ValidationDef) -> Self {
        if def.only_when_valid && !self.valid {
            return self;
        }
        if let Err(error) = validation::assert_usable(&*def.validation, (&self).into()) {
            return self.add_error(error);
        }
        if def.before_action {
            let def = def.clone();
            return self.before_action(move |query| query.run_validation_now(&def));
        }
        self.run_validation_now(def)
    }
    fn run_validation_now(self, def: &ValidationDef) -> Self {
        if def.only_when_valid && !self.valid {
            return self;
        }
        let mut context = self.build_context();
        match self.conditions_hold(&def.where_, &context) {
            Ok(true) => {}
            Ok(false) => return self,
            Err(error) => return self.add_error(error),
        }
        context.message = def.message.clone();
        let name = def.validation.name();
        let title = || format!("validate: {name}");
        let result = SpanInfo::of((&self).into()).step(
            SpanType::Validation,
            "validation",
            title,
            name,
            || validation::run(&*def.validation, (&self).into(), &context),
        );
        match (result, &def.message) {
            (Ok(()), _) => self,
            (Err(error), None) => self.add_error(error),
            (Err(error), Some(message)) if error.input_kind() == Some(ErrorInput::Keyword) => {
                self.add_error(error.message(message))
            }
            (Err(error), Some(message)) => {
                self.add_error(override_validation_message(error, message))
            }
        }
    }

    fn add_action_filter(self, action: &Action, actor: Option<&Value>) -> Self {
        let Some(filter) = &action.filter else { return self };
        if actor.is_none_or(Value::is_nil) && references_actor(filter) {
            return self.add_error(AshError::new(ErrorKind::ReadActionRequiresActor));
        }
        let arguments = self.arguments_map();
        let filled = fill_placeholders(
            filter,
            &TemplateOpts {
                actor: Some(actor.unwrap_or(&Value::Nil)),
                tenant: Some(self.to_tenant.as_ref().unwrap_or(&Value::Nil)),
                args: Some(&arguments),
                context: Some(&self.context),
                private: Some(&self.private),
                ..Default::default()
            },
        );
        match filled {
            Ok(filter) => self.filter(filter),
            Err(error) => self.add_error_at(error, &[Value::atom("filter")]),
        }
    }
    /// The arguments as a map with atom keys, as templates expect them.
    pub(crate) fn arguments_map(&self) -> Map {
        Map::from(&self.arguments)
    }

    /// Sets an argument. When the query was built for an action, the value is cast and validated,
    /// and names that are not arguments of the action are ignored.
    pub fn set_argument(mut self, argument: impl Into<Atom>, value: impl Into<Value>) -> Self {
        let (name, value) = (argument.into(), value.into());
        self.warn_if_validated("set_argument");
        let Some(action) = self.action.clone() else {
            self.arguments.insert(name, value);
            return self;
        };
        let Some(argument) = action.argument(name) else { return self };
        let constraints =
            crate::types::include_source(&argument.type_, &argument.constraints, &self);
        let list = crate::types::handle_indexed_maps(&argument.type_, value.clone());
        match crate::types::cast(&argument.type_, list, &constraints) {
            Ok(casted) => {
                self.arguments.insert(name, casted);
                self
            }
            Err(error) => {
                self.arguments.insert(name, value.clone());
                self.add_invalid_argument(argument, value, error)
            }
        }
    }
    fn add_invalid_argument(mut self, argument: &Argument, value: Value, error: TypeError) -> Self {
        self.invalid_keys.insert(argument.name);
        let kind = ErrorKind::InvalidQueryArgument;
        crate::types::errors_for_field(error, argument.name, kind, Some(&value))
            .into_iter()
            .fold(self, |query, error| query.add_error(error))
    }
    fn warn_if_validated(&self, function: &str) {
        if let Some(action) = self.validated_for_action {
            crate::config::log_with(LogLevel::Warn, || {
                format!(
                    "Query has already been validated for action {action:?}.\n\n\
                     For safety, we prevent any changes after that point because they will bypass \
                     validations or other action logic.\nHowever, you should prefer a pattern like \
                     the below, which makes any custom modifications *before* calling the action.\
                     \n\n  Query::new(resource).{function}(..).for_read(..)\n"
                )
            });
        }
    }
}

fn no_such_action(resource: Resource, name: Atom) -> AshError {
    AshError::new(ErrorKind::NoSuchAction)
        .resource(resource)
        .with("action", name)
        .with("type", ActionType::Read.as_atom())
}
