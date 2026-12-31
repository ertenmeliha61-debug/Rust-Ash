//! Running statements, in the open transaction or on a connection of their own.
//!
//! A transaction keeps a connection until it ends. Helper threads share the open transactions of the
//! thread that started them, and wait for each other's statements. A statement that fails ends the
//! transaction, since PostgreSQL does not accept any other after it, unless it runs in a savepoint.
//!
//! A savepoint belongs to the connection and not to a thread: going back to it undoes everything
//! that was written since. That is why a thread knows the innermost savepoint that its work is part
//! of, and hands it on to its helpers. While another savepoint is open inside of that one, only the
//! threads that work in there can use the connection. All others wait for its end, and so does the
//! end of whatever is around it. Work that has lost its savepoint is refused.

use crate::changes::{self, Counts};
use crate::error::{self, Subject};
use crate::param::{Param, Raw};
use crate::repo::{self, Pooled, Repo};
use crate::types::SqlType;
use ash::data_layer::{self, DlResult, TransactionBody, TransactionOutcome, TransactionReason};
use ash::error::Result;
use ash::{AshError, Atom, ErrorKind, Resource, Value, process, writes};
use parking_lot::{Condvar, Mutex, MutexGuard};
use postgres::Client;
use postgres::types::{ToSql, Type};
use std::sync::Arc;
use std::time::{Duration, Instant};

const OPEN: &str = "ash.postgres.transactions";
type OpenTransactions = Vec<Scope>;

/// How long a transaction can take, and what its error says when it takes longer.
pub(crate) struct Limit {
    name: String,
    timeout: Option<u64>,
    deadline: Option<Instant>,
}
impl Limit {
    pub fn none() -> Self {
        Limit::new(String::new(), None)
    }
    /// The time starts to run now.
    fn new(name: String, timeout: Option<u64>) -> Self {
        let deadline =
            timeout.and_then(|timeout| Instant::now().checked_add(Duration::from_millis(timeout)));
        Limit { name, timeout, deadline }
    }
    fn is_over(&self) -> bool {
        self.deadline.is_some_and(|deadline| deadline <= Instant::now())
    }
    pub fn error(&self) -> AshError {
        AshError::new(ErrorKind::Timeout)
            .with("timeout", self.timeout)
            .with("name", self.name.as_str())
    }
    /// The time that is left. Fails when there is none.
    pub fn remaining(&self) -> Result<Option<Duration>> {
        let Some(deadline) = self.deadline else { return Ok(None) };
        let remaining = deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() { Err(self.error()) } else { Ok(Some(remaining)) }
    }
}

struct Transaction {
    repo: Atom,
    limit: Limit,
    /// How long a thread waits for the savepoint of another one in which nothing happens. They may
    /// wait for each other, for example when a thread waits in a savepoint for a helper that was
    /// started before it. See [`Repo::nested_transaction_timeout`].
    patience: Duration,
    state: Mutex<State>,
    /// Tells the threads that wait that a savepoint or the transaction has ended.
    ended: Condvar,
}
struct State {
    /// `None` once the transaction has ended.
    connection: Option<Pooled>,
    /// Why all of the transaction has to be rolled back.
    given_up: Option<AshError>,
    /// The transaction itself, and the savepoints that are open, the innermost last.
    levels: Vec<Level>,
    /// The number of the last savepoint. A number is never used again.
    last_level: u64,
    /// When the last statement ended.
    last_used: Instant,
    /// How long the server lets a statement run, as long as that is not known to have changed.
    statement_limit: Option<Duration>,
    /// What was written, for errors that only the `COMMIT` reports.
    written: Vec<Subject>,
    /// The rows that PostgreSQL had counted after the last statement, while somebody records.
    counted: Option<Counts>,
}
struct Level {
    number: u64,
    /// Why this level has to be rolled back.
    failed: Option<AshError>,
    /// Whether its body is done, so that nothing else can start in it.
    is_closing: bool,
    /// The number of writes whose results are not read yet. When that fails, the level has to be
    /// rolled back.
    unread: usize,
}
const WHOLE: u64 = 0;

impl Level {
    fn new(number: u64) -> Self {
        Level { number, failed: None, is_closing: false, unread: 0 }
    }
}
impl State {
    fn position(&self, level: u64) -> Option<usize> {
        self.levels.iter().position(|other| other.number == level)
    }
    /// Why nothing can be done any more in a level.
    fn failure(&self, level: u64) -> Option<AshError> {
        if let Some(error) = &self.given_up {
            return Some(error.clone());
        }
        match self.position(level) {
            Some(position) => {
                self.levels[..=position].iter().find_map(|level| level.failed.clone())
            }
            None => Some(has_ended()),
        }
    }
    /// Makes sure that a level is rolled back. The first error is kept.
    fn fail(&mut self, level: u64, error: &AshError) {
        if let Some(position) = self.position(level) {
            self.levels[position].failed.get_or_insert_with(|| error.clone());
        }
    }
}

fn open_transactions() -> Arc<OpenTransactions> {
    process::handle(OPEN).unwrap_or_default()
}
fn has_ended() -> AshError {
    AshError::framework("the transaction has already ended")
}
fn stands_still(patience: Duration) -> AshError {
    AshError::framework(format!(
        "could not use the transaction, because another thread has a nested one open, in which \
         nothing has happened for {patience:?}"
    ))
}

impl Transaction {
    /// Uses the connection, with the time that is left as a limit.
    fn execute<T>(
        &self,
        state: &mut State,
        f: impl FnOnce(&mut Client) -> Result<T, postgres::Error>,
        explain: impl FnOnce(postgres::Error) -> AshError,
    ) -> Result<T> {
        repo::check_can_wait();
        let State { connection, statement_limit, last_used, .. } = state;
        let client = connection.as_mut().ok_or_else(has_ended)?.client();
        let result = match self.limit.remaining()? {
            Some(remaining) if !is_about(*statement_limit, remaining) => {
                let limited = client.batch_execute(&limit_statements(remaining));
                limited.map(|()| *statement_limit = Some(remaining))
            }
            _ => Ok(()),
        };
        let result = result.and_then(|()| f(client));
        *last_used = Instant::now();
        result.map_err(|error| self.explain(error, explain))
    }
    /// The role or the database can have a stricter limit, and an administrator can cancel statements
    /// as well.
    fn explain(
        &self,
        error: postgres::Error,
        explain: impl FnOnce(postgres::Error) -> AshError,
    ) -> AshError {
        match error::is_canceled(&error) && self.limit.is_over() {
            true => self.limit.error().source(error),
            false => explain(error),
        }
    }
    fn command(&self, state: &mut State, command: &str) -> Result<()> {
        self.execute(state, |client| client.batch_execute(command), |e| error::explain(e, None))
    }
    /// Ends the transaction for all threads, and returns the connection if it was still open.
    fn end(&self, mut state: MutexGuard<'_, State>) -> Option<Pooled> {
        state.given_up.get_or_insert_with(has_ended);
        state.levels.clear();
        self.ended.notify_all();
        state.connection.take()
    }
}

/// An open transaction as a thread sees it.
#[derive(Clone)]
pub(crate) struct Scope {
    transaction: Arc<Transaction>,
    /// The innermost savepoint that the work of the thread is part of.
    level: u64,
}
impl Scope {
    /// The transaction that is open for a database in this thread.
    pub fn current(repo: Atom) -> Option<Scope> {
        open_transactions().iter().rfind(|scope| scope.transaction.repo == repo).cloned()
    }
    /// Why nothing can be done any more.
    pub fn failure(&self) -> Option<AshError> {
        self.transaction.state.lock().failure(self.level)
    }
    /// Makes sure that the whole transaction is rolled back. The first error is kept.
    pub fn give_up(&self, error: AshError) {
        self.transaction.state.lock().given_up.get_or_insert(error);
        self.transaction.ended.notify_all();
    }

    /// Waits until the connection can be used in this level, which is when no savepoint is open
    /// inside of it. A level that `closes` waits for what has begun, and lets nothing else begin.
    /// What has been written also has to be read by then.
    fn turn(&self, closes: bool) -> Result<MutexGuard<'_, State>> {
        let Transaction { state, ended, limit, patience, .. } = &*self.transaction;
        let started = Instant::now();
        let mut state = state.lock();
        loop {
            if let Some(error) = state.failure(self.level) {
                return Err(error);
            }
            let innermost = state.levels.len() - 1;
            let position = state.position(self.level).unwrap_or(innermost);
            if closes {
                state.levels[position].is_closing = true;
            } else if state.levels[position].is_closing {
                return Err(has_ended());
            }
            if position == innermost && !(closes && state.levels[position].unread > 0) {
                return Ok(state);
            }
            let left = patience.saturating_sub(state.last_used.max(started).elapsed());
            if left.is_zero() {
                return Err(stands_still(*patience));
            }
            let remaining = limit.remaining()?.unwrap_or(left);
            ended.wait_for(&mut state, remaining.min(left));
        }
    }
    /// Uses the connection. An error of `f` ends this level.
    fn run<T>(
        &self,
        text: &str,
        f: impl FnOnce(&mut Client) -> Result<T, postgres::Error>,
        subject: Option<&Subject>,
    ) -> Result<T> {
        self.run_in(&mut *self.turn(false)?, text, f, subject)
    }
    fn run_in<T>(
        &self,
        state: &mut State,
        text: &str,
        f: impl FnOnce(&mut Client) -> Result<T, postgres::Error>,
        subject: Option<&Subject>,
    ) -> Result<T> {
        let run =
            |state: &mut State| self.transaction.execute(state, f, |e| error::explain(e, subject));
        let result = match writes::is_recorded() {
            true => self.run_counted(state, text, run),
            false => run(state),
        };
        if let Err(error) = &result {
            state.fail(self.level, error);
        }
        if let Some(subject) = subject.filter(|subject| subject.writes())
            && !state.written.contains(subject)
        {
            state.written.push(*subject);
        }
        if subject.is_some_and(|subject| subject.any_table) {
            // It can have changed settings.
            state.statement_limit = None;
        }
        result
    }
    /// Tells whoever records which tables a statement has changed.
    fn run_counted<T>(
        &self,
        state: &mut State,
        text: &str,
        run: impl FnOnce(&mut State) -> Result<T>,
    ) -> Result<T> {
        let count = |state: &mut State| {
            self.transaction.execute(state, changes::count, |e| error::explain(e, None))
        };
        let before = match state.counted.take() {
            Some(before) => before,
            None => count(state)?,
        };
        let result = run(state)?;
        let after = count(state)?;
        changes::report(&before, &after, text);
        state.counted = Some(after);
        Ok(result)
    }
    /// [`Scope::run`] for a write. This level can not end before the [`Unread`] is dropped.
    fn run_unread<T>(
        &self,
        text: &str,
        f: impl FnOnce(&mut Client) -> Result<T, postgres::Error>,
        subject: &Subject,
    ) -> Result<(T, Unread<'_>)> {
        let mut state = self.turn(false)?;
        let result = self.run_in(&mut state, text, f, Some(subject))?;
        if let Some(position) = state.position(self.level) {
            state.levels[position].unread += 1;
        }
        Ok((result, Unread(self)))
    }
    /// [`Scope::run`] for something whose error does not end this level.
    fn try_run<T>(
        &self,
        text: &str,
        f: impl FnOnce(&mut Client) -> Result<T, postgres::Error>,
        subject: Option<&Subject>,
    ) -> Result<T> {
        // In one go, because helper threads must not use the transaction in between.
        let result = self.run(
            text,
            |client| {
                client.batch_execute("SAVEPOINT ash_try")?;
                let result = f(client);
                client.batch_execute(match result {
                    Ok(_) => "RELEASE SAVEPOINT ash_try",
                    Err(_) => "ROLLBACK TO SAVEPOINT ash_try; RELEASE SAVEPOINT ash_try",
                })?;
                Ok(result)
            },
            None,
        )?;
        result.map_err(|error| self.transaction.explain(error, |e| error::explain(e, subject)))
    }

    /// Commits the transaction. Nothing can use the connection in between of the `COMMIT` and the
    /// moment in which the transaction has ended for everybody.
    fn commit(&self) -> Result<()> {
        let mut state = self.turn(true)?;
        let written = std::mem::take(&mut state.written);
        let commit = |client: &mut Client| client.batch_execute("COMMIT");
        let result = self
            .transaction
            .execute(&mut state, commit, |error| error::explain_commit(error, &written));
        if let Err(error) = &result {
            state.fail(self.level, error);
            return result;
        }
        if let Some(mut connection) = self.transaction.end(state) {
            connection.in_transaction = false;
        }
        Ok(())
    }

    /// Runs `f` in a savepoint: when it fails, what it did is undone, and the transaction goes on.
    pub fn in_savepoint<T, E: From<AshError>>(
        &self,
        f: impl FnOnce() -> Result<T, E>,
    ) -> Result<T, E> {
        let savepoint = Savepoint::new(self)?;
        let result = {
            let _entered = Entered::new(savepoint.scope.clone());
            f()?
        };
        // Whatever `f` made of the error of a statement, the ones after it did not run.
        savepoint.release()?;
        Ok(result)
    }
}
/// The result of a write that is about to be read, by a thread that may use the transaction for that.
struct Unread<'a>(&'a Scope);
impl Unread<'_> {
    /// The result can not be read. What is reported as an error must not stay, whatever becomes of
    /// the error.
    fn fail(&self, error: &AshError) {
        self.0.transaction.state.lock().fail(self.0.level, error);
    }
}
impl Drop for Unread<'_> {
    fn drop(&mut self) {
        let Scope { transaction, level } = self.0;
        let mut state = transaction.state.lock();
        if let Some(position) = state.position(*level) {
            state.levels[position].unread -= 1;
        }
        drop(state);
        transaction.ended.notify_all();
    }
}
/// The name of a savepoint.
fn savepoint_name(level: u64) -> String {
    format!("ash_{level}")
}
/// A savepoint that is rolled back when it is dropped, also by a panic.
struct Savepoint {
    scope: Scope,
    is_released: bool,
}
impl Savepoint {
    fn new(around: &Scope) -> Result<Self> {
        let transaction = &around.transaction;
        let mut state = around.turn(false)?;
        let level = state.last_level + 1;
        let command = format!("SAVEPOINT {}", savepoint_name(level));
        if let Err(error) = transaction.command(&mut state, &command) {
            state.fail(around.level, &error);
            return Err(error);
        }
        state.last_level = level;
        state.levels.push(Level::new(level));
        let scope = Scope { transaction: transaction.clone(), level };
        Ok(Savepoint { scope, is_released: false })
    }
    fn release(mut self) -> Result<()> {
        let Scope { transaction, level } = &self.scope;
        let mut state = self.scope.turn(true)?;
        transaction
            .command(&mut state, &format!("RELEASE SAVEPOINT {}", savepoint_name(*level)))?;
        state.levels.pop();
        drop(state);
        transaction.ended.notify_all();
        self.is_released = true;
        Ok(())
    }
}
impl Drop for Savepoint {
    /// Going back to a savepoint also undoes the ones inside of it, so that nobody has to be waited
    /// for.
    fn drop(&mut self) {
        if self.is_released {
            return;
        }
        let Scope { transaction, level } = &self.scope;
        let mut state = transaction.state.lock();
        // Something around it can have been rolled back already.
        let Some(position) = state.position(*level) else { return };
        state.levels.truncate(position);
        if let Some(connection) = &mut state.connection {
            let name = savepoint_name(*level);
            let undo = format!("ROLLBACK TO SAVEPOINT {name}; RELEASE SAVEPOINT {name}");
            // Without the savepoint, the transaction has nothing to go back to.
            if let Err(error) = connection.client().batch_execute(&undo) {
                state.given_up.get_or_insert(error::explain(error, None));
            }
            state.last_used = Instant::now();
            // Settings go back as well.
            state.statement_limit = None;
        }
        drop(state);
        transaction.ended.notify_all();
    }
}

/// How much longer than the time that is left a statement may run. Without this, the limit would have
/// to be sent before each statement, which takes as long as the statement itself.
const TOLERANCE: Duration = Duration::from_millis(10);
/// Whether a limit that the server already has is good enough for the time that is left.
fn is_about(limit: Option<Duration>, remaining: Duration) -> bool {
    limit.is_some_and(|limit| limit.saturating_sub(remaining) <= TOLERANCE)
}
/// Limits every statement until the end of the transaction. A stricter limit that the role or the
/// database has stays.
fn limit_statements(remaining: Duration) -> String {
    // Zero means no limit. Several statements can not be sent together with parameters, but this
    // is only a number.
    let milliseconds = i64::try_from(remaining.as_millis()).unwrap_or(i64::MAX).saturating_add(1);
    let milliseconds = milliseconds.min(i32::MAX.into());
    format!(
        "SELECT set_config('statement_timeout', least(nullif(extract(epoch FROM \
         current_setting('statement_timeout')::interval) * 1000, 0), {milliseconds})::bigint::text, \
         true)"
    )
}

/// A transaction that is rolled back when it is dropped before it was committed, also by a panic.
struct Running(Scope);
impl Running {
    fn start(repo: Atom, limit: Limit) -> Result<Self> {
        let pool = Repo::find(repo)?;
        let mut connection = pool.get(&limit)?;
        let remaining = limit.remaining()?;
        let begin = match remaining {
            Some(remaining) => format!("BEGIN; {}", limit_statements(remaining)),
            None => "BEGIN".to_owned(),
        };
        // A connection that is in the middle of this is not used again.
        connection.in_transaction = true;
        connection.client().batch_execute(&begin).map_err(|e| error::explain(e, None))?;
        let state = State {
            connection: Some(connection),
            given_up: None,
            levels: vec![Level::new(WHOLE)],
            last_level: WHOLE,
            last_used: Instant::now(),
            statement_limit: remaining,
            written: vec![],
            counted: None,
        };
        let transaction = Transaction {
            repo,
            limit,
            patience: pool.patience(),
            state: Mutex::new(state),
            ended: Condvar::new(),
        };
        Ok(Running(Scope { transaction: Arc::new(transaction), level: WHOLE }))
    }
}
impl Drop for Running {
    /// The connection is closed when that does not work.
    fn drop(&mut self) {
        let transaction = &self.0.transaction;
        if let Some(mut connection) = transaction.end(transaction.state.lock()) {
            connection.in_transaction = connection.client().batch_execute("ROLLBACK").is_err();
        }
    }
}

/// Makes the work of this thread a part of a scope until it is dropped.
struct Entered(Arc<OpenTransactions>);
impl Entered {
    fn new(scope: Scope) -> Self {
        let before = open_transactions();
        let mut open = (*before).clone();
        open.push(scope);
        process::put_handle(OPEN, Arc::new(open));
        Entered(before)
    }
}
impl Drop for Entered {
    fn drop(&mut self) {
        process::put_handle(OPEN, self.0.clone());
    }
}

/// Runs `body` in a new transaction, or in a savepoint of the one that is open, whose timeout goes
/// on.
pub(crate) fn run(
    resource: Resource,
    repo: Atom,
    body: TransactionBody<'_>,
    timeout: Option<u64>,
    reason: &TransactionReason,
) -> Result<()> {
    let run_body = &mut || match body() {
        TransactionOutcome::Commit => Ok(()),
        TransactionOutcome::Rollback(error) => Err(error),
    };
    if let Some(scope) = Scope::current(repo) {
        return scope.in_savepoint(run_body);
    }
    let metadata = |name| reason.metadata.get_atom(name);
    let name = match (metadata("resource"), metadata("action")) {
        (Some(resource), Some(Value::Atom(action))) => format!("{resource:?}.{action}"),
        _ => format!("{resource:?}"),
    };
    let running = Running::start(repo, Limit::new(name, timeout))?;
    {
        let _entered = Entered::new(running.0.clone());
        run_body()?;
    }
    running.0.commit()
}
/// Runs several statements so that all of them have an effect, or none.
pub(crate) fn atomically<T>(
    resource: Resource,
    repo: Atom,
    f: impl FnMut() -> DlResult<T>,
) -> DlResult<T> {
    match Scope::current(repo) {
        Some(scope) => scope.in_savepoint(f),
        // This way, Ash knows about the transaction, and actions that run inside of it join it.
        None => data_layer::transaction(&[resource], None, &TransactionReason::custom(), f),
    }
}

/// A statement with its parameters.
#[derive(Clone, Debug, Default)]
pub(crate) struct Statement {
    pub text: String,
    pub params: Vec<Param>,
    /// The types of the columns that it returns.
    pub columns: Vec<SqlType>,
    /// Whether an error is to be expected, such as a division by zero. It does not end the
    /// transaction then.
    pub can_fail: bool,
}
/// The most parameters that a statement can have.
pub(crate) const MAX_PARAMS: usize = u16::MAX as usize;

/// The server would not understand more parameters, and close the connection.
pub(crate) fn check_count(params: usize) -> Result<()> {
    if params <= MAX_PARAMS {
        return Ok(());
    }
    Err(AshError::framework(format!(
        "a statement can not have {params} values, because PostgreSQL only allows {MAX_PARAMS}"
    )))
}
/// Runs a statement in the transaction that is open, whose level an error ends, or alone on a
/// connection of the pool.
pub(crate) fn run_statement<T>(
    repo: Atom,
    subject: &Subject,
    text: &str,
    f: impl FnOnce(&mut Client) -> Result<T, postgres::Error>,
) -> Result<T> {
    if let Some(scope) = Scope::current(repo) {
        return scope.run(text, f, Some(subject));
    }
    if writes::is_recorded() && changes::can_be_counted(text) {
        let running = Running::start(repo, Limit::none())?;
        let result = running.0.run(text, f, Some(subject))?;
        running.0.commit()?;
        return Ok(result);
    }
    let mut connection = Repo::find(repo)?.get(&Limit::none())?;
    connection.run(f).map_err(|error| error::explain(error, Some(subject)))
}

impl Statement {
    /// Runs the statement, and reads the rows that it returns. `subject` tells what errors are about.
    pub fn run(&self, repo: Atom, subject: &Subject) -> Result<Vec<Vec<Value>>> {
        check_count(self.params.len())?;
        let query = |client: &mut Client| self.query(client);
        let rows = match Scope::current(repo).filter(|_| self.can_fail) {
            Some(scope) => scope.try_run(&self.text, query, Some(subject))?,
            None => run_statement(repo, subject, &self.text, query)?,
        };
        self.read_all(&rows)
    }
    /// Runs a statement that writes, and makes something of the rows that it returns. When that
    /// fails, nothing was written. A statement of which it is known that this `can_not_fail` does not
    /// need a transaction for it, which would keep its locks until two more messages have arrived.
    pub fn write<T>(
        &self,
        repo: Atom,
        subject: &Subject,
        can_not_fail: bool,
        finish: impl FnOnce(Vec<Vec<Value>>) -> Result<T>,
    ) -> Result<T> {
        check_count(self.params.len())?;
        if let Some(scope) = Scope::current(repo) {
            return self.write_in(&scope, subject, finish);
        }
        if can_not_fail {
            return finish(self.run(repo, subject)?);
        }
        let running = Running::start(repo, Limit::none())?;
        let result = self.write_in(&running.0, subject, finish)?;
        running.0.commit()?;
        Ok(result)
    }
    fn write_in<T>(
        &self,
        scope: &Scope,
        subject: &Subject,
        finish: impl FnOnce(Vec<Vec<Value>>) -> Result<T>,
    ) -> Result<T> {
        let (rows, unread) = scope.run_unread(&self.text, |client| self.query(client), subject)?;
        self.read_all(&rows).and_then(finish).inspect_err(|error| unread.fail(error))
    }
    fn query(&self, client: &mut Client) -> Result<Vec<postgres::Row>, postgres::Error> {
        let params: Vec<(&(dyn ToSql + Sync), Type)> = self
            .params
            .iter()
            .map(|param| (param as &(dyn ToSql + Sync), param.type_.wire()))
            .collect();
        client.query_typed(&self.text, &params)
    }
    fn read_all(&self, rows: &[postgres::Row]) -> Result<Vec<Vec<Value>>> {
        rows.iter().map(|row| self.read(row)).collect()
    }
    fn read(&self, row: &postgres::Row) -> Result<Vec<Value>> {
        let read = |(index, type_): (usize, &SqlType)| {
            let raw = row.try_get::<_, Option<Raw<'_>>>(index).map_err(AshError::from_std)?;
            let Some(raw) = raw else { return Ok(Value::Nil) };
            raw.read(type_).map_err(|error| {
                AshError::unknown(format!(
                    "could not read a value of the type {}: {error}",
                    type_.name()
                ))
            })
        };
        self.columns.iter().enumerate().map(read).collect()
    }
}
