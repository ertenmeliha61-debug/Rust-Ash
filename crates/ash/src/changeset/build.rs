//! Building of changesets for actions.

use super::attributes::ChangeMode;
use super::*;
use crate::actions::helpers::{maybe_embedded_domain, try_set_context_and_get_opts, upsert_keys};
use crate::gettext::error_message;
use crate::resource::validation::Validation;
use crate::resource::{
    Accept, ActionStep, Attribute, ChangeDef, DefaultValue, Identity, RelationshipType,
    ValidationDef,
};
use crate::tracer::{self, SpanType, telemetry};
use crate::{Context, ErrorKind, Opts, Query};

/// What to do with a change or validation that has to run atomically, but can not.
const NO_ATOMIC_CREATES: &str = "Create actions cannot be made atomic";

impl Changeset {
    /// An empty changeset without an action. Attributes and arguments that are set on it can be
    /// used by the changes of the action it is turned into with [`Changeset::for_action`].
    pub fn new(initial: impl Into<Initial>) -> Changeset {
        let (resource, data, action_type) = match initial.into() {
            Initial::Changeset(changeset) => return *changeset,
            Initial::Record(record) => (record.resource, record, ActionType::Update),
            Initial::Resource(resource) => {
                (resource, Box::new(Record::new(resource)), ActionType::Create)
            }
        };
        let tenant = data.get_metadata("tenant").cloned().unwrap_or_default();
        let changeset = Changeset::empty(resource, ChangesetData::Record(data), action_type);
        changeset.set_context(resource.default_context().clone()).set_tenant(tenant)
    }
    pub(super) fn empty(
        resource: Resource,
        data: ChangesetData,
        action_type: ActionType,
    ) -> Changeset {
        Changeset {
            resource,
            domain: None,
            action: None,
            action_type,
            data,
            attributes: IndexMap::new(),
            arguments: IndexMap::new(),
            params: Map::new(),
            defaults: vec![],
            atomics: vec![],
            create_atomics: vec![],
            atomic_validations: vec![],
            no_atomic_constraints: vec![],
            casted_attributes: Map::new(),
            casted_arguments: Map::new(),
            relationships: IndexMap::new(),
            filter: None,
            added_filter: None,
            attribute_changes: IndexMap::new(),
            atomic_changes: vec![],
            context_changes: Map::new(),
            atomic_after_action_prepend: vec![],
            atomic_after_action: vec![],
            atomic_after_transaction_prepend: vec![],
            atomic_after_transaction: vec![],
            context: Map::new(),
            private: Default::default(),
            tenant: None,
            to_tenant: None,
            as_of: None,
            timeout: None,
            select: None,
            action_select: vec![],
            load: LoadStatement::default(),
            errors: vec![],
            valid: true,
            invalid_keys: HashSet::new(),
            handle_errors: None,
            action_failed: false,
            phase: Phase::Pending,
            validated_for_action: None,
            before_action: vec![],
            after_action: vec![],
            around_action: vec![],
            before_transaction: vec![],
            after_transaction: vec![],
            around_transaction: vec![],
            authorize_results: vec![],
            dirty_hooks: vec![],
        }
    }

    /// Builds a changeset for an action of any type: casts and validates the input, and runs the
    /// changes.
    ///
    /// Creates start from a resource, updates and destroys from a record. Mistakes, such as an
    /// action that does not exist, are errors of the changeset like invalid input.
    pub fn for_action(
        initial: impl Into<Initial>,
        action: impl Into<Atom>,
        params: impl Into<Map>,
        opts: impl Into<Opts>,
    ) -> Changeset {
        let (initial, action) = (initial.into(), action.into());
        let resource = initial.resource();
        match resource.action(action).map(|a| a.type_) {
            Some(ActionType::Create) => Changeset::for_create(initial, action, params, opts),
            Some(ActionType::Update) => Changeset::for_update(initial, action, params, opts),
            Some(ActionType::Destroy) => Changeset::for_destroy(initial, action, params, opts),
            Some(type_) => {
                let article = if type_ == ActionType::Read { "a read" } else { "a generic" };
                Changeset::new(initial).wrong_usage(format!(
                    "Passed {article} action `{resource:?}.{action}` into `Changeset::for_action`. \
                     Use `Query::for_read` or `ActionInput::for_action` instead."
                ))
            }
            None => {
                let changeset = Changeset::new(initial);
                let type_ = changeset.action_type;
                changeset.no_such_action(action, type_)
            }
        }
    }
    /// [`Changeset::for_action`] for create actions.
    pub fn for_create(
        initial: impl Into<Initial>,
        action: impl Into<Atom>,
        params: impl Into<Map>,
        opts: impl Into<Opts>,
    ) -> Changeset {
        let (name, opts) = (action.into(), opts.into());
        let mut changeset = Changeset::new(initial);
        if changeset.action_type != ActionType::Create {
            let got = format!("{:?}", changeset.data);
            return changeset.wrong_usage(format!(
                "The first argument of `Changeset::for_create` must be a resource.\n\nGot:\n\n{got}"
            ));
        }
        let resource = changeset.resource;
        let Some(action) = resource.action_of_type(name, ActionType::Create) else {
            return changeset.no_such_action(name, ActionType::Create);
        };

        let upsert = Opts::is_true(opts.upsert) || action.upsert;
        let identity = opts.upsert_identity.or(action.upsert_identity);
        let fields = opts.upsert_fields.clone().or_else(|| action.upsert_fields.clone());
        let keys =
            if upsert { upsert_keys(resource, identity).unwrap_or_default() } else { vec![] };
        let expanded = fields.as_ref().map(|f| Changeset::expand_upsert_fields(f, resource, &keys));

        let private = &mut changeset.private;
        private.upsert = upsert;
        private.upsert_identity = identity;
        private.upsert_condition =
            opts.upsert_condition.clone().or_else(|| action.upsert_condition.clone());
        private.return_skipped_upsert =
            opts.return_skipped_upsert.unwrap_or(false) || action.return_skipped_upsert;
        if matches!(fields, Some(UpsertFields::ReplaceAll | UpsertFields::ReplaceAllExcept(_))) {
            private.upsert_fields_initial = expanded.clone();
            private.upsert_fields_spec = fields;
        }
        private.upsert_fields = expanded;
        changeset.do_for_action(name, params.into(), opts)
    }
    /// [`Changeset::for_action`] for update actions.
    pub fn for_update(
        initial: impl Into<Initial>,
        action: impl Into<Atom>,
        params: impl Into<Map>,
        opts: impl Into<Opts>,
    ) -> Changeset {
        let changeset = Changeset::new(initial.into().without_internal_metadata());
        // A destroy is possible to support soft destroys.
        if changeset.action_type == ActionType::Create {
            let got = changeset.resource;
            return changeset.wrong_usage(format!(
                "The first argument of `Changeset::for_update` must be one of:

- a record
- a changeset with an action_type `:destroy`.

Got:

{got:?}"
            ));
        }
        changeset.do_for_action(action.into(), params.into(), opts.into())
    }
    /// [`Changeset::for_action`] for destroy actions.
    pub fn for_destroy(
        initial: impl Into<Initial>,
        action: impl Into<Atom>,
        params: impl Into<Map>,
        opts: impl Into<Opts>,
    ) -> Changeset {
        let initial = initial.into().without_internal_metadata();
        if let Initial::Resource(resource) = initial {
            return Changeset::new(resource).wrong_usage(format!(
                "The first argument of `Changeset::for_destroy` must be one of:

- a record
- a changeset with an action_type `:destroy`.

Got:

{resource:?}"
            ));
        }
        let (name, params, opts) = (action.into(), params.into(), opts.into());
        let mut changeset = Changeset::new(initial);
        changeset.action_type = ActionType::Destroy;
        let Some(action) = changeset.resource.action_of_type(name, ActionType::Destroy).cloned()
        else {
            return changeset.no_such_action(name, ActionType::Destroy);
        };
        if action.soft {
            return changeset.do_for_action(name, params, opts);
        }
        let (mut changeset, opts) = match changeset.start(&action, opts) {
            Ok(started) => started,
            Err(changeset) => return *changeset,
        };
        changeset.timeout = changeset.timeout.or(opts.timeout);
        let given = opts.tenant.clone().filter(|tenant| !tenant.is_nil());
        let tenant = given.or_else(|| changeset.tenant.clone()).unwrap_or_default();
        changeset.in_span(action.name, |changeset| {
            changeset
                .set_private_arguments_for_action(opts.private_arguments.as_ref())
                .use_error_handler_of(&action)
                .load_with(opts.load.clone().unwrap_or_default(), Opts::is_true(opts.strict))
                .set_tenant(tenant)
                .cast_params(&action, params, &opts)
                .set_argument_defaults(&action)
                .require_arguments(&action)
                .validate_attributes_accepted(&action)
                .run_action_changes(&action)
                .add_validations(&action)
                .mark_validated(&action)
        })
    }

    /// Passes a mistake of the caller on as an error.
    fn wrong_usage(self, message: String) -> Self {
        self.add_error(AshError::framework(message))
    }
    fn no_such_action(self, name: Atom, type_: ActionType) -> Self {
        let error = AshError::new(ErrorKind::NoSuchAction)
            .resource(self.resource)
            .with("action", name)
            .with("type", type_.as_atom());
        self.add_error(error)
    }

    /// Finds the domain, and applies the options that all kinds of actions have in common. An `Err`
    /// is a changeset that does not have to be built any further.
    fn start(
        mut self,
        action: &Arc<Action>,
        opts: Opts,
    ) -> std::result::Result<(Changeset, Opts), Box<Changeset>> {
        let domain = self
            .domain
            .or(opts.domain)
            .or_else(|| self.resource.domain())
            .or_else(|| maybe_embedded_domain(self.resource));
        if domain.is_none() {
            return Err(Box::new(
                self.wrong_usage(
                    "Could not determine domain for changeset. Provide the `domain` option or \
                 configure a domain in the resource directly."
                        .into(),
                ),
            ));
        }
        self.domain = domain;
        self.action = Some(action.clone());
        let valid = self.valid;
        let (changeset, opts) = try_set_context_and_get_opts(domain, self, opts);
        match opts {
            // Options that are refused do not hide mistakes in the input.
            Ok(opts) if valid => Ok((changeset, opts)),
            Ok(_) => Err(Box::new(changeset)),
            Err(error) => Err(Box::new(changeset.add_error(error))),
        }
    }

    /// Everything that create, update, and soft destroy actions have in common.
    fn do_for_action(self, name: Atom, params: Map, opts: Opts) -> Changeset {
        let Some(action) = self.resource.action(name).cloned() else {
            let type_ = self.action_type;
            return self.no_such_action(name, type_);
        };
        let (changeset, opts) = match self.start(&action, opts) {
            Ok(started) => started,
            Err(changeset) => return *changeset,
        };
        let expected = changeset.action_type;
        if action.type_ != expected {
            let (type_, expected) = (action.type_.as_atom(), expected.as_atom());
            let resource = changeset.resource;
            return changeset.wrong_usage(format!(
                "Action {name:?} is a {type_:?} action, but we were expecting an {expected:?} \
                 action.\n\nPerhaps `{resource:?}.{name}` is not an {expected:?} action?"
            ));
        }
        let condition = changeset.private.upsert_condition.clone();
        changeset.in_span(action.name, |changeset| {
            let changeset = changeset
                .set_private_arguments_for_action(opts.private_arguments.as_ref())
                .prepare_for_action(&action, &opts)
                .handle_params(&action, Some(params), &opts);
            let changeset = match condition {
                Some(condition) => changeset.filter(condition),
                None => changeset,
            };
            let changeset = changeset
                .run_action_changes(&action)
                .add_validations(&action)
                .mark_validated(&action)
                .eager_validate_identities();
            if opts.require.unwrap_or(true) {
                changeset.require_values(action.type_, false, None)
            } else {
                changeset
            }
        })
    }

    /// Runs the building of a changeset inside of a span.
    fn in_span(self, name: Atom, build: impl FnOnce(Changeset) -> Changeset) -> Changeset {
        let resource = self.resource;
        let span = SpanInfo::of((&self).into());
        let tracers = self.private.tracer.clone();
        let action = self.action.as_ref().map(|a| a.name.as_str()).unwrap_or_default();
        tracer::span(
            &tracers,
            SpanType::Changeset,
            || format!("changeset:{}:{action}", resource.trace_name()),
            || span.metadata(),
            || {
                telemetry::span(
                    &["ash", "changeset"],
                    || Map::new().with("resource_short_name", resource.short_name()),
                    || crate::writes::while_building(resource, name, || build(self)),
                )
            },
        )
    }

    /// Applies options, and casts the arguments that were set before the action was known.
    pub(crate) fn prepare_for_action(mut self, action: &Arc<Action>, opts: &Opts) -> Self {
        self.action = Some(action.clone());
        self.timeout = self.timeout.or(opts.timeout);
        self.action_type = action.type_;
        let given = opts.tenant.clone().filter(|tenant| !tenant.is_nil());
        let tenant = given
            .or_else(|| self.tenant.clone())
            .or_else(|| self.data_record().and_then(|data| data.get_metadata("tenant")).cloned());
        let refused = self.errors.iter().any(|error| error.kind() == ErrorKind::InvalidAsOf);
        let as_of = opts.as_of.clone().or_else(|| self.as_of.clone()).filter(|_| !refused);
        let arguments = self.arguments.clone();
        let changeset = arguments
            .into_iter()
            .fold(self, |changeset, (name, value)| changeset.set_argument(name, value))
            .use_error_handler_of(action)
            .load_with(opts.load.clone().unwrap_or_default(), Opts::is_true(opts.strict))
            .set_tenant(tenant.unwrap_or_default());
        match as_of {
            Some(as_of) => changeset.as_of(as_of),
            None => changeset,
        }
    }
    fn use_error_handler_of(mut self, action: &Action) -> Self {
        if let Some(handler) = action.error_handler.clone() {
            self.handle_errors =
                Some(Arc::new(move |changeset, error| handler(&changeset.clone().into(), error)));
        }
        self
    }

    /// Casts the input, and sets defaults. Without `params`, everything that was already set is
    /// taken as it is.
    pub(crate) fn handle_params(
        self,
        action: &Arc<Action>,
        params: Option<Map>,
        opts: &Opts,
    ) -> Self {
        let changeset = match params {
            Some(params) => self.cast_params(action, params, opts),
            None => self,
        };
        let action_type = changeset.action_type;
        changeset
            .set_argument_defaults(action)
            .require_arguments(action)
            .validate_attributes_accepted(action)
            .require_values(action.type_, false, Some(&action.require_attributes))
            .set_defaults(action_type, false)
    }

    fn cast_params(mut self, action: &Arc<Action>, params: Map, opts: &Opts) -> Self {
        self.params = std::mem::take(&mut self.params).merge(params.clone());
        self.casted_arguments = Map::new();
        self.casted_attributes = Map::new();
        let mode = ChangeMode { force: false, store_casted: true };
        params.into_iter().fold(self, |changeset, (key, value)| {
            let name = key.as_text().unwrap_or_default();
            let argument = action.arguments.iter().find(|a| a.public && a.name == *name);
            if let Some(argument) = argument {
                return changeset.do_set_argument(argument.name, value, true);
            }
            let accepted = action.accepted().iter().find(|attribute| **attribute == *name);
            let attribute = accepted.and_then(|name| changeset.resource.attribute(*name));
            match attribute {
                Some(attribute) if attribute.writable => {
                    changeset.do_change_attribute(attribute.name, value, mode)
                }
                _ if is_ignored_input(opts.skip_unknown_inputs.as_ref(), &key) => changeset,
                // Private arguments are not input, but this does not give away that they exist.
                _ if action.arguments.iter().any(|a| a.name == *name)
                    && changeset.resource.attribute_names().iter().all(|a| *a != *name) =>
                {
                    changeset
                }
                _ => {
                    let error = changeset.no_such_input(action, &key);
                    changeset.add_error(error)
                }
            }
        })
    }

    pub(super) fn set_argument_defaults(mut self, action: &Action) -> Self {
        for argument in &action.arguments {
            if let Some(default) = &argument.default
                && !self.arguments.contains_key(&argument.name)
            {
                let value = self.resolve_default(default, argument.name);
                self.arguments.insert(argument.name, value);
            }
        }
        self
    }
    pub(super) fn require_arguments(self, action: &Action) -> Self {
        action.arguments.iter().filter(|a| !a.allow_nil).fold(self, |changeset, argument| {
            let given = changeset.arguments.get(&argument.name).is_some_and(|v| !v.is_nil());
            if given || changeset.invalid_keys.contains(&argument.name) {
                return changeset;
            }
            let error = AshError::required(argument.name, "argument").resource(changeset.resource);
            changeset.add_error(error)
        })
    }
    fn validate_attributes_accepted(self, action: &Action) -> Self {
        let Some(Accept::Names(accepted)) = &action.accept else {
            return self;
        };
        let refused: Vec<(Atom, Value)> = self
            .attributes
            .iter()
            .filter(|(name, _)| !accepted.contains(name))
            .map(|(name, value)| (*name, value.clone()))
            .collect();
        refused.into_iter().fold(self, |changeset, (name, value)| {
            let error =
                AshError::invalid_attribute(name, error_message("cannot be changed")).value(value);
            changeset.add_error(error)
        })
    }
    fn mark_validated(mut self, action: &Action) -> Self {
        self.validated_for_action = Some(action.name);
        self
    }

    // Changes and validations
    fn run_action_changes(self, action: &Arc<Action>) -> Self {
        let resource = self.resource;
        let changeset = action
            .steps
            .iter()
            .fold(self.with_phase(Phase::Validate), |changeset, step| changeset.run_step(step));
        resource
            .changes(changeset.action_type)
            .fold(changeset, |changeset, change| changeset.run_change(change))
            .with_phase(Phase::Pending)
    }
    pub(crate) fn run_step(self, step: &ActionStep) -> Self {
        match step {
            ActionStep::Change(change) => self.run_change(change),
            ActionStep::Validation(validation) => self.run_validation_step(validation),
            _ => self,
        }
    }
    fn can_not_be_atomic(&self, name: Atom, reason: &str) -> AshError {
        AshError::new(ErrorKind::CanNotBeAtomic)
            .resource(self.resource)
            .with("change", name)
            .with("reason", reason)
    }
    fn is_create(&self) -> bool {
        self.action.as_ref().map_or(self.action_type, |a| a.type_) == ActionType::Create
    }

    fn run_change(self, def: &ChangeDef) -> Self {
        if def.only_when_valid && !self.valid {
            return self;
        }
        let change = &def.change;
        let name = change.name();
        let only_atomic = !(change.has_change() || change.has_batch_change());
        if def.always_atomic && self.is_create() {
            let error = self.can_not_be_atomic(name, NO_ATOMIC_CREATES);
            return self.add_error(error);
        }
        if (def.always_atomic || only_atomic) && !self.is_create() {
            return self.run_change_atomically(def);
        }
        let context = self.build_context();
        let span = SpanInfo::of((&self).into());
        // There is no record yet, so the conditions of creates can always be checked right away.
        for condition in &def.where_ {
            let title = || format!("change condition: {}", condition.name());
            let holds =
                span.step(SpanType::Validation, "validation", title, condition.name(), || {
                    self.condition_holds(&**condition, &context)
                });
            match holds {
                Ok(true) => {}
                Ok(false) => return self,
                Err(error) => return self.add_error(error),
            }
        }
        if only_atomic {
            return self.run_change_atomically(&ChangeDef { where_: vec![], ..def.clone() });
        }
        let title = || format!("change: {name}");
        span.step(SpanType::Change, "change", title, name, || {
            crate::resource::change::run(change, self, &context)
        })
    }

    fn run_change_atomically(self, def: &ChangeDef) -> Self {
        let name = def.change.name();
        let context = self.build_context();
        match self.clone().run_atomic_change(def, &context) {
            Ok(changeset) => changeset,
            Err(reason) if def.always_atomic => self.add_error(format!(
                "Change {name} was configured with `always_atomic?` to `true`, but could not be \
                 done atomically: {reason}"
            )),
            Err(reason) => self.add_error(format!(
                "Change {name} must be atomic, but could not be done atomically: {reason}"
            )),
        }
    }

    /// Whether a condition in `where` holds. An `Err` means that it can not be used here.
    pub(crate) fn condition_holds(
        &self,
        condition: &dyn Validation,
        context: &Context,
    ) -> Result<bool> {
        crate::resource::validation::holds(condition, self.into(), context)
    }

    /// Runs a validation of an action, which other than a global one may be configured to run
    /// atomically.
    fn run_validation_step(self, def: &ValidationDef) -> Self {
        if def.only_when_valid && !self.valid {
            return self;
        }
        if def.always_atomic {
            self.run_validation_atomically(def)
        } else {
            self.run_validation(def)
        }
    }
    fn run_validation_atomically(self, def: &ValidationDef) -> Self {
        let name = def.validation.name();
        if self.is_create() {
            let error = self.can_not_be_atomic(name, NO_ATOMIC_CREATES);
            return self.add_error(error);
        }
        let context = self.build_context();
        match self.clone().run_atomic_validation(def, &context) {
            Ok(changeset) => changeset,
            Err(reason) => self.add_error(format!(
                "Validation {name} must be run atomically, but it could not be: {reason}"
            )),
        }
    }
    pub(crate) fn run_validation(self, def: &ValidationDef) -> Self {
        if !def.validation.has_validate() || !def.where_.iter().all(|v| v.has_validate()) {
            return self.run_validation_atomically(def);
        }
        if def.before_action {
            let def = def.clone();
            return self.before_action(move |changeset| changeset.run_validation_now(&def));
        }
        self.run_validation_now(def)
    }
    fn run_validation_now(self, def: &ValidationDef) -> Self {
        if def.only_when_valid && !self.valid {
            return self;
        }
        let mut context = self.build_context();
        for condition in &def.where_ {
            match self.condition_holds(&**condition, &context) {
                Ok(true) => {}
                Ok(false) => return self,
                Err(error) => return self.add_error(error),
            }
        }
        context.message = def.message.clone();
        let name = def.validation.name();
        let result = SpanInfo::of((&self).into()).step(
            SpanType::Validation,
            "validation",
            || format!("validate: {name}"),
            name,
            || crate::resource::validation::run(&*def.validation, (&self).into(), &context),
        );
        match result {
            Ok(()) => self,
            Err(error) => self.add_validation_error(error, def.message.as_deref()),
        }
    }
    /// Runs the global validations.
    fn add_validations(self, action: &Action) -> Self {
        if action.skip_global_validations {
            return self;
        }
        self.resource.validations(self.action_type).fold(self, |changeset, def| {
            if action.delay_global_validations && !def.before_action {
                let def = ValidationDef { before_action: true, ..def.clone() };
                changeset.run_validation(&def)
            } else {
                changeset.run_validation(def)
            }
        })
    }

    // Identities
    fn eager_validate_identities(self) -> Self {
        self.resource.identities().iter().fold(self, |changeset, identity| {
            let own_domain = changeset.domain;
            let domain_for = |enabled: bool, with: Option<crate::DomainRef>| {
                with.map(|domain| domain.get()).or(own_domain.filter(|_| enabled))
            };
            let changeset = match domain_for(identity.eager_check, identity.eager_check_with) {
                Some(domain) => changeset.validate_identity(identity, domain),
                None => changeset,
            };
            match domain_for(identity.pre_check, identity.pre_check_with) {
                Some(domain) => changeset
                    .before_action(move |changeset| changeset.validate_identity(identity, domain)),
                None => changeset,
            }
        })
    }
    /// Reads whether another record already has the values of an identity.
    fn validate_identity(self, identity: &'static Identity, domain: Domain) -> Self {
        let writes = self
            .action
            .as_ref()
            .is_some_and(|a| a.soft || matches!(a.type_, ActionType::Create | ActionType::Update));
        let is_target = self.private.upsert_identity == Some(identity.name);
        let changes = self.action_type == ActionType::Create
            || identity.keys.iter().any(|key| self.changing_attribute(*key));
        // What an expression results in is only known to the data layer.
        let is_known = !identity.keys.iter().any(|key| has(&self.atomics, *key));
        if !writes || is_target || !changes || !is_known {
            return self;
        }
        if identity.keys.iter().any(|key| self.resource.calculation(*key).is_some()) {
            return self.wrong_usage(
                "Cannot pre or eager check an identity based on calculated fields.".into(),
            );
        }
        let values: Vec<Value> = identity.keys.iter().map(|key| self.get_attribute(*key)).collect();
        if identity.nils_distinct && values.iter().any(Value::is_nil) {
            return self;
        }
        if identity.all_tenants && !self.resource.multitenancy_global() {
            return self.wrong_usage(
                "Cannot pre or eager check an identity that has `all_tenants?: true`
unless the resource supports global multitenancy."
                    .into(),
            );
        }
        let filter: Map = identity
            .keys
            .iter()
            .zip(values)
            .map(|(key, value)| match value {
                Value::Nil => (Value::Atom(*key), Value::map(Map::new().with("is_nil", true))),
                value => (Value::Atom(*key), value),
            })
            .collect();
        let existing = self.resource.require_primary_action(ActionType::Read).and_then(|read| {
            let mut opts = Opts::new().domain(domain);
            opts.tenant = self.tenant.clone().filter(|_| !identity.all_tenants);
            opts.actor = self.private.actor.clone();
            opts.authorize = self.private.authorize;
            opts.tracer = self.private.tracer.clone();
            // A write only conflicts with what is valid at the time it applies to.
            opts.as_of = self.as_of.as_ref().and_then(AsOf::write_instant).map(AsOf::from);
            let query = Query::new(self.resource).for_read(read.name, Map::new(), opts);
            let mut query = query.filter(filter).limit(1);
            query.private.internal = true;
            crate::read_one(query, Opts::new().authorize(false))
        });
        match existing {
            Ok(None) => self,
            Ok(Some(_)) => {
                let fields = identity.field_names.as_ref().unwrap_or(&identity.keys);
                let message = identity.message.as_deref().unwrap_or("has already been taken");
                self.add_error(AshError::invalid_changes(fields, message))
            }
            Err(error) => self.add_error(error),
        }
    }

    // Required values
    /// Adds errors for attributes that must have a value, but do not. `final_` includes attributes
    /// that are not set by input, which are only required once the action runs. `names` checks other
    /// attributes than the ones that the action requires.
    pub(crate) fn require_values(
        self,
        action_type: ActionType,
        final_: bool,
        names: Option<&[Atom]>,
    ) -> Self {
        let Some(action) = self.action.clone() else {
            return self;
        };
        let resource = self.resource;
        let attributes: Vec<&'static Arc<Attribute>> = match names {
            Some(names) => names.iter().filter_map(|name| resource.attribute(*name)).collect(),
            None if final_ => resource.attributes_to_require().iter().collect(),
            None => resource.action_attributes_to_require(action.name).iter().collect(),
        };
        let missing: Vec<&Attribute> = attributes
            .into_iter()
            .map(|attribute| &**attribute)
            .filter(|attribute| {
                let name = attribute.name;
                if (!final_ && self.attribute_is_managed(name, false))
                    || self.invalid_keys.contains(&name)
                {
                    return false;
                }
                let is_nil = || self.get_attribute(name).is_nil();
                match action_type {
                    ActionType::Create if has(&self.create_atomics, name) => false,
                    ActionType::Create if self.changing_attribute(name) => is_nil(),
                    ActionType::Create => {
                        attribute.default.is_none() || action.require_attributes.contains(&name)
                    }
                    ActionType::Update => {
                        let setting = self.attributes.contains_key(&name)
                            || self.casted_attributes.get_atom(name).is_some();
                        setting && !has(&self.atomics, name) && is_nil()
                    }
                    _ => false,
                }
            })
            .collect();
        missing.into_iter().fold(self, |changeset, attribute| {
            changeset.add_required_attribute_error(attribute.name)
        })
    }
    /// The error for a missing attribute. When it belongs to a relationship and is not accepted
    /// itself, the relationship is what is missing.
    pub(super) fn add_required_attribute_error(self, attribute: Atom) -> Self {
        let relationship =
            self.resource.relationships().iter().find(|r| {
                r.type_ == RelationshipType::BelongsTo && r.source_attribute() == attribute
            });
        let accepted = self.action.as_ref().is_some_and(|a| a.accepted().contains(&attribute));
        let error = match relationship {
            Some(relationship) if !accepted => {
                AshError::required(relationship.name, "relationship")
            }
            _ => AshError::required(attribute, "attribute"),
        };
        let resource = self.resource;
        self.add_error(error.resource(resource))
    }

    /// Whether the attribute is set by managing related records: the source attribute of a managed
    /// `belongs_to` relationship, or the destination attribute of the relationship that this record
    /// is managed through.
    pub(super) fn attribute_is_managed(&self, name: Atom, only_if_relating: bool) -> bool {
        let by_relationship = self.relationships.iter().any(|(relationship, inputs)| {
            let [(records, opts)] = inputs.as_slice() else {
                return false;
            };
            opts.order_is_key == Some(name)
                || (self.resource.relationship(*relationship).is_some_and(|r| {
                    r.type_ == RelationshipType::BelongsTo && r.source_attribute() == name
                }) && (!only_if_relating || !records.is_empty()))
        });
        if by_relationship || (self.private.unrelating && only_if_relating) {
            return by_relationship;
        }
        self.private.accessing_from.is_some_and(|(source, relationship)| {
            self.private.order_is_key == Some(name)
                || source.relationship(relationship).is_some_and(|r| {
                    r.type_ != RelationshipType::BelongsTo && r.destination_attribute() == name
                })
        })
    }
    pub(super) fn relationship_is_managed(&self, name: Atom) -> bool {
        let Some([(records, _)]) = self.relationships.get(&name).map(Vec::as_slice) else {
            return false;
        };
        !records.is_empty()
            && self
                .resource
                .relationship(name)
                .is_some_and(|r| r.type_ == RelationshipType::BelongsTo)
    }

    // Defaults
    /// Sets the attributes with a default that are not changing. Functions are only called when
    /// `lazy` is set, which happens when the action runs.
    pub(crate) fn set_defaults(self, action_type: ActionType, lazy: bool) -> Self {
        let default_of: fn(&Attribute) -> Option<&DefaultValue> = match action_type {
            ActionType::Create => |attribute| attribute.default.as_ref(),
            ActionType::Update => |attribute| attribute.update_default.as_ref(),
            _ => return self,
        };
        let resource = self.resource;
        let apply = |changeset: Changeset, attribute: &Attribute, default: Value| {
            let name = attribute.name;
            changeset.force_change_attribute(name, default).mark_default(name)
        };
        let set = |changeset: Changeset, attributes: &'static [Arc<Attribute>]| {
            attributes.iter().fold(changeset, |changeset, attribute| match default_of(attribute) {
                Some(default) if !changeset.changing_attribute(attribute.name) => {
                    let value = changeset.resolve_default(default, attribute.name);
                    apply(changeset, attribute, value)
                }
                _ => changeset,
            })
        };
        let changeset = self.pin_temporal_write_now();
        let changeset = set(changeset, resource.static_default_attributes(action_type));
        if !lazy {
            return changeset;
        }
        let mut changeset =
            set(changeset, resource.lazy_non_matching_default_attributes(action_type));
        // Matching defaults are only computed once, so that they are equal.
        let mut computed: Vec<(&DefaultValue, Value)> = vec![];
        for attribute in resource.lazy_matching_default_attributes(action_type) {
            let name = attribute.name;
            let Some(default) = default_of(attribute) else { continue };
            if changeset.changing_attribute(name) {
                continue;
            }
            let known = computed.iter().find(|(other, _)| *other == default);
            let value = match known {
                Some((_, value)) if !changeset.is_recorded_at(name) => value.clone(),
                _ => changeset.resolve_default(default, name),
            };
            if known.is_none() && !changeset.is_recorded_at(name) {
                computed.push((default, value.clone()));
            }
            changeset = apply(changeset, attribute, value);
        }
        changeset
    }
    /// Uses one instant as the `as_of` of a write to a temporal resource that has none, so that
    /// timestamps and the period of the record agree.
    pub(crate) fn pin_temporal_write_now(self) -> Self {
        if self.as_of.is_some() || !self.resource.is_temporal() {
            return self;
        }
        let now = self.private.temporal_now.map_or(AsOf::Now, AsOf::Instant);
        let mut changeset = self.as_of(now);
        if let Some(AsOf::Instant(now)) = changeset.as_of {
            changeset.private.temporal_recorded_at = Some(now);
        }
        changeset
    }
    pub(crate) fn is_recorded_at(&self, attribute: Atom) -> bool {
        self.resource.temporal_recorded_at() == Some(attribute)
    }
    /// The instant that a write to a temporal resource is recorded at: the time of the write itself,
    /// not the one it applies to.
    pub(crate) fn temporal_recorded_at(&self) -> crate::UtcDateTime {
        self.private.temporal_recorded_at.unwrap_or_else(crate::temporal::utc_now)
    }
    /// The value of a default. The current time is the one that the write applies to.
    pub(crate) fn resolve_default(&self, default: &DefaultValue, name: Atom) -> Value {
        if !default.is_utc_now() {
            return default.resolve();
        }
        let instant = if self.is_recorded_at(name) {
            Some(Value::DateTime(self.temporal_recorded_at()))
        } else {
            self.as_of.as_ref().and_then(AsOf::write_instant)
        };
        match instant {
            Some(instant @ Value::DateTime(_)) => instant,
            _ => default.resolve(),
        }
    }

    // Templates
    /// Fills in actor, tenant, arguments and context.
    pub(crate) fn fill_template(&self, expr: &Expr) -> Result<Expr> {
        crate::subject::SubjectRef::Changeset(self).fill_template(expr)
    }
}

fn has(atomics: &[(Atom, Expr)], name: Atom) -> bool {
    atomics.iter().any(|(attribute, _)| *attribute == name)
}

/// Whether unknown input is ignored: because of the `skip_unknown_inputs` option, or because the
/// name is a string that starts with an underscore.
pub(crate) fn is_ignored_input(skip: Option<&Accept>, input: &Value) -> bool {
    let skipped = match skip {
        None => false,
        Some(Accept::All) => true,
        Some(Accept::Names(names)) => {
            names.iter().any(|name| *name == "*" || input.as_text() == Some(name))
        }
    };
    skipped || input.as_str().is_some_and(|name| name.starts_with('_'))
}

impl Initial {
    pub(crate) fn resource(&self) -> Resource {
        match self {
            Initial::Resource(resource) => *resource,
            Initial::Record(record) => record.resource,
            Initial::Changeset(changeset) => changeset.resource,
        }
    }
    /// Removes what a previous action left in the metadata of the record.
    fn without_internal_metadata(mut self) -> Self {
        if let Initial::Record(record) = &mut self {
            for key in ["upsert_skipped", "manual_key", "private", "__reactor__"] {
                record.metadata.remove_name(key);
            }
        }
        self
    }
}
