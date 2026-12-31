//! Threads that run jobs.

use crate::call::Call;
use crate::entry::{Entry, KeyUntil, State, now};
use crate::run::{Outcome, run, shorten, tenant_key};
use crate::section::{Plan, PlanKind, check, plans};
use crate::store::{BELL, SharedStore, after};
use crate::{default_store, describe, install, memory};
use ash::UtcDateTime;
use ash::config::{LogLevel, log};
use ash::describe::report_runs_with;
use ash::prelude::*;
use jiff::SignedDuration;
use parking_lot::{Condvar, Mutex};
use std::collections::HashMap;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

const DAY: Duration = Duration::from_secs(86_400);
const LONGEST_PAUSE: Duration = Duration::from_secs(6 * 3600);
const CLEAN_EVERY: Duration = Duration::from_secs(3600);

type Tenants = dyn Fn() -> Result<Vec<Value>> + Send + Sync;

/// Runs the jobs of some domains, and adds those of their schedules and triggers.
///
/// ```no_run
/// # use ash::prelude::*;
/// # domain! { pub Shop; resources {} }
/// use ash_jobs::Worker;
///
/// # fn main() -> ash::Result<()> {
/// let running = Worker::new([Shop::domain()]).concurrency(4).start()?;
/// // .. when the program ends:
/// running.stop();
/// # Ok(())
/// # }
/// ```
///
/// Any number of processes can do this at the same time.
pub struct Worker {
    domains: Vec<Domain>,
    store: SharedStore,
    concurrency: usize,
    poll_every: Duration,
    lease: Duration,
    keep_for: Duration,
    make_up_for: Duration,
    first_pause: Duration,
    stop_within: Duration,
    tenants: Option<Box<Tenants>>,
    id: String,
    /// Until when the times of a schedule or trigger were looked at.
    seen: Mutex<HashMap<String, UtcDateTime>>,
}
impl Worker {
    pub fn new(domains: impl IntoIterator<Item = Domain>) -> Worker {
        Worker {
            domains: domains.into_iter().collect(),
            store: default_store(),
            concurrency: 4,
            poll_every: Duration::from_secs(1),
            lease: Duration::from_secs(60),
            keep_for: DAY * 7,
            make_up_for: Duration::from_secs(3600),
            first_pause: Duration::from_secs(15),
            stop_within: Duration::from_secs(30),
            tenants: None,
            id: uuid::Uuid::new_v4().to_string(),
            seen: Mutex::default(),
        }
    }
    /// Keeps the jobs in the memory of this process, for development and tests. They are gone when it ends.
    pub fn in_memory(mut self) -> Self {
        self.store = memory::store();
        self
    }
    /// How many jobs run at the same time. 4 by default. Each needs a connection to the database, and two more are
    /// needed for the schedules and the queue.
    pub fn concurrency(mut self, threads: usize) -> Self {
        self.concurrency = threads.max(1);
        self
    }
    /// How often it looks for jobs of other processes. Every second by default. Those of this process start at once.
    pub fn poll_every(mut self, time: Duration) -> Self {
        self.poll_every = time.max(Duration::from_millis(10));
        self
    }
    /// After this time, others take over the jobs of a process that has died. A minute by default. It is renewed while
    /// a job runs, so jobs can take much longer than that.
    pub fn lease(mut self, time: Duration) -> Self {
        self.lease = time.max(Duration::from_millis(100));
        self
    }
    /// How long jobs are kept after they have ended. A week by default.
    pub fn keep_for(mut self, time: Duration) -> Self {
        self.keep_for = time;
        self
    }
    /// When no worker was there at the time of a schedule, it runs late, if it is not later than this. An hour by
    /// default. Of several missed times, only the last one counts.
    pub fn make_up_for(mut self, time: Duration) -> Self {
        self.make_up_for = time;
        self
    }
    /// The pause after the first failure. 15 seconds by default. It is four times as long after each other one, up to
    /// six hours, and always a bit random.
    pub fn first_pause(mut self, time: Duration) -> Self {
        self.first_pause = time;
        self
    }
    /// How long [`Running::stop`] waits for the jobs that run. 30 seconds by default.
    pub fn stop_within(mut self, time: Duration) -> Self {
        self.stop_within = time;
        self
    }
    /// The tenants that schedules and triggers run for, when their resource needs one.
    pub fn tenants(
        mut self,
        tenants: impl Fn() -> Result<Vec<Value>> + Send + Sync + 'static,
    ) -> Self {
        self.tenants = Some(Box::new(tenants));
        self
    }

    /// Starts the threads. `Later` and `run_later` use the same queue from now on.
    pub fn start(self) -> Result<Running> {
        let plans = self.prepare()?;
        let (known, store) = (plans.clone(), self.store.clone());
        report_runs_with(move || describe::runs(&known, &*store));
        let threads = self.concurrency;
        let crew = Arc::new(Crew {
            worker: self,
            plans,
            is_stopping: AtomicBool::new(false),
            working: Mutex::new(0),
            changed: Condvar::new(),
        });
        let spawn = |name: String, work: fn(&Crew)| {
            let shared = crew.clone();
            let thread = std::thread::Builder::new().name(name).spawn(move || work(&shared));
            thread.map(drop).map_err(|error| {
                crew.stop();
                AshError::framework(format!("a thread for jobs could not be started: {error}"))
            })
        };
        spawn("ash-jobs clock".into(), Crew::watch_clock)?;
        spawn("ash-jobs lease".into(), Crew::renew_leases)?;
        for number in 1..=threads {
            *crew.working.lock() += 1;
            let spawned = spawn(format!("ash-jobs {number}"), Crew::work);
            if spawned.is_err() {
                *crew.working.lock() -= 1;
            }
            spawned?;
        }
        Ok(Running { crew })
    }
    /// Runs everything that is due in this thread, and returns how many jobs there were. For tests, and for programs
    /// that are started by something else. A job that has failed and is due again counts again. Other processes take over
    /// what takes longer than an hour.
    pub fn run_waiting(&self) -> Result<usize> {
        let plans = self.prepare()?;
        self.add_planned(&plans, now())?;
        let resources = self.resources();
        let mut count = 0;
        // Nobody renews it here.
        let lease = self.lease.max(Duration::from_secs(3600));
        while let Some(entry) = self.store.take(&self.id, &resources, lease)? {
            self.run(entry, &plans);
            count += 1;
        }
        Ok(count)
    }
    /// Adds the jobs of all schedules and triggers whose time has come, as if it was `now`. Running workers do this all
    /// the time. For tests.
    pub fn add_due(&self, now: UtcDateTime) -> Result<()> {
        let plans = self.prepare()?;
        self.add_planned(&plans, now)
    }

    /// Checks the definitions, and makes everything in this process use the queue.
    fn prepare(&self) -> Result<Vec<Plan>> {
        let mut found = vec![];
        for resource in self.domains.iter().flat_map(Domain::resources) {
            check(*resource)?;
            found.extend(plans(*resource)?);
        }
        install(self.store.clone());
        Ok(found)
    }
    fn resources(&self) -> Vec<Atom> {
        self.domains.iter().flat_map(Domain::resources).map(Resource::name).collect()
    }
    fn add_planned(&self, plans: &[Plan], now: UtcDateTime) -> Result<()> {
        for plan in plans {
            for tenant in self.tenants_of(plan.resource)? {
                self.add_if_due(plan, tenant, now)?;
            }
        }
        Ok(())
    }
    fn tenants_of(&self, resource: Resource) -> Result<Vec<Option<Value>>> {
        if resource.multitenancy_strategy().is_none() {
            return Ok(vec![None]);
        }
        match &self.tenants {
            Some(tenants) => Ok(tenants()?.into_iter().map(Some).collect()),
            None if resource.multitenancy_global() => Ok(vec![None]),
            None => Err(AshError::framework(format!(
                "the jobs of `{}` need a tenant: say which there are with `Worker::tenants`",
                resource.name()
            ))),
        }
    }
    fn add_if_due(&self, plan: &Plan, tenant: Option<Value>, now: UtcDateTime) -> Result<()> {
        let prefix = format!("{}{}@", plan.key(), tenant_key(tenant.as_ref()));
        let made_up_for = SignedDuration::try_from(self.make_up_for).unwrap_or_default();
        let earliest = now.checked_sub(made_up_for).unwrap_or(now);
        let seen = self.seen.lock().get(&prefix).copied();
        let time = plan.cron.last(seen.unwrap_or(earliest).max(earliest), now, &plan.timezone);
        if let Some(time) = time {
            self.add_plan(plan, tenant, &prefix, time)?;
        }
        self.seen.lock().insert(prefix, now);
        Ok(())
    }
    /// All processes do this. The first one adds the job, and the others find its key.
    fn add_plan(
        &self,
        plan: &Plan,
        tenant: Option<Value>,
        prefix: &str,
        time: UtcDateTime,
    ) -> Result<()> {
        let Some(action) = plan.resource.action(plan.action) else { return Ok(()) };
        let mut call = Call { tenant, ..Call::default() };
        match &plan.kind {
            PlanKind::Schedule { overlap, .. } if !overlap && self.store.is_busy(prefix)? => {
                return Ok(());
            }
            PlanKind::Schedule { input, .. } => call.input = input.clone(),
            PlanKind::Trigger { .. } => call.scan = true,
        }
        let call = call.encode(plan.resource, action)?;
        let mut entry = Entry::new(plan.resource.name(), plan.action, call);
        entry.trigger = Some(plan.name);
        entry.max_attempts = plan.max_attempts;
        entry.unique_key = Some(format!("{prefix}{}", time.as_second()));
        entry.key_until = KeyUntil::Deletion;
        self.store.add(entry).map(drop)
    }

    fn run(&self, mut entry: Entry, plans: &[Plan]) {
        let outcome = if entry.attempts > entry.max_attempts {
            // It has not said how it went, not even the last time.
            Outcome::Dead("the process has ended each time while it was running".into())
        } else {
            let run = || run(&entry, plans, &*self.store);
            catch_unwind(AssertUnwindSafe(run)).unwrap_or_else(|panic| {
                let message = panic
                    .downcast_ref::<String>()
                    .map(String::as_str)
                    .or_else(|| panic.downcast_ref::<&str>().copied());
                Outcome::Failed(shorten(&format!("panicked: {}", message.unwrap_or("unknown"))))
            })
        };
        let name = format!("{}.{}", entry.resource, entry.action);
        let (state, error) = match outcome {
            Outcome::Done => (State::Done, None),
            Outcome::Cancelled(reason) => (State::Cancelled, Some(reason)),
            Outcome::Failed(error) if entry.attempts < entry.max_attempts => {
                log(LogLevel::Warn, &format!("the job {name} has failed: {error}"));
                (State::Waiting, Some(error))
            }
            Outcome::Failed(error) | Outcome::Dead(error) => {
                let text = format!("the job {name} ({}) is given up: {error}", entry.id);
                log(LogLevel::Error, &text);
                (State::Dead, Some(error))
            }
        };
        entry.state = state;
        entry.error = error;
        if state == State::Waiting {
            entry.run_at = after(now(), self.pause(entry.attempts));
        } else {
            entry.finished_at = Some(now());
            if entry.key_until != KeyUntil::Deletion {
                entry.unique_key = None;
            }
        }
        self.save(&entry, &name);
    }
    /// When this does not work, the lease ends, and the job runs again.
    fn save(&self, entry: &Entry, name: &str) {
        for wait in [1, 5, 0] {
            let problem = match self.store.finish(entry) {
                Ok(true) => return,
                Ok(false) => {
                    let text =
                        format!("the job {name} took too long, and somebody has taken it over");
                    return log(LogLevel::Warn, &text);
                }
                Err(error) => error.message_text(),
            };
            log(LogLevel::Error, &format!("the end of the job {name} was not saved: {problem}"));
            std::thread::sleep(Duration::from_secs(wait));
        }
    }
    fn pause(&self, attempts: u32) -> Duration {
        let factor = 4u32.saturating_pow(attempts.saturating_sub(1));
        let pause = self.first_pause.saturating_mul(factor).min(LONGEST_PAUSE);
        let random = f64::from(uuid::Uuid::new_v4().as_bytes()[0]) / 255.0;
        pause.mul_f64(1.0 + random / 5.0)
    }
}

/// What the threads of a worker share.
struct Crew {
    worker: Worker,
    plans: Vec<Plan>,
    is_stopping: AtomicBool,
    /// How many threads still take or run jobs.
    working: Mutex<usize>,
    changed: Condvar,
}
impl Crew {
    fn work(&self) {
        let _leaves = Leaves(self);
        let resources = self.worker.resources();
        while !self.is_stopping() {
            let rung = BELL.count();
            match self.worker.store.take(&self.worker.id, &resources, self.worker.lease) {
                Ok(Some(entry)) => self.worker.run(entry, &self.plans),
                Ok(None) => BELL.wait(rung, self.worker.poll_every),
                Err(error) => {
                    log(LogLevel::Error, &format!("no job can be taken: {}", error.message_text()));
                    self.sleep(self.worker.poll_every.max(Duration::from_secs(5)));
                }
            }
        }
    }
    fn watch_clock(&self) {
        let mut cleaned: Option<Instant> = None;
        while !self.is_stopping() {
            let result = self.worker.add_planned(&self.plans, now()).and_then(|()| {
                if cleaned.is_none_or(|cleaned| cleaned.elapsed() > CLEAN_EVERY) {
                    // The key of a schedule has to stay for as long as its time can be made up for.
                    let kept = self.worker.keep_for.max(self.worker.make_up_for * 2);
                    let kept = SignedDuration::try_from(kept).unwrap_or_default();
                    now().checked_sub(kept).map_or(Ok(()), |time| self.worker.store.clean(time))?;
                    cleaned = Some(Instant::now());
                }
                Ok(())
            });
            if let Err(error) = result {
                let problem = error.message_text();
                log(LogLevel::Error, &format!("schedules and triggers do not work: {problem}"));
            }
            self.sleep(self.worker.poll_every);
        }
    }
    /// Goes on until the last job is done.
    fn renew_leases(&self) {
        while !(self.is_stopping() && *self.working.lock() == 0) {
            if let Err(error) = self.worker.store.renew(&self.worker.id, self.worker.lease) {
                let problem = error.message_text();
                log(LogLevel::Error, &format!("the leases of jobs are not renewed: {problem}"));
            }
            let mut working = self.working.lock();
            self.changed.wait_for(&mut working, self.worker.lease / 3);
        }
    }
    fn is_stopping(&self) -> bool {
        self.is_stopping.load(Ordering::SeqCst)
    }
    fn sleep(&self, time: Duration) {
        let mut working = self.working.lock();
        if !self.is_stopping() {
            self.changed.wait_for(&mut working, time);
        }
    }
    fn stop(&self) {
        let working = self.working.lock();
        self.is_stopping.store(true, Ordering::SeqCst);
        drop(working);
        self.changed.notify_all();
        BELL.ring();
    }
}
/// Says that a thread does not take jobs any more, also when it panics.
struct Leaves<'a>(&'a Crew);
impl Drop for Leaves<'_> {
    fn drop(&mut self) {
        *self.0.working.lock() -= 1;
        self.0.changed.notify_all();
    }
}

/// A worker that was started. It goes on when this is dropped.
pub struct Running {
    crew: Arc<Crew>,
}
impl Running {
    /// Takes no new jobs, and waits for the ones that run. Returns whether all of them have ended in time, see
    /// [`Worker::stop_within`]. The others go on until the process ends, and then run again somewhere else.
    pub fn stop(self) -> bool {
        self.crew.stop();
        let until = Instant::now() + self.crew.worker.stop_within;
        let mut working = self.crew.working.lock();
        while *working > 0 {
            if self.crew.changed.wait_until(&mut working, until).timed_out() {
                return *working == 0;
            }
        }
        true
    }
}
