//! What the resources of the comparison are made of: changes, validations and so on that log what
//! happens. The counterpart of `tools/differential/writes/support.exs`.

use super::encode;
use ash::changeset::{AfterAction, BeforeAction, ManageOpts};
use ash::notifier::{Notification, Notifier};
use ash::prelude::*;
use ash::resource::action_impl::{ActionImpl, ActionResult};
use ash::resource::change::{AtomicChange, AtomicValidation, AtomicValue, BatchItem, Change};
use ash::resource::manual::{
    ManualBulkResult, ManualContext, ManualCreate as Create, ManualDestroy as Destroy,
    ManualResult, ManualUpdate as Update,
};
use ash::resource::preparation::Preparation;
use ash::resource::validation::{SubjectKind, Validation};
use ash::types::Atomic as AtomicResult;
use ash::{ActionInput, Subject, SubjectRef, callbacks};
use parking_lot::Mutex;
use serde_json::{Value as Json, json};
use std::sync::atomic::{AtomicI64, Ordering};

static LOG: Mutex<Vec<Json>> = Mutex::new(vec![]);
static NEXT_ID: AtomicI64 = AtomicI64::new(1);

pub fn log(entry: Json) {
    LOG.lock().push(entry);
}
pub fn take_log() -> Vec<Json> {
    std::mem::take(&mut LOG.lock())
}
pub fn set_next_id(id: i64) {
    NEXT_ID.store(id, Ordering::SeqCst);
}

// Functions that the definitions refer to
pub fn next_id() -> i64 {
    NEXT_ID.fetch_add(1, Ordering::SeqCst)
}
pub fn fixed_name() -> &'static str {
    "fixed"
}
pub fn seven() -> i64 {
    7
}
pub fn touched() -> &'static str {
    "touched"
}

pub fn upcase(value: Value) -> Value {
    value.as_text().map_or(Value::Nil, |text| text.to_uppercase().into())
}
pub fn double(value: Value) -> Value {
    value.as_int().map_or(Value::Nil, |number| (number * 2).into())
}

/// How a changeset is written to the log: its id, and whether it is valid.
pub fn id(changeset: &Changeset) -> Json {
    let key = changeset.resource.primary_key()[0];
    let id = match (changeset.fetch_change(key), changeset.data_record()) {
        (Some(id), _) => encode::value(&id),
        (None, None) => json!("?"),
        (None, Some(data)) => encode::value(&data.value(key)),
    };
    match (changeset.valid, id) {
        (true, id) => id,
        (false, Json::Null) => json!("nil!"),
        (false, Json::String(id)) => json!(format!("{id}!")),
        (false, id) => json!(format!("{id}!")),
    }
}
pub fn record_id(record: &Record) -> Json {
    encode::value(&record.value(record.resource.primary_key()[0]))
}
fn ids(changesets: &[Changeset]) -> Vec<Json> {
    changesets.iter().map(id).collect()
}
fn id_of(changeset: &Changeset) -> Value {
    let Some(data) = changeset.data_record() else { return Value::Nil };
    let key = changeset.resource.primary_key()[0];
    match changeset.fetch_change(key) {
        Some(id) if id.is_truthy() => id,
        _ => data.value(key),
    }
}
fn spec(context: &Map, name: &str) -> Value {
    let spec = context.get_atom("spec").and_then(Value::as_map);
    spec.and_then(|spec| spec.get_str(name)).cloned().unwrap_or(Value::Nil)
}
/// Whether the scenario asks for this to fail.
pub fn fails(changeset: &Changeset, what: &str) -> bool {
    match spec(&changeset.context, "fail").as_map().and_then(|fail| fail.get_str(what)) {
        None => false,
        Some(Value::List(ids)) => ids.contains(&id_of(changeset)),
        Some(all) => all.as_str() == Some("all"),
    }
}
fn has(changeset: &Changeset, name: &str, what: &str) -> bool {
    spec(&changeset.context, name).as_list().is_some_and(|list| list.contains(&what.into()))
}
fn notifies(changeset: &Changeset, what: &str) -> bool {
    has(changeset, "notify", what)
}
fn sets(changeset: &Changeset, what: &str) -> bool {
    has(changeset, "set", what)
}
fn notification(changeset: &Changeset, what: &str) -> Notification {
    Notification {
        action: changeset.action.clone(),
        metadata: map! { from: what },
        ..Notification::new(changeset.resource)
    }
}
pub fn error(what: &str) -> AshError {
    AshError::invalid_attribute("name", format!("{what} failed"))
}

// Callbacks of the builtin changes for hooks
pub fn on_before_action(changeset: Changeset, _: &Context) -> Changeset {
    log(json!(["before_action()", id(&changeset)]));
    changeset
}
pub fn on_after_action(changeset: &Changeset, record: Record, _: &Context) -> ash::Result<Record> {
    log(json!(["after_action()", record_id(&record)]));
    if fails(changeset, "after_action()") { Err(error("after_action()")) } else { Ok(record) }
}
pub fn on_before_transaction(changeset: Changeset, _: &Context) -> ash::Result<Changeset> {
    log(json!(["before_transaction()", id(&changeset)]));
    Ok(changeset)
}
pub fn on_after_transaction(
    _: &Changeset,
    result: ash::Result<Record>,
    _: &Context,
) -> ash::Result<Record> {
    log(json!(["after_transaction()", result.is_ok()]));
    result
}
pub fn handle_error(subject: &Subject, error: AshError) -> Vec<AshError> {
    let Subject::Changeset(changeset) = subject else { unreachable!() };
    match error.get_field() {
        Some(field) if field == "qty" => vec![],
        Some(field) if field == "name" => {
            vec![AshError::required("name", "argument").resource(changeset.resource)]
        }
        _ => vec![error],
    }
}

/// Logs notifications.
pub struct Recorder;
impl Notifier for Recorder {
    fn name(&self) -> Atom {
        Atom::new("Diff.Recorder")
    }
    fn notify(&self, notification: &Notification) {
        log(json!(["notified", encode::notification(notification)]));
    }
}

// ------------------------------------------------------------------------------------- changes

fn change(tag: &str, changeset: Changeset, context: &Context) -> Changeset {
    log(json!(["change", tag, id(&changeset), context.bulk]));
    if fails(&changeset, "change") { changeset.add_error(error("change")) } else { changeset }
}
fn batch_change(tag: &str, changesets: Vec<Changeset>) -> Vec<Changeset> {
    log(json!(["batch_change", tag, ids(&changesets)]));
    let fail = |changeset: Changeset| match fails(&changeset, "batch_change") {
        true => changeset.add_error(error("batch_change")),
        false => changeset,
    };
    changesets.into_iter().map(fail).collect()
}
fn before_batch(tag: &str, changesets: Vec<Changeset>) -> Vec<BatchItem<Changeset>> {
    log(json!(["before_batch", tag, ids(&changesets)]));
    let mut items = vec![];
    for mut changeset in changesets {
        if sets(&changeset, "before_batch") {
            changeset = changeset.force_change_attribute("internal", "before_batch");
        }
        if fails(&changeset, "before_batch") {
            changeset = changeset.add_error(error("before_batch"));
        }
        let notification =
            notifies(&changeset, "before_batch").then(|| notification(&changeset, "before_batch"));
        items.push(BatchItem::Ok(changeset));
        items.extend(notification.map(BatchItem::Notification));
    }
    items
}
fn after_batch(tag: &str, results: Vec<(Changeset, Record)>) -> Vec<BatchItem<Record>> {
    let ids: Vec<Json> = results.iter().map(|(_, record)| record_id(record)).collect();
    log(json!(["after_batch", tag, ids]));
    let mut items = vec![];
    for (changeset, mut record) in results {
        if sets(&changeset, "after_batch") {
            record.put("internal", "after_batch");
        }
        items.push(match fails(&changeset, "after_batch") {
            true => BatchItem::Error(error("after_batch")),
            false => BatchItem::Ok(record),
        });
        if notifies(&changeset, "after_batch") {
            items.push(BatchItem::Notification(notification(&changeset, "after_batch")));
        }
    }
    items
}
fn atomic(tag: &str, changeset: &Changeset) {
    log(json!(["atomic", tag, id(changeset)]));
}

pub struct Single(pub &'static str);
#[callbacks]
impl Change for Single {
    fn change(&self, changeset: Changeset, context: &Context) -> Changeset {
        change(self.0, changeset, context)
    }
}

pub struct Batch(pub &'static str);
#[callbacks]
impl Change for Batch {
    fn batch_change(&self, changesets: Vec<Changeset>, _: &Context) -> Vec<Changeset> {
        batch_change(self.0, changesets)
    }
    fn before_batch(&self, changesets: Vec<Changeset>, _: &Context) -> Vec<BatchItem<Changeset>> {
        before_batch(self.0, changesets)
    }
    fn after_batch(
        &self,
        results: Vec<(Changeset, Record)>,
        _: &Context,
    ) -> Vec<BatchItem<Record>> {
        after_batch(self.0, results)
    }
}

pub struct All(pub &'static str);
#[callbacks]
impl Change for All {
    fn change(&self, changeset: Changeset, context: &Context) -> Changeset {
        change(self.0, changeset, context)
    }
    fn batch_change(&self, changesets: Vec<Changeset>, _: &Context) -> Vec<Changeset> {
        batch_change(self.0, changesets)
    }
    fn before_batch(&self, changesets: Vec<Changeset>, _: &Context) -> Vec<BatchItem<Changeset>> {
        before_batch(self.0, changesets)
    }
    fn after_batch(
        &self,
        results: Vec<(Changeset, Record)>,
        _: &Context,
    ) -> Vec<BatchItem<Record>> {
        after_batch(self.0, results)
    }
    fn atomic(
        &self,
        changeset: &Changeset,
        _: &Context,
    ) -> ash::Result<AtomicResult<AtomicChange>> {
        atomic(self.0, changeset);
        Ok(AtomicResult::Atomic(AtomicChange::none()))
    }
}

/// Only has an atomic form and `after_batch`.
pub struct AfterBatch(pub &'static str);
#[callbacks]
impl Change for AfterBatch {
    fn change(&self, changeset: Changeset, context: &Context) -> Changeset {
        change(self.0, changeset, context)
    }
    fn after_batch(
        &self,
        results: Vec<(Changeset, Record)>,
        _: &Context,
    ) -> Vec<BatchItem<Record>> {
        after_batch(self.0, results)
    }
    fn atomic(
        &self,
        changeset: &Changeset,
        _: &Context,
    ) -> ash::Result<AtomicResult<AtomicChange>> {
        atomic(self.0, changeset);
        Ok(AtomicResult::Atomic(AtomicChange::changeset(changeset.clone())))
    }
}

/// Has batch callbacks, but does not want them.
pub struct NoBatch(pub &'static str);
#[callbacks]
impl Change for NoBatch {
    fn change(&self, changeset: Changeset, context: &Context) -> Changeset {
        change(self.0, changeset, context)
    }
    fn batch_change(&self, changesets: Vec<Changeset>, _: &Context) -> Vec<Changeset> {
        batch_change(self.0, changesets)
    }
    fn before_batch(&self, changesets: Vec<Changeset>, _: &Context) -> Vec<BatchItem<Changeset>> {
        before_batch(self.0, changesets)
    }
    fn after_batch(
        &self,
        results: Vec<(Changeset, Record)>,
        _: &Context,
    ) -> Vec<BatchItem<Record>> {
        after_batch(self.0, results)
    }
    fn batch_callbacks(&self, _: &[Changeset], _: &Context) -> bool {
        false
    }
    fn atomic(
        &self,
        changeset: &Changeset,
        _: &Context,
    ) -> ash::Result<AtomicResult<AtomicChange>> {
        atomic(self.0, changeset);
        Ok(AtomicResult::Atomic(AtomicChange::none()))
    }
}

/// Only has an atomic form.
pub struct Atomic(pub &'static str);
#[callbacks]
impl Change for Atomic {
    fn atomic(
        &self,
        changeset: &Changeset,
        _: &Context,
    ) -> ash::Result<AtomicResult<AtomicChange>> {
        atomic(self.0, changeset);
        Ok(AtomicResult::Atomic(match self.0 {
            "set" => AtomicChange::set("qty", expr!(qty + 1)),
            "both" => AtomicChange {
                atomic_sets: vec![("internal".into(), expr!("a" <> "b").into())],
                ..AtomicChange::set("internal", expr!("c"))
            },
            "raw" => AtomicChange::set("qty", AtomicValue::Raw(expr!(3 + 4))),
            "error" => return Err(error("atomic")),
            _ => AtomicChange::none(),
        }))
    }
}

pub struct NotAtomic(pub &'static str);
#[callbacks]
impl Change for NotAtomic {
    fn change(&self, changeset: Changeset, context: &Context) -> Changeset {
        change(self.0, changeset, context)
    }
    fn atomic(
        &self,
        changeset: &Changeset,
        _: &Context,
    ) -> ash::Result<AtomicResult<AtomicChange>> {
        atomic(self.0, changeset);
        Ok(AtomicResult::NotAtomic("it says no".into()))
    }
}

/// Adds every kind of hook.
pub struct Hooks(pub &'static str);
#[callbacks]
impl Change for Hooks {
    fn change(&self, changeset: Changeset, _: &Context) -> Changeset {
        log(json!(["hooks", self.0, id(&changeset)]));
        add_hooks(changeset, self.0)
    }
}
pub fn add_hooks(changeset: Changeset, tag: &str) -> Changeset {
    let (tag_transaction, tag_action) = (tag.to_owned(), tag.to_owned());
    let changeset = changeset.around_transaction(move |changeset, run| {
        log(json!(["around_transaction start", tag_transaction, id(&changeset)]));
        let result = run(changeset);
        log(json!(["around_transaction end", tag_transaction, result.is_ok()]));
        result
    });
    let changeset = add_before_action(add_before_transaction(changeset, tag), tag);
    let changeset = changeset.around_action(move |changeset, run| {
        log(json!(["around_action start", tag_action, id(&changeset)]));
        let result = run(changeset);
        // Upstream throws errors of the data layer past this, see `docs/porting.md`.
        if result.is_ok() {
            log(json!(["around_action end", tag_action]));
        }
        result
    });
    add_late_hooks(changeset, tag)
}
fn add_before_transaction(changeset: Changeset, tag: &str) -> Changeset {
    let tag = tag.to_owned();
    changeset.before_transaction(move |changeset| {
        log(json!(["before_transaction", tag, id(&changeset)]));
        Ok(match fails(&changeset, "before_transaction") {
            true => changeset.add_error(error("before_transaction")),
            false => changeset,
        })
    })
}
fn add_before_action(changeset: Changeset, tag: &str) -> Changeset {
    let tag = tag.to_owned();
    changeset.before_action(move |mut changeset: Changeset| {
        log(json!(["before_action", tag, id(&changeset)]));
        if sets(&changeset, "before_action") {
            changeset = changeset.force_change_attribute("internal", "before_action");
        }
        if fails(&changeset, "before_action") {
            return changeset.add_error(error("before_action")).into();
        }
        let notifications: Vec<Notification> = notifies(&changeset, "before_action")
            .then(|| notification(&changeset, "before_action"))
            .into_iter()
            .collect();
        BeforeAction::with_notifications(changeset, notifications)
    })
}
/// Hooks that atomic updates can have, too.
pub fn add_late_hooks(changeset: Changeset, tag: &str) -> Changeset {
    let (tag, tag_transaction) = (tag.to_owned(), tag.to_owned());
    changeset
        .after_action(move |changeset: &Changeset, mut record: Record| {
            log(json!(["after_action", tag, record_id(&record)]));
            if sets(changeset, "after_action") {
                record.put("internal", "after_action");
            }
            if fails(changeset, "after_action") {
                return Err(error("after_action"));
            }
            let notifications: Vec<Notification> = notifies(changeset, "after_action")
                .then(|| notification(changeset, "after_action"))
                .into_iter()
                .collect();
            Ok(AfterAction::with_notifications(record, notifications))
        })
        .after_transaction(move |changeset, result| {
            log(json!(["after_transaction", tag_transaction, result.is_ok(), id(changeset)]));
            if fails(changeset, "after_transaction") {
                return Err(error("after_transaction"));
            }
            if sets(changeset, "recover") && result.is_err() {
                return Ok(match changeset.data_record() {
                    Some(data) => data.clone().with("name", "recovered"),
                    None => Record::new(changeset.resource).with("id", 0).with("name", "recovered"),
                });
            }
            result
        })
}

pub struct LateHooks(pub &'static str);
impl LateHooks {
    fn add(&self, changeset: Changeset) -> Changeset {
        log(json!(["late hooks", self.0, id(&changeset)]));
        add_late_hooks(changeset, self.0)
    }
}
#[callbacks]
impl Change for LateHooks {
    fn change(&self, changeset: Changeset, _: &Context) -> Changeset {
        self.add(changeset)
    }
    fn atomic(
        &self,
        changeset: &Changeset,
        _: &Context,
    ) -> ash::Result<AtomicResult<AtomicChange>> {
        Ok(AtomicResult::Atomic(AtomicChange::changeset(self.add(changeset.clone()))))
    }
}

/// Hooks before the action, as the atomic form of a change.
pub struct EarlyHooks(pub &'static str);
impl EarlyHooks {
    fn add(&self, changeset: Changeset) -> Changeset {
        log(json!(["early hooks", self.0, id(&changeset)]));
        add_before_action(add_before_transaction(changeset, self.0), self.0)
    }
}
#[callbacks]
impl Change for EarlyHooks {
    fn change(&self, changeset: Changeset, _: &Context) -> Changeset {
        self.add(changeset)
    }
    fn atomic(
        &self,
        changeset: &Changeset,
        _: &Context,
    ) -> ash::Result<AtomicResult<AtomicChange>> {
        Ok(AtomicResult::Atomic(AtomicChange::changeset(self.add(changeset.clone()))))
    }
}

/// Manages relationships as the scenario says.
pub struct Manage;
#[callbacks]
impl Change for Manage {
    fn change(&self, mut changeset: Changeset, _: &Context) -> Changeset {
        for step in spec(&changeset.context, "manage").wrap_list() {
            let Some([name, value, options]) = step.as_list() else { unreachable!() };
            changeset = manage(changeset, name, value, options);
        }
        changeset
    }
}
pub fn manage(changeset: Changeset, name: &Value, value: &Value, options: &Value) -> Changeset {
    let options = options.to_keyword().expect("options are a keyword list");
    let options = ManageOpts::from_keyword(&options).expect("the options are valid");
    changeset.manage_relationship(name.as_atom().expect("an atom"), value.clone(), options)
}

// --------------------------------------------------------------------------------- validations

fn check(tag: &str, subject: SubjectRef<'_>) -> ash::Result<()> {
    let SubjectRef::Changeset(changeset) = subject else { unreachable!() };
    log(json!(["validate", tag, id(changeset)]));
    if fails(changeset, "validate") {
        let error = Keyword::new().with("field", atom!("name")).with("what", tag);
        return Err(error.with("message", "validate failed for %{what}").into());
    }
    Ok(())
}
fn log_atomic_validation(tag: &str, subject: SubjectRef<'_>) {
    let SubjectRef::Changeset(changeset) = subject else { unreachable!() };
    log(json!(["atomic validation", tag, id(changeset)]));
}

pub struct Check(pub &'static str);
#[callbacks]
impl Validation for Check {
    fn validate(&self, subject: SubjectRef<'_>, _: &Context) -> ash::Result<()> {
        check(self.0, subject)
    }
}

pub struct CheckBatch(pub &'static str);
#[callbacks]
impl Validation for CheckBatch {
    fn validate(&self, subject: SubjectRef<'_>, _: &Context) -> ash::Result<()> {
        check(self.0, subject)
    }
    fn batch_validate(&self, changesets: Vec<Changeset>, _: &Context) -> Vec<Changeset> {
        log(json!(["batch_validate", self.0, ids(&changesets)]));
        let fail = |changeset: Changeset| match fails(&changeset, "batch_validate") {
            true => changeset.add_error(error("batch_validate")),
            false => changeset,
        };
        changesets.into_iter().map(fail).collect()
    }
    fn atomic(
        &self,
        subject: SubjectRef<'_>,
        _: &Context,
    ) -> ash::Result<AtomicResult<Vec<AtomicValidation>>> {
        log_atomic_validation(self.0, subject);
        Ok(AtomicResult::Atomic(vec![]))
    }
}

/// Only has an atomic form.
pub struct CheckAtomic(pub &'static str);
impl Validation for CheckAtomic {
    fn validate(&self, _: SubjectRef<'_>, _: &Context) -> ash::Result<()> {
        unreachable!()
    }
    fn has_validate(&self) -> bool {
        false
    }
    fn is_atomic(&self) -> bool {
        true
    }
    fn atomic(
        &self,
        subject: SubjectRef<'_>,
        _: &Context,
    ) -> ash::Result<AtomicResult<Vec<AtomicValidation>>> {
        log_atomic_validation(self.0, subject);
        Ok(AtomicResult::Atomic(vec![AtomicValidation {
            fields: Some(vec!["qty".into()]),
            condition: expr!(^atomic_ref(:qty) > 40),
            error: expr!(error(InvalidAttribute, %{
                field: :qty,
                value: ^atomic_ref(:qty),
                message: "too much: %{max}",
                vars: %{max: 40}
            })),
        }]))
    }
}

// ------------------------------------------------------------------------------ manual actions

fn create(changeset: &Changeset) -> ash::Result<ManualResult> {
    Ok(ash::data_layer::create(changeset.resource, changeset)?.into())
}
fn update(changeset: &Changeset) -> ash::Result<ManualResult> {
    Ok(ash::data_layer::update(changeset.resource, changeset)?.into())
}
fn destroy(changeset: &Changeset) -> ash::Result<ManualResult> {
    ash::data_layer::destroy(changeset.resource, changeset)?;
    Ok(changeset.data_record().expect("there is a record").clone().into())
}
fn many(
    what: &str,
    tag: &str,
    changesets: Vec<Changeset>,
    write: impl Fn(&Changeset) -> ash::Result<ManualResult>,
) -> Vec<ManualBulkResult> {
    let what = format!("manual bulk {what}");
    log(json!([what, tag, ids(&changesets)]));
    let write = |changeset: &Changeset| {
        if fails(changeset, "manual") {
            return ManualBulkResult::Error(error("manual"));
        }
        match write(changeset) {
            Ok(mut result) => {
                ash::data_layer::memory::put_bulk_metadata(&mut result.record, changeset);
                ManualBulkResult::Record(result)
            }
            Err(error) => ManualBulkResult::Error(error),
        }
    };
    changesets.iter().map(write).collect()
}
fn one(
    entry: Json,
    changeset: &Changeset,
    write: impl Fn(&Changeset) -> ash::Result<ManualResult>,
) -> ash::Result<ManualResult> {
    log(entry);
    if fails(changeset, "manual") { Err(error("manual")) } else { write(changeset) }
}

macro_rules! manual {
    ($single:ident, $bulk:ident, $trait:ident, $function:ident, $many:ident, $has_many:ident, |$changeset:ident, $context:ident, $tag:ident| $entry:expr) => {
        pub struct $single(pub &'static str);
        impl $trait for $single {
            fn $function(
                &self,
                $changeset: &Changeset,
                $context: &ManualContext,
            ) -> ash::Result<ManualResult> {
                let $tag = self.0;
                one($entry, $changeset, $function)
            }
        }
        pub struct $bulk(pub &'static str);
        impl $trait for $bulk {
            fn $function(
                &self,
                changeset: &Changeset,
                context: &ManualContext,
            ) -> ash::Result<ManualResult> {
                $single(self.0).$function(changeset, context)
            }
            fn $many(
                &self,
                changesets: Vec<Changeset>,
                _: &ManualContext,
            ) -> Vec<ManualBulkResult> {
                many(stringify!($function), self.0, changesets, $function)
            }
            fn $has_many(&self) -> bool {
                true
            }
        }
    };
}
manual!(
    ManualCreate,
    ManualBulkCreate,
    Create,
    create,
    bulk_create,
    has_bulk_create,
    |changeset, _context, tag| json!(["manual create", tag, id(changeset)])
);
manual!(
    ManualUpdate,
    ManualBulkUpdate,
    Update,
    update,
    bulk_update,
    has_bulk_update,
    |changeset, _context, tag| json!(["manual update", tag, id(changeset)])
);
manual!(
    ManualDestroy,
    ManualBulkDestroy,
    Destroy,
    destroy,
    bulk_destroy,
    has_bulk_destroy,
    |changeset, _context, tag| json!(["manual destroy", tag, id(changeset)])
);

// ----------------------------------------------------------------------------- generic actions

/// Returns what the action was given.
pub struct Echo(pub &'static str);
impl ActionImpl for Echo {
    fn run(&self, input: &ActionInput, _: &Context) -> ash::Result<ActionResult> {
        log(json!(["run", self.0]));
        if self.0 == "writes" {
            let group = input.resource.relationship("group").expect("a relationship").destination();
            let input = map! { title: format!("made {}", next_id()) };
            ash::create(Changeset::for_create(group, "create", input, ()), ())?;
        }
        let value = if self.0 == "effect" { Value::Nil } else { input.get_argument("value") };
        match input.get_argument("mode").as_text() {
            Some("error") => Err(error("run")),
            Some("text_error") => Err("just a text".into()),
            Some("notify") => Ok(ActionResult {
                value,
                notifications: vec![Notification {
                    resource: Some(input.resource),
                    for_: Some(vec![&Recorder]),
                    metadata: map! { from: "run" },
                    ..Notification::default()
                }],
            }),
            _ => Ok(value.into()),
        }
    }
}

/// Adds every kind of hook to the input of a generic action.
pub struct InputHooks(pub &'static str);
impl InputHooks {
    fn fails(&self, input: &ActionInput, point: &str) -> bool {
        let points = spec(&input.context, "fail");
        let points = points.as_map().and_then(|points| points.get_str(point)).cloned();
        points.unwrap_or_default().wrap_list().contains(&self.0.into())
    }
}
impl Preparation for InputHooks {
    fn supports(&self) -> Vec<SubjectKind> {
        vec![SubjectKind::ActionInput]
    }
    fn prepare_input(&self, input: ActionInput, _: &Context) -> ActionInput {
        let tag = self.0;
        let add_error = move |input: ActionInput, point: &str| {
            log(json!([point, tag]));
            let fails = InputHooks(tag).fails(&input, point);
            if fails { input.add_error(error(point)) } else { input }
        };
        let sent = move |input: &ActionInput, point: &str| -> Vec<Notification> {
            let asked = spec(&input.context, "notify");
            let notification = Notification {
                resource: Some(input.resource),
                for_: Some(vec![&Recorder]),
                metadata: map! { from: point },
                ..Notification::default()
            };
            asked.wrap_list().contains(&point.into()).then_some(notification).into_iter().collect()
        };
        input
            .around_transaction(move |input, run| {
                log(json!(["around_transaction start", tag]));
                let result = run(input);
                log(json!(["around_transaction end", tag, result.is_ok()]));
                result
            })
            .before_transaction(move |input| Ok(add_error(input, "before_transaction")))
            .before_action(move |input| {
                let input = add_error(input, "before_action");
                let notifications = sent(&input, "before_action");
                BeforeAction::with_notifications(input, notifications)
            })
            .after_action(move |input, value| {
                log(json!(["after_action", tag]));
                if InputHooks(tag).fails(input, "after_action") {
                    return Err(error("after_action"));
                }
                Ok(AfterAction::with_notifications(value, sent(input, "after_action")))
            })
            .after_transaction(move |input, result| {
                log(json!(["after_transaction", tag, result.is_ok()]));
                if InputHooks(tag).fails(input, "after_transaction") {
                    return Err(error("after_transaction"));
                }
                result
            })
    }
}
