//! Statements that an application writes itself: [`Postgres::query`] and [`Postgres::execute`].
//!
//! They run like the ones of the data layer. What would end the transaction, or stay on the
//! connection for whoever uses it next, is refused before it is sent. That only looks at the words that
//! a statement begins with, since these decide what it is, and the protocol takes one statement at a
//! time: PostgreSQL itself refuses `SELECT 1; COMMIT`.

use crate::Postgres;
use crate::error::Subject;
use crate::transaction::{check_count, run_statement};
use ash::error::Result;
use ash::{AshError, Resource};
use postgres::types::ToSql;
use postgres::{Client, Row};

impl Postgres {
    /// Runs a statement of your own, and returns its rows. For what expressions, even with a
    /// `fragment`, can not say.
    ///
    /// The resource only names the [database](crate::Repo). When a transaction of it is open, as in an
    /// action or in `ash::transact`, the statement is a part of it: it sees what was written before,
    /// and is rolled back with the rest. An error rolls the transaction back, whatever becomes of the
    /// error. Otherwise, the statement runs alone on a connection of the pool.
    ///
    /// ```no_run
    /// # use ash::prelude::*;
    /// # use ash_postgres::Postgres;
    /// # fn example(entries: Resource, month: &str) -> ash::Result<()> {
    /// let sql = "SELECT account, sum(amount)::bigint FROM entries WHERE month = $1 GROUP BY account";
    /// for row in Postgres::query(entries, sql, &[&month])? {
    ///     let (account, total): (String, i64) = (row.get(0), row.get(1));
    ///     println!("{account}: {total}");
    /// }
    /// # Ok(())
    /// # }
    /// ```
    ///
    /// The parameters and the rows are those of the crate `postgres`, whose features decide which types
    /// they can have. Send every value as a parameter, and never as a part of the text.
    ///
    /// Nothing of Ash knows about the statement: no policy, tenant, validation or notification.
    ///
    /// # Errors
    ///
    /// `BEGIN`, `COMMIT`, `SAVEPOINT` and everything else that starts or ends transactions is refused,
    /// and so is `SET` without `LOCAL` and what else would stay on the connection of the pool. The guide
    /// `docs/postgres.md` has the whole list, and says what is not recognized.
    ///
    /// # Panics
    ///
    /// In async code, like all calls that need the database. See [Async programs](crate#async-programs).
    pub fn query(
        resource: impl Into<Resource>,
        sql: &str,
        params: &[&(dyn ToSql + Sync)],
    ) -> Result<Vec<Row>> {
        run(resource.into(), sql, params, |client| client.query(sql, params))
    }
    /// Runs a statement of your own like [`Postgres::query`], and returns how many rows it has written,
    /// or read when it only reads.
    ///
    /// ```no_run
    /// use ash::prelude::*;
    /// use ash_postgres::Postgres;
    ///
    /// resource! {
    ///     pub Month, domain: Books, data_layer: Postgres;
    ///     postgres { table "months" }
    ///     attributes {
    ///         attribute :name, :string, primary_key?: true, allow_nil?: false, public?: true
    ///         attribute :entries, :integer, public?: true
    ///     }
    ///     actions {
    ///         defaults [:read, create: :*]
    ///         action :close {
    ///             argument :name, :string, allow_nil?: false
    ///             transaction? true
    ///             run |input, _| {
    ///                 let name = input.get_argument("name").to_string();
    ///                 let sql = "UPDATE entries SET closed = true WHERE month = $1 AND NOT closed";
    ///                 let closed = Postgres::execute(Month, sql, &[&name])? as i64;
    ///                 // When this fails, no entry is closed.
    ///                 ash::create_input(Month, map! { name: name, entries: closed }, ())?;
    ///                 Ok(())
    ///             }
    ///         }
    ///     }
    /// }
    /// domain! { pub Books; resources { resource Month } }
    /// # fn main() {}
    /// ```
    ///
    /// The violation of a constraint of the table of the resource is an error of its fields, as in an
    /// action. Any other error has the message of PostgreSQL.
    pub fn execute(
        resource: impl Into<Resource>,
        sql: &str,
        params: &[&(dyn ToSql + Sync)],
    ) -> Result<u64> {
        run(resource.into(), sql, params, |client| client.execute(sql, params))
    }
}
fn run<T>(
    resource: Resource,
    sql: &str,
    params: &[&(dyn ToSql + Sync)],
    f: impl FnOnce(&mut Client) -> Result<T, postgres::Error>,
) -> Result<T> {
    check(sql)?;
    check_count(params.len())?;
    run_statement(Postgres::repo(resource), &Subject::sql(resource), sql, f)
}

const TRANSACTION: &str = "Ash starts and ends transactions itself. Use `ash::transact`, or \
                           `transaction? true` in an action";
const SETTING: &str = "the setting would stay on the connection, which others use after this. Use \
                       `SET LOCAL` in a transaction";
const SESSION: &str = "it would change the connection, which others use after this";

/// Refuses what Ash has to know about. The error does not quote the statement.
fn check(sql: &str) -> Result<()> {
    let mut words = Words(sql).map(str::to_ascii_uppercase);
    let words: [String; 3] = std::array::from_fn(|_| words.next().unwrap_or_default());
    let words = words.each_ref().map(String::as_str);
    let reason = match words {
        ["BEGIN" | "START" | "COMMIT" | "END" | "ROLLBACK" | "ABORT", ..]
        | ["SAVEPOINT" | "RELEASE", ..]
        | ["PREPARE" | "SET", "TRANSACTION", _]
        | ["SET", "LOCAL", "TRANSACTION"] => TRANSACTION,
        // These end with the transaction.
        ["SET", "LOCAL" | "CONSTRAINTS", _] => return Ok(()),
        ["SET", ..] => SETTING,
        // The client has statements of its own, which it would look for in vain.
        ["DEALLOCATE", "ALL", _] | ["DEALLOCATE", "PREPARE", "ALL"] => SESSION,
        ["RESET" | "DISCARD" | "LISTEN" | "UNLISTEN", ..] => SESSION,
        _ => return Ok(()),
    };
    let name = match words {
        [first, "TRANSACTION", _] => format!("{first} TRANSACTION"),
        [first, ..] => first.to_owned(),
    };
    Err(AshError::framework(format!(
        "`{name}` can not be run as a statement of your own: {reason}"
    )))
}

/// The words that a statement begins with, up to the first thing that is none, such as a text or a
/// parenthesis. A name with a schema is one word, so that the setting `local.name` is not `LOCAL`.
pub(crate) struct Words<'a>(pub &'a str);
impl<'a> Iterator for Words<'a> {
    type Item = &'a str;
    fn next(&mut self) -> Option<&'a str> {
        let rest = skip_blank(self.0);
        let is_part =
            |char: char| char.is_alphanumeric() || !char.is_ascii() || "_$.".contains(char);
        let (word, rest) = rest.split_at(rest.find(|c| !is_part(c)).unwrap_or(rest.len()));
        self.0 = rest;
        Some(word).filter(|word| !word.is_empty())
    }
}
pub(crate) fn begins_with(sql: &str, word: &str) -> bool {
    Words(sql).next().is_some_and(|first| first.eq_ignore_ascii_case(word))
}
/// Skips whitespace, comments and empty statements.
fn skip_blank(mut sql: &str) -> &str {
    loop {
        sql = sql.trim_start_matches(|char: char| char.is_whitespace() || char == ';');
        sql = match sql {
            _ if sql.starts_with("--") => sql.find(['\n', '\r']).map_or("", |end| &sql[end..]),
            _ if sql.starts_with("/*") => skip_comment(sql),
            _ => return sql,
        };
    }
}
/// Comments of this kind can contain others.
fn skip_comment(mut sql: &str) -> &str {
    let mut depth = 0;
    while let Some(char) = sql.chars().next() {
        let length = match sql {
            _ if sql.starts_with("/*") => {
                depth += 1;
                2
            }
            _ if sql.starts_with("*/") => {
                depth -= 1;
                2
            }
            _ => char.len_utf8(),
        };
        sql = &sql[length..];
        if depth == 0 {
            break;
        }
    }
    sql
}
