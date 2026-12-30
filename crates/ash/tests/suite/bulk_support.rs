//! Changes, notifiers and data layers shared by the tests of bulk actions.

use crate::support::{clear, see, seen, stored};
use ash::bulk::BulkStatus;
use ash::data_layer::{BulkCreateOptions, BulkWrite, DataLayer, DlQuery, DlResult, Feature};
use ash::notifier::{Notification, Notifier};
use ash::opts::BulkTransaction;
use ash::prelude::*;
use ash::resource::BulkStrategy;
use ash::resource::change::{AtomicChange, AtomicValidation, BatchItem, Change};
use ash::resource::manual::{ManualBulkResult, ManualResult};
use ash::resource::validation::Validation;
use ash::types::Atomic;
use ash::{Action, BulkTarget, SubjectRef};

/// Notes the title of what it is notified of, and the author if there is one.
pub struct TitleRecorder;
impl Notifier for TitleRecorder {
    fn notify(&self, notification: &Notification) {
        let title = notification.data.as_ref().map(title).unwrap_or_default();
        let has_author = notification.resource.is_some_and(|r| r.relationship("author").is_some());
        let author = has_author.then(|| notification.data.as_ref()?.related("author"));
        see(match author.flatten() {
            Some(author) => format!("notified {title} by {}", author["name"]),
            None => format!("notified {title}"),
        });
    }
}
pub fn title(record: &Record) -> String {
    record["title"].as_str().unwrap_or("?").to_owned()
}
fn fails(record: &Record) -> bool {
    title(record).contains("fail")
}

/// Adds after action and after transaction hooks. They note what happens, and do what the fields
/// say for records whose title contains "fail".
#[derive(Clone, Copy)]
pub struct Hooks {
    fail_action: bool,
    fail_transaction: bool,
    panic: bool,
    /// Turn errors into a record, which remembers the title of the original in its metadata.
    recover: bool,
    /// Change the record or the error after the transaction.
    replace: bool,
}
impl Hooks {
    pub const NOTE: Hooks = Hooks {
        fail_action: false,
        fail_transaction: false,
        panic: false,
        recover: false,
        replace: false,
    };
    pub const FAIL_ACTION: Hooks = Hooks { fail_action: true, ..Hooks::NOTE };
    pub const FAIL_ACTION_AND_RECOVER: Hooks = Hooks { recover: true, ..Hooks::FAIL_ACTION };
    pub const FAIL_TRANSACTION: Hooks = Hooks { fail_transaction: true, ..Hooks::NOTE };
    pub const PANIC: Hooks = Hooks { panic: true, ..Hooks::NOTE };
    pub const RECOVER: Hooks = Hooks { recover: true, ..Hooks::NOTE };
    pub const REPLACE: Hooks = Hooks { replace: true, ..Hooks::FAIL_ACTION };
}
impl Change for Hooks {
    fn change(&self, changeset: Changeset, _: &Context) -> Changeset {
        let hooks = *self;
        changeset
            .after_action(move |_, record| {
                if hooks.fail_action && fails(&record) {
                    see(format!("action failed {}", title(&record)));
                    return Err(AshError::invalid_attribute("title", "title cannot contain fail"));
                }
                see(format!("action {}", title(&record)));
                Ok(record)
            })
            .after_transaction(move |changeset, result| match result {
                Ok(record) => {
                    if (hooks.fail_transaction || hooks.panic) && fails(&record) {
                        see(format!("transaction failed {}", title(&record)));
                        assert!(!hooks.panic, "Hook intentionally raised exception");
                        return Err("Hook intentionally returned error".into());
                    }
                    see(format!("transaction {}", title(&record)));
                    let replaced = format!("{} replaced", title(&record));
                    Ok(if hooks.replace { record.with("title", replaced) } else { record })
                }
                Err(_) if hooks.replace => {
                    see("transaction error replaced");
                    Err("custom error from hook".into())
                }
                Err(_) if hooks.recover => {
                    see("recovered");
                    let original = changeset.data_record();
                    let was = original.map(title).unwrap_or_default();
                    let record =
                        original.cloned().unwrap_or_else(|| Record::new(changeset.resource));
                    let record = match changeset.fetch_change("author_id") {
                        Some(author) => record.with("author_id", author),
                        None => record,
                    };
                    let mut record =
                        record.with("id", ash::uuid::generate()).with("title", "recovered");
                    record.put_metadata("was", was);
                    Ok(record)
                }
                Err(error) => {
                    see(format!("transaction error {:?}", error.class()));
                    Err(error)
                }
            })
    }
    fn is_atomic(&self) -> bool {
        true
    }
    fn atomic(
        &self,
        changeset: &Changeset,
        context: &Context,
    ) -> ash::Result<Atomic<AtomicChange>> {
        Ok(Atomic::Atomic(AtomicChange::changeset(self.change(changeset.clone(), context))))
    }
}

/// Adds another hook after the ones of [`Hooks::NOTE`].
pub struct TwoHooks;
impl Change for TwoHooks {
    fn change(&self, changeset: Changeset, context: &Context) -> Changeset {
        Hooks::NOTE.change(changeset, context).after_transaction(|_, result| {
            see("second");
            result
        })
    }
    fn is_atomic(&self) -> bool {
        true
    }
    fn atomic(
        &self,
        changeset: &Changeset,
        context: &Context,
    ) -> ash::Result<Atomic<AtomicChange>> {
        Ok(Atomic::Atomic(AtomicChange::changeset(self.change(changeset.clone(), context))))
    }
}

/// Refuses records whose stored title contains "fail". The atomic form is checked by the data layer.
#[derive(Clone, Copy)]
pub struct NotFailing {
    /// Only has the atomic form.
    pub atomic_only: bool,
}
impl Validation for NotFailing {
    fn has_validate(&self) -> bool {
        !self.atomic_only
    }
    fn validate(&self, subject: SubjectRef<'_>, _: &Context) -> ash::Result<()> {
        let SubjectRef::Changeset(changeset) = subject else { unreachable!() };
        if changeset.data_record().is_some_and(fails) {
            return Err(AshError::invalid_attribute("title", "conditional validation failed"));
        }
        Ok(())
    }
    fn is_atomic(&self) -> bool {
        true
    }
    fn atomic(&self, _: SubjectRef<'_>, _: &Context) -> ash::Result<Atomic<Vec<AtomicValidation>>> {
        Ok(Atomic::Atomic(vec![AtomicValidation {
            fields: Some(vec![Atom::new("title")]),
            condition: expr!(contains(title, "fail")),
            error: expr!(error(InvalidAttribute, %{
                field: :title,
                message: "conditional validation failed"
            })),
        }]))
    }
}
/// Notes what happens, and can not be done atomically: it either says so, or adds a hook that runs
/// before the action.
#[derive(Clone, Copy)]
pub struct NeedsRecords {
    pub hook: bool,
}
impl Change for NeedsRecords {
    fn change(&self, changeset: Changeset, context: &Context) -> Changeset {
        Hooks::NOTE.change(changeset, context).before_action(|changeset| {
            see("before");
            changeset
        })
    }
    fn is_atomic(&self) -> bool {
        true
    }
    fn atomic(
        &self,
        changeset: &Changeset,
        context: &Context,
    ) -> ash::Result<Atomic<AtomicChange>> {
        if self.hook {
            let changeset = self.change(changeset.clone(), context);
            return Ok(Atomic::Atomic(AtomicChange::changeset(changeset)));
        }
        Ok(Atomic::NotAtomic("this has to go through the records".into()))
    }
}

/// Never lets anything through: with an error, or with a validation for the data layer.
#[derive(Clone, Copy)]
pub struct Impossible {
    pub validation: bool,
}
impl Change for Impossible {
    fn change(&self, changeset: Changeset, context: &Context) -> Changeset {
        Hooks::NOTE.change(changeset, context).add_error("always fails")
    }
    fn is_atomic(&self) -> bool {
        true
    }
    fn atomic(
        &self,
        changeset: &Changeset,
        context: &Context,
    ) -> ash::Result<Atomic<AtomicChange>> {
        let mut change = AtomicChange::changeset(Hooks::NOTE.change(changeset.clone(), context));
        if self.validation {
            change.validations.push(AtomicValidation {
                fields: Some(vec![Atom::new("title")]),
                condition: expr!(true),
                error: expr!(error(InvalidAttribute, %{field: :title, message: "always fails"})),
            });
        } else {
            let changeset = change.changeset.take().expect("just set");
            let error = AshError::invalid_attribute("title", "always fails");
            change.changeset = Some(Box::new(changeset.add_error(error)));
        }
        Ok(Atomic::Atomic(change))
    }
}

/// Wraps the action and its transaction, which have to run on their own for that. Fails like
/// [`Hooks::FAIL_ACTION`].
pub struct Around;
impl Change for Around {
    fn change(&self, changeset: Changeset, _: &Context) -> Changeset {
        changeset
            .after_action(|_, record| match fails(&record) {
                true => Err(AshError::invalid_attribute("title", "title cannot contain fail")),
                false => Ok(record),
            })
            .around_transaction(|changeset, run| {
                see("transaction starts");
                let result = run(changeset);
                see(format!("transaction ends {}", result.is_ok()));
                result
            })
            .around_action(|changeset, run| {
                see("action starts");
                let result = run(changeset);
                see(format!("action ends {}", result.is_ok()));
                result
            })
    }
}

/// Notes which callbacks run, for how many changesets, and in which phase they are.
pub struct Callbacks;
impl Change for Callbacks {
    fn has_change(&self) -> bool {
        false
    }
    fn has_batch_change(&self) -> bool {
        true
    }
    fn batch_change(&self, changesets: Vec<Changeset>, context: &Context) -> Vec<Changeset> {
        see(format!("batch_change {} {:?}", changesets.len(), context.actor()));
        changesets
    }
    fn is_atomic(&self) -> bool {
        true
    }
    fn atomic(
        &self,
        changeset: &Changeset,
        context: &Context,
    ) -> ash::Result<Atomic<AtomicChange>> {
        see(format!("atomic {:?}", context.actor()));
        Ok(Atomic::Atomic(AtomicChange::changeset(changeset.clone())))
    }
    fn has_before_batch(&self) -> bool {
        true
    }
    fn before_batch(
        &self,
        changesets: Vec<Changeset>,
        context: &Context,
    ) -> Vec<BatchItem<Changeset>> {
        let phase = changesets[0].phase;
        see(format!("before_batch {} {:?} {phase:?}", changesets.len(), context.actor()));
        changesets.into_iter().map(BatchItem::Ok).collect()
    }
    fn has_after_batch(&self) -> bool {
        true
    }
    fn after_batch(
        &self,
        results: Vec<(Changeset, Record)>,
        context: &Context,
    ) -> Vec<BatchItem<Record>> {
        let phase = results[0].0.phase;
        see(format!("after_batch {} {:?} {phase:?}", results.len(), context.actor()));
        results.into_iter().map(|(_, record)| BatchItem::Ok(record)).collect()
    }
}

/// Sends one notification for a whole batch.
pub struct NotifyOncePerBatch;
impl Change for NotifyOncePerBatch {
    fn has_change(&self) -> bool {
        false
    }
    fn has_batch_change(&self) -> bool {
        true
    }
    fn batch_change(&self, changesets: Vec<Changeset>, _: &Context) -> Vec<Changeset> {
        changesets
    }
    fn has_after_batch(&self) -> bool {
        true
    }
    fn after_batch(
        &self,
        results: Vec<(Changeset, Record)>,
        _: &Context,
    ) -> Vec<BatchItem<Record>> {
        let mut titles: Vec<String> = results.iter().map(|(_, record)| title(record)).collect();
        titles.sort();
        let mut notification = Notification::new(results[0].0.resource);
        notification.metadata = map! { batch: titles.join(",") };
        notification.for_ = Some(vec![&BatchRecorder]);
        let records = results.into_iter().map(|(_, record)| BatchItem::Ok(record));
        records.chain([BatchItem::Notification(notification)]).collect()
    }
}
pub struct BatchRecorder;
impl Notifier for BatchRecorder {
    fn notify(&self, notification: &Notification) {
        if let Some(batch) = notification.metadata.get_atom("batch") {
            see(format!("batch {}", batch.as_str().unwrap()));
        }
    }
}

/// Adds a text to the title of the results of a batch, whether it is written atomically or not.
pub struct AfterTitle;
impl Change for AfterTitle {
    fn has_change(&self) -> bool {
        false
    }
    fn has_batch_change(&self) -> bool {
        true
    }
    fn batch_change(&self, changesets: Vec<Changeset>, _: &Context) -> Vec<Changeset> {
        changesets
    }
    fn is_atomic(&self) -> bool {
        true
    }
    fn atomic(&self, _: &Changeset, _: &Context) -> ash::Result<Atomic<AtomicChange>> {
        Ok(Atomic::Atomic(AtomicChange::none()))
    }
    fn has_after_batch(&self) -> bool {
        true
    }
    fn after_batch(
        &self,
        results: Vec<(Changeset, Record)>,
        _: &Context,
    ) -> Vec<BatchItem<Record>> {
        let change = |(_, record): (Changeset, Record)| {
            let title = format!("{}_after", title(&record));
            BatchItem::Ok(record.with("title", title))
        };
        results.into_iter().map(change).collect()
    }
}

/// How a data layer says which changeset a record belongs to.
#[derive(Clone, Copy, PartialEq)]
pub enum Mark {
    Reference,
    /// The position in the action, like data layers did it before there were references.
    Index,
}
/// Can only create, whole batches at once. Titles that contain "fail" are refused.
pub struct CreateOnly {
    pub partial_success: bool,
    pub mark: Mark,
}
impl DataLayer for CreateOnly {
    fn name(&self) -> Atom {
        Atom::new("CreateOnly")
    }
    fn can(&self, _: Resource, feature: Feature<'_>) -> bool {
        match feature {
            Feature::Create | Feature::BulkCreate | Feature::Read => true,
            Feature::BulkCreateWithPartialSuccess => self.partial_success,
            _ => false,
        }
    }
    fn resource_to_query(&self, _: Resource, _: Option<Domain>) -> DlQuery {
        DlQuery::new(())
    }
    fn run_query(&self, _: DlQuery, _: Resource) -> DlResult<Vec<Record>> {
        Ok(vec![])
    }
    fn create(&self, _: Resource, changeset: &Changeset) -> DlResult<Record> {
        Ok(changeset.force_apply_attributes())
    }
    fn bulk_create(
        &self,
        _: Resource,
        changesets: Vec<Changeset>,
        _: &BulkCreateOptions,
    ) -> DlResult<BulkWrite> {
        see(format!("write {}", changesets.len()));
        let (mut records, mut failed) = (vec![], vec![]);
        for changeset in changesets {
            let mut record = changeset.force_apply_attributes();
            if fails(&record) && self.partial_success {
                failed.push((AshError::from("Partial failure"), changeset));
                continue;
            }
            let position = changeset.private.bulk_create.unwrap();
            let (key, position) = match self.mark {
                Mark::Reference => ("bulk_action_ref", position.reference as i64),
                Mark::Index => ("bulk_create_index", position.index as i64),
            };
            record.put_metadata(key, position);
            records.push(record);
        }
        // The order does not matter.
        records.reverse();
        Ok(BulkWrite { records: Some(records), failed })
    }
    fn default_bulk_batch_size(&self, _: Resource, action: &Action) -> Option<usize> {
        Some(if action.name == "create_small" { 4 } else { 2 })
    }
}
pub static CREATE_ONLY: CreateOnly = CreateOnly { partial_success: false, mark: Mark::Reference };
pub static INDEX_ONLY: CreateOnly = CreateOnly { partial_success: false, mark: Mark::Index };
pub static PARTIAL_SUCCESS: CreateOnly =
    CreateOnly { partial_success: true, mark: Mark::Reference };

/// How a manual implementation answers.
#[derive(Clone, Copy, PartialEq)]
pub enum Answer {
    Records,
    /// Without the notifications of the action that wrote them.
    OnlyRecords,
    Notifications,
    Ok,
}
impl Answer {
    /// The answer for a record that was written. `position` is the metadata that says which one.
    pub fn of(self, mut result: ManualResult, position: (&str, usize)) -> ManualBulkResult {
        match self {
            Answer::Ok => ManualBulkResult::Ok,
            Answer::Notifications => ManualBulkResult::Notifications(result.notifications),
            Answer::Records | Answer::OnlyRecords => {
                if self == Answer::OnlyRecords {
                    result.notifications.clear();
                }
                result.record.put_metadata(position.0, position.1 as i64);
                ManualBulkResult::Record(result)
            }
        }
    }
}

// ---------------------------------------------------------------- Checks for updates and destroys

pub const ATOMIC: &[BulkStrategy] = &[BulkStrategy::Atomic];
pub const ATOMIC_BATCHES: &[BulkStrategy] = &[BulkStrategy::AtomicBatches];
pub const STREAM: &[BulkStrategy] = &[BulkStrategy::Stream];
pub const STRATEGIES: [&[BulkStrategy]; 3] = [ATOMIC, ATOMIC_BATCHES, STREAM];

pub fn count(seen: &[String], what: &str) -> usize {
    seen.iter().filter(|seen| seen.starts_with(what)).count()
}
pub fn titles_of(result: &BulkResult) -> Vec<String> {
    result.records.as_ref().expect("records").iter().map(title).collect()
}
#[track_caller]
pub fn assert_status(result: &BulkResult, status: BulkStatus, error_count: usize) {
    assert_eq!((result.status, result.error_count), (status, error_count), "{result:?}");
}

/// A resource with a title, an optional author named fred, and one action of the same type for each
/// of the [`Hooks`]. Updates set `title2` to "new".
pub struct Subject {
    pub resource: fn() -> Resource,
    pub run: fn(BulkTarget, &str, Opts) -> BulkResult,
    /// Counts the stored records that were written.
    pub written: fn(before: usize, Vec<Record>) -> usize,
    /// The stream strategy goes through the records one by one, instead of in batches.
    pub one_by_one: bool,
}
/// What an action did.
pub struct Ran {
    pub result: BulkResult,
    pub seen: Vec<String>,
    pub written: usize,
}
impl Subject {
    pub fn seed(&self, titles: &[&str]) -> Vec<Record> {
        let resource = (self.resource)();
        clear(resource);
        let author = resource.relationship("author").map(|author| {
            clear(author.destination());
            ash::create_input(author.destination(), map! { name: "fred" }, ()).unwrap()
        });
        let create = |title: &&str| {
            let mut input = map! { title: *title };
            if let Some(author) = &author {
                input.put("author_id", author["id"].clone());
            }
            let opts = Opts::new().authorize(false);
            ash::create(Changeset::for_create(resource, "create", input, opts), ()).unwrap()
        };
        let created = titles.iter().map(create).collect();
        seen();
        created
    }
    /// Runs an action on records with these titles, in that order. Titles have to be sorted.
    pub fn on(&self, titles: &[&str], action: &str, opts: Opts) -> Ran {
        self.seed(titles);
        let query = Query::new((self.resource)()).sort("title");
        self.run_on(titles.len(), query.into(), action, opts)
    }
    /// Gives the records themselves to the action.
    pub fn on_records(&self, titles: &[&str], action: &str, opts: Opts) -> Ran {
        let records = self.seed(titles);
        self.run_on(titles.len(), records.into(), action, opts)
    }
    fn run_on(&self, before: usize, target: BulkTarget, action: &str, opts: Opts) -> Ran {
        let result = (self.run)(target, action, opts);
        Ran { result, seen: seen(), written: (self.written)(before, stored((self.resource)())) }
    }
}

fn returning() -> Opts {
    Opts::new().return_records(true).return_errors(true).stop_on_error(true).batch_size(2)
}

/// Runs an action on a query or on records, and returns the records or not.
type On = fn(&Subject, &[&str], &str, Opts) -> Ran;
fn both_ways() -> [(On, bool); 4] {
    [
        (Subject::on, true),
        (Subject::on, false),
        (Subject::on_records, true),
        (Subject::on_records, false),
    ]
}

/// Hooks, loading and notifications work with every strategy.
pub fn check_success(subject: &Subject) {
    let titles = ["a", "b", "c", "d", "e"];
    let by_fred = |record: &Record| {
        assert_eq!(record.related("author").expect("loaded")["name"], Value::from("fred"));
    };
    let transactions = [BulkTransaction::Batch, BulkTransaction::All, BulkTransaction::None];
    for (strategy, transaction) in STRATEGIES
        .iter()
        .flat_map(|strategy| transactions.map(|transaction| (*strategy, transaction)))
    {
        let opts = || {
            let opts = returning().strategy(strategy).sorted(true).load("author");
            opts.transaction(transaction)
        };
        for (on, returned) in both_ways() {
            let opts_given = opts().notify(true).return_records(returned);
            let ran = on(subject, &titles, "note", opts_given);
            assert_status(&ran.result, BulkStatus::Success, 0);
            assert_eq!((ran.result.errors.as_deref(), ran.written), (Some(&[][..]), 5));
            assert!(ran.result.notifications.is_none());
            for what in ["action", "transaction", "notified"] {
                assert_eq!(count(&ran.seen, what), 5, "{strategy:?} {what}");
            }
            let notified = ran.seen.iter().filter(|seen| seen.starts_with("notified"));
            assert_eq!(notified.filter(|seen| seen.ends_with(" by fred")).count(), 5);
            if !returned {
                assert!(ran.result.records.unwrap_or_default().is_empty());
                continue;
            }
            assert_eq!(titles_of(&ran.result), titles);
            for record in ran.result.records.unwrap() {
                by_fred(&record);
                assert!(record.get_metadata("bulk_action_ref").is_none());
            }
        }

        // Notifications contain what was loaded, also when records are not returned.
        for (on, returned) in both_ways() {
            let opts = opts().return_notifications(true).return_records(returned);
            let ran = on(subject, &titles, "note", opts.timeout(5000));
            assert_status(&ran.result, BulkStatus::Success, 0);
            let records = ran.result.records.unwrap_or_default().len();
            assert_eq!(
                (records, count(&ran.seen, "transaction")),
                (if returned { 5 } else { 0 }, 5)
            );
            assert_eq!(count(&ran.seen, "notified"), 0);
            let notifications = ran.result.notifications.unwrap();
            assert_eq!(notifications.len(), 5, "{strategy:?}");
            for notification in notifications {
                by_fred(notification.data.as_ref().unwrap());
                assert_eq!(notification.action.unwrap().name, "note");
                assert_eq!(notification.changeset.unwrap().timeout, Some(5000));
            }
        }

        let ran = subject.on(&titles, "note", Opts::new().strategy(strategy));
        assert_status(&ran.result, BulkStatus::Success, 0);
        assert_eq!(ran.written, 5);
        // A single statement always has a list of records.
        let records = if strategy == ATOMIC { Some(0) } else { None };
        assert_eq!(ran.result.records.map(|records| records.len()), records);
        assert!(ran.result.errors.is_none());
        assert_eq!((count(&ran.seen, "transaction"), count(&ran.seen, "notified")), (5, 0));
        let ran = subject.on(&[], "note", opts());
        assert_status(&ran.result, BulkStatus::Success, 0);
        assert!(ran.result.records.unwrap().is_empty() && ran.seen.is_empty());

        let ran = subject.on(&["a", "b", "c"], "two_hooks", opts());
        assert_status(&ran.result, BulkStatus::Success, 0);
        let hooks: Vec<&String> =
            ran.seen.iter().filter(|seen| !seen.starts_with("action")).collect();
        let expected =
            ["transaction a", "second", "transaction b", "second", "transaction c", "second"];
        assert_eq!(hooks, expected, "{strategy:?}");
        let ran = subject.on(&["a", "b", "c"], "after_batch", opts());
        assert_eq!(titles_of(&ran.result), ["a_after", "b_after", "c_after"], "{strategy:?}");
    }
}

/// What the hooks return is what the caller gets.
pub fn check_replacing(subject: &Subject) {
    for strategy in STRATEGIES {
        let opts = || returning().strategy(strategy).sorted(true);
        let ran = subject.on(&["a", "b", "c"], "replace", opts().load("author"));
        assert_status(&ran.result, BulkStatus::Success, 0);
        assert_eq!(titles_of(&ran.result), ["a replaced", "b replaced", "c replaced"]);
        for record in ran.result.records.unwrap() {
            assert_eq!(record.related("author").expect("loaded")["name"], Value::from("fred"));
        }
        let ran = subject.on(&["fail"], "replace", opts());
        assert_status(&ran.result, BulkStatus::Error, 1);
        let message = ran.result.errors.unwrap()[0].to_string();
        assert!(message.contains("custom error from hook"), "{message}");

        for transaction in [BulkTransaction::Batch, BulkTransaction::All] {
            let failing = ["fail 1", "fail 2", "fail 3", "fail 4", "fail 5"];
            let opts = opts().transaction(transaction);
            let ran = subject.on(&failing, "fail_action_and_recover", opts);
            assert_status(&ran.result, BulkStatus::Success, 0);
            assert_eq!(titles_of(&ran.result), ["recovered"; 5]);
            assert_eq!(count(&ran.seen, "recovered"), 5, "{strategy:?}");
        }
    }

    // The same goes for records that a validation refuses. Atomic strategies refuse all of them.
    let titles = ["a", "b", "fail 1", "fail 2", "z"];
    for transaction in [BulkTransaction::Batch, BulkTransaction::All] {
        let opts = || returning().strategy(STREAM).transaction(transaction);
        for sorted in [true, false] {
            let opts = opts().sorted(sorted).load("author");
            let ran = subject.on(&titles, "refused_and_recover", opts);
            assert_status(&ran.result, BulkStatus::Success, 0);
            assert_eq!((count(&ran.seen, "recovered"), ran.written), (2, 3), "{transaction:?}");
            let mut returned = vec![];
            for record in ran.result.records.unwrap() {
                assert_eq!(record.related("author").expect("loaded")["name"], Value::from("fred"));
                let was = record.get_metadata("was").and_then(Value::as_str);
                returned.push(was.map_or_else(|| title(&record), str::to_owned));
            }
            if !sorted {
                returned.sort();
            }
            assert_eq!(returned, titles);
        }
        let ran = subject.on(&titles[2..], "refused_and_replace", opts());
        assert_status(&ran.result, BulkStatus::Error, 1);
        let message = ran.result.errors.unwrap()[0].to_string();
        assert!(message.contains("custom error from hook"), "{message}");
        assert_eq!((count(&ran.seen, "transaction error replaced"), ran.written), (1, 0));
    }
}

/// Records are validated on their own, or by the statement for all of them.
pub fn check_validations(subject: &Subject) {
    let titles = ["a", "b", "c", "fail 1", "fail 2"];
    let destroys = subject.one_by_one;
    for (action, atomic_only) in [("not_failing", false), ("not_failing_atomically", true)] {
        for strategy in STRATEGIES {
            let ran = subject.on(&titles, action, returning().strategy(strategy));
            // An invalid changeset is found before anything of its batch is written. The data layer
            // checks atomic validations of updates while it writes, and has no transactions.
            let (written, finished) = match strategy {
                ATOMIC => (if destroys { 0 } else { 3 }, 0),
                ATOMIC_BATCHES => (if destroys { 2 } else { 3 }, 2),
                _ if destroys => (3, 3),
                _ if atomic_only => (3, 2),
                _ => (2, 2),
            };
            let status = if finished == 0 { BulkStatus::Error } else { BulkStatus::PartialSuccess };
            assert_status(&ran.result, status, 1);
            assert_eq!(ran.written, written, "{action} {strategy:?}");
            let message = ran.result.errors.unwrap()[0].to_string();
            assert!(message.contains("conditional validation failed"), "{message}");
            // An error of the data layer stops the action right away.
            let failed = usize::from(!(atomic_only && strategy == STREAM));
            assert_eq!(count(&ran.seen, "transaction error Invalid"), failed, "{strategy:?}");
            assert_eq!(count(&ran.seen, "transaction"), finished + failed, "{action} {strategy:?}");
        }
    }
}

/// What is known to fail before the records are read, fails for all of them. The hooks still run.
pub fn check_impossible(subject: &Subject) {
    for action in ["impossible", "impossible_validation"] {
        for strategy in STRATEGIES {
            let opts = || returning().strategy(strategy);
            let ran = subject.on(&["a", "b", "c"], action, opts());
            assert_status(&ran.result, BulkStatus::Error, 1);
            assert!(ran.result.errors.unwrap()[0].to_string().contains("always fails"));
            assert_eq!(
                (ran.written, count(&ran.seen, "transaction error")),
                (0, 1),
                "{strategy:?}"
            );
            let ran = subject.on(&["a", "b", "c"], action, opts().stop_on_error(false));
            let errors = match strategy {
                STREAM => 3,
                // Every batch of an update fails.
                ATOMIC_BATCHES if !subject.one_by_one => 2,
                _ => 1,
            };
            assert_status(&ran.result, BulkStatus::Error, errors);
        }
    }
}

/// Actions that can not be done atomically go through the records, when that is allowed.
pub fn check_fallback(subject: &Subject) {
    let titles = ["a", "b", "c"];
    for action in ["not_atomic", "hook_before"] {
        for allowed in [&[BulkStrategy::Atomic, BulkStrategy::Stream], STREAM] {
            let ran = subject.on(&titles, action, returning().strategy(allowed));
            assert_status(&ran.result, BulkStatus::Success, 0);
            assert_eq!((titles_of(&ran.result).len(), ran.written), (3, 3));
            assert_eq!((count(&ran.seen, "before"), count(&ran.seen, "transaction")), (3, 3));
        }
        for refused in [ATOMIC, ATOMIC_BATCHES] {
            let ran = subject.on(&titles, action, returning().strategy(refused));
            assert_status(&ran.result, BulkStatus::Error, 1);
            assert_eq!((ran.written, ran.seen.len()), (0, 0), "{:?}", ran.seen);
        }
    }
}

/// Without transactions, failures only affect one record, and end the action when they should.
pub fn check_failures(subject: &Subject) {
    let titles = ["a", "b", "c", "fail", "z"];
    for strategy in STRATEGIES {
        let opts = || returning().strategy(strategy);
        for action in ["fail_transaction", "panic"] {
            let ran = subject.on(&titles, action, opts());
            assert_status(&ran.result, BulkStatus::PartialSuccess, 1);
            assert_eq!(ran.result.errors.unwrap().len(), 1);
            // Only the error is returned.
            assert!(ran.result.records.unwrap().is_empty(), "{strategy:?}");
            assert_eq!(count(&ran.seen, "transaction"), 4, "{strategy:?} {:?}", ran.seen);
            assert_eq!(count(&ran.seen, "transaction failed"), 1);
            assert_eq!(ran.written, if strategy == ATOMIC { 5 } else { 4 });

            let ran = subject.on(&titles, action, opts().stop_on_error(false));
            assert_status(&ran.result, BulkStatus::PartialSuccess, 1);
            assert_eq!(titles_of(&ran.result).len(), 4, "{strategy:?}");
            assert_eq!((count(&ran.seen, "transaction"), ran.written), (5, 5));
            let ran =
                subject.on(&["fail 1", "fail 2", "fail 3"], action, opts().stop_on_error(false));
            assert_status(&ran.result, BulkStatus::Error, 3);
            // The records were written before the hooks ran.
            assert_eq!((ran.result.records.unwrap().len(), ran.written), (0, 3));
        }

        let ran = subject.on(&titles, "fail_action", opts().notify(true).load("author"));
        assert_status(&ran.result, BulkStatus::PartialSuccess, 1);
        assert_eq!(count(&ran.seen, "transaction error Invalid"), 1);
        // A statement for everything has nothing that was finished before the failure.
        let notified = match strategy {
            ATOMIC => 0,
            STREAM if subject.one_by_one => 3,
            _ => 2,
        };
        assert_eq!(count(&ran.seen, "notified"), notified, "{strategy:?}");
        let with_author = ran.seen.iter().filter(|seen| seen.ends_with(" by fred"));
        assert_eq!(with_author.count(), notified);
        let opts_returning = opts().return_notifications(true).load("author");
        let ran = subject.on(&titles, "fail_action", opts_returning);
        assert_status(&ran.result, BulkStatus::PartialSuccess, 1);
        let notifications = ran.result.notifications.unwrap();
        assert_eq!(notifications.len(), notified, "{strategy:?}");
        for notification in notifications {
            let data = notification.data.unwrap();
            assert_eq!(data.related("author").expect("loaded")["name"], Value::from("fred"));
        }
        let ran = subject.on(&titles, "fail_action", opts().stop_on_error(false).notify(true));
        assert_status(&ran.result, BulkStatus::PartialSuccess, 1);
        assert_eq!(count(&ran.seen, "notified"), 4);

        for transaction in [BulkTransaction::Batch, BulkTransaction::All] {
            let opts = opts().transaction(transaction);
            let ran = subject.on(&titles, "fail_action_and_recover", opts);
            assert_status(&ran.result, BulkStatus::Success, 0);
            let mut recovered = titles_of(&ran.result);
            recovered.sort();
            assert_eq!(recovered, ["a", "b", "c", "recovered", "z"], "{strategy:?}");
        }
    }
}

/// Hooks around the action are run for each record, together with the batch callbacks.
pub fn check_around(subject: &Subject) {
    let ran =
        subject.on(&["a", "b"], "around", returning().strategy(STREAM).notify(true).actor("me"));
    assert_status(&ran.result, BulkStatus::Success, 0);
    assert_eq!((titles_of(&ran.result).len(), ran.written), (2, 2));
    for record in ran.result.records.unwrap() {
        assert!(record.get_metadata("bulk_action_ref").is_none());
    }
    let mut each = vec!["transaction starts", "action starts", "before_batch 1", "after_batch 1"];
    each.extend(["action ends true", "transaction ends true"]);
    let own: Vec<&String> = ran
        .seen
        .iter()
        .filter(|seen| !seen.starts_with("notified") && !seen.starts_with("batch_change"))
        .collect();
    assert_eq!(own.len(), 12, "{:?}", ran.seen);
    for (seen, expected) in own.iter().zip(each.iter().chain(&each)) {
        assert!(seen.starts_with(expected), "{:?}", ran.seen);
    }
    assert_eq!(count(&ran.seen, "notified"), 2);

    // An action that stops only remembers the successes of records without such hooks.
    let ran = subject.on(&["a", "fail", "z"], "around", returning().strategy(STREAM));
    assert_eq!((ran.result.status, ran.result.error_count), (BulkStatus::Error, 1));
    let ran = subject.on(
        &["a", "fail", "z"],
        "around",
        returning().strategy(STREAM).stop_on_error(false),
    );
    assert_eq!((titles_of(&ran.result).len(), ran.result.error_count), (2, 1));
}

/// Manual actions answer in different ways, and the caller only gets what it asks for. `run` gives an
/// action three records with these titles.
pub fn check_answers(titles: [&str; 3], run: impl Fn(&str, Opts) -> BulkResult) {
    // How many notifications there are: some of a nested action, and one of the manual action.
    let answers = [
        ("one_by_one", 6, true),
        ("batches", 6, true),
        ("only_records", 3, true),
        ("only_notifications", 3, false),
        ("nothing", 0, false),
    ];
    for (action, notified, has_records) in answers {
        for asked in 0..8 {
            let [records, notifications, errors] = [1, 2, 4].map(|bit| asked & bit != 0);
            let opts = Opts::new().return_records(records).return_notifications(notifications);
            let result = run(action, opts.return_errors(errors));
            if records && !has_records {
                assert_eq!(result.status, BulkStatus::Error, "{action}");
                if let Some(errors) = result.errors {
                    let text = errors[0].to_string();
                    let expected = "without a record when `return_records?` is true";
                    assert!(text.contains(expected), "{text}");
                }
                continue;
            }
            assert_status(&result, BulkStatus::Success, 0);
            assert_eq!(result.errors, errors.then(Vec::new));
            assert_eq!(result.notifications.map(|n| n.len()), notifications.then_some(notified));
            let returned =
                result.records.map(|records| records.iter().map(title).collect::<Vec<_>>());
            assert_eq!(returned, records.then(|| titles.map(String::from).to_vec()), "{action}");
        }
    }
}
/// Manual actions replace the data layer, one record at a time or whole batches. The actions of the
/// subject are named after how the implementation answers.
pub fn check_manual(subject: &Subject) {
    let titles = ["a", "b", "c"];
    let run = |titles: &[&str], action: &str, opts: Opts| {
        subject.on(titles, action, opts.strategy(STREAM).sorted(true))
    };
    let errors = || Opts::new().return_errors(true);
    for transaction in [BulkTransaction::Batch, BulkTransaction::All] {
        check_answers(titles, |action, opts| {
            let ran = run(&titles, action, opts.transaction(transaction));
            assert_eq!(count(&ran.seen, "manual"), usize::from(action != "one_by_one"));
            assert_eq!(ran.written, 3, "{action}");
            ran.result
        });
    }
    for action in ["one_by_one", "batches"] {
        // The status only knows about successes when the records are returned.
        for (returned, status) in [(false, BulkStatus::Error), (true, BulkStatus::PartialSuccess)] {
            let opts = errors().stop_on_error(false).batch_size(1).return_records(returned);
            let ran = run(&["a", "b", "fail"], action, opts);
            assert_status(&ran.result, status, 1);
            assert_eq!(ran.written, 2);
        }
        let ran = run(&["a", "b", "fail"], action, errors().stop_on_error(false).batch_size(1));
        assert!(ran.result.errors.unwrap()[0].to_string().contains("intentional manual error"));
    }
    for transaction in [BulkTransaction::Batch, BulkTransaction::All] {
        let opts = errors().return_records(true).transaction(transaction);
        let ran = run(&["a", "b", "fail 1", "fail 2"], "with_hooks", opts);
        assert_status(&ran.result, BulkStatus::Success, 0);
        assert_eq!(
            (titles_of(&ran.result), ran.written),
            (["a", "b", "recovered", "recovered"].map(String::from).into(), 2,)
        );
        assert_eq!((count(&ran.seen, "transaction"), count(&ran.seen, "recovered")), (2, 2));
    }
}

/// Data layers with transactions roll back what failed.
pub fn check_transactions(subject: &Subject) {
    let titles = ["a", "b", "c", "fail", "z"];
    let opts = || returning().notify(true);
    for strategy in [ATOMIC_BATCHES, STREAM] {
        let run = |action: &str, transaction: BulkTransaction| {
            subject.on(&titles, action, opts().strategy(strategy).transaction(transaction))
        };
        let ran = run("fail_action", BulkTransaction::Batch);
        assert_status(&ran.result, BulkStatus::PartialSuccess, 1);
        let committed = if strategy == STREAM && subject.one_by_one { 3 } else { 2 };
        assert_eq!((ran.written, count(&ran.seen, "notified")), (committed, committed));
        assert_eq!(count(&ran.seen, "transaction error"), 1);
        assert_eq!(count(&ran.seen, "transaction"), committed + 1, "{strategy:?}");

        // The hooks after the transaction can not undo it.
        let ran = run("fail_transaction", BulkTransaction::Batch);
        assert_status(&ran.result, BulkStatus::PartialSuccess, 1);
        assert_eq!(ran.written, 4, "{strategy:?}");

        for action in ["fail_action", "fail_transaction"] {
            let ran = run(action, BulkTransaction::All);
            assert_status(&ran.result, BulkStatus::Error, 1);
            assert_eq!(ran.result.errors.unwrap().len(), 1);
            assert_eq!((ran.written, count(&ran.seen, "notified")), (0, 0), "{strategy:?}");
            // Each batch is an action of its own when it is atomic.
            let hooks = usize::from(strategy == ATOMIC_BATCHES && action == "fail_action");
            assert_eq!(count(&ran.seen, "transaction error"), hooks, "{strategy:?} {action}");
            // They ran for what was written before the failure.
            let hooks = if action == "fail_action" { committed + hooks } else { 4 };
            assert_eq!(count(&ran.seen, "transaction"), hooks, "{strategy:?} {action}");
        }
        let ran = run("fail_action", BulkTransaction::None);
        assert_status(&ran.result, BulkStatus::PartialSuccess, 1);
        // An atomic batch is always all or nothing.
        let written = if strategy == ATOMIC_BATCHES { 2 } else { 4 };
        assert_eq!(ran.written, written, "{strategy:?}");
    }
    for transaction in [BulkTransaction::Batch, BulkTransaction::All] {
        let ran =
            subject.on(&titles, "fail_action", opts().strategy(ATOMIC).transaction(transaction));
        assert_status(&ran.result, BulkStatus::Error, 1);
        assert_eq!((ran.written, count(&ran.seen, "notified")), (0, 0));
        assert_eq!(count(&ran.seen, "transaction error"), 1);
    }
}
