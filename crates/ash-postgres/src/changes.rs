//! Which tables a statement has really changed, for [`ash::writes`].
//!
//! PostgreSQL counts the rows that a transaction writes. Those of triggers, functions and references are
//! among them, and it does not matter how the statement was made. Only a recording asks for these numbers.

use crate::sql::{Words, begins_with};
use ash::writes;
use postgres::Client;
use std::collections::HashMap;

/// The rows that were written so far, by table. A partition is a table of its own, with the name of the one
/// that it belongs to.
pub(crate) type Counts = HashMap<Table, i64>;
#[derive(Clone, PartialEq, Eq, Hash)]
pub(crate) struct Table {
    name: String,
    partition_of: Option<String>,
}

/// The numbers can contain those of transactions before this one, so only what is added to them counts.
pub(crate) fn count(client: &mut Client) -> Result<Counts, postgres::Error> {
    // The schema is only a part of the name when the table is not found without it.
    const COUNTS: &str = "\
        WITH counts AS ( \
            SELECT relid::regclass AS own, pg_partition_root(relid::regclass) AS root, \
                n_tup_ins + n_tup_upd + n_tup_del AS written \
            FROM pg_stat_xact_user_tables \
        ), names AS ( \
            SELECT c.oid, CASE WHEN pg_table_is_visible(c.oid) THEN '' ELSE n.nspname || '.' END || c.relname AS name \
            FROM pg_class c JOIN pg_namespace n ON n.oid = c.relnamespace WHERE c.relpersistence <> 't' \
        ) \
        SELECT own.name, root.name, written FROM counts \
        JOIN names own ON own.oid = counts.own \
        LEFT JOIN names root ON root.oid = counts.root AND counts.root <> counts.own \
        WHERE written > 0";
    let rows = client.query(COUNTS, &[])?;
    let table = |row: &postgres::Row| Table { name: row.get(0), partition_of: row.get(1) };
    Ok(rows.iter().map(|row| (table(row), row.get(2))).collect())
}
/// Tells whoever records what a statement has done.
pub(crate) fn report(before: &Counts, after: &Counts, statement: &str) {
    for (table, _) in after.iter().filter(|(table, count)| before.get(table) != Some(count)) {
        let named = [Some(&table.name), table.partition_of.as_ref()];
        let named = named.into_iter().flatten().find(|name| mentions(statement, name));
        let name = named.or(table.partition_of.as_ref()).unwrap_or(&table.name);
        writes::wrote_table(name, statement, named.is_none());
    }
    // These rows are not counted.
    truncated(statement).for_each(|table| writes::wrote_table(table, statement, false));
}
/// Whether a statement can run in a transaction of its own, so that it can be counted what it writes. A procedure
/// can end transactions, and `VACUUM` and the like refuse to be in one.
pub(crate) fn can_be_counted(statement: &str) -> bool {
    const COUNTED: [&str; 7] =
        ["SELECT", "WITH", "INSERT", "UPDATE", "DELETE", "MERGE", "TRUNCATE"];
    COUNTED.iter().any(|word| begins_with(statement, word))
}

/// Whether a statement has the name of a table in it, with or without its schema.
fn mentions(statement: &str, table: &str) -> bool {
    let name = table.rsplit('.').next().unwrap_or(table).to_lowercase();
    let text = statement.to_lowercase();
    let is_part = |char: char| char.is_alphanumeric() || char == '_' || char == '$';
    text.match_indices(&name).any(|(start, _)| {
        let (before, after) = (&text[..start], &text[start + name.len()..]);
        !before.ends_with(is_part) && !after.starts_with(is_part)
    })
}
fn truncated(statement: &str) -> impl Iterator<Item = String> {
    let is_it = begins_with(statement, "TRUNCATE");
    let tables = statement.split(',').filter(move |_| is_it);
    tables.filter_map(|part| {
        let part = part.replace('"', "");
        let mut words = Words(&part);
        let is_name = |word: &&str| {
            !["TRUNCATE", "TABLE", "ONLY"].iter().any(|other| word.eq_ignore_ascii_case(other))
        };
        words.find(is_name).map(str::to_owned)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_table_is_found_in_a_statement() {
        assert!(mentions("UPDATE \"billing\".\"Wallets\" SET energy = 0", "billing.Wallets"));
        assert!(mentions("delete from wallets", "wallets"));
        assert!(!mentions("UPDATE wallets_old SET energy = 0", "wallets"));
        assert!(!mentions("SELECT close_month($1)", "months"));
    }
    #[test]
    fn a_statement_can_empty_several_tables() {
        let tables = |statement| truncated(statement).collect::<Vec<_>>();
        assert_eq!(tables("TRUNCATE TABLE ONLY \"a\", shop.b CASCADE"), ["a", "shop.b"]);
        assert_eq!(tables("-- now\ntruncate c restart identity"), ["c"]);
        assert!(tables("SELECT a, b FROM c").is_empty());
    }
}
