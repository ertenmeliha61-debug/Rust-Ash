//! What happens when an action runs, in the order in which it really happens.
//!
//! The order is the one of `Changeset::for_action`, `Query::for_read` and `ActionInput::for_action`, and then
//! of `actions::{create, update, destroy, read, generic}` with `Changeset::with_hooks`:
//!
//! 1. The input is cast, defaults are filled in, and what is missing is refused.
//! 2. The changes and validations of the action run as they are written, then the global changes, then the
//!    global validations. For reads and generic actions, the global preparations come first.
//! 3. The policies are asked, but only when nothing was wrong before.
//! 4. The hooks run that were registered in 2: `before_transaction`, then in the transaction `before_action`,
//!    the write and `after_action`, and after it `after_transaction`.
//! 5. The notifications are sent. Those of a generic action go out before its `after_transaction` hooks,
//!    but Ash makes none for it.
//!
//! The tests run actions of each type and compare.

use crate::blueprint::{LinkKind, Opt, Origin, Stage, StageKind, Step, StepKind};
use crate::features::Voice;
use crate::known::Known;
use crate::phrases::{Phrase, Several, Text, all, any};
use crate::{actions, features, logic, phrases, policies, reactors, text, titles};
use ash::data_layer::{self, Feature};
use ash::describe;
use ash::notifier::pub_sub::{PublishOn, TopicPart};
use ash::reactor::RunReactor;
use ash::resource::validation::Validation;
use ash::resource::{
    ActionStep, ActionType, ChangeDef, DefaultValue, Manual, MultitenancyMode, PreparationDef,
    RelationshipType, SignalPhase, ValidationDef,
};
use ash::{Action, Atom, Location, Resource};
use ash_api::Status;
use std::sync::Arc;

/// When a step runs.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Place {
    /// While the changeset, query or input is built.
    Logic,
    BeforeTransaction,
    BeforeAction,
    AfterAction,
    AfterTransaction,
}

struct Plan<'a> {
    known: &'a Known,
    resource: Resource,
    action: &'a Action,
    /// Whether an update runs as one statement, with its changes as expressions in it.
    is_atomic: bool,
    logic: Vec<Step>,
    before_transaction: Vec<Step>,
    before_action: Vec<Step>,
    after_action: Vec<Step>,
    after_transaction: Vec<Step>,
    /// Records of `belongs_to` relationships, which are written before the record that refers to them.
    managed_before: Vec<Step>,
    /// Records of other relationships, which refer to it.
    managed_after: Vec<Step>,
    /// What extensions do, with the changes and so on that they do it with.
    voices: Vec<Voice>,
    first: Vec<Step>,
    allowed: Vec<Step>,
    /// Around the write, read or function.
    around: Vec<Step>,
    committed: Vec<Step>,
}

pub(crate) fn stages(
    known: &Known,
    resource: Resource,
    action: &Action,
    voices: Vec<Voice>,
    starts_itself: bool,
) -> Vec<Stage> {
    let mut plan = Plan {
        known,
        resource,
        action,
        is_atomic: is_atomic(resource, action),
        logic: vec![],
        before_transaction: vec![],
        before_action: vec![],
        after_action: vec![],
        after_transaction: vec![],
        managed_before: vec![],
        managed_after: vec![],
        voices,
        first: vec![],
        allowed: vec![],
        around: vec![],
        committed: vec![],
    };
    match action.type_ {
        ActionType::Read | ActionType::Action => plan.prepare(),
        _ => plan.change(),
    }
    let mut stages = plan.finish();
    if starts_itself {
        // A schedule has no user, and the signature of a webhook has been checked instead.
        let asked = stages.iter_mut().filter(|stage| stage.kind == StageKind::Authorize);
        asked.for_each(|stage| stage.summary = Some(phrases::CHECK_POLICIES_CALLED.into()));
    }
    stages
}

impl Plan<'_> {
    fn place(&mut self, place: Place, mut step: Step, first: bool) {
        // Other than functions, which also hear of failures
        if place == Place::AfterTransaction && step.kind == StepKind::Signal {
            step.conditions.push(phrases::HAS_WORKED.into());
        }
        let steps = match place {
            Place::Logic => &mut self.logic,
            Place::BeforeTransaction => &mut self.before_transaction,
            Place::BeforeAction => &mut self.before_action,
            Place::AfterAction => &mut self.after_action,
            Place::AfterTransaction => &mut self.after_transaction,
        };
        steps.insert(if first { 0 } else { steps.len() }, step);
    }

    /// Whether an extension describes a step, which is then not shown on its own.
    fn is_described(
        &mut self,
        type_name: Atom,
        location: Option<Location>,
        conditions: impl FnOnce() -> Vec<Text>,
    ) -> bool {
        features::describes(&mut self.voices, self.resource, &type_name, location, conditions)
    }
    fn add_features(&mut self) {
        let features = std::mem::take(&mut self.voices).into_iter().flat_map(Voice::into_features);
        self.place_features(features.collect());
    }
    fn place_features(&mut self, features: Vec<(describe::Place, Step)>) {
        for (place, step) in features {
            let steps = match place {
                describe::Place::First => &mut self.first,
                describe::Place::Logic => &mut self.logic,
                describe::Place::Allowed => &mut self.allowed,
                describe::Place::Before => &mut self.before_action,
                describe::Place::Run => &mut self.around,
                describe::Place::After => &mut self.after_action,
                describe::Place::Committed => &mut self.committed,
            };
            steps.push(step);
        }
    }

    // ------------------------------------------------------------- Creates, updates and destroys

    fn change(&mut self) {
        let (resource, action) = (self.resource, self.action);
        for step in &action.steps {
            let origin = origin(resource, step);
            match step {
                ActionStep::Change(def) => self.add_change(def, origin),
                ActionStep::Validation(def) => self.add_validation(def, origin, false),
                _ => {}
            }
        }
        for def in resource.changes(action.type_) {
            self.add_change(def, Origin::Resource);
        }
        if !action.skip_global_validations {
            for def in resource.validations(action.type_) {
                self.add_validation(def, Origin::Resource, action.delay_global_validations);
            }
        }
        self.add_dynamic_signals();
        let writes = action.type_ != ActionType::Destroy || action.soft;
        if writes {
            self.check_identities();
        }
        if action.type_ == ActionType::Create {
            self.require_attributes();
        }
        self.require_tenant();
        if action.type_ == ActionType::Create {
            self.logic.extend(self.defaults(phrases::FILL_GENERATED, |default| {
                matches!(default, DefaultValue::Lazy(_))
            }));
        }
    }
    fn add_change(&mut self, def: &ChangeDef, origin: Origin) {
        let change = &*def.change;
        let conditions = || conditions(&def.where_, def.only_when_valid);
        if self.is_described(change.name(), def.location, conditions) {
            return;
        }
        let own = change.features(self.resource, self.action);
        if !own.is_empty() {
            return self.place_features(features::own(self.known, own, def.location, conditions));
        }
        let step = titles::change(change, self.resource, self.known);
        let mut step = Step { origin, source: def.location.map(Into::into), ..step };
        describe(&mut step, def.description.as_deref());
        step.conditions.splice(0..0, conditions());
        let opts = change.opts();
        let first = opts.get_bool("prepend?") == Some(true);
        let has_foreign_key = || {
            let relationship = opts.get_atom("relationship");
            let relationship = relationship.and_then(|name| self.resource.relationship(name));
            relationship.is_some_and(|r| r.type_ == RelationshipType::BelongsTo)
        };
        let name = change.name();
        let place = match name.as_str().strip_prefix("Ash.Resource.Change.").unwrap_or_default() {
            "BeforeTransaction" => Place::BeforeTransaction,
            "BeforeAction" | "GetAndLock" | "GetAndLockForUpdate" => Place::BeforeAction,
            "UpdateChange" | "PreventChange" => Place::BeforeAction,
            "Increment" | "OptimisticLock" if !self.is_atomic => Place::BeforeAction,
            "AfterAction" | "CascadeUpdate" => Place::AfterAction,
            "CascadeDestroy"
                if opts.get_bool("after_action?") == Some(false) && !has_foreign_key() =>
            {
                Place::BeforeAction
            }
            "CascadeDestroy" => Place::AfterAction,
            "AfterTransaction" => Place::AfterTransaction,
            // Next to the write, whatever the order of the hooks is.
            "ManageRelationship" | "RelateActor" => {
                match has_foreign_key() {
                    true => self.managed_before.push(step),
                    false => self.managed_after.push(step),
                }
                return;
            }
            "EmitSignal" => signal_place(opts.get_atom("phase").map(|phase| phase.to_string())),
            _ if !change.has_change() && change.has_before_batch() => {
                self.place(Place::BeforeAction, step.clone(), false);
                Place::Logic
            }
            _ => Place::Logic,
        };
        if place == Place::Logic && !change.has_change() && change.has_after_batch() {
            self.place(Place::AfterAction, step.clone(), false);
        }
        self.place(place, step, first);
    }
    /// Whether something waits for a change of an attribute that this action leaves alone.
    fn never_applies(&self, where_: &[Arc<dyn Validation>]) -> bool {
        where_.iter().any(|condition| {
            let is_changing = condition.name() == "Ash.Resource.Validation.Changing";
            let field = condition.opts().get_atom("field").filter(|_| is_changing);
            field.is_some_and(|field| {
                self.resource.attribute(field).is_some() && !self.can_change(field)
            })
        })
    }
    fn add_validation(&mut self, def: &ValidationDef, origin: Origin, delay: bool) {
        if origin == Origin::Resource && self.never_applies(&def.where_) {
            return;
        }
        let conditions = || conditions(&def.where_, def.only_when_valid);
        if self.is_described(def.validation.name(), def.location, conditions) {
            return;
        }
        let own = def.validation.features(self.resource, self.action);
        if !own.is_empty() {
            return self.place_features(features::own(self.known, own, def.location, conditions));
        }
        let message = titles::message(&*def.validation);
        let vars = def.validation.describe().1;
        let message = match &def.message {
            Some(message) => Some(text::interpolate(message, &vars)),
            None => Some(message).filter(|message| !message.is_empty()),
        };
        let mut step = Step {
            origin,
            source: def.location.map(Into::into),
            conditions: conditions(),
            type_name: Some(def.validation.name().to_string()),
            ..Step::new(StepKind::Validation, titles::validation(&*def.validation))
        };
        if step.title.is(phrases::A_FUNCTION)
            && let Some(message) = &message
        {
            step.title = Text::Own(text::sentence(message));
        }
        step.failure = Some(titles::invalid(message));
        describe(&mut step, def.description.as_deref());
        let is_late = def.before_action || delay;
        self.place(if is_late { Place::BeforeAction } else { Place::Logic }, step, false);
    }
    /// Signals that the code of the action emits itself.
    fn add_dynamic_signals(&mut self) {
        for emit in self.action.emits.iter().filter(|emit| emit.dynamic) {
            let module = emit.signal_module.name();
            let link = self.known.signal_link(&module, emit.signal.as_str(), "emits");
            let mut step = Step {
                origin: Origin::Action,
                conditions: vec![phrases::CODE_DECIDES.into()],
                links: link.into_iter().collect(),
                source: emit.location.map(Into::into),
                ..Step::new(
                    StepKind::Signal,
                    phrases::EMIT.with([("name", emit.signal.to_string().into())]),
                )
            };
            describe(&mut step, emit.description.as_deref());
            self.place(signal_place(Some(emit.phase.as_str().to_owned())), step, false);
        }
    }
    /// Whether an action can give an attribute another value. Functions can do whatever they want.
    fn can_change(&self, attribute: Atom) -> bool {
        const CLEAR: [&str; 9] = [
            "SetAttribute",
            "Atomic",
            "AtomicSet",
            "Increment",
            "AfterAction",
            "AfterTransaction",
            "RelateActor",
            "Load",
            "Select",
        ];
        let changes = |change: &ChangeDef| {
            let name = change.change.name();
            if features::is_known(&self.voices, self.resource, change) {
                return false;
            }
            let builtin = name.as_str().strip_prefix("Ash.Resource.Change.").unwrap_or_default();
            !CLEAR.contains(&builtin)
                || change.change.opts().get_atom("attribute") == Some(attribute)
        };
        self.action.type_ == ActionType::Create
            || self.action.accepted().contains(&attribute)
            || self.action.changes().any(changes)
            || self.resource.changes(self.action.type_).any(changes)
    }
    fn check_identities(&mut self) {
        for identity in self.resource.identities() {
            if !identity.keys.iter().any(|key| self.can_change(*key)) {
                continue;
            }
            let keys = &identity.keys;
            let message = identity.message.as_deref().unwrap_or("has already been taken");
            // An update that leaves them alone does not look.
            let is_update = self.action.type_ != ActionType::Create;
            let changes = is_update.then(|| phrases::CHANGES.with([("name", any(keys))]));
            let step = Step {
                origin: Origin::Resource,
                conditions: changes.into_iter().collect(),
                description: identity.description.clone().map(Text::Own),
                failure: Some(titles::invalid(message.to_owned())),
                ..Step::new(StepKind::Validation, phrases::UNIQUE.with([("names", all(keys))]))
            };
            if identity.eager_check || identity.eager_check_with.is_some() {
                self.place(Place::Logic, step.clone(), false);
            }
            if identity.pre_check || identity.pre_check_with.is_some() {
                self.place(Place::BeforeAction, step, false);
            }
        }
    }
    /// What clients can not give has to be set by a change.
    fn require_attributes(&mut self) {
        let accepted = self.action.accepted();
        let required = self.resource.attributes_to_require().iter();
        let required = required.filter(|a| a.default.is_none() && !accepted.contains(&a.name));
        // These are only known once the related record is, right before the write.
        let related: Vec<Atom> = self
            .action
            .changes()
            .filter_map(|change| change.change.opts().get_atom("relationship"))
            .filter_map(|name| self.resource.relationship(name)?.source_attribute)
            .collect();
        let required = required.filter(|a| !related.contains(&a.name));
        let names: Vec<&str> = required.map(|attribute| attribute.name.as_str()).collect();
        if names.is_empty() {
            return;
        }
        let title = phrases::IS_SET.with([("names", all(names))]);
        let failure = titles::failure(Status::Invalid, "required", "is required".to_owned());
        let step = Step { failure: Some(failure), ..Step::new(StepKind::Validation, title) };
        self.place(Place::Logic, step, false);
    }
    fn require_tenant(&mut self) {
        let is_required = self.resource.multitenancy().is_some_and(|settings| !settings.global)
            && self.action.multitenancy == MultitenancyMode::Enforce
            && self.action.type_ != ActionType::Action;
        if is_required {
            let message = "a tenant is required".to_owned();
            let failure = Some(titles::failure(Status::Invalid, "tenant_required", message));
            let step = Step::new(StepKind::Validation, phrases::NEEDS_TENANT);
            self.place(Place::Logic, Step { failure, ..step }, false);
        }
    }
    /// The step that sets defaults of attributes, if there are some.
    fn defaults(&self, title: Phrase, is_one: impl Fn(&DefaultValue) -> bool) -> Option<Step> {
        let is_create = self.action.type_ == ActionType::Create;
        let of = |attribute: &ash::resource::Attribute| {
            let default = if is_create {
                attribute.default.clone()
            } else {
                attribute.update_default.clone()
            };
            let default = default.filter(&is_one)?;
            let value = match attribute.sensitive {
                true => phrases::NOT_SHOWN.into(),
                false => Text::Own(text::default(&default)),
            };
            Some(Opt::new(attribute.name.to_string(), value))
        };
        let options: Vec<Opt> = self.resource.attributes().iter().filter_map(of).collect();
        (!options.is_empty()).then(|| Step { options, ..Step::new(StepKind::Change, title) })
    }

    // ----------------------------------------------------------------- Reads and generic actions

    fn prepare(&mut self) {
        let (resource, action) = (self.resource, self.action);
        let is_read = action.type_ == ActionType::Read;
        if let Some(filter) = resource.base_filter().filter(|_| is_read) {
            let step = titles::only_matching(format!("{filter:?}"));
            self.logic.push(Step { origin: Origin::Resource, ..step });
        }
        for def in resource.preparations(action.type_) {
            self.add_preparation(def, Origin::Resource);
        }
        for step in &action.steps {
            let origin = origin(resource, step);
            match step {
                ActionStep::Preparation(def) => self.add_preparation(def, origin),
                ActionStep::Validation(def) => self.add_validation(def, origin, false),
                _ => {}
            }
        }
        if !action.skip_global_validations {
            for def in resource.validations(action.type_) {
                self.add_validation(def, Origin::Resource, false);
            }
        }
        self.add_dynamic_signals();
        if let Some(filter) = &action.filter {
            let needs_actor = ash::expr::template::references_actor(filter);
            let step = titles::only_matching(format!("{filter:?}"));
            self.logic.push(Step {
                origin: Origin::Action,
                failure: needs_actor.then(policies::unauthenticated),
                ..step
            });
        }
        self.require_tenant();
    }
    fn add_preparation(&mut self, def: &PreparationDef, origin: Origin) {
        let preparation = &*def.preparation;
        let opts = preparation.opts();
        let name = preparation.name();
        let conditions = || conditions(&def.where_, def.only_when_valid);
        if self.is_described(name, def.location, conditions) {
            return;
        }
        let own = preparation.features(self.resource, self.action);
        if !own.is_empty() {
            return self.place_features(features::own(self.known, own, def.location, conditions));
        }
        let place =
            match name.as_str().strip_prefix("Ash.Resource.Preparation.").unwrap_or_default() {
                "BeforeAction" => Place::BeforeAction,
                "AfterAction" => Place::AfterAction,
                "EmitSignal" => signal_place(opts.get_atom("phase").map(|phase| phase.to_string())),
                _ => Place::Logic,
            };
        for step in titles::preparation(preparation, self.known) {
            let mut step = Step { origin, source: def.location.map(Into::into), ..step };
            step.conditions = conditions();
            self.place(place, step, false);
        }
    }

    // --------------------------------------------------------------------------------- All of it

    fn finish(mut self) -> Vec<Stage> {
        let (resource, action) = (self.resource, self.action);
        let transacts = action.is_transactional() && data_layer::can(resource, Feature::Transact);
        let is_read = action.type_ == ActionType::Read;
        let stage = |kind, title: Phrase, steps, in_transaction| Stage {
            id: String::new(),
            kind,
            title: title.into(),
            summary: None,
            steps,
            in_transaction,
        };
        let logic = match action.type_ {
            ActionType::Read => phrases::BUILD_QUERY,
            ActionType::Action => phrases::CHECK_RULES,
            _ => phrases::DECIDE_CHANGES,
        };
        let (before, run, after) = match action.type_ {
            ActionType::Read => (phrases::BEFORE_READ, phrases::READ, phrases::AFTER_READ),
            ActionType::Action => (phrases::BEFORE_RUN, phrases::RUN, phrases::AFTER_RUN),
            _ => (phrases::BEFORE_WRITE, phrases::WRITE, phrases::AFTER_WRITE),
        };
        // Notifiers are the last that an extension can describe.
        let notify = self.notify();
        self.add_features();
        self.before_action.append(&mut self.managed_before);
        self.after_action.splice(0..0, std::mem::take(&mut self.managed_after));
        let input = self.input();
        let policies = policies::steps(resource, action);
        let (run_steps, result) = (self.run(), self.result());
        let around = std::mem::take(&mut self.around);
        // The function of an extension that says what it does
        let is_told = action.type_ == ActionType::Action && action.location.is_none();
        let run_steps = match is_told && !around.is_empty() {
            true => around,
            false => around.into_iter().chain(run_steps).collect(),
        };
        self.before_action.extend(option(
            action,
            action.modify_query.is_some(),
            "modify_query",
            phrases::MODIFY_QUERY,
        ));
        let handles = action.error_handler.is_some();
        self.after_transaction.extend(option(
            action,
            handles,
            "error_handler",
            phrases::ERROR_HANDLER,
        ));
        let mut stages = vec![
            stage(StageKind::First, phrases::BEFORE_ALL, self.first, false),
            stage(StageKind::Input, phrases::CHECK_INPUT, input, false),
            stage(StageKind::Logic, logic, std::mem::take(&mut self.logic), false),
            stage(StageKind::Authorize, phrases::CHECK_POLICIES, policies, false),
            stage(StageKind::Before, phrases::BEFORE_START, self.allowed, false),
            stage(StageKind::Before, phrases::BEFORE_TRANSACTION, self.before_transaction, false),
            stage(StageKind::Before, before, self.before_action, transacts),
            stage(StageKind::Run, run, run_steps, transacts),
            stage(StageKind::After, after, self.after_action, transacts),
            // Of a read, they run before its transaction ends.
            stage(
                StageKind::After,
                phrases::AT_THE_END,
                self.after_transaction,
                transacts && is_read,
            ),
            stage(StageKind::After, phrases::ONCE_WORKED, self.committed, false),
            stage(StageKind::Notify, phrases::TELL_OTHERS, notify, false),
            stage(StageKind::Result, phrases::ANSWER, vec![result], false),
        ];
        // A destroy tells others itself, which only waits for the end of a transaction.
        if action.type_ == ActionType::Destroy && !action.soft && !transacts {
            let place = |kind| stages.iter().position(|stage| stage.kind == kind);
            if let (Some(from), Some(to)) = (place(StageKind::Notify), place(StageKind::After)) {
                let notify = stages.remove(from);
                stages.insert(to, notify);
            }
        }
        stages.retain(|stage| !stage.steps.is_empty());
        for stage in &mut stages {
            stage.summary = summary(stage, action, transacts).map(Text::from);
        }
        let id = crate::known::action_id(resource, action.name);
        for (index, stage) in stages.iter_mut().enumerate() {
            stage.id = format!("{id}/{index}");
            for (step, number) in stage.steps.iter_mut().zip(0..) {
                step.id = format!("{}/{number}", stage.id);
                step.logic = self.known.logic_of(resource, step);
            }
        }
        stages
    }
    fn input(&self) -> Vec<Step> {
        let (resource, action) = (self.resource, self.action);
        let mut steps = vec![];
        if resource.domain().is_some_and(|domain| domain.require_actor()) {
            steps.push(Step {
                origin: Origin::Domain,
                failure: Some(policies::unauthenticated()),
                ..Step::new(StepKind::Policy, phrases::SIGNED_IN_REQUIRED)
            });
        }
        // Clients only have the key. In Rust, an update starts with the record.
        let id = crate::known::action_id(resource, action.name);
        let is_exposed = self.known.is_exposed(&id);
        let needs_record = matches!(action.type_, ActionType::Update | ActionType::Destroy);
        if is_exposed && needs_record {
            let read = resource.primary_action(ActionType::Read).map(|read| read.name);
            let read = action.atomic_upgrade_with.or(read);
            let link = read.and_then(|read| self.known.action_link(resource, read, "calls"));
            steps.push(Step {
                failure: Some(titles::not_found()),
                conditions: vec![phrases::CLIENT_CALLS.into()],
                links: link.into_iter().collect(),
                ..Step::new(StepKind::Read, about(phrases::FIND_BY_KEY, resource))
            });
        }
        for input in actions::inputs(resource, action) {
            let failure = match input.required {
                true => titles::failure(Status::Invalid, "required", "is required".to_owned()),
                false => titles::invalid(None),
            };
            let given = [
                input.default.map(|default| Opt::new(phrases::OPTION_DEFAULT, default)),
                match input.constraints.as_slice() {
                    [] => None,
                    several => {
                        Some(Opt::new(phrases::OPTION_CONSTRAINTS, one_after_another(several)))
                    }
                },
            ];
            steps.push(Step {
                failure: Some(failure),
                description: input.description.map(Text::Own),
                options: given.into_iter().flatten().collect(),
                ..Step::new(
                    StepKind::Cast,
                    phrases::CONVERT
                        .with([("name", input.name.into()), ("type", input.type_.into())]),
                )
            });
        }
        if matches!(action.type_, ActionType::Create | ActionType::Update) {
            let is_static = |default: &DefaultValue| matches!(default, DefaultValue::Value(_));
            steps.extend(self.defaults(phrases::FILL_DEFAULTS, is_static));
        }
        steps
    }
    fn run(&self) -> Vec<Step> {
        let (resource, action) = (self.resource, self.action);
        if action.type_ == ActionType::Action {
            return vec![self.run_generic()];
        }
        let mut steps = vec![];
        let (title, label, kind) = match action.type_ {
            ActionType::Create if action.upsert => {
                (phrases::CREATE_OR_UPDATE_RECORD, "creates", StepKind::Write)
            }
            ActionType::Create => (phrases::CREATE_RECORD, "creates", StepKind::Write),
            ActionType::Update => (phrases::UPDATE_RECORD, "updates", StepKind::Write),
            ActionType::Destroy if action.soft => {
                (phrases::MARK_DESTROYED, "updates", StepKind::Write)
            }
            ActionType::Destroy => (phrases::DESTROY_RECORD, "destroys", StepKind::Write),
            _ if action.get => (phrases::READ_RECORD, "reads", StepKind::Read),
            _ => (phrases::READ_PAGE, "reads", StepKind::Read),
        };
        if action.type_ == ActionType::Update {
            let is_lazy = |default: &DefaultValue| matches!(default, DefaultValue::Lazy(_));
            steps.extend(self.defaults(phrases::FILL_GENERATED, is_lazy));
        }
        let manual = action.manual.as_ref().map(manual_name);
        let has_identities = !resource.identities().is_empty();
        let failure = match action.type_ {
            ActionType::Read if action.get => Some(titles::not_found()),
            ActionType::Read => None,
            ActionType::Create if has_identities => {
                Some(titles::invalid("has already been taken".to_owned()))
            }
            ActionType::Create => None,
            _ => Some(titles::conflict()),
        };
        let options = match (&manual, &action.upsert_identity) {
            (_, Some(identity)) if action.upsert => {
                vec![Opt::new(phrases::OPTION_IDENTITY, identity.to_string())]
            }
            (Some(manual), _) => vec![Opt::new(phrases::OPTION_BY, manual.clone())],
            _ => page_options(action),
        };
        steps.push(Step {
            kind: if manual.is_some() { StepKind::Function } else { kind },
            origin: if manual.is_some() { Origin::Action } else { Origin::Framework },
            failure,
            options,
            links: self.known.resource_link(resource, label).into_iter().collect(),
            source: action.run_location.map(Into::into),
            type_name: action.manual.as_ref().map(manual_type),
            ..Step::new(kind, about(title, resource))
        });
        if action.type_ == ActionType::Destroy && !action.soft && action.manual.is_none() {
            let deleted = self.known.deleted_with(resource);
            steps.extend(deleted.into_iter().map(|(other, field)| self.by_database(other, field)));
        }
        steps
    }
    /// What the database does to the records that refer to one that is deleted.
    fn by_database(&self, other: Resource, field: Option<Atom>) -> Step {
        let name = text::last_segment(other.name().as_str()).to_owned();
        let (title, label) = match field {
            None => (phrases::DATABASE_DESTROYS.with([("resource", name.into())]), "destroys"),
            Some(field) => {
                let field = field.to_string();
                let values = [("resource", name.into()), ("field", field.into())];
                (phrases::DATABASE_CLEARS.with(values), "updates")
            }
        };
        let links = self.known.resource_link(other, label).into_iter().collect();
        Step { links, ..Step::new(StepKind::Write, title) }
    }
    fn run_generic(&self) -> Step {
        let step = Step {
            origin: Origin::Action,
            source: self.action.run_location.map(Into::into),
            ..Step::new(StepKind::Function, phrases::A_FUNCTION)
        };
        let Some(run) = &self.action.run else {
            return Step { title: phrases::NOTHING_TO_RUN.into(), ..step };
        };
        let reactor = run.as_any().and_then(|run| run.downcast_ref::<RunReactor>());
        if let Some(reactor) = reactor.and_then(|run| run.reactor.get().ok()) {
            let name = text::last_segment(reactor.name().as_str()).to_owned();
            return Step {
                kind: StepKind::Reactor,
                title: phrases::RUN_REACTOR.with([("name", name.into())]),
                description: reactor.description().map(Text::own),
                links: vec![reactors::link(self.known, &reactor, "runs")],
                ..step
            };
        }
        match run.name() == "Ash.Resource.Action.ImplementationFunction" {
            true => step,
            false => Step {
                title: titles::type_name(run.name().as_str()),
                type_name: Some(run.name().to_string()),
                ..step
            },
        }
    }
    fn notify(&mut self) -> Vec<Step> {
        let (resource, action) = (self.resource, self.action);
        if matches!(action.type_, ActionType::Read | ActionType::Action) {
            return vec![];
        }
        let mut steps: Vec<Step> = vec![];
        let own = action.notifiers.iter().map(|notifier| (Origin::Action, *notifier));
        let shared = resource.notifiers().into_iter().map(|notifier| (Origin::Resource, notifier));
        for (origin, notifier) in shared.chain(own) {
            let name = notifier.name();
            if self.is_described(name, None, Vec::new) {
                continue;
            }
            match name.as_str() {
                "Ash.Api.Feed" => {
                    steps.push(Step::new(StepKind::Publish, phrases::TELL_CLIENTS));
                }
                name if name.ends_with("PubSub") && resource.dsl.pub_sub.is_some() => {
                    steps.extend(self.publications());
                }
                name => {
                    let title = text::words(name).map_or(phrases::CALL_NOTIFIER.into(), Text::Own);
                    steps.push(Step { origin, ..Step::new(StepKind::Publish, title) });
                }
            }
        }
        steps
    }
    fn publications(&self) -> Vec<Step> {
        let Some(pub_sub) = &self.resource.dsl.pub_sub else { return vec![] };
        let matching = pub_sub.publications.iter().filter(|p| p.matches(self.action));
        let step = |publication: &ash::notifier::pub_sub::Publication| {
            let prefix = pub_sub.prefix.iter().cloned();
            let topic: Vec<String> =
                prefix.chain(publication.topic.iter().filter_map(topic)).collect();
            let event = publication.event.clone().unwrap_or_else(|| self.action.name.to_string());
            let is_shared = matches!(publication.on, PublishOn::Type(_));
            Step {
                origin: Origin::Resource,
                conditions: publication
                    .filter
                    .iter()
                    .map(|_| phrases::FUNCTION_DECIDES.into())
                    .collect(),
                options: vec![
                    Opt::new(phrases::OPTION_EVENT, event),
                    Opt::new(
                        phrases::OPTION_FOR,
                        if is_shared { phrases::ALL_OF_ITS_TYPE } else { phrases::THIS_ACTION },
                    ),
                ],
                ..Step::new(
                    StepKind::Publish,
                    phrases::PUBLISH.with([("topic", topic.join(":").into())]),
                )
            }
        };
        matching.map(step).collect()
    }
    fn result(&self) -> Step {
        let (resource, action) = (self.resource, self.action);
        let output = actions::output(self.known, resource, action);
        let title = match (action.type_, output.kind) {
            (_, "nothing") => phrases::RETURN_NOTHING.into(),
            (ActionType::Create, _) => phrases::RETURN_NEW.with([("type", output.type_.into())]),
            (ActionType::Update, _) => {
                phrases::RETURN_UPDATED.with([("type", output.type_.into())])
            }
            _ => phrases::RETURN.with([("type", output.type_.into())]),
        };
        let hides_fields =
            ash::policy::info::authorizes_fields(resource) && output.resource.is_some();
        Step {
            description: hides_fields.then(|| phrases::WITHOUT_HIDDEN_FIELDS.into()),
            links: (output.resource.into_iter())
                .map(|id| crate::blueprint::Link {
                    kind: LinkKind::Resource,
                    id,
                    label: "returns".into(),
                })
                .collect(),
            ..Step::new(StepKind::Return, title)
        }
    }
}

fn about(phrase: Phrase, resource: Resource) -> Text {
    phrase.with([("resource", text::last_segment(resource.name().as_str()).into())])
}
fn one_after_another(texts: &[Text]) -> Text {
    phrases::SERIES.with([("texts", Several::List(texts.to_vec()).into())])
}
fn describe(step: &mut Step, description: Option<&str>) {
    let description = description.map(str::trim).filter(|text| !text.is_empty());
    let Some(description) = description else { return };
    // A sentence of the developer says more than the name of a function
    let is_vague = step.title.is(phrases::A_FUNCTION);
    match is_vague && !description.contains('\n') {
        true => step.title = Text::own(description),
        false => step.description = Some(Text::own(description)),
    }
}
fn conditions(where_: &[Arc<dyn Validation>], only_when_valid: bool) -> Vec<Text> {
    let mut conditions: Vec<Text> =
        where_.iter().map(|validation| titles::condition(&**validation)).collect();
    if only_when_valid {
        conditions.push(phrases::NOTHING_WRONG.into());
    }
    conditions
}
fn signal_place(phase: Option<String>) -> Place {
    match phase.as_deref() {
        Some(phase) if phase == SignalPhase::BeforeAction.as_str() => Place::BeforeAction,
        Some(phase) if phase == SignalPhase::AfterTransaction.as_str() => Place::AfterTransaction,
        _ => Place::AfterAction,
    }
}
/// Steps of pipelines are the same objects in all actions that use them.
fn origin(resource: Resource, step: &ActionStep) -> Origin {
    let is_same = |other: &ActionStep| match (step, other) {
        (ActionStep::Change(a), ActionStep::Change(b)) => Arc::ptr_eq(&a.change, &b.change),
        (ActionStep::Validation(a), ActionStep::Validation(b)) => {
            Arc::ptr_eq(&a.validation, &b.validation)
        }
        (ActionStep::Preparation(a), ActionStep::Preparation(b)) => {
            Arc::ptr_eq(&a.preparation, &b.preparation)
        }
        _ => false,
    };
    let is_shared = resource.pipelines().iter().any(|p| p.steps.iter().any(is_same));
    if is_shared { Origin::Pipeline } else { Origin::Action }
}
/// Whether an update of a record is upgraded to a single statement, as far as the definition tells. See
/// `actions::update::upgrade`.
fn is_atomic(resource: Resource, action: &Action) -> bool {
    let is_update = action.type_ == ActionType::Update || action.is_update_like();
    let changes = || {
        let shared = resource.changes(action.type_).all(|def| def.change.is_atomic());
        shared && action.changes().all(|def| def.change.is_atomic())
    };
    let validations = || {
        let shared = resource.validations(action.type_).all(|def| def.validation.is_atomic());
        shared && action.validations().all(|def| def.validation.is_atomic())
    };
    is_update
        && (action.require_atomic || action.atomic_upgrade)
        && action.manual.is_none()
        && data_layer::can(resource, Feature::UpdateQuery)
        && data_layer::can(resource, Feature::ExprError)
        && resource.primary_action(ActionType::Read).is_some()
        && changes()
        && validations()
}
/// A function that is an option of the action itself.
fn option(action: &Action, is_there: bool, name: &str, title: Phrase) -> Option<Step> {
    let source = || logic::option(&action.location?.into(), name);
    is_there.then(|| Step {
        origin: Origin::Action,
        source: source(),
        ..Step::new(StepKind::Function, title)
    })
}
fn manual_type(manual: &Manual) -> String {
    let name = match manual {
        Manual::Create(manual) => manual.name(),
        Manual::Read(manual) => manual.name(),
        Manual::Update(manual) => manual.name(),
        Manual::Destroy(manual) => manual.name(),
    };
    name.to_string()
}
fn manual_name(manual: &Manual) -> Text {
    titles::type_name(&manual_type(manual))
}
fn page_options(action: &Action) -> Vec<Opt> {
    let Some(pagination) = &action.pagination else { return vec![] };
    let number =
        |name: Phrase, value: Option<usize>| value.map(|value| Opt::new(name, value.to_string()));
    let options = [
        number(phrases::OPTION_DEFAULT_LIMIT, pagination.default_limit),
        number(phrases::OPTION_MAX_PAGE_SIZE, pagination.max_page_size),
    ];
    options.into_iter().flatten().collect()
}
fn topic(part: &TopicPart) -> Option<String> {
    match part {
        TopicPart::Text(text) => Some(text.clone()),
        TopicPart::Field(name) => Some(format!("{{{name}}}")),
        TopicPart::AnyOf(parts) => {
            let parts: Vec<String> = parts.iter().filter_map(topic).collect();
            Some(format!("({})", parts.join("|")))
        }
        TopicPart::Nil => None,
    }
}
fn summary(stage: &Stage, action: &Action, transacts: bool) -> Option<Phrase> {
    Some(match stage.kind {
        StageKind::Input => phrases::CHECK_INPUT_WHY,
        StageKind::Logic if action.type_ == ActionType::Read => phrases::NOTHING_READ_YET,
        StageKind::Logic => phrases::NOTHING_WRITTEN_YET,
        StageKind::Authorize => phrases::CHECK_POLICIES_WHY,
        StageKind::Notify => phrases::TELL_OTHERS_WHY,
        _ if stage.title.is(phrases::AT_THE_END) => phrases::AT_THE_END_WHY,
        _ if transacts && stage.title.is(phrases::ONCE_WORKED) => phrases::ONCE_WORKED_WHY,
        _ => return None,
    })
}
