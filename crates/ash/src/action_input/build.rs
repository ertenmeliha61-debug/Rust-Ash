//! Preparing an input for its action.

use super::*;
use crate::actions::helpers::{maybe_embedded_domain, try_set_context_and_get_opts};
use crate::changeset::{SpanInfo, is_ignored_input, no_such_input, override_validation_message};
use crate::resource::validation::{self, Validation};
use crate::resource::{ActionStep, ActionType, PreparationDef, ValidationDef, preparation};
use crate::tracer::SpanType;
use crate::{Context, ErrorKind, Opts};

impl ActionInput {
    /// Builds the input for a generic action: casts and validates the arguments, and runs the
    /// preparations.
    pub fn for_action(
        resource: impl Into<Resource>,
        action: impl Into<Atom>,
        params: impl Into<Map>,
        opts: impl Into<Opts>,
    ) -> ActionInput {
        ActionInput::new(resource).with_action(action, params, opts)
    }
    /// [`ActionInput::for_action`] for an existing input.
    pub fn with_action(
        mut self,
        action: impl Into<Atom>,
        params: impl Into<Map>,
        opts: impl Into<Opts>,
    ) -> Self {
        let (name, opts) = (action.into(), opts.into());
        let resource = self.resource;
        let Some(action) = resource.action_of_type(name, ActionType::Action).cloned() else {
            let error = AshError::new(ErrorKind::NoSuchAction)
                .resource(resource)
                .with("action", name)
                .with("type", ActionType::Action.as_atom());
            return self.add_error(error);
        };
        self.action = Some(action.clone());
        self.domain = self
            .domain
            .or(opts.domain)
            .or_else(|| resource.domain())
            .or_else(|| maybe_embedded_domain(resource));
        if self.domain.is_none() {
            return self.add_error(AshError::framework(
                "Could not determine domain for action. Provide the `domain` option or configure a \
                 domain in the resource directly.",
            ));
        }
        let (input, opts) = try_set_context_and_get_opts(self.domain, self, opts);
        let opts = match opts {
            Ok(opts) => opts,
            Err(error) => return input.add_error(error),
        };
        let private = opts.private_arguments.clone().unwrap_or_default();
        let mut input =
            private.into_iter().fold(input, |input, (name, value)| match name.as_text() {
                Some(name) => input.set_private_argument(name, value),
                None => input,
            });
        if let Some(handler) = action.error_handler.clone() {
            input.handle_errors =
                Some(Arc::new(move |input, error| handler(&input.clone().into(), error)));
        }
        crate::writes::while_building(resource, action.name, || {
            input
                .cast_params(&action, params.into(), &opts)
                .set_defaults(&action)
                .require_arguments(&action)
                .run_preparations_and_validations(&action)
                .load(opts.load.clone().unwrap_or_default())
        })
    }

    fn cast_params(mut self, action: &Arc<Action>, params: Map, opts: &Opts) -> Self {
        self.params = std::mem::take(&mut self.params).merge(params.clone());
        params.into_iter().fold(self, |input, (key, value)| {
            let name = key.as_text().unwrap_or_default();
            let argument = action.arguments.iter().find(|a| a.public && a.name == *name);
            if let Some(argument) = argument {
                return input.set_argument(argument.name, value);
            }
            if is_ignored_input(opts.skip_unknown_inputs.as_ref(), &key) {
                return input;
            }
            let inputs = input.resource.action_inputs(action.name);
            let error = no_such_input(input.resource, action, &key, inputs);
            input.add_error_at(error, &[key])
        })
    }
    /// Defaults are for arguments that were left out, not for ones that are `nil`.
    fn set_defaults(self, action: &Action) -> Self {
        action.arguments.iter().fold(self, |input, argument| match &argument.default {
            Some(default) if !input.arguments.contains_key(&argument.name) => {
                input.set_argument(argument.name, default.resolve())
            }
            _ => input,
        })
    }
    fn require_arguments(self, action: &Action) -> Self {
        action.arguments.iter().filter(|a| !a.allow_nil).fold(self, |input, argument| {
            let given = input.arguments.get(&argument.name).is_some_and(|v| !v.is_nil());
            if given || input.invalid_keys.contains(&argument.name) {
                return input;
            }
            let error = AshError::required(argument.name, "argument").resource(input.resource);
            input.add_error(error)
        })
    }

    fn run_preparations_and_validations(self, action: &Action) -> Self {
        let resource = self.resource;
        let input = resource
            .preparations(ActionType::Action)
            .fold(self, |input, preparation| input.run_preparation(preparation));
        let input = action.steps.iter().fold(input, |input, step| match step {
            ActionStep::Preparation(preparation) => input.run_preparation(preparation),
            ActionStep::Validation(validation) => input.run_validation(validation),
            _ => input,
        });
        if action.skip_global_validations {
            return input;
        }
        resource
            .validations(ActionType::Action)
            .fold(input, |input, validation| input.run_validation(validation))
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
        let span = SpanInfo::of((&self).into());
        span.step(
            SpanType::Preparation,
            "preparation",
            || format!("prepare: {name}"),
            name,
            || def.preparation.prepare_input(self, &context),
        )
    }

    fn run_validation(self, def: &ValidationDef) -> Self {
        if let Err(error) = validation::assert_usable(&*def.validation, (&self).into()) {
            return self.add_error(error);
        }
        if def.before_action {
            let def = def.clone();
            return self.before_action(move |input| input.run_validation_now(&def));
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
        let span = SpanInfo::of((&self).into());
        let title = || format!("validate: {name}");
        let result = span.step(SpanType::Validation, "validation", title, name, || {
            validation::run(&*def.validation, (&self).into(), &context)
        });
        match (result, &def.message) {
            (Ok(()), _) => self,
            (Err(error), None) => self.add_error(error),
            (Err(error), Some(message)) => {
                let error = if error.input_kind() == Some(crate::error::ErrorInput::Keyword) {
                    error.message(message)
                } else {
                    override_validation_message(error, message)
                };
                self.add_error(error)
            }
        }
    }
}
