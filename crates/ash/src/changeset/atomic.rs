//! Atomic changes: setting attributes to expressions that the data layer evaluates.

use super::build::is_ignored_input;
use super::errors::InputKind;
use super::*;
use crate::actions::helpers::try_set_context_and_get_opts;
use crate::data_layer::{self, Feature};
use crate::expr::function::Evaluated;
use crate::expr::{Call, EvalOpts, FunctionExpr, RefField, Template, eval, function, template};
use crate::filter::unstable::unstable_storage_refs_in;
use crate::filter::{HydrateContext, hydrate_refs, list_refs};
use crate::resource::change::AtomicChange;
use crate::resource::validation::Validation;
use crate::resource::{ActionStep, Attribute, ChangeDef, DefaultValue, ValidationDef};
use crate::types::{self, Atomic, StorageStability};
use crate::value::RecordState;
use crate::{Context, ErrorKind, Keyword, Opts, TypeRef};

/// A step that can fail because it is not possible atomically, with the reason.
pub(crate) type AtomicResult<T = Changeset> = std::result::Result<T, String>;

/// Options of [`Changeset::fully_atomic_with`] that only Ash itself uses.
#[derive(Clone, Default)]
pub(crate) struct FullyAtomicOpts {
    /// The original record, when there is only one.
    pub data: Option<Record>,
    /// The private context to start with, such as the actor.
    pub private: Box<PrivateContext>,
    /// Atomics to start with, whose types and constraints were already dealt with.
    pub atomics: Vec<(Atom, Expr)>,
    pub no_atomic_constraints: Vec<Atom>,
    /// Do not evaluate conditions that can be evaluated already.
    pub not_eager: bool,
    /// Compare changed attributes with the incoming values of the statement instead of literals,
    /// so that many changesets share the same expressions.
    pub reference_changes_via_conflict: bool,
}

/// Options of [`Changeset::hydrate_atomic_refs`].
#[derive(Clone, Copy, Debug)]
pub(crate) struct HydrateOpts {
    /// Evaluate what can be evaluated already, to report errors early.
    pub eager: bool,
    /// Expressions that can not be resolved make the change impossible to do atomically, instead
    /// of being an error.
    pub error_is_not_atomic: bool,
}
impl Default for HydrateOpts {
    fn default() -> Self {
        HydrateOpts { eager: true, error_is_not_atomic: false }
    }
}

/// How the value of an attribute is applied.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Target {
    /// `atomics`, for updates.
    Update,
    /// `create_atomics`
    Create,
}
impl Target {
    fn verb(self) -> &'static str {
        match self {
            Target::Update => "update",
            Target::Create => "set",
        }
    }
}
/// What to do when an attribute can not be set to an expression.
#[derive(Clone, Copy, PartialEq, Eq)]
enum IfNotAtomic {
    AddError,
    Return,
    /// Use the expression without casting it.
    SkipCast,
}

// ------------------------------------------------------------------------------ Public functions

impl Changeset {
    /// Sets an attribute to an expression in an update.
    ///
    /// Refs are the values before the update; `^atomic_ref(:field)` is the value after the changes
    /// so far. The value is cast to the type of the attribute, and checked by its constraints.
    pub fn atomic_update(self, attribute: impl Into<Atom>, value: impl Into<Expr>) -> Self {
        let attribute = attribute.into();
        self.set_atomic(Target::Update, attribute, value.into(), IfNotAtomic::AddError)
            .unwrap_or_else(|_| unreachable!("errors are added to the changeset"))
    }
    /// [`Changeset::atomic_update`] without casting and constraints of the type.
    pub fn atomic_update_raw(self, attribute: impl Into<Atom>, value: impl Into<Expr>) -> Self {
        let (attribute, value) = (attribute.into(), value.into());
        match self.unstable_reason(attribute, &value) {
            None => self.put_raw_atomic(Target::Update, attribute, value),
            Some(reason) => self
                .update_without_data_layer(attribute, value, reason, IfNotAtomic::AddError)
                .unwrap_or_else(|_| unreachable!("errors are added to the changeset")),
        }
    }
    /// Sets an attribute to an expression in a create. The expression can not refer to related
    /// data. In updates this is the same as [`Changeset::atomic_update`].
    pub fn atomic_set(self, attribute: impl Into<Atom>, value: impl Into<Expr>) -> Self {
        let (attribute, value) = (attribute.into(), value.into());
        if self.action_type == ActionType::Update {
            return self.atomic_update(attribute, value);
        }
        if let Err(message) = validate_atomic_set(self.resource, &value) {
            return self.add_error(AshError::unknown(message));
        }
        self.set_atomic(Target::Create, attribute, value, IfNotAtomic::AddError)
            .unwrap_or_else(|_| unreachable!("errors are added to the changeset"))
    }
    /// [`Changeset::atomic_set`] without casting and constraints of the type.
    pub fn atomic_set_raw(self, attribute: impl Into<Atom>, value: impl Into<Expr>) -> Self {
        if self.action_type == ActionType::Update {
            return self.atomic_update_raw(attribute, value);
        }
        self.put_raw_atomic(Target::Create, attribute.into(), value.into())
    }

    /// An expression for the current value of a field, with the changes so far.
    ///
    /// In an upsert this is the value that an existing record is about to get. Fields that the
    /// upsert does not set, or only on create, keep their stored value.
    pub fn atomic_ref(&self, field: impl Into<Atom>) -> Expr {
        let field = field.into();
        let upsert = self.private.upsert && self.is_create_action();
        if upsert && self.defaults.contains(&field) && get(&self.atomics, field).is_none() {
            return Expr::field(field);
        }
        let on_create = if upsert { None } else { get(&self.create_atomics, field) };
        self.changed_value(field, get(&self.atomics, field).or(on_create))
            .unwrap_or_else(|| Expr::field(field))
    }
    /// What `^atomic_ref(field)` stands for in expressions about the changeset itself, such as
    /// policies: the values of creates include their defaults.
    pub(crate) fn new_value_ref(&self, field: Atom) -> Expr {
        let atomic = get(&self.atomics, field).or_else(|| get(&self.create_atomics, field));
        self.changed_value(field, atomic).unwrap_or_else(|| Expr::field(field))
    }
    /// The atomic, or else the attribute that is set.
    fn changed_value(&self, field: Atom, atomic: Option<&Expr>) -> Option<Expr> {
        let value = match atomic {
            Some(atomic) => atomic.clone(),
            None => Expr::Value(self.attributes.get(&field)?.clone()),
        };
        Some(match self.resource.attribute(field) {
            Some(attribute) => typed(value, &attribute.type_, &attribute.constraints),
            None => value,
        })
    }
    fn is_create_action(&self) -> bool {
        self.action.as_ref().map_or(self.action_type, |a| a.type_) == ActionType::Create
    }

    /// Builds a changeset without data that can run as a single update or destroy query, or says
    /// why that is not possible.
    pub fn fully_atomic(
        resource: Resource,
        action: &Arc<Action>,
        params: impl Into<Map>,
        opts: impl Into<Opts>,
    ) -> Result<Atomic<Changeset>> {
        let atomic_opts = FullyAtomicOpts::default();
        Changeset::fully_atomic_with(resource, action, params.into(), opts.into(), &atomic_opts)
    }
    pub(crate) fn fully_atomic_with(
        resource: Resource,
        action: &Arc<Action>,
        params: Map,
        opts: Opts,
        atomic_opts: &FullyAtomicOpts,
    ) -> Result<Atomic<Changeset>> {
        if action.manual.is_some() {
            return Ok(Atomic::NotAtomic(format!(
                "manual action `{resource:?}.{}` cannot be performed atomically",
                action.name
            )));
        }
        let data = match &atomic_opts.data {
            Some(record) => ChangesetData::Record(Box::new(record.clone())),
            None => ChangesetData::NotAvailable,
        };
        let mut changeset = Changeset::empty(resource, data, action.type_);
        changeset.private = atomic_opts.private.clone();
        changeset.params = params.clone();
        changeset.action = Some(action.clone());
        changeset.no_atomic_constraints = atomic_opts.no_atomic_constraints.clone();
        changeset.atomics = atomic_opts.atomics.clone();
        changeset.timeout = opts.timeout;
        let changeset = changeset.set_private_arguments_for_action(opts.private_arguments.as_ref());
        let domain = opts.domain.or_else(|| resource.domain());
        let (changeset, opts) = try_set_context_and_get_opts(domain, changeset, opts);
        let opts = opts?;
        let changeset = changeset.pin_temporal_write_now().with_phase(Phase::Atomic);
        Ok(match changeset.build_atomically(action, params, &opts, atomic_opts) {
            Ok(changeset) => Atomic::Atomic(changeset.with_phase(Phase::Pending)),
            Err(reason) => Atomic::NotAtomic(reason),
        })
    }
    fn build_atomically(
        self,
        action: &Arc<Action>,
        params: Map,
        opts: &Opts,
        atomic_opts: &FullyAtomicOpts,
    ) -> AtomicResult {
        self.verify_notifiers_support_atomic(action, opts)?;
        let mut changeset = self
            .atomic_params(action, params, opts)?
            .set_argument_defaults(action)
            .require_arguments(action)
            .run_atomic_changes(action)?;
        for (attribute, value) in opts.atomic_update.iter().flatten() {
            changeset = changeset.atomic_update(*attribute, value.clone());
        }
        let changed = !changeset.atomics.is_empty() || !changeset.attributes.is_empty();
        let changeset = changeset
            .put_context("changed?", changed)
            .set_atomic_defaults(atomic_opts.reference_changes_via_conflict)?;
        let hydrate = HydrateOpts { eager: !atomic_opts.not_eager, error_is_not_atomic: true };
        Ok(changeset.try_hydrate_atomic_refs(&hydrate)?.apply_atomic_constraints())
    }

    /// Builds the changeset again as one that can run as a single update query, from the input and
    /// the changes that were made to it outside of its action. Also returns the input.
    pub(crate) fn atomic_upgrade(
        &self,
        action: &Arc<Action>,
        opts: &Opts,
    ) -> Result<Atomic<(Changeset, Map)>> {
        let is_private =
            |name: &Atom| action.argument(*name).is_some_and(|argument| !argument.public);
        let mut params = self.casted_attributes.clone();
        let mut private_arguments = Map::new();
        for (name, value) in &self.arguments {
            let target = if is_private(name) { &mut private_arguments } else { &mut params };
            target.put(*name, value.clone());
        }
        for (name, value) in &self.casted_arguments {
            if name.as_atom().is_some_and(|name| !is_private(&name)) {
                params.insert(name.clone(), value.clone());
            }
        }

        let mut no_atomic_constraints = self.no_atomic_constraints.clone();
        let mut atomics: Vec<(Atom, Expr)> = vec![];
        for (name, value) in &self.atomic_changes {
            if self.attribute_changes.contains_key(name) {
                continue;
            }
            match value {
                AtomicValue::Expr(value) => atomics.push((*name, value.clone())),
                AtomicValue::Raw(value) => {
                    no_atomic_constraints.push(*name);
                    atomics.push((*name, value.clone()));
                }
            }
        }
        let attributes = self.attribute_changes.iter();
        atomics.extend(attributes.map(|(name, value)| (*name, Expr::Value(value.clone()))));

        let mut context = self.context_changes.clone();
        if let Some(as_of) = &self.private.as_of {
            // The shared context only has the instant that a write for a period starts at.
            let private = Map::new().with("as_of", as_of.clone());
            context = context.deep_merge(Map::new().with("private", private));
        }
        let build = Opts {
            context: Some(context),
            private_arguments: Some(private_arguments),
            tenant: self.tenant.clone(),
            timeout: opts.timeout.or(self.timeout),
            assume_casted: Some(true),
            notify: Some(true),
            ..opts.clone()
        };
        let atomic_opts = FullyAtomicOpts {
            data: self.data_record().cloned(),
            private: self.private.clone(),
            atomics,
            no_atomic_constraints,
            ..Default::default()
        };
        let resource = self.resource;
        let built =
            Changeset::fully_atomic_with(resource, action, params.clone(), build, &atomic_opts)?;
        let mut changeset = match built {
            Atomic::Atomic(changeset) => changeset,
            Atomic::NotAtomic(reason) => return Ok(Atomic::NotAtomic(reason)),
        };
        // Hooks that were added before the ones of the action run before them.
        changeset.after_action.splice(0..0, self.atomic_after_action_prepend.iter().cloned());
        changeset.after_action.extend(self.atomic_after_action.iter().cloned());
        changeset
            .after_transaction
            .splice(0..0, self.atomic_after_transaction_prepend.iter().cloned());
        changeset.after_transaction.extend(self.atomic_after_transaction.iter().cloned());

        changeset.load = self.load.clone();
        changeset.select = self.select.clone();
        let use_data = Map::new().with("use_atomic_update_data?", true);
        let mut changeset = changeset
            .set_context(Map::new().with("data_layer", use_data))
            .set_context(self.context.clone());
        // The filters of the changes of the action are there already.
        if let Some(added) = self.added_filter.clone() {
            let filter = match &changeset.filter {
                Some(filter) => filter.and(added),
                None => Ok(added),
            };
            match filter {
                Ok(filter) => changeset.filter = Some(filter),
                Err(error) => changeset = changeset.add_error(error),
            }
        }
        Ok(Atomic::Atomic((changeset, params)))
    }

    /// The original record is only needed for notifications.
    fn verify_notifiers_support_atomic(&self, action: &Action, opts: &Opts) -> AtomicResult<()> {
        if opts.notify == Some(false) && !Opts::is_true(opts.return_notifications) {
            return Ok(());
        }
        let resource = self.resource;
        let notifiers: Vec<Atom> = crate::notifier::notifiers_of(resource, None)
            .into_iter()
            .filter(|notifier| notifier.requires_original_data(resource, action))
            .map(|notifier| notifier.name())
            .collect();
        if notifiers.is_empty() {
            return Ok(());
        }
        let notifiers: Vec<&str> = notifiers.iter().map(Atom::as_str).collect();
        Err(format!(
            "notifiers [{}] require original data for {resource:?}.{}",
            notifiers.join(", "),
            action.name
        ))
    }

    fn atomic_params(self, action: &Arc<Action>, params: Map, opts: &Opts) -> AtomicResult {
        let casted = Opts::is_true(opts.assume_casted);
        params.into_iter().try_fold(self, |mut changeset, (key, value)| {
            let name = key.as_text().unwrap_or_default();
            let argument = action.arguments.iter().find(|a| a.public && a.name == *name);
            if let Some(argument) = argument {
                if casted {
                    changeset.arguments.insert(argument.name, value);
                    return Ok(changeset);
                }
                return Ok(changeset.do_set_argument(argument.name, value, false));
            }
            let accepted = action.accepted().iter().find(|attribute| **attribute == *name);
            let any = || changeset.resource.attributes().iter().find(|a| a.name == *name);
            if casted && let Some(attribute) = any() {
                let name = attribute.name;
                return Ok(changeset.atomic_update_raw(name, Expr::value(value)));
            }
            if let Some(attribute) = accepted {
                let value = Expr::value(value);
                return changeset.set_atomic(
                    Target::Update,
                    *attribute,
                    value,
                    IfNotAtomic::Return,
                );
            }
            if is_ignored_input(opts.skip_unknown_inputs.as_ref(), &key) {
                return Ok(changeset);
            }
            let error = changeset.no_such_input(action, &key);
            Ok(changeset.add_error(error))
        })
    }

    fn run_atomic_changes(self, action: &Arc<Action>) -> AtomicResult {
        let resource = self.resource;
        let action_type = self.action_type;
        let mut changeset = self;
        for step in &action.steps {
            changeset = match step {
                ActionStep::Change(change) => changeset.run_atomic_change_step(change)?,
                ActionStep::Validation(validation) => {
                    let context = changeset.build_context();
                    changeset.run_atomic_validation(validation, &context)?
                }
                _ => changeset,
            };
        }
        for change in resource.changes(action_type) {
            changeset = changeset.run_atomic_change_step(change)?;
        }
        if !action.skip_global_validations {
            for validation in resource.validations(action_type) {
                let context = changeset.build_context();
                changeset = changeset.run_atomic_validation(validation, &context)?;
            }
        }
        Ok(changeset)
    }
    fn run_atomic_change_step(self, change: &ChangeDef) -> AtomicResult {
        let context = self.build_context();
        let before = self.unsupported_hooks();
        let changeset = self.run_atomic_change(change, &context)?;
        // Atomic actions only run after action and after transaction hooks. Any other hook would
        // silently never run.
        let added: Vec<String> = changeset
            .unsupported_hooks()
            .iter()
            .zip(before)
            .filter(|((_, now), (_, before))| *now != *before)
            .map(|((name, _), _)| format!("`{name}`"))
            .collect();
        if added.is_empty() {
            return Ok(changeset);
        }
        Err(format!(
            "change `{}` added {} hooks, which cannot run when the action is done atomically",
            change.change.name(),
            added.join(", ")
        ))
    }
    fn unsupported_hooks(&self) -> [(&'static str, usize); 4] {
        [
            ("around_transaction", self.around_transaction.len()),
            ("before_transaction", self.before_transaction.len()),
            ("around_action", self.around_action.len()),
            ("before_action", self.before_action.len()),
        ]
    }
}

// ----------------------------------------------------------------------- Changes and validations

impl Changeset {
    /// Applies a change through its atomic implementation. `Err` means that this is not possible.
    pub(crate) fn run_atomic_change(self, def: &ChangeDef, context: &Context) -> AtomicResult {
        let name = def.change.name();
        let condition = self.atomic_condition(&def.where_, context)?;
        let change = match crate::resource::change::run_atomic(&*def.change, &self, context) {
            Ok(Atomic::Atomic(change)) => change,
            Ok(Atomic::NotAtomic(reason)) => return Err(reason),
            Err(error) => return Ok(self.add_error(error)),
        };
        let AtomicChange { changeset: modified, atomics, atomic_sets, validations } = change;
        for (attribute, value) in atomics.iter().chain(&atomic_sets) {
            let (AtomicValue::Expr(value) | AtomicValue::Raw(value)) = value;
            if let Some(reason) = self.unstable_reason(*attribute, value) {
                return Err(reason);
            }
        }
        if condition.is_false() || condition.is_nil() {
            return Ok(self);
        }
        let creates = self.action_type == ActionType::Create;
        let was_modified = modified.is_some();
        let mut changeset = modified.map_or(self, |changeset| *changeset);
        if condition.is_true() {
            for (attribute, value) in atomics {
                changeset = changeset.apply_atomic(Target::Update, attribute, value)?;
            }
            let target = if creates { Target::Create } else { Target::Update };
            for (attribute, value) in atomic_sets {
                changeset = changeset.apply_atomic(target, attribute, value)?;
            }
        } else if was_modified {
            return Err(format!(
                "change `{name}` modified the changeset, but had a condition that could not be \
                 checked without running the action"
            ));
        } else if creates && !atomic_sets.is_empty() {
            return Err(format!(
                "change `{name}` sets atomic values on create, but had a condition that could not \
                 be checked without running the action"
            ));
        } else {
            for (attribute, value) in atomics {
                let when =
                    |value: Expr| if_else(condition.clone(), value, Expr::atomic_ref(attribute));
                let value = match value {
                    AtomicValue::Expr(value) => AtomicValue::Expr(when(value)),
                    AtomicValue::Raw(value) => AtomicValue::Raw(when(value)),
                };
                changeset = changeset.apply_atomic(Target::Update, attribute, value)?;
            }
        }
        for validation in validations {
            let failed = if condition.is_true() {
                validation.condition
            } else {
                condition.clone().and(validation.condition)
            };
            changeset = changeset.validate_atomically(failed, validation.error)?;
        }
        Ok(changeset)
    }

    fn apply_atomic(self, target: Target, attribute: Atom, value: AtomicValue) -> AtomicResult {
        match value {
            AtomicValue::Raw(value) => {
                let value = self.rewrite_atomics(target, &value);
                Ok(self.put_raw_atomic(target, attribute, value))
            }
            AtomicValue::Expr(value) => {
                let value = self.rewrite_atomics(target, &value);
                let resource = self.resource;
                self.cast_and_put_atomic(target, attribute, value, IfNotAtomic::Return).map_err(
                    |reason| {
                        let verb = target.verb();
                        format!("Cannot atomically {verb} {resource:?}.{attribute}: {reason}")
                    },
                )
            }
        }
    }

    /// Applies a validation through its atomic implementation. `Err` means that this is not
    /// possible.
    pub(crate) fn run_atomic_validation(
        self,
        def: &ValidationDef,
        context: &Context,
    ) -> AtomicResult {
        let name = def.validation.name();
        if def.before_action {
            return Err(format!(
                "before_action? validation `{name}` cannot be run atomically. To use \
                 before_action? validations, set `require_atomic? false` or use `strategy: \
                 [:stream]`."
            ));
        }
        let condition = self.atomic_condition(&def.where_, context)?;
        if condition.is_false() || condition.is_nil() {
            return Ok(self);
        }
        let context = Context { message: def.message.clone(), ..context.clone() };
        let validation = &*def.validation;
        let result = crate::resource::validation::run_atomic(validation, (&self).into(), &context);
        let validations = match result {
            Ok(Atomic::Atomic(validations)) => validations,
            Ok(Atomic::NotAtomic(reason)) => return Err(reason),
            Err(error) => return Ok(self.add_validation_error(error, def.message.as_deref())),
        };
        for validation in &validations {
            if let Some(reason) = self.unstable_storage_reason(&validation.condition) {
                return Err(reason);
            }
        }
        validations.into_iter().try_fold(self, |changeset, validation| {
            let failed = if condition.is_true() {
                validation.condition
            } else {
                condition.clone().and(validation.condition)
            };
            let failed = changeset.rewrite_atomics(Target::Update, &failed);
            changeset.validate_atomically(failed, validation.error)
        })
    }

    /// Adds an error now if it is known that the validation fails, or lets the data layer check it.
    fn validate_atomically(mut self, condition: Expr, error: Expr) -> AtomicResult {
        let filled = self
            .fill_template(&condition)
            .and_then(|condition| Ok((condition, self.fill_template(&error)?)));
        let (condition, error) = match filled {
            Ok(filled) => filled,
            Err(error) => return Ok(self.add_error(error)),
        };
        match self.eval_early(&condition) {
            Ok(Evaluated::Known(failed)) if !failed.is_truthy() => return Ok(self),
            Ok(Evaluated::Known(_)) => match self.eval_early(&error) {
                Ok(Evaluated::Known(_)) => return Ok(self),
                Err(error) => return Ok(self.add_error(error)),
                Ok(Evaluated::Unknown) => {}
            },
            Ok(Evaluated::Unknown) => {}
            Err(error) => return Ok(self.add_error(error)),
        }
        if !data_layer::can(self.resource, Feature::ExprError) {
            return Err(format!(
                "data layer `{}` does not support the expr_error.\nValidation {error:?} with \
                 condition {condition:?}",
                self.resource.data_layer().name()
            ));
        }
        self.atomic_validations.insert(0, AtomicValidation { fields: None, condition, error });
        Ok(self)
    }

    /// An expression that is true when all conditions of a `where` hold, simplified as far as
    /// possible.
    ///
    /// Validations describe when they fail, so their expressions are negated here.
    pub(crate) fn atomic_condition(
        &self,
        conditions: &[Arc<dyn Validation>],
        context: &Context,
    ) -> AtomicResult<Expr> {
        let mut combined: Option<Expr> = None;
        for condition in conditions {
            let result =
                crate::resource::validation::run_atomic(&**condition, self.into(), context);
            match result {
                Ok(Atomic::Atomic(validations)) => {
                    for validation in validations {
                        let holds = validation.condition.not();
                        combined = Some(match combined {
                            Some(combined) => combined.and(holds),
                            None => holds,
                        });
                    }
                }
                Ok(Atomic::NotAtomic(reason)) => return Err(reason),
                // It already is known not to hold.
                Err(_) => return Ok(Expr::Value(Value::Bool(false))),
            }
        }
        let Some(condition) = combined else {
            return Ok(Expr::Value(Value::Bool(true)));
        };
        if let Some(reason) = self.unstable_storage_reason(&condition) {
            return Err(reason);
        }
        Ok(match self.eval_early(&condition) {
            Ok(Evaluated::Known(value)) => Expr::Value(value),
            Ok(Evaluated::Unknown) => condition,
            Err(_) => Expr::Value(Value::Bool(false)),
        })
    }
}

// --------------------------------------------------------------------------------------- Setting

impl Changeset {
    fn set_atomic(
        self,
        target: Target,
        name: Atom,
        value: Expr,
        if_not_atomic: IfNotAtomic,
    ) -> AtomicResult {
        if self.resource.attribute(name).is_none() {
            let error = AshError::new(ErrorKind::NoSuchAttribute)
                .resource(self.resource)
                .with("attribute", name);
            return Ok(self.add_error(error));
        }
        let value = self.rewrite_atomics(target, &value);
        if target == Target::Update
            && let Some(reason) = self.unstable_reason(name, &value)
        {
            return self.update_without_data_layer(name, value, reason, if_not_atomic);
        }
        self.cast_and_put_atomic(target, name, value, if_not_atomic)
    }
    /// A record that is about to be created has no current value to refer to.
    fn create_atomic_ref(&self, field: Atom) -> Expr {
        self.changed_value(field, get(&self.create_atomics, field))
            .unwrap_or(Expr::Value(Value::Nil))
    }

    /// Casts the value, and stores it as an atomic, or as an attribute when it is a plain value.
    fn cast_and_put_atomic(
        mut self,
        target: Target,
        name: Atom,
        value: Expr,
        if_not_atomic: IfNotAtomic,
    ) -> AtomicResult {
        let Some(attribute) = self.resource.attribute(name) else {
            let error = AshError::new(ErrorKind::NoSuchAttribute)
                .resource(self.resource)
                .with("attribute", name);
            return Ok(self.add_error(error));
        };
        let casted = types::cast_atomic(&attribute.type_, value.clone(), &attribute.constraints);
        match casted {
            Ok(Atomic::Atomic(casted)) => {
                let Some(plain) = casted.to_value() else {
                    return Ok(self.put_atomic(target, name, casted, false));
                };
                match target {
                    Target::Update => self.atomics.retain(|(other, _)| *other != name),
                    Target::Create => self.create_atomics.retain(|(other, _)| *other != name),
                }
                if plain.is_nil() && !self.allows_nil(attribute) {
                    return Ok(self.add_required_attribute_error(name));
                }
                self.casted_attributes.put(name, plain.clone());
                self.attributes.insert(name, plain);
                Ok(self)
            }
            Err(error) => {
                let value = Value::expr(value);
                Ok(self.add_invalid_errors(InputKind::Attribute, name, &value, error))
            }
            Ok(Atomic::NotAtomic(reason)) => match if_not_atomic {
                IfNotAtomic::Return => Err(reason),
                IfNotAtomic::SkipCast => Ok(self.put_raw_atomic(target, name, value)),
                IfNotAtomic::AddError => {
                    let error = AshError::unknown(format!(
                        "Cannot atomically {} {:?}.{name}: {reason}",
                        target.verb(),
                        self.resource
                    ));
                    Ok(self.add_error(error))
                }
            },
        }
    }
    fn put_raw_atomic(self, target: Target, name: Atom, value: Expr) -> Self {
        self.put_atomic(target, name, value, true)
    }
    /// Stores an expression. The latest one is first.
    fn put_atomic(mut self, target: Target, name: Atom, value: Expr, raw: bool) -> Self {
        if raw {
            self.no_atomic_constraints.push(name);
        }
        if target == Target::Update && self.phase == Phase::Pending {
            let value = value.clone();
            let value = if raw { AtomicValue::Raw(value) } else { AtomicValue::Expr(value) };
            self.atomic_changes.retain(|(other, _)| *other != name);
            self.atomic_changes.insert(0, (name, value));
        }
        let atomics = match target {
            Target::Update => &mut self.atomics,
            Target::Create => &mut self.create_atomics,
        };
        atomics.retain(|(other, _)| *other != name);
        atomics.insert(0, (name, value));
        self
    }
    fn allows_nil(&self, attribute: &Attribute) -> bool {
        self.action.as_ref().is_none_or(|action| {
            attribute.allow_nil && !action.require_attributes.contains(&attribute.name)
        })
    }

    /// Computes the value here, because the data layer can not. That is only possible for the
    /// update of a record whose fields are loaded.
    fn update_without_data_layer(
        self,
        name: Atom,
        value: Expr,
        reason: String,
        if_not_atomic: IfNotAtomic,
    ) -> AtomicResult {
        if if_not_atomic == IfNotAtomic::Return {
            return Err(reason);
        }
        match self.eval_on_data(&value) {
            Some(value) => {
                self.cast_and_put_atomic(Target::Update, name, Expr::Value(value), if_not_atomic)
            }
            None => {
                let error = AshError::unknown(format!(
                    "Cannot atomically update {:?}.{name}: {reason}",
                    self.resource
                ));
                Ok(self.add_error(error))
            }
        }
    }
    fn eval_on_data(&self, value: &Expr) -> Option<Value> {
        let record = self.data_record()?;
        if self.action_type != ActionType::Update || record.state != RecordState::Loaded {
            return None;
        }
        let all_loaded = list_refs(value, false, false).iter().all(|reference| {
            reference.relationship_path.is_empty()
                && record.get(reference.name()).is_some_and(|value| !value.is_not_loaded())
        });
        if !all_loaded {
            return None;
        }
        let opts = EvalOpts { record: Some(record.clone()), ..self.eval_opts() };
        match eval(value, &opts) {
            Ok(Evaluated::Known(value)) => Some(value),
            _ => None,
        }
    }

    /// Why the data layer can not compute a value for an attribute: values with unstable storage
    /// can not be compared, and for example not be encrypted by it.
    fn unstable_reason(&self, name: Atom, value: &Expr) -> Option<String> {
        if !value.is_expr() {
            return None;
        }
        let unstable = self.resource.attribute(name).is_some_and(|attribute| {
            types::storage_stability(&attribute.type_, &attribute.constraints)
                != StorageStability::Stable
        });
        if unstable {
            return Some(format!(
                "the data layer cannot compute values for {name:?}, because its storage is unstable"
            ));
        }
        self.unstable_storage_reason(value)
    }
    fn unstable_storage_reason(&self, expr: &Expr) -> Option<String> {
        let expr = self.rewrite_atomics(Target::Update, expr);
        let refs = unstable_storage_refs_in(&expr, self.resource);
        refs.first().map(|reference| {
            format!(
                "the data layer cannot evaluate {:?}, because its storage is unstable",
                reference.name()
            )
        })
    }

    /// Replaces `^atomic_ref(..)`.
    fn rewrite_atomics(&self, target: Target, expr: &Expr) -> Expr {
        expr.map(&mut |expr| match expr {
            Expr::Template(Template::AtomicRef(field)) => Some(match target {
                Target::Update => self.atomic_ref(*field),
                Target::Create => self.create_atomic_ref(*field),
            }),
            _ => None,
        })
    }
    fn eval_opts(&self) -> EvalOpts {
        EvalOpts {
            resource: Some(self.resource),
            unknown_on_unknown_refs: true,
            ..Default::default()
        }
    }
    /// Evaluates an expression as far as that is possible without data.
    fn eval_early(&self, expr: &Expr) -> Result<Evaluated> {
        match expr.to_value() {
            Some(value) => Ok(Evaluated::Known(value)),
            None => eval(expr, &self.eval_opts()),
        }
    }
}

// -------------------------------------------------------------------------------------- Defaults

impl Changeset {
    /// Sets update defaults, but only if anything changes: whether it does may only be known when
    /// the query runs.
    fn set_atomic_defaults(self, reference_changes_via_conflict: bool) -> AtomicResult {
        let changed = self.context.get_atom("changed?").is_some_and(Value::is_truthy);
        if !changed {
            return Ok(self);
        }
        let condition = self.is_changed_condition(reference_changes_via_conflict);
        let when_changed = |name: Atom, value: Expr| match &condition {
            Some(condition) => if_else(condition.clone(), value, Expr::field(name)),
            None => Expr::field(name),
        };
        let resource = self.resource;
        let mut changeset = self;
        let mut lazy = vec![];
        for attribute in resource.attributes() {
            match &attribute.update_default {
                None => {}
                Some(DefaultValue::Lazy(_)) => lazy.push(attribute),
                Some(DefaultValue::Value(default)) => {
                    if changeset.changing_attribute(attribute.name) {
                        continue;
                    }
                    let value = Expr::value(default.clone());
                    let casted =
                        types::cast_atomic(&attribute.type_, value, &attribute.constraints);
                    changeset = match casted {
                        Ok(Atomic::Atomic(value)) => {
                            let name = attribute.name;
                            changeset.atomic_update_raw(name, when_changed(name, value))
                        }
                        Ok(Atomic::NotAtomic(reason)) => return Err(reason),
                        Err(error) => changeset.add_invalid_errors(
                            InputKind::Attribute,
                            attribute.name,
                            default,
                            error,
                        ),
                    };
                }
            }
        }
        for attribute in lazy {
            let name = attribute.name;
            let Some(default) = &attribute.update_default else { continue };
            if changeset.changing_attribute(name) {
                continue;
            }
            let value = if !default.is_utc_now() {
                Expr::value(default.resolve())
            } else if changeset.is_recorded_at(name) {
                // `now()` is the time that the write applies to, not the one it happens at.
                Expr::value(changeset.temporal_recorded_at())
            } else {
                Expr::call("now", vec![])
            };
            changeset = changeset.atomic_update_raw(name, when_changed(name, value));
        }
        Ok(changeset)
    }

    /// Whether any attribute gets another value than it has.
    fn is_changed_condition(&self, reference_changes_via_conflict: bool) -> Option<Expr> {
        let is_distinct_from = function::builtin("is_distinct_from");
        let atomics = self.atomics.iter().map(|(name, value)| (*name, strip_errors(value)));
        let attributes = self.attributes.iter().map(|(name, value)| {
            let value = if reference_changes_via_conflict {
                Expr::upsert_conflict(*name)
            } else {
                Expr::Value(value.clone())
            };
            (*name, value)
        });
        atomics
            .chain(attributes)
            .filter_map(|(name, value)| {
                let attribute = self.resource.attribute(name)?;
                let current = Expr::field(name);
                let not_equal =
                    |left: &Expr, right: &Expr| Expr::op("!=", left.clone(), right.clone());
                let stability = types::storage_stability(&attribute.type_, &attribute.constraints);
                Some(if stability != StorageStability::Stable {
                    Expr::Value(Value::Bool(true))
                } else if !attribute.allow_nil && !template::can_return_nil(&value) {
                    not_equal(&value, &current)
                } else if is_distinct_from.is_some_and(|function| {
                    data_layer::can(self.resource, Feature::FilterFunction(function))
                }) {
                    Expr::call("is_distinct_from", vec![value, current])
                } else {
                    let is_nil = |expr: &Expr| Expr::call("is_nil", vec![expr.clone()]);
                    let any_nil = is_nil(&value).or(is_nil(&current));
                    if_else(any_nil, Expr::Value(Value::Bool(false)), not_equal(&value, &current))
                })
            })
            .reduce(Expr::or)
    }
}

// ------------------------------------------------------------------------ Preparing for the query

impl Changeset {
    /// Moves atomic validations into the expressions, fills in templates and resolves names.
    /// `eager` evaluates what can be evaluated already, to report errors early.
    pub(crate) fn hydrate_atomic_refs(self, eager: bool) -> Self {
        if self.atomics.is_empty() && self.atomic_validations.is_empty() {
            return self;
        }
        let opts = HydrateOpts { eager, ..Default::default() };
        self.or_error(|changeset| changeset.try_hydrate_atomic_refs(&opts))
    }
    pub(crate) fn try_hydrate_atomic_refs(self, opts: &HydrateOpts) -> AtomicResult {
        let changeset = self.try_add_atomic_validations(opts)?.resolve_atomics()?;
        Ok(if opts.eager { changeset.extract_eager_errors() } else { changeset })
    }
    /// Adds the reason why something is not possible as an error.
    fn or_error(self, f: impl FnOnce(Changeset) -> AtomicResult) -> Self {
        match f(self.clone()) {
            Ok(changeset) => changeset,
            Err(reason) => self.add_error(reason),
        }
    }

    fn resolve(&self, expr: &Expr) -> AtomicResult<Expr> {
        let context = HydrateContext::new(self.resource);
        self.fill_template(expr).and_then(|expr| hydrate_refs(&expr, &context)).map_err(|error| {
            format!("Failed to validate expression {expr:?}: {}", error.message_text())
        })
    }
    fn resolve_atomics(mut self) -> AtomicResult {
        let atomics = std::mem::take(&mut self.atomics);
        let mut resolved = Vec::with_capacity(atomics.len());
        for (name, expr) in atomics {
            resolved.push((name, self.resolve(&expr)?));
        }
        self.atomics = resolved;
        Ok(self)
    }

    /// Adds the constraints of types to the expressions.
    pub(crate) fn apply_atomic_constraints(mut self) -> Self {
        if self.atomics.is_empty() {
            return self;
        }
        let atomics = std::mem::take(&mut self.atomics);
        for (name, value) in atomics {
            let Some(attribute) = self.resource.attribute(name) else { continue };
            let with_field = |value: Expr| {
                if attribute.primary_key { value } else { set_error_field(&value, name) }
            };
            let (type_, constraints) = (&attribute.type_, &attribute.constraints);
            let value = if self.no_atomic_constraints.contains(&name) {
                with_field(value)
            } else {
                match types::apply_atomic_constraints(type_, value.clone(), constraints) {
                    Ok(constrained) if constrained == value => value,
                    Ok(constrained) => with_field(typed(constrained, type_, constraints)),
                    Err(error) => {
                        self = self.add_error(AshError::from(error));
                        continue;
                    }
                }
            };
            self.atomics.push((name, value));
        }
        self.or_error(Changeset::resolve_atomics).extract_eager_errors()
    }

    /// Atomics that are known to be nothing but an error are errors of the changeset.
    fn extract_eager_errors(self) -> Self {
        let errors: Vec<AshError> = self
            .atomics
            .iter()
            .filter(|(_, value)| error_arguments(value).is_some())
            .filter_map(|(_, value)| self.eval_early(value).err())
            .collect();
        self.add_errors(errors)
    }

    /// Turns the validations that the data layer has to check into parts of the update of an
    /// attribute, or of the filter of a destroy.
    pub(crate) fn add_atomic_validations(self) -> Self {
        if self.atomic_validations.is_empty() {
            return self;
        }
        self.or_error(|changeset| changeset.try_add_atomic_validations(&HydrateOpts::default()))
    }
    fn try_add_atomic_validations(mut self, opts: &HydrateOpts) -> AtomicResult {
        let validations = std::mem::take(&mut self.atomic_validations);
        let updates = self
            .action
            .as_ref()
            .map_or(self.action_type == ActionType::Update, |action| action.is_update_like());
        let mut changeset = self;
        for AtomicValidation { condition, error, .. } in validations {
            let resolved = changeset
                .resolve(&condition)
                .and_then(|condition| Ok((condition, changeset.resolve(&error)?)));
            let (condition, error) = match resolved {
                Ok(resolved) => resolved,
                Err(reason) if opts.error_is_not_atomic => return Err(reason),
                Err(reason) => {
                    changeset = changeset.add_error(reason);
                    continue;
                }
            };
            if opts.eager {
                match changeset.eval_early(&condition) {
                    Ok(Evaluated::Known(Value::Bool(false))) => continue,
                    Ok(Evaluated::Known(Value::Bool(true))) => {
                        if let Err(error) = changeset.eval_early(&error)
                            && error.class() == crate::ErrorClass::Invalid
                        {
                            changeset = changeset.add_error(error);
                            continue;
                        }
                    }
                    _ => {}
                }
            }
            if !updates {
                let holds = Expr::Value(Value::Bool(true));
                changeset = changeset.filter(if_else(condition, error, holds));
                continue;
            }
            let attribute = changeset.validation_attribute();
            let value = if_else(condition, error, changeset.atomic_ref(attribute));
            changeset = match hydrate_refs(&value, &HydrateContext::new(changeset.resource)) {
                Ok(value) => {
                    changeset.set_atomic(Target::Update, attribute, value, IfNotAtomic::SkipCast)?
                }
                Err(error) => {
                    let reason = format!(
                        "Failed to validate expression {value:?}: {}",
                        error.message_text()
                    );
                    if opts.error_is_not_atomic {
                        return Err(reason);
                    }
                    changeset.add_error(reason)
                }
            };
        }
        Ok(changeset)
    }
    /// The attribute whose update checks validations: one that is updated anyway, if possible.
    fn validation_attribute(&self) -> Atom {
        self.atomics
            .last()
            .map(|(name, _)| *name)
            .or(self.resource.dsl.atomic_validation_default_target_attribute)
            .or_else(|| self.resource.primary_key().first().copied())
            .unwrap_or_else(|| self.resource.attributes()[0].name)
    }

    /// Makes atomics fail when they would set `nil` where that is not allowed.
    pub(crate) fn handle_allow_nil_atomics(mut self) -> Self {
        for target in [Target::Update, Target::Create] {
            let atomics = match target {
                Target::Update => std::mem::take(&mut self.atomics),
                Target::Create => std::mem::take(&mut self.create_atomics),
            };
            let mut checked = Vec::with_capacity(atomics.len());
            for (name, value) in atomics {
                let attribute = self.resource.attribute(name);
                let value = match attribute {
                    Some(attribute)
                        if !attribute.primary_key
                            && !self.allows_nil(attribute)
                            && template::can_return_nil(&value) =>
                    {
                        match self.require_atomic(attribute, value.clone()) {
                            Ok(value) => value,
                            Err(reason) => {
                                self = self.add_error(reason);
                                value
                            }
                        }
                    }
                    _ => value,
                };
                checked.push((name, value));
            }
            match target {
                Target::Update => self.atomics = checked,
                Target::Create => self.create_atomics = checked,
            }
        }
        let changeset = self.hydrate_atomic_refs(true);
        if changeset.action.as_ref().map(|a| a.type_) != Some(ActionType::Update) {
            return changeset;
        }
        let not_nil: Vec<Atom> = changeset
            .attributes
            .keys()
            .copied()
            .filter(|name| changeset.resource.attribute(*name).is_some_and(|a| !a.allow_nil))
            .collect();
        changeset.require_values(ActionType::Update, false, Some(&not_nil))
    }
    fn require_atomic(&self, attribute: &Attribute, value: Expr) -> AtomicResult<Expr> {
        let cast = typed(value.clone(), &attribute.type_, &attribute.constraints);
        if data_layer::can(self.resource, Feature::RequiredError) {
            let attribute = Map::new().with("name", attribute.name).with("resource", self.resource);
            return Ok(Expr::call("required!", vec![cast, Expr::value(attribute)]));
        }
        if !data_layer::can(self.resource, Feature::ExprError) {
            return Err(format!(
                "Failed to validate expression {value:?}: data layer `{}` does not support the \
                 expr_error",
                self.resource.data_layer().name()
            ));
        }
        let fields = Map::new()
            .with("field", attribute.name)
            .with("type", Atom::new("attribute"))
            .with("resource", self.resource);
        let missing = Expr::call("is_nil", vec![cast]);
        let error = Expr::call(
            "error",
            vec![Expr::value(Atom::new(ErrorKind::Required.name())), Expr::value(fields)],
        );
        Ok(if_else(missing, error, value))
    }
}

// ----------------------------------------------------------------------------------- Expressions

fn get(atomics: &[(Atom, Expr)], name: Atom) -> Option<&Expr> {
    atomics.iter().find(|(attribute, _)| *attribute == name).map(|(_, value)| value)
}
/// `type(value, type, constraints)`
fn typed(value: Expr, type_: &TypeRef, constraints: &Keyword) -> Expr {
    let constraints = Expr::Value(Value::keyword(constraints.clone()));
    Expr::call("type", vec![value, Expr::Value(Value::Type(type_.clone())), constraints])
}
pub(crate) fn if_else(condition: Expr, then: Expr, otherwise: Expr) -> Expr {
    Expr::call("if", vec![condition, then, otherwise])
}
/// The arguments of a call of a function, resolved or not.
fn call_arguments<'a>(expr: &'a Expr, name: &str) -> Option<&'a [Expr]> {
    match expr {
        Expr::Call(call) if call.name == *name && !call.operator => Some(&call.args),
        Expr::Function(call) if call.func.name() == *name => Some(&call.args),
        _ => None,
    }
}
fn error_arguments(expr: &Expr) -> Option<&[Expr]> {
    call_arguments(expr, "error")
}
/// Replaces `if(condition, value, error(..))` by the value, for comparing it.
fn strip_errors(expr: &Expr) -> Expr {
    expr.map(&mut |expr| match call_arguments(expr, "if") {
        Some([_, value, otherwise]) if error_arguments(otherwise).is_some() => Some(value.clone()),
        _ => None,
    })
}
/// Adds the field to errors in the expression that do not say which field they are about.
fn set_error_field(expr: &Expr, field: Atom) -> Expr {
    expr.map(&mut |expr| {
        let [kind, fields] = error_arguments(expr)? else {
            return None;
        };
        let takes_list = kind
            .as_value()
            .and_then(Value::as_text)
            .is_some_and(|name| name == ErrorKind::InvalidChanges.name());
        let is_key = |key: &Expr| key.as_value().and_then(Value::as_text).is_some_and(is_field_key);
        let fields = match fields {
            Expr::Map(entries) => {
                if entries.iter().any(|(key, _)| is_key(key)) {
                    return None;
                }
                let mut entries = entries.clone();
                entries.push(field_entry(field, takes_list));
                Expr::Map(entries)
            }
            Expr::Value(Value::Map(map)) => {
                if map.keys().any(|key| key.as_text().is_some_and(is_field_key)) {
                    return None;
                }
                let (key, value) = field_entry(field, takes_list);
                let mut map = (**map).clone();
                map.insert(key.to_value()?, value.to_value()?);
                Expr::Value(map.into())
            }
            _ => return None,
        };
        let args = vec![kind.clone(), fields];
        Some(match expr {
            Expr::Call(call) => Expr::Call(Arc::new(Call { args, ..(**call).clone() })),
            Expr::Function(call) => {
                Expr::Function(Arc::new(FunctionExpr { args, ..(**call).clone() }))
            }
            _ => return None,
        })
    })
}
fn is_field_key(key: &str) -> bool {
    matches!(key, "field" | "fields")
}
fn field_entry(field: Atom, takes_list: bool) -> (Expr, Expr) {
    if takes_list {
        (Atom::new("fields").into(), Expr::value(vec![field]))
    } else {
        (Atom::new("field").into(), field.into())
    }
}

/// The value of an attribute of a new record can not depend on related data.
fn validate_atomic_set(resource: Resource, expr: &Expr) -> std::result::Result<(), &'static str> {
    let uses_exists = expr.any(&mut |expr| {
        matches!(expr, Expr::Exists(e) if e.related() && (!e.path.is_empty() || !e.at_path.is_empty()))
    });
    if uses_exists {
        return Err("atomic_set cannot use exists with relationships");
    }
    for reference in list_refs(expr, false, false) {
        if !reference.relationship_path.is_empty() {
            return Err("atomic_set cannot reference related fields");
        }
        let related = match &reference.field {
            RefField::Aggregate(aggregate) => !aggregate.relationship_path.is_empty(),
            RefField::Name(name) => resource
                .aggregate(*name)
                .is_some_and(|aggregate| !aggregate.relationship_path().is_empty()),
            _ => false,
        };
        if related {
            return Err("atomic_set cannot reference related aggregates");
        }
    }
    Ok(())
}
