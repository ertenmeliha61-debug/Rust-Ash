//! Thread local state, the counterpart of the process dictionary, and running code in other
//! threads or with a timeout (`Ash.ProcessHelpers`).
//!
//! An action may do parts of its work in helper threads. Whatever is kept here follows it there:
//! named values are copied, handles are shared, and so are the private tables of data layers and
//! the span contexts of tracers. Use [`run_all`], [`spawn`] or [`with_timeout`] to start helper
//! threads, or [`capture`] to carry the state into a thread that was started by other means.

use crate::error::ErrorKind;
use crate::resource::Resource;
use crate::tracer::TracerRef;
use crate::{AshError, Result, Value};
use parking_lot::Mutex;
use std::any::Any;
use std::cell::RefCell;
use std::collections::HashMap;
use std::panic::{AssertUnwindSafe, catch_unwind, resume_unwind};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};

type Handles = HashMap<&'static str, Arc<dyn Any + Send + Sync>>;

/// Evaluating nested loads and expressions can recurse deeply.
const STACK_SIZE: usize = 8 * 1024 * 1024;

/// Runs something recursive with enough stack. Actions run other actions, loads other loads, and
/// expressions and values contain others, to any depth. Data layers that translate expressions can use
/// it as well, around each step of the recursion. It costs next to nothing while there is enough stack.
pub fn with_stack<T>(f: impl FnOnce() -> T) -> T {
    const RED_ZONE: usize = 1024 * 1024;
    stacker::maybe_grow(RED_ZONE, STACK_SIZE, f)
}
/// [`with_stack`] for comparing, hashing and showing values. That happens so often that a new stack for
/// each small value would be slow in a thread whose whole stack is smaller than what [`with_stack`] asks
/// for. One level of it needs little, so it only gets a new stack when almost nothing is left.
pub(crate) fn with_stack_for_value<T>(f: impl FnOnce() -> T) -> T {
    const RED_ZONE: usize = 128 * 1024;
    stacker::maybe_grow(RED_ZONE, STACK_SIZE, f)
}

/// Everything that has to follow an action into another thread.
#[derive(Clone, Default)]
pub struct ProcessContext {
    /// Named values. See [`put`].
    pub values: HashMap<&'static str, Value>,
    /// Data layers store handles to open transactions here.
    pub handles: Handles,
    /// See [`shared`].
    family: Arc<Mutex<Handles>>,
    /// The open transactions, the outermost first, with the resource that each was started for.
    open_transactions: Vec<Option<Resource>>,
    /// The position of the outermost one that was given up, and why.
    given_up: Option<(usize, AshError)>,
    /// The one of the innermost action with a timeout.
    deadline: Option<Arc<Deadline>>,
}
thread_local! {
    static CONTEXT: RefCell<ProcessContext> = RefCell::default();
}

/// The value stored under a name in this thread.
pub fn get(key: &str) -> Option<Value> {
    CONTEXT.with_borrow(|c| c.values.get(key).cloned())
}
/// Stores a value under a name in this thread, and returns the previous one. Helper threads that
/// are started later get a copy.
pub fn put(key: &'static str, value: impl Into<Value>) -> Option<Value> {
    let value = value.into();
    CONTEXT.with_borrow_mut(|c| c.values.insert(key, value))
}
/// Removes the value stored under a name in this thread, and returns it.
pub fn delete(key: &str) -> Option<Value> {
    CONTEXT.with_borrow_mut(|c| c.values.remove(key))
}

/// The handle stored under a name in this thread.
pub fn handle<T: Any + Send + Sync>(key: &str) -> Option<Arc<T>> {
    CONTEXT.with_borrow(|c| c.handles.get(key).cloned())?.downcast().ok()
}
/// Stores a handle under a name in this thread. Helper threads that are started later share it.
pub fn put_handle<T: Any + Send + Sync>(key: &'static str, handle: Arc<T>) {
    CONTEXT.with_borrow_mut(|c| c.handles.insert(key, handle));
}
pub fn delete_handle(key: &str) {
    CONTEXT.with_borrow_mut(|c| c.handles.remove(key));
}
/// The state stored under a name that this thread has in common with the threads that it helps and
/// that help it, whichever of them asks for it first.
pub fn shared<T: Any + Send + Sync + Default>(key: &'static str) -> Arc<T> {
    let family = CONTEXT.with_borrow(|c| c.family.clone());
    let handle = family.lock().entry(key).or_insert_with(|| Arc::new(T::default())).clone();
    handle.downcast().expect("shared state always has the same type")
}

/// Whether a transaction of any data layer is open in this thread. Work that is done inside of a
/// transaction is not spread over threads.
pub fn in_transaction() -> bool {
    CONTEXT.with_borrow(|c| !c.open_transactions.is_empty())
}
/// Whether an open transaction was given up, so that nothing that still happens in it stays. Hooks and
/// other code that goes on after the error of an action can ask this to stop early.
pub fn is_rolled_back() -> bool {
    CONTEXT.with_borrow(|c| c.given_up.is_some())
}
/// Why the outermost of the open transactions that were given up ended.
pub(crate) fn any_rollback_error() -> Option<AshError> {
    CONTEXT.with_borrow(|c| c.given_up.as_ref().map(|(_, error)| error.clone()))
}
/// Why the open transaction of a resource was given up, or one around it. Whatever succeeded in it is
/// lost.
pub(crate) fn rollback_error(resource: Resource) -> Option<AshError> {
    CONTEXT.with_borrow(|c| {
        let (outermost, error) = c.given_up.as_ref()?;
        let position = c.transaction_of(resource)?;
        (position >= *outermost).then(|| error.clone())
    })
}
/// Notes that the transaction that is open for a resource was given up.
pub(crate) fn give_up_transaction(resource: Resource, error: &AshError) {
    CONTEXT.with_borrow_mut(|c| {
        let innermost = c.open_transactions.len().saturating_sub(1);
        let position = c.transaction_of(resource).unwrap_or(innermost);
        if c.given_up.as_ref().is_none_or(|(outer, _)| position < *outer) {
            c.given_up = Some((position, error.clone()));
        }
    });
}
impl ProcessContext {
    /// The position of the open transaction that a resource takes part in.
    fn transaction_of(&self, resource: Resource) -> Option<usize> {
        let data_layer = resource.data_layer();
        self.open_transactions.iter().rposition(|other| {
            other.is_some_and(|other| {
                other.data_layer().name() == data_layer.name()
                    && data_layer.share_transactions(resource, other)
            })
        })
    }
}
/// Marks a transaction as open in this thread for as long as it lives.
pub(crate) struct TransactionMark {
    position: usize,
}
impl TransactionMark {
    pub(crate) fn new(resource: Option<Resource>) -> Self {
        CONTEXT.with_borrow_mut(|c| {
            c.open_transactions.push(resource);
            TransactionMark { position: c.open_transactions.len() - 1 }
        })
    }
    /// Why a transaction around this one was given up. Then this one must not be committed.
    pub(crate) fn outer_failure(&self) -> Option<AshError> {
        CONTEXT.with_borrow(|c| {
            let (position, error) = c.given_up.as_ref()?;
            (*position < self.position).then(|| error.clone())
        })
    }
}
impl Drop for TransactionMark {
    fn drop(&mut self) {
        CONTEXT.with_borrow_mut(|c| {
            c.open_transactions.truncate(self.position);
            if c.given_up.as_ref().is_some_and(|(position, _)| *position >= self.position) {
                c.given_up = None;
            }
        });
    }
}

/// Captures the state of this thread, including the span contexts of tracers. The returned function
/// installs the captured state in the thread it runs in.
pub fn capture(tracers: &[TracerRef]) -> impl FnOnce() + Send + 'static {
    let context = CONTEXT.with_borrow(Clone::clone);
    let spans: Vec<(TracerRef, Value)> =
        tracers.iter().map(|tracer| (tracer.clone(), tracer.get_span_context())).collect();
    move || {
        CONTEXT.set(context);
        spans.into_iter().for_each(|(tracer, span)| tracer.set_span_context(span));
    }
}

/// Until when an action has to be done, with everything that it does. After that, nobody waits for it
/// any more, so nothing may be read or written for it. Data layers get to know it from
/// [`crate::data_layer::run_query`] and the like.
pub(crate) struct Deadline {
    at: Instant,
    timeout: u64,
    name: String,
    /// The action was done in time. What it has started in other threads may go on.
    met: AtomicBool,
    outer: Option<Arc<Deadline>>,
}
impl Deadline {
    fn new(timeout: u64, name: impl Into<String>) -> Self {
        Deadline {
            at: Instant::now() + Duration::from_millis(timeout),
            timeout,
            name: name.into(),
            met: AtomicBool::new(false),
            outer: CONTEXT.with_borrow(|c| c.deadline.clone()),
        }
    }
    /// The time that is left, or `None` when it is over.
    pub fn remaining(&self) -> Option<Duration> {
        Some(self.at.saturating_duration_since(Instant::now())).filter(|left| !left.is_zero())
    }
    pub fn error(&self) -> AshError {
        AshError::new(ErrorKind::Timeout)
            .with("timeout", self.timeout)
            .with("name", self.name.as_str())
    }
}
/// The next deadline of the actions that this thread works for.
pub(crate) fn deadline() -> Option<Arc<Deadline>> {
    let innermost = CONTEXT.with_borrow(|c| c.deadline.clone())?;
    std::iter::successors(Some(innermost), |deadline| deadline.outer.clone())
        .filter(|deadline| !deadline.met.load(Ordering::Acquire))
        .min_by_key(|deadline| deadline.at)
}
/// Runs a function in this thread. What it reads and writes has to be done before the timeout, in
/// milliseconds, is over.
pub(crate) fn with_deadline<T>(timeout: Option<u64>, name: &str, f: impl FnOnce() -> T) -> T {
    let _open = timeout.map(|timeout| OpenDeadline::new(Deadline::new(timeout, name).into()));
    f()
}
struct OpenDeadline(Arc<Deadline>);
impl OpenDeadline {
    fn new(deadline: Arc<Deadline>) -> Self {
        CONTEXT.with_borrow_mut(|c| c.deadline = Some(deadline.clone()));
        OpenDeadline(deadline)
    }
}
impl Drop for OpenDeadline {
    fn drop(&mut self) {
        self.0.met.store(self.0.remaining().is_some(), Ordering::Release);
        CONTEXT.with_borrow_mut(|c| c.deadline = self.0.outer.clone());
    }
}

fn worker_name() -> String {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    format!("ash-worker-{}", NEXT.fetch_add(1, Ordering::Relaxed))
}
fn new_worker() -> thread::Builder {
    thread::Builder::new().name(worker_name()).stack_size(STACK_SIZE)
}

/// Work that runs in a helper thread.
pub struct Task<T> {
    result: mpsc::Receiver<thread::Result<T>>,
}
impl<T> Task<T> {
    /// Waits for the result. A panic of the task continues in this thread.
    pub fn join(self) -> T {
        self.result
            .recv()
            .expect("a task always sends its result")
            .unwrap_or_else(|panic| resume_unwind(panic))
    }
    /// Waits for the result for a limited time. A panic of the task continues in this thread.
    pub fn join_timeout(&self, timeout: Duration) -> Option<T> {
        match self.result.recv_timeout(timeout) {
            Ok(result) => Some(result.unwrap_or_else(|panic| resume_unwind(panic))),
            Err(_) => None,
        }
    }
}
/// Runs a function in a helper thread, with the state of this one (`Ash.ProcessHelpers.async/2`).
pub fn spawn<T: Send + 'static>(
    tracers: &[TracerRef],
    f: impl FnOnce() -> T + Send + 'static,
) -> Task<T> {
    let install = capture(tracers);
    let (sender, result) = mpsc::channel();
    new_worker()
        .spawn(move || {
            install();
            // Nobody is listening any more when the task was dropped or timed out.
            let _ = sender.send(catch_unwind(AssertUnwindSafe(f)));
        })
        .expect("failed to start a thread");
    Task { result }
}

/// Runs a function with a timeout in milliseconds. Without a timeout, inside of a transaction (which
/// has a timeout of its own), or with `disable_async`, it runs in this thread. After a timeout the
/// function keeps running in the background, since a thread can not be ended from the outside. But it
/// can not read or write with a data layer any more, and its result is dropped.
pub fn with_timeout<T: Send + 'static>(
    timeout: Option<u64>,
    name: &str,
    tracers: &[TracerRef],
    f: impl FnOnce() -> Result<T> + Send + 'static,
) -> Result<T> {
    let Some(timeout) = timeout else {
        return f();
    };
    if in_transaction() || crate::config::get().disable_async {
        return f();
    }
    let deadline = Arc::new(Deadline::new(timeout, name));
    let task = {
        let deadline = deadline.clone();
        spawn(tracers, move || {
            let _open = OpenDeadline::new(deadline);
            f()
        })
    };
    match task.join_timeout(deadline.remaining().unwrap_or_default()) {
        // The function may be the first to notice, and say so in another way.
        Some(Err(error))
            if deadline.remaining().is_none() && error.has_kind(ErrorKind::Timeout) =>
        {
            Err(deadline.error())
        }
        Some(result) => result,
        None => Err(deadline.error()),
    }
}
/// [`with_timeout`] for an action of a resource. The function runs in this thread when the data
/// layer of the resource does not support being used from several threads
/// (`Ash.ProcessHelpers.task_with_timeout/5`). When its transactions have a deadline, a statement that
/// is still running after the timeout is ended, so that it does not hold a connection any longer.
pub fn task_with_timeout<T: Send + 'static>(
    resource: Resource,
    timeout: Option<u64>,
    name: &str,
    tracers: &[TracerRef],
    f: impl FnOnce() -> Result<T> + Send + 'static,
) -> Result<T> {
    let uses_threads = crate::data_layer::can(resource, crate::data_layer::Feature::AsyncEngine)
        && !crate::config::get().disable_async;
    if uses_threads || in_transaction() {
        return with_timeout(timeout, name, tracers, f);
    }
    let has_deadline = crate::data_layer::has_deadlines(resource);
    with_deadline(timeout.filter(|_| has_deadline), name, f)
}

/// The number of threads that work on one action, including everything it calls.
struct Limiter {
    active: AtomicUsize,
    limit: usize,
}
const LIMITER: &str = "ash.limiter";
impl Limiter {
    fn claim(self: &Arc<Self>) -> Option<Slot> {
        if self.active.fetch_add(1, Ordering::AcqRel) < self.limit {
            return Some(Slot(self.clone()));
        }
        self.active.fetch_sub(1, Ordering::AcqRel);
        None
    }
}
struct Slot(Arc<Limiter>);
impl Drop for Slot {
    fn drop(&mut self) {
        self.0.active.fetch_sub(1, Ordering::AcqRel);
    }
}
/// Removes the limiter from this thread when the outermost call is done.
struct OwnedLimiter(bool);
impl Drop for OwnedLimiter {
    fn drop(&mut self) {
        if self.0 {
            delete_handle(LIMITER);
        }
    }
}
/// Lets a function use up to `max_concurrency` threads, including everything that it calls. Without
/// a number, every [`run_all`] in it has a limit of its own. A limit around it counts already.
pub(crate) fn limited<T>(max_concurrency: Option<usize>, f: impl FnOnce() -> T) -> T {
    let limit = max_concurrency.filter(|_| handle::<Limiter>(LIMITER).is_none());
    let _owned = OwnedLimiter(limit.is_some());
    if let Some(limit) = limit {
        put_handle(LIMITER, Arc::new(Limiter { active: AtomicUsize::new(1), limit }));
    }
    f()
}
fn default_concurrency() -> usize {
    thread::available_parallelism().map_or(2, |n| n.get() * 2)
}

/// Runs independent jobs, on up to `max_concurrency` threads when that is allowed, and returns
/// their results in order.
///
/// The limit is shared with everything that the jobs run themselves. A job that finds no free
/// thread runs in the current one, which is also what happens to all jobs inside of a transaction,
/// or with `disable_async`. The default limit is twice the number of processors.
pub fn run_all<T: Send>(
    jobs: Vec<Box<dyn FnOnce() -> T + Send + '_>>,
    max_concurrency: Option<usize>,
    tracers: &[TracerRef],
) -> Vec<T> {
    let inherited = handle::<Limiter>(LIMITER);
    let limit = inherited
        .as_ref()
        .map_or_else(|| max_concurrency.unwrap_or_else(default_concurrency), |l| l.limit);
    if jobs.len() < 2 || limit < 2 || in_transaction() || crate::config::get().disable_async {
        return jobs.into_iter().map(|job| job()).collect();
    }
    let _owned = OwnedLimiter(inherited.is_none());
    let limiter = inherited.unwrap_or_else(|| {
        let limiter = Arc::new(Limiter { active: AtomicUsize::new(1), limit });
        put_handle(LIMITER, limiter.clone());
        limiter
    });

    enum Outcome<'scope, T> {
        Done(T),
        Running(thread::ScopedJoinHandle<'scope, T>),
    }
    let last = jobs.len() - 1;
    thread::scope(|scope| {
        let outcomes: Vec<Outcome<'_, T>> = jobs
            .into_iter()
            .enumerate()
            .map(|(index, job)| match (index < last).then(|| limiter.claim()).flatten() {
                Some(slot) => {
                    let install = capture(tracers);
                    let work = move || {
                        let _slot = slot;
                        install();
                        job()
                    };
                    Outcome::Running(
                        new_worker().spawn_scoped(scope, work).expect("failed to start a thread"),
                    )
                }
                None => Outcome::Done(job()),
            })
            .collect();
        outcomes
            .into_iter()
            .map(|outcome| match outcome {
                Outcome::Done(result) => result,
                Outcome::Running(handle) => {
                    handle.join().unwrap_or_else(|panic| resume_unwind(panic))
                }
            })
            .collect()
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Barrier;

    fn jobs<'a, T: 'a>(
        jobs: impl IntoIterator<Item = impl FnOnce() -> T + Send + 'a>,
    ) -> Vec<Box<dyn FnOnce() -> T + Send + 'a>> {
        jobs.into_iter().map(|job| Box::new(job) as Box<dyn FnOnce() -> T + Send + 'a>).collect()
    }

    #[test]
    fn values_and_handles_follow_into_helper_threads() {
        put("value", 1);
        put_handle("handle", Arc::new(AtomicUsize::new(1)));
        spawn(&[], || {
            assert_eq!(get("value"), Some(Value::Int(1)));
            put("value", 2);
            handle::<AtomicUsize>("handle").unwrap().store(2, Ordering::SeqCst);
        })
        .join();
        assert_eq!(get("value"), Some(Value::Int(1)));
        assert_eq!(handle::<AtomicUsize>("handle").unwrap().load(Ordering::SeqCst), 2);
        assert_eq!(delete("value"), Some(Value::Int(1)));
        assert_eq!(get("value"), None);
    }

    #[test]
    fn shared_state_is_found_again_by_the_thread_that_was_helped() {
        spawn(&[], || shared::<AtomicUsize>("shared").store(7, Ordering::SeqCst)).join();
        assert_eq!(shared::<AtomicUsize>("shared").load(Ordering::SeqCst), 7);
        thread::spawn(|| assert_eq!(shared::<AtomicUsize>("shared").load(Ordering::SeqCst), 0))
            .join()
            .unwrap();
    }

    #[test]
    fn run_all_keeps_the_order_and_borrows() {
        let numbers: Vec<usize> = (0..50).collect();
        let doubled = run_all(jobs(numbers.iter().map(|n| move || n * 2)), Some(4), &[]);
        assert_eq!(doubled, numbers.iter().map(|n| n * 2).collect::<Vec<_>>());
    }

    #[test]
    fn run_all_runs_jobs_at_the_same_time() {
        let barrier = Barrier::new(3);
        run_all(jobs((0..3).map(|_| || barrier.wait())), Some(3), &[]);
    }

    #[test]
    fn the_limit_includes_nested_jobs() {
        let (active, most) = (AtomicUsize::new(0), AtomicUsize::new(0));
        let work = || {
            most.fetch_max(active.fetch_add(1, Ordering::SeqCst) + 1, Ordering::SeqCst);
            thread::sleep(Duration::from_millis(5));
            active.fetch_sub(1, Ordering::SeqCst);
        };
        let nested = || {
            run_all(jobs((0..4).map(|_| work)), Some(100), &[]);
        };
        run_all(jobs((0..4).map(|_| nested)), Some(3), &[]);
        assert!(most.load(Ordering::SeqCst) <= 3);
        assert!(handle::<Limiter>(LIMITER).is_none());
    }

    #[test]
    fn run_all_stays_in_the_thread_of_a_transaction() {
        let _mark = TransactionMark::new(None);
        let current = thread::current().id();
        let threads = run_all(jobs((0..3).map(|_| || thread::current().id())), None, &[]);
        assert!(threads.iter().all(|id| *id == current));
    }

    #[test]
    fn panics_of_jobs_are_passed_on() {
        let result = catch_unwind(|| {
            run_all(jobs((0..3).map(|n| move || assert_ne!(n, 1))), Some(3), &[]);
        });
        assert!(result.is_err());
        assert!(handle::<Limiter>(LIMITER).is_none());
    }

    #[test]
    fn threads_are_available_again_after_a_panic() {
        let limiter = Arc::new(Limiter { active: AtomicUsize::new(1), limit: 4 });
        put_handle(LIMITER, limiter.clone());
        for _ in 0..2 {
            let result = catch_unwind(|| {
                run_all(jobs((0..4).map(|n| move || assert_eq!(n % 2, 1))), None, &[]);
            });
            assert!(result.is_err());
            assert_eq!(limiter.active.load(Ordering::Acquire), 1);
        }
        // The limiter belongs to the caller, who goes on with it.
        assert!(handle::<Limiter>(LIMITER).is_some());
        delete_handle(LIMITER);
    }

    #[test]
    fn a_timeout_returns_an_error_without_waiting() {
        let started = Instant::now();
        let error = with_timeout(Some(20), "Post.read", &[], || {
            thread::sleep(Duration::from_secs(2));
            Ok(())
        })
        .unwrap_err();
        assert_eq!(error.kind(), ErrorKind::Timeout);
        assert_eq!(error.get("timeout"), Some(&Value::Int(20)));
        assert_eq!(error.get("name"), Some(&Value::str("Post.read")));
        assert!(started.elapsed() < Duration::from_secs(1));

        assert_eq!(with_timeout(Some(5_000), "", &[], || Ok(1)).unwrap(), 1);
        assert_eq!(
            with_timeout(None, "", &[], || Ok(thread::current().id())).unwrap(),
            thread::current().id()
        );
    }
}
