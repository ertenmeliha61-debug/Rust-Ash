//! What `docs/jobs.md` promises.

use ash::UtcDateTime;
use ash::describe::Place;
use ash::later::Later;
use ash::prelude::*;
use ash::resource::Extension;
use ash_jobs::{Cron, Jobs, State, Worker, run_later};
use jiff::Timestamp;
use jiff::tz::TimeZone;
use std::sync::{Mutex, MutexGuard};
use std::time::{Duration, Instant};

/// All tests share the queue of the process.
fn alone() -> MutexGuard<'static, ()> {
    static TEST: Mutex<()> = Mutex::new(());
    TEST.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}
fn time(text: &str) -> UtcDateTime {
    let time: Timestamp = text.parse().unwrap();
    UtcDateTime::from_unix(time.as_second(), 0).unwrap()
}

// --------------------------------------------------------------------------------------------- Cron

#[test]
fn cron_finds_the_next_times() {
    #[rustfmt::skip]
    let table: &[(&str, &str, &str, &[&str])] = &[
        ("*/10 * * * *", "UTC", "2026-01-01T00:05:30Z", &["2026-01-01T00:10:00Z", "2026-01-01T00:20:00Z"]),
        ("0 3 1 * *", "Asia/Seoul", "2026-01-15T00:00:00Z", &["2026-01-31T18:00:00Z", "2026-02-28T18:00:00Z"]),
        ("30 9 * * mon-fri", "UTC", "2026-01-02T10:00:00Z", &["2026-01-05T09:30:00Z", "2026-01-06T09:30:00Z"]),
        ("0 0 * * 7", "UTC", "2026-01-01T00:00:00Z", &["2026-01-04T00:00:00Z"]),
        ("0 0 L * *", "UTC", "2028-02-01T00:00:00Z", &["2028-02-29T00:00:00Z", "2028-03-31T00:00:00Z"]),
        ("0 0 29 2 *", "UTC", "2026-01-01T00:00:00Z", &["2028-02-29T00:00:00Z", "2032-02-29T00:00:00Z"]),
        ("0 0 13 * fri", "UTC", "2026-01-01T00:00:00Z", &["2026-01-02T00:00:00Z", "2026-01-09T00:00:00Z", "2026-01-13T00:00:00Z"]),
        ("0 8-18/5,23 * JAN,mar *", "UTC", "2026-01-31T12:00:00Z", &["2026-01-31T13:00:00Z", "2026-01-31T18:00:00Z", "2026-01-31T23:00:00Z", "2026-03-01T08:00:00Z"]),
        ("*/20 59 23 * * *", "UTC", "2026-01-01T23:59:20Z", &["2026-01-01T23:59:40Z", "2026-01-02T23:59:00Z"]),
        ("@daily", "UTC", "2026-01-01T00:00:00Z", &["2026-01-02T00:00:00Z"]),
        // On 29 March 2026, 02:00 becomes 03:00 in Berlin. What is missing runs at the first moment after it.
        ("30 2 * * *", "Europe/Berlin", "2026-03-28T02:00:00Z", &["2026-03-29T01:00:00Z", "2026-03-30T00:30:00Z"]),
        ("0 2,3 * * *", "Europe/Berlin", "2026-03-28T12:00:00Z", &["2026-03-29T01:00:00Z", "2026-03-30T00:00:00Z"]),
        ("30 * * * *", "Europe/Berlin", "2026-03-29T00:00:00Z", &["2026-03-29T00:30:00Z", "2026-03-29T01:30:00Z"]),
        // On 25 October 2026, 03:00 becomes 02:00. A time only runs once, but every hour still means every hour.
        ("30 2 * * *", "Europe/Berlin", "2026-10-24T12:00:00Z", &["2026-10-25T00:30:00Z", "2026-10-26T01:30:00Z"]),
        ("30 2 * * *", "Europe/Berlin", "2026-10-25T01:10:00Z", &["2026-10-26T01:30:00Z"]),
        ("30 * * * *", "Europe/Berlin", "2026-10-25T00:00:00Z", &["2026-10-25T00:30:00Z", "2026-10-25T01:30:00Z", "2026-10-25T02:30:00Z"]),
    ];
    for (cron, timezone, after, expected) in table {
        let (parsed, timezone) = (Cron::parse(cron).unwrap(), TimeZone::get(timezone).unwrap());
        let mut last = time(after);
        for expected in *expected {
            last = parsed.next(last, &timezone).unwrap();
            assert_eq!(last, time(expected), "{cron} after {after}");
        }
    }
    let mistakes =
        ["", "* * * *", "60 * * * *", "* * * * mo", "5-1 * * * *", "*/0 * * * *", "0 0 31 2 *"];
    for cron in mistakes {
        assert!(Cron::parse(cron).is_err(), "{cron}");
    }
}

#[test]
fn cron_in_words() {
    #[rustfmt::skip]
    let table = [
        ("*/5 * * * *", ["5분마다", "5分ごと", "Every 5 minutes", "每 5 分鐘", "每 5 分钟"]),
        ("0 * * * *", ["매시 정각", "毎時0分", "Every hour, on the hour", "每小時整點", "每小时整点"]),
        ("0 */2 * * *", ["2시간마다", "2時間ごと", "Every 2 hours", "每 2 小時", "每 2 小时"]),
        ("0 9,18 * * *", ["매일 09:00, 18:00", "毎日 09:00、18:00", "Every day at 09:00 and 18:00", "每天 09:00、18:00", "每天 09:00、18:00"]),
        ("30 8 * * 1-5", ["평일 08:30", "平日 08:30", "On weekdays at 08:30", "平日 08:30", "工作日 08:30"]),
        ("0 9 * * sun,mon", ["매주 월·일요일 09:00", "毎週月・日曜日 09:00", "Every Monday and Sunday at 09:00", "每週一、週日 09:00", "每周一、周日 09:00"]),
        ("0 3 1,15 * *", ["매월 1일·15일 03:00", "毎月1日・15日 03:00", "On the 1st and 15th of each month at 03:00", "每月 1 日、15 日 03:00", "每月 1 日、15 日 03:00"]),
        ("0 23 L * *", ["매월 말일 23:00", "毎月末日 23:00", "On the last day of each month at 23:00", "每月最後一天 23:00", "每月最后一天 23:00"]),
        ("0 0 1 1 *", ["매년 1월 1일 00:00", "毎年1月1日 00:00", "Every year on January 1 at 00:00", "每年 1 月 1 日 00:00", "每年 1 月 1 日 00:00"]),
        ("*/7 9-17 * * 2", ["*/7 9-17 * * 2"; 5]),
    ];
    for (cron, expected) in table {
        let said = Cron::parse(cron).unwrap().describe();
        assert_eq!(
            ["ko", "ja", "en", "zh-TW", "zh-CN"].map(|language| said.text(language)),
            expected
        );
    }
}

// ---------------------------------------------------------------------------------------- In memory

resource! {
    pub User, domain: Shop, data_layer: Ets;
    attributes { uuid_primary_key :id  attribute :name, :string, public?: true }
    actions { defaults [:read, :destroy, create: :*] }
}
resource! {
    pub Order, domain: Shop, data_layer: Ets, extensions: [Jobs], authorizers: [PolicyAuthorizer];
    ets { transaction_group :shop }
    jobs {
        schedule :close_month, cron: "0 3 1 * *", timezone: "Asia/Seoul", input: [note: "monthly"]
        trigger :remind, where: expr(status == "open" and not reminded), cron: "*/10 * * * *", max_attempts: 2
    }
    attributes {
        uuid_primary_key :id
        attribute :status, :string, public?: true, default: "open"
        attribute :reminded, :boolean, public?: true, default: false
        attribute :receipt, :string, public?: true
        attribute :total, :decimal, public?: true
        attribute :due, :date, public?: true
        attribute :tags, {:array, :atom}, public?: true
    }
    actions {
        defaults [:read, create: :*]
        create :buy {
            accept [:status]
            change run_later(:send_receipt).input_with(|_, order| map! { to: order.value("status") })
        }
        update :send_receipt {
            argument :to, :string, allow_nil?: false
            require_atomic? false
            change |changeset, context| {
                let to = changeset.get_argument("to");
                let who = context.actor().field("name");
                let shared = context.source_context.get_atom("shared").cloned().unwrap_or_default();
                assert!(!shared.field("job_id").is_nil(), "an action knows its job");
                changeset.change_attribute("receipt", format!("{to} by {who}"))
            }
        }
        update :fill { accept [:total, :due, :tags] }
        update :remind { change set_attribute(:reminded, true)  change set_attribute(:receipt, "reminded") }
        action :close_month { argument :note, :string  run |input, _| closed(input) }
        action :fail { run |_, _| failed() }
        action :panic { run |_, _| panicked() }
        update :refuse { change |changeset, _| changeset.add_error(wrong_password()) }
    }
    policies {
        policy action(:send_receipt) { authorize_if actor_present() }
        policy always() { authorize_if always() }
    }
}
domain! { pub Shop; resources { resource User  resource Order } }

static CLOSED: Mutex<Vec<String>> = Mutex::new(vec![]);
fn closed(input: &ActionInput) -> Result<()> {
    CLOSED.lock().unwrap().push(input.get_argument("note").to_string());
    Ok(())
}
fn failed() -> Result<()> {
    Err(AshError::unknown("no paper"))
}
fn wrong_password() -> AshError {
    AshError::invalid_argument("password", "is wrong").value("hunter2")
}
fn panicked() -> Result<()> {
    panic!("out of ink")
}
/// A worker for a time when none of the schedules and triggers is due.
fn worker() -> Worker {
    let worker = Worker::new([Shop::domain()]).in_memory();
    let worker = worker.first_pause(Duration::ZERO).make_up_for(Duration::ZERO);
    worker.run_waiting().unwrap();
    worker
}

#[test]
fn actions_run_later_as_the_same_actor() {
    let _alone = alone();
    let worker = worker();
    let ada = ash::create_input(User, map! { name: "Ada" }, ()).unwrap();
    let buy = || opts! { action: "buy", actor: &ada };

    // Nothing happens when the transaction does not succeed.
    let failed: Result<()> = ash::transact(&[Order::resource()], || {
        ash::create_input(Order, (), buy())?;
        Err(AshError::unknown("changed my mind"))
    });
    assert!(failed.is_err());
    assert_eq!(worker.run_waiting().unwrap(), 0);

    let order = ash::create_input(Order, (), buy()).unwrap();
    assert!(ash::reload(&order, ()).unwrap()["receipt"].is_nil());
    assert_eq!(worker.run_waiting().unwrap(), 1);
    assert_eq!(ash::reload(&order, ()).unwrap()["receipt"], "open by Ada".into());

    // It does not run as somebody who is gone, and not without anybody either.
    let order = ash::create_input(Order, (), buy()).unwrap();
    ash::destroy(&ada, ()).unwrap();
    assert_eq!(worker.run_waiting().unwrap(), 1);
    assert!(ash::reload(&order, ()).unwrap()["receipt"].is_nil());
    assert!(ash_jobs::dead().unwrap()[0].error.as_ref().unwrap().contains("actor"));
}

#[test]
fn input_survives_as_json() {
    let _alone = alone();
    let worker = worker();
    let order = ash::create_input(Order, (), ()).unwrap();
    let total = ash::create_input(Order, map! { total: "12.50" }, ()).unwrap()["total"].clone();
    let input =
        map! { total: total.clone(), due: "2026-02-03", tags: [atom!("gift"), atom!("express")] };
    Later::new(Order, "fill").record(&order).input(input).add().unwrap();
    assert_eq!(worker.run_waiting().unwrap(), 1);
    let order = ash::reload(&order, ()).unwrap();
    assert_eq!(order["total"], total);
    assert_eq!(order["due"].to_string(), "2026-02-03");
    assert_eq!(order["tags"], Value::list([atom!("gift"), atom!("express")]));

    let wrong = |later: Later| later.add().unwrap_err().to_string();
    let fill = || Later::new(Order, "fill");
    assert!(wrong(fill().record(&order).input(map! { nope: 1 })).contains("no input `nope`"));
    assert!(wrong(fill()).contains("which record"));
    assert!(wrong(Later::new(Order, "nope")).contains("no action `nope`"));
}

#[test]
fn failures_are_tried_again_until_they_are_given_up() {
    let _alone = alone();
    let worker = worker();
    let id = Later::new(Order, "fail").max_attempts(3).add().unwrap();
    assert_eq!(worker.run_waiting().unwrap(), 3);
    let dead = ash_jobs::dead().unwrap().into_iter().find(|job| job.id == id).unwrap();
    assert_eq!((dead.state, dead.attempts), (State::Dead, 3));
    assert!(dead.error.unwrap().contains("no paper"));

    ash_jobs::retry(&id).unwrap();
    assert!(ash_jobs::retry(&id).is_err());
    assert_eq!(worker.run_waiting().unwrap(), 3);

    let id = Later::new(Order, "panic").max_attempts(1).add().unwrap();
    assert_eq!(worker.run_waiting().unwrap(), 1);
    let dead = ash_jobs::dead().unwrap().into_iter().find(|job| job.id == id).unwrap();
    assert_eq!(dead.error.unwrap(), "panicked: out of ink");

    // Errors do not tell the values of the input.
    let order = ash::create_input(Order, (), ()).unwrap();
    let id = Later::new(Order, "refuse").record(&order).max_attempts(1).add().unwrap();
    assert_eq!(worker.run_waiting().unwrap(), 1);
    let dead = ash_jobs::dead().unwrap().into_iter().find(|job| job.id == id).unwrap();
    let error = dead.error.unwrap();
    assert!(error.contains("is wrong") && !error.contains("hunter2"), "{error}");

    let hour = Duration::from_secs(3600);
    let id = Later::new(Order, "fail").after(hour).add().unwrap();
    assert_eq!(worker.run_waiting().unwrap(), 0);
    ash_jobs::cancel(&id).unwrap();
    assert!(ash_jobs::cancel(&id).is_err());
}

#[test]
fn unique_jobs_are_added_once() {
    let _alone = alone();
    let worker = worker();
    let add = || Later::new(Order, "close_month").input(map! { note: "u" }).unique("one").add();
    let first = add().unwrap();
    assert_eq!(add().unwrap(), first);
    assert_eq!(worker.run_waiting().unwrap(), 1);
    assert_ne!(add().unwrap(), first);
    assert_eq!(worker.run_waiting().unwrap(), 1);
}

#[test]
fn triggers_run_for_the_records_that_need_it() {
    let _alone = alone();
    let worker = worker();
    let create = |status: &str| ash::create_input(Order, map! { status: status }, ()).unwrap();
    let (open, changed, paid) = (create("open"), create("open"), create("paid"));

    let at = time("2026-05-05T10:10:30Z");
    let soon = || Worker::new([Shop::domain()]).in_memory();
    soon().add_due(at).unwrap();
    // Another process, or the same one after a restart.
    soon().add_due(at).unwrap();
    // Finds the records, and adds a job for each.
    let store = soon().make_up_for(Duration::ZERO);
    assert!(store.run_waiting().unwrap() >= 3);
    let receipt = |order: &Record| ash::reload(order, ()).unwrap()["receipt"].clone();
    assert_eq!(receipt(&open), "reminded".into());
    assert_eq!(receipt(&changed), "reminded".into());
    assert!(receipt(&paid).is_nil());

    // Nobody needs it any more, so only the search for records runs.
    soon().add_due(time("2026-05-05T10:20:30Z")).unwrap();
    assert_eq!(worker.run_waiting().unwrap(), 1);
}

#[test]
fn schedules_run_once_for_each_time() {
    let _alone = alone();
    let worker = worker();
    CLOSED.lock().unwrap().clear();
    let (one, other) =
        (Worker::new([Shop::domain()]).in_memory(), Worker::new([Shop::domain()]).in_memory());
    let runs = |now: &str| {
        one.add_due(time(now)).unwrap();
        other.add_due(time(now)).unwrap();
        worker.run_waiting().unwrap();
        std::mem::take(&mut *CLOSED.lock().unwrap()).len()
    };
    // 03:00 on the first day of the month in Seoul
    assert_eq!(runs("2026-06-30T17:59:59Z"), 0);
    assert_eq!(runs("2026-06-30T18:00:00Z"), 1);
    assert_eq!(runs("2026-06-30T18:00:01Z"), 0);
    // Nobody was there at the time. Half an hour later it is made up for, but not two hours later.
    assert_eq!(runs("2026-07-31T18:30:00Z"), 1);
    assert_eq!(runs("2026-08-31T20:00:00Z"), 0);
}

#[test]
fn started_workers_run_new_jobs_at_once_and_finish_them() {
    let _alone = alone();
    drop(worker());
    let running = Worker::new([Shop::domain()]).in_memory().poll_every(Duration::from_secs(60));
    let running = running.make_up_for(Duration::ZERO).concurrency(2).start().unwrap();
    std::thread::sleep(Duration::from_millis(50));
    CLOSED.lock().unwrap().clear();
    Later::new(Order, "close_month").input(map! { note: "now" }).add().unwrap();
    let begin = Instant::now();
    while CLOSED.lock().unwrap().is_empty() && begin.elapsed() < Duration::from_secs(10) {
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(*CLOSED.lock().unwrap(), ["now"]);
    let runs = ash::describe::runs().unwrap().unwrap();
    let schedule = runs.iter().find(|run| run.trigger == Some(atom!("close_month"))).unwrap();
    assert!(schedule.next.is_some());
    assert!(running.stop());
}

resource! {
    pub Invoice, domain: Office, data_layer: Ets, extensions: [Jobs];
    jobs { trigger :send, where: expr(not sent), cron: "0 0 1 1 *" }
    multitenancy { strategy :attribute  attribute :company }
    attributes {
        uuid_primary_key :id
        attribute :company, :string
        attribute :sent, :boolean, default: false
    }
    actions { defaults [:read, create: :*]  update :send { change set_attribute(:sent, true) } }
}
domain! { pub Office; resources { resource Invoice } }

#[test]
fn triggers_run_for_each_tenant() {
    let _alone = alone();
    let worker = || Worker::new([Office::domain()]).in_memory().make_up_for(Duration::ZERO);
    assert!(worker().run_waiting().unwrap_err().to_string().contains("Worker::tenants"));

    let worker = || worker().tenants(|| Ok(vec!["one".into(), "two".into()]));
    let create = |tenant: &str| ash::create_input(Invoice, (), opts! { tenant: tenant }).unwrap();
    let invoices = [create("one"), create("two"), create("three")];
    worker().make_up_for(Duration::from_secs(60)).add_due(time("2027-01-01T00:00:10Z")).unwrap();
    assert_eq!(worker().run_waiting().unwrap(), 4);
    let sent = invoices.map(|invoice| ash::reload(&invoice, ()).unwrap()["sent"].is_truthy());
    assert_eq!(sent, [true, true, false]);
}

// --------------------------------------------------------------------------------------- Definitions

#[test]
fn jobs_are_described_in_all_languages() {
    let order = Order::resource();
    let describe = |action: &str| Jobs.describe_action(order, order.action(action).unwrap());

    let feature = &describe("buy").features[0];
    assert_eq!(feature.place, Place::After);
    assert_eq!(feature.title.text("en"), "Run “send_receipt” in the background");
    assert_eq!(feature.links[0].action, Some(atom!("send_receipt")));

    let trigger = &describe("close_month").triggers[0];
    assert_eq!(trigger.title.text("ko"), "매월 1일 03:00");
    assert_eq!(trigger.timezone.as_deref(), Some("Asia/Seoul"));
    let trigger = &describe("remind").triggers[0];
    assert!(trigger.condition.as_ref().unwrap().contains("reminded"));
    assert!(trigger.notes.last().unwrap().text("zh-TW").contains("2 次"));
}

#[test]
fn mistakes_are_found_when_definitions_are_checked() {
    macro_rules! mistake {
        ($name:ident, $expected:expr, $($jobs:tt)*) => {{
            resource! {
                pub $name, domain: Wrong, data_layer: Ets, extensions: [Jobs];
                $($jobs)*
                attributes { uuid_primary_key :id }
            }
            let error = $name::resource().verify().unwrap_err().to_string();
            assert!(error.contains($expected), "{error}");
        }};
    }
    mistake!(NoAction, "no such action", jobs { schedule :nope, cron: "@daily" } actions { defaults [:read] });
    mistake!(WrongCron, "from 0 to 59", jobs { schedule :go, cron: "99 * * * *" }
        actions { action :go { run |_, _| Ok(()) } });
    mistake!(WrongTimezone, "no timezone", jobs { schedule :go, cron: "@daily", timezone: "Asia/Soul" }
        actions { action :go { run |_, _| Ok(()) } });
    mistake!(NoInput, "needs the input `to`", jobs { schedule :go, cron: "@daily" }
        actions { action :go { argument :to, :string, allow_nil?: false  run |_, _| Ok(()) } });
    mistake!(NoRecord, "use a `trigger`", jobs { schedule :change, cron: "@daily" }
        actions { defaults [:read]  update :change {} });
    mistake!(Twice, "is there twice", jobs { schedule :go, cron: "@daily"  schedule :go, cron: "@hourly" }
        actions { action :go { run |_, _| Ok(()) } });
    mistake!(NoTarget, "has no action `nope`", actions { create :make { change run_later(:nope) } });
}
domain! { pub Wrong; resources {} }

// ------------------------------------------------------------------------------------- In PostgreSQL

#[cfg(feature = "postgres")]
mod database {
    use super::*;
    use ash::resource::BulkStrategy;
    use ash_jobs::{Job, JobQueue};
    use ash_postgres::migrations::Codegen;
    use ash_postgres::{CreateTable, Postgres, Repo};

    resource! {
        pub Parcel, domain: Post, data_layer: Postgres, extensions: [Jobs];
        postgres { table "jobs_test_parcels" }
        jobs {
            trigger :deliver, where: expr(delivered == 0), cron: "0 0 1 1 *"
            schedule :sweep, cron: "0 0 1 1 *"
        }
        attributes { uuid_primary_key :id  attribute :delivered, :integer, public?: true, default: 0 }
        actions {
            defaults [:read]
            create :pack { change run_later(:deliver) }
            update :deliver { change atomic_update(:delivered, expr(delivered + 1)) }
            update :touch { require_atomic? true  change run_later(:deliver, wait: 0, unique: true) }
            action :sweep { run |_, _| Ok(()) }
        }
    }
    domain! { pub Post; resources { resource Parcel } }

    #[test]
    fn the_table_is_the_one_of_the_resource() {
        JobQueue::domain().verify().unwrap();
        let codegen =
            Codegen::new(std::env::temp_dir().join("ash_jobs_no_migrations")).name("jobs");
        let changes = codegen.generate(&[JobQueue::domain()]).unwrap();
        assert!(changes.files().any(|(_, sql)| sql.contains("CREATE TABLE \"ash_jobs\"")));

        let mut table = ash_jobs::postgres::TABLE.replace(";\n", "\n").replace("\n", " ");
        for statement in CreateTable::new(Job).statements().unwrap() {
            let statement = statement.replace('\n', " ");
            assert!(table.contains(&statement), "{statement}\n\n{table}");
            table = table.replace(&statement, "");
        }
    }

    #[test]
    fn the_database_is_the_queue() {
        let _alone = alone();
        let Ok(url) = std::env::var("ASH_POSTGRES_URL") else {
            return eprintln!("skipped, because ASH_POSTGRES_URL is not set");
        };
        Repo::connect(&url).unwrap().start();
        ash_jobs::postgres::drop_table().unwrap();
        ash_jobs::postgres::create_table().unwrap();
        Postgres::drop_table(Parcel).unwrap();
        CreateTable::new(Parcel).run().unwrap();
        let worker = || Worker::new([Post::domain()]).make_up_for(Duration::ZERO);
        assert_eq!(worker().run_waiting().unwrap(), 0);
        let (system, pack) = (|| opts! { authorize: false }, || opts! { action: "pack" });
        let jobs = || ash::read(Job, system()).unwrap().into_records();

        // Adding a job belongs to the transaction.
        let failed: Result<()> = ash::transact(&[Parcel::resource()], || {
            ash::create_input(Parcel, (), pack())?;
            assert_eq!(jobs().len(), 1);
            Err(AshError::unknown("changed my mind"))
        });
        assert!(failed.is_err());
        assert!(jobs().is_empty());

        // Two processes share the jobs.
        for _ in 0..8 {
            ash::create_input(Parcel, (), pack()).unwrap();
        }
        let running =
            [worker().concurrency(2).start().unwrap(), worker().concurrency(2).start().unwrap()];
        let begin = Instant::now();
        let is_done = |job: &Record| job["state"] == "done".into();
        while !jobs().iter().all(is_done) && begin.elapsed() < Duration::from_secs(20) {
            std::thread::sleep(Duration::from_millis(20));
        }
        assert!(running.into_iter().all(|running| running.stop()));
        let delivered = |count: i64| {
            let parcels = ash::read(Parcel, ()).unwrap().into_records();
            parcels.iter().filter(|parcel| parcel["delivered"] == count.into()).count()
        };
        assert_eq!(delivered(1), 8);
        assert!(jobs().iter().all(|job| job["attempts"] == 1.into()));

        // An update that has to be done in one statement can ask for more, too.
        let all = opts! { strategy: &[BulkStrategy::Atomic], return_errors: true };
        ash::bulk_update(Parcel, "touch", (), all).into_result().unwrap();
        // A worker has taken one of the jobs, and has died.
        let job = jobs().into_iter().find(|job| job["state"] == "waiting".into()).unwrap();
        let taken =
            map! { state: "running", worker: "gone", lease_until: time("2020-01-01T00:00:00Z") };
        ash::update_input(&job, taken, opts! { authorize: false, action: "take" }).unwrap();
        assert_eq!(worker().run_waiting().unwrap(), 8);
        assert_eq!(delivered(2), 8);

        // A schedule or trigger has one job for each time, and a key that others find.
        ash::create_input(Parcel, (), pack()).unwrap();
        for _ in 0..2 {
            Worker::new([Post::domain()]).add_due(time("2027-01-01T00:00:10Z")).unwrap();
        }
        // The new parcel, the search for others, and the schedule.
        assert_eq!(worker().run_waiting().unwrap(), 3);
        assert_eq!(delivered(1), 1);

        let _running = worker().start().unwrap();
        let runs = ash::describe::runs().unwrap().unwrap();
        let trigger = runs.iter().find(|run| run.trigger.is_some()).unwrap();
        assert_eq!((trigger.worked, trigger.failed), (Some(true), 0));
        let parcel = ash::read(Parcel, ()).unwrap().into_records().remove(0);
        let later = || Later::new(Parcel, "deliver").record(&parcel).after(Duration::from_secs(99));
        let id = later().unique("one").add().unwrap();
        assert_eq!(later().unique("one").add().unwrap(), id);
        ash_jobs::cancel(&id).unwrap();
        assert!(ash_jobs::dead().unwrap().is_empty());
    }
}
