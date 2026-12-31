//! Jobs in the database of the application, so that adding one belongs to the transaction around it.

use crate::entry::{Call, Entry, KeyUntil, State, now};
use crate::store::{BELL, Group, SharedStore, Store, after};
use ash::notifier::{Notification, Notifier};
use ash::prelude::*;
use ash::resource::BulkStrategy;
use ash::{UtcDateTime, Value};
use ash_postgres::{CreateTable, Postgres};
use std::sync::{Arc, LazyLock};
use std::time::Duration;

/// The table, for those who write their own migrations. The index at the end is not made by `cargo ash codegen`.
pub const TABLE: &str = r#"CREATE TABLE "ash_jobs" (
  "id" uuid NOT NULL,
  "resource" text NOT NULL,
  "action" text NOT NULL,
  "trigger" text,
  "state" text NOT NULL,
  "priority" bigint NOT NULL,
  "run_at" timestamp NOT NULL,
  "attempts" bigint NOT NULL,
  "max_attempts" bigint NOT NULL,
  "error" text,
  "call" jsonb NOT NULL,
  "unique_key" text,
  "key_until" text NOT NULL,
  "worker" text,
  "lease_until" timestamp,
  "inserted_at" timestamp NOT NULL,
  "started_at" timestamp,
  "finished_at" timestamp,
  CONSTRAINT "ash_jobs_pkey" PRIMARY KEY ("id")
);
CREATE UNIQUE INDEX "ash_jobs_unique_key_index" ON "ash_jobs" ("unique_key");
CREATE INDEX "ash_jobs_state_index" ON "ash_jobs" ("state", "priority" DESC, "run_at");
"#;

/// Creates the table, for tests and development. Fails when it exists.
pub fn create_table() -> Result<()> {
    CreateTable::new(Job).run()
}
/// Deletes the table with all jobs, if it exists. For tests and development.
pub fn drop_table() -> Result<()> {
    Postgres::drop_table(Job)
}

resource! {
    /// An action that runs later.
    pub Job, domain: JobQueue, data_layer: Postgres, notifiers: [Added];
    resource {
        description "Actions that run later"
        labels [ko: "작업", ja: "ジョブ", en: "Job", zh_TW: "背景工作", zh_CN: "后台任务"]
    }
    postgres { table "ash_jobs" }

    attributes {
        attribute :id, :uuid, primary_key?: true, allow_nil?: false, public?: true
        attribute :resource, :string, allow_nil?: false, public?: true,
            labels: [ko: "리소스", ja: "リソース", en: "Resource", zh_TW: "資源", zh_CN: "资源"]
        attribute :action, :string, allow_nil?: false, public?: true,
            labels: [ko: "액션", ja: "アクション", en: "Action", zh_TW: "動作", zh_CN: "操作"]
        attribute :trigger, :string, public?: true,
            labels: [ko: "예약 이름", ja: "スケジュール名", en: "Schedule", zh_TW: "排程名稱", zh_CN: "计划名称"]
        attribute :state, :string, allow_nil?: false, public?: true,
            labels: [ko: "상태", ja: "状態", en: "State", zh_TW: "狀態", zh_CN: "状态"]
        attribute :priority, :integer, allow_nil?: false, public?: true,
            labels: [ko: "우선순위", ja: "優先度", en: "Priority", zh_TW: "優先順序", zh_CN: "优先级"]
        attribute :run_at, :utc_datetime_usec, allow_nil?: false, public?: true,
            labels: [ko: "실행 예정 일시", ja: "実行予定日時", en: "Runs at", zh_TW: "預定執行時間", zh_CN: "计划执行时间"]
        attribute :attempts, :integer, allow_nil?: false, public?: true,
            labels: [ko: "시도 횟수", ja: "試行回数", en: "Attempts", zh_TW: "已嘗試次數", zh_CN: "已尝试次数"]
        attribute :max_attempts, :integer, allow_nil?: false, public?: true,
            labels: [ko: "최대 시도 횟수", ja: "最大試行回数", en: "Most attempts", zh_TW: "嘗試次數上限", zh_CN: "最大尝试次数"]
        attribute :error, :string, public?: true, constraints: [trim?: false, allow_empty?: true],
            labels: [ko: "마지막 오류", ja: "直近のエラー", en: "Last error", zh_TW: "上次的錯誤", zh_CN: "上次的错误"]
        attribute :call, :map, allow_nil?: false, sensitive?: true,
            labels: [ko: "입력", ja: "入力", en: "Input", zh_TW: "輸入內容", zh_CN: "输入内容"]
        attribute :unique_key, :string,
            labels: [ko: "중복 방지 키", ja: "重複防止キー", en: "Unique key", zh_TW: "防止重複的鍵", zh_CN: "防重复键"]
        attribute :key_until, :string, allow_nil?: false,
            labels: [ko: "중복 방지 기간", ja: "重複防止の期間", en: "Unique until", zh_TW: "防止重複的期間", zh_CN: "防重复期限"]
        attribute :worker, :string,
            labels: [ko: "워커", ja: "ワーカー", en: "Worker", zh_TW: "執行者", zh_CN: "执行进程"]
        attribute :lease_until, :utc_datetime_usec,
            labels: [ko: "점유 만료 일시", ja: "占有期限", en: "Taken until", zh_TW: "占用期限", zh_CN: "占用期限"]
        attribute :inserted_at, :utc_datetime_usec, allow_nil?: false, public?: true,
            labels: [ko: "추가 일시", ja: "追加日時", en: "Added at", zh_TW: "加入時間", zh_CN: "添加时间"]
        attribute :started_at, :utc_datetime_usec, public?: true,
            labels: [ko: "시작 일시", ja: "開始日時", en: "Started at", zh_TW: "開始時間", zh_CN: "开始时间"]
        attribute :finished_at, :utc_datetime_usec, public?: true,
            labels: [ko: "종료 일시", ja: "終了日時", en: "Finished at", zh_TW: "結束時間", zh_CN: "结束时间"]
    }
    identities { identity :unique_key, [:unique_key] }

    actions {
        read :read {
            primary? true
            labels [ko: "작업 조회", ja: "ジョブを表示", en: "Read jobs", zh_TW: "查詢背景工作", zh_CN: "查询后台任务"]
        }
        create :add {
            labels [ko: "작업 추가", ja: "ジョブを追加", en: "Add a job", zh_TW: "加入背景工作", zh_CN: "添加后台任务"]
            accept [:id, :resource, :action, :trigger, :state, :priority, :run_at, :attempts, :max_attempts, :call,
                :unique_key, :key_until, :inserted_at]
        }
        create :add_once {
            labels [ko: "작업을 한 번만 추가", ja: "重複なしでジョブを追加", en: "Add a job once",
                zh_TW: "加入不重複的背景工作", zh_CN: "添加不重复的后台任务"]
            accept [:id, :resource, :action, :trigger, :state, :priority, :run_at, :attempts, :max_attempts, :call,
                :unique_key, :key_until, :inserted_at]
            upsert? true
            upsert_identity :unique_key
            upsert_fields [:unique_key]
        }
        update :take {
            labels [ko: "작업 시작", ja: "ジョブを開始", en: "Take a job", zh_TW: "開始執行工作", zh_CN: "开始执行任务"]
            accept [:state, :worker, :lease_until, :started_at]
            change atomic_update(:attempts, expr(attempts + 1))
            change atomic_update(:unique_key, expr(if key_until == "start" { nil } else { unique_key }))
        }
        update :save {
            labels [ko: "작업 결과 저장", ja: "ジョブの結果を保存", en: "Save how a job went", zh_TW: "儲存執行結果",
                zh_CN: "保存执行结果"]
            accept [:state, :run_at, :attempts, :error, :unique_key, :worker, :lease_until, :finished_at]
        }
        destroy :delete {
            primary? true
            labels [ko: "작업 삭제", ja: "ジョブを削除", en: "Delete a job", zh_TW: "刪除背景工作", zh_CN: "删除后台任务"]
        }
    }
}
domain! {
    /// Add it to the domains of the application, so that `cargo ash codegen` makes the table.
    pub JobQueue;
    domain {
        description "Actions that run later"
        labels [ko: "작업 대기열", ja: "ジョブキュー", en: "Job queue", zh_TW: "背景工作佇列", zh_CN: "后台任务队列"]
    }
    resources { resource Job }
}
struct Added;
impl Notifier for Added {
    fn notify(&self, notification: &Notification) {
        if notification.action.as_ref().is_some_and(|action| action.name.starts_with("add")) {
            BELL.ring();
        }
    }
}

pub(crate) fn store() -> SharedStore {
    static STORE: LazyLock<SharedStore> = LazyLock::new(|| Arc::new(InPostgres));
    STORE.clone()
}
struct InPostgres;

fn system() -> Opts {
    opts! { authorize: false }
}
/// Updates in one statement, and returns the records.
fn update(query: Query, action: &str, input: Map) -> Result<Vec<Record>> {
    let opts = opts! {
        authorize: false,
        return_records: true,
        return_errors: true,
        strategy: &[BulkStrategy::Atomic],
    };
    let result = ash::bulk_update(query, action, input, opts).into_result()?;
    Ok(result.records.unwrap_or_default())
}
fn with_state(state: State) -> Query {
    Query::new(Job).filter(expr!(state == ^state.as_str()))
}
fn with_id(id: &str, state: State) -> Query {
    with_state(state).filter(expr!(id == ^id))
}
fn is_id(id: &str) -> bool {
    uuid::Uuid::try_parse(id).is_ok()
}

impl Store for InPostgres {
    fn add(&self, entry: Entry) -> Result<String> {
        let action = if entry.unique_key.is_some() { "add_once" } else { "add" };
        let input = map! {
            id: entry.id,
            resource: entry.resource.as_str(),
            action: entry.action.as_str(),
            trigger: entry.trigger.map(|trigger| trigger.to_string()),
            state: entry.state.as_str(),
            priority: entry.priority,
            run_at: entry.run_at,
            attempts: entry.attempts,
            max_attempts: entry.max_attempts,
            call: Value::from(entry.call.0),
            unique_key: entry.unique_key,
            key_until: entry.key_until.as_str(),
            inserted_at: entry.inserted_at,
        };
        let job = ash::create_input(Job, input, system().action(action))?;
        Ok(job.value("id").to_string())
    }
    fn take(&self, worker: &str, resources: &[Atom], lease: Duration) -> Result<Option<Entry>> {
        let now = now();
        let resources = Value::list(resources.iter().map(|name| name.as_str()));
        let (waiting, running) = (State::Waiting.as_str(), State::Running.as_str());
        let query = Query::new(Job)
            .filter(expr!(resource in ^resources))
            .filter(expr!((state == ^waiting and run_at <= ^now) or (state == ^running and lease_until < ^now)))
            .sort(["-priority", "run_at"])
            .limit(1)
            .lock("FOR UPDATE SKIP LOCKED");
        let input = map! {
            state: running,
            worker: worker,
            lease_until: after(now, lease),
            started_at: now,
        };
        update(query, "take", input)?.pop().map(|job| entry_of(&job)).transpose()
    }
    fn renew(&self, worker: &str, lease: Duration) -> Result<()> {
        let query = with_state(State::Running).filter(expr!(worker == ^worker));
        update(query, "save", map! { lease_until: after(now(), lease) }).map(drop)
    }
    fn finish(&self, entry: &Entry) -> Result<bool> {
        let (worker, attempts) = (entry.worker.clone(), entry.attempts);
        let query = with_id(&entry.id, State::Running)
            .filter(expr!(worker == ^worker and attempts == ^attempts));
        let input = map! {
            state: entry.state.as_str(),
            run_at: entry.run_at,
            error: entry.error.clone(),
            unique_key: entry.unique_key.clone(),
            finished_at: entry.finished_at,
            worker: Value::Nil,
            lease_until: Value::Nil,
        };
        Ok(!update(query, "save", input)?.is_empty())
    }
    fn retry(&self, id: &str) -> Result<bool> {
        if !is_id(id) {
            return Ok(false);
        }
        let input = map! {
            state: State::Waiting.as_str(),
            attempts: 0,
            run_at: now(),
            finished_at: Value::Nil,
        };
        let is_found = !update(with_id(id, State::Dead), "save", input)?.is_empty();
        BELL.ring();
        Ok(is_found)
    }
    fn cancel(&self, id: &str) -> Result<bool> {
        if !is_id(id) {
            return Ok(false);
        }
        let input = |unique_key: Value| {
            map! {
                state: State::Cancelled.as_str(),
                finished_at: now(),
                unique_key: unique_key,
            }
        };
        let query = with_id(id, State::Waiting);
        let Some(job) = ash::read_one(query.clone(), system())? else { return Ok(false) };
        let entry = entry_of(&job)?;
        let key = entry.unique_key.filter(|_| entry.key_until == KeyUntil::Deletion);
        Ok(!update(query, "save", input(key.into()))?.is_empty())
    }
    fn dead(&self) -> Result<Vec<Entry>> {
        let query = with_state(State::Dead).sort("-finished_at");
        ash::read(query, system())?.into_records().iter().map(entry_of).collect()
    }
    fn is_busy(&self, prefix: &str) -> Result<bool> {
        let (waiting, running) = (State::Waiting.as_str(), State::Running.as_str());
        let query = Query::new(Job)
            .filter(expr!(state in [^waiting, ^running]))
            .filter(expr!(string_starts_with(unique_key, ^prefix)));
        ash::exists(query, system())
    }
    fn clean(&self, before: UtcDateTime) -> Result<()> {
        let query = Query::new(Job).filter(expr!(finished_at < ^before));
        let opts = system().strategy(&[BulkStrategy::Atomic]).return_errors(true);
        ash::bulk_destroy(query, "delete", (), opts).into_result().map(drop)
    }
    fn groups(&self) -> Result<Vec<Group>> {
        let query = Query::new(Job).distinct(["resource", "action", "trigger"]);
        ash::read(query, system())?
            .into_records()
            .iter()
            .map(|job| group_of(&entry_of(job)?))
            .collect()
    }
}
fn group_of(entry: &Entry) -> Result<Group> {
    let (resource, action) = (entry.resource.as_str(), entry.action.as_str());
    let same = |query: Query| {
        let query = query.filter(expr!(resource == ^resource and action == ^action));
        match entry.trigger {
            Some(trigger) => query.filter(expr!(trigger == ^trigger.as_str())),
            None => query.filter(expr!(is_nil(trigger))),
        }
    };
    let count = |state: State| ash::count(same(with_state(state)), system());
    let first =
        |query: Query| ash::read_first(query, system())?.map(|job| entry_of(&job)).transpose();
    let next = same(with_state(State::Waiting)).sort("run_at");
    let last = same(Query::new(Job).filter(expr!(not is_nil(started_at))));
    Ok(Group {
        resource: entry.resource,
        action: entry.action,
        trigger: entry.trigger,
        waiting: count(State::Waiting)?,
        running: count(State::Running)?,
        dead: count(State::Dead)?,
        next: first(next)?.map(|entry| entry.run_at),
        last: first(last.sort("-started_at"))?,
    })
}
fn entry_of(job: &Record) -> Result<Entry> {
    let text = |name: &str| job.value(name).as_text().map(str::to_owned);
    let name = |field: &str| text(field).map(|name| Atom::new(&name));
    let number = |name: &str| job.value(name).as_int().and_then(|n| u32::try_from(n).ok());
    let time = |name: &str| match job.value(name) {
        Value::DateTime(time) => Some(time),
        _ => None,
    };
    let entry = || {
        Some(Entry {
            id: job.value("id").to_string(),
            resource: name("resource")?,
            action: name("action")?,
            trigger: name("trigger"),
            state: State::parse(&text("state")?)?,
            priority: job.value("priority").as_int().and_then(|n| i32::try_from(n).ok())?,
            run_at: time("run_at")?,
            attempts: number("attempts")?,
            max_attempts: number("max_attempts")?,
            error: text("error"),
            inserted_at: time("inserted_at")?,
            started_at: time("started_at"),
            finished_at: time("finished_at"),
            call: Call(job.value("call").to_json()),
            unique_key: text("unique_key"),
            key_until: KeyUntil::parse(&text("key_until")?)?,
            worker: text("worker"),
            lease_until: time("lease_until"),
        })
    };
    entry().ok_or_else(|| AshError::framework("a row of the table `ash_jobs` is not a job"))
}
