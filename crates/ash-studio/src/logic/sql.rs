//! What an SQL statement does, clause by clause.

use super::compact;
use crate::blueprint::{Node, NodeKind};
use crate::known::Known;
use crate::phrases::{self, Phrase, all};
use sqlparser::ast::{
    ConflictTarget, Expr, FromTable, GroupByExpr, InTarget, Insert, JoinOperator, LimitClause,
    ObjectName, OnConflictAction, OnInsert, OrderByKind, Query, Select, SetExpr, Statement,
    TableFactor, TableObject, TableWithJoins, Update, UpdateTableFromKind, Visit, Visitor,
};
use sqlparser::dialect::{Dialect, GenericDialect, PostgreSqlDialect, SQLiteDialect};
use sqlparser::parser::Parser;
use std::fmt::Display;
use std::ops::ControlFlow;

/// What `CREATE`, `ALTER` and `DROP` are about.
const OBJECTS: [&str; 19] = [
    "TABLE",
    "INDEX",
    "VIEW",
    "FUNCTION",
    "PROCEDURE",
    "TRIGGER",
    "TYPE",
    "SCHEMA",
    "SEQUENCE",
    "EXTENSION",
    "ROLE",
    "USER",
    "DATABASE",
    "POLICY",
    "MATERIALIZED",
    "TEMP",
    "TEMPORARY",
    "UNIQUE",
    "OR",
];
/// Whether a text is probably a statement, and not a sentence that begins with "Update".
pub(super) fn is_sql(text: &str) -> bool {
    let text = without_comments(text);
    let mut words = text.split(|char: char| char.is_whitespace() || char == '(');
    let first = words.find(|word| !word.is_empty()).unwrap_or_default();
    let has = |word: &str| text.split_whitespace().any(|other| other.eq_ignore_ascii_case(word));
    let is_statement = match first.to_ascii_uppercase().as_str() {
        "SELECT" => {
            // `SELECT 1`
            let second = words.find(|word| !word.is_empty()).unwrap_or_default();
            has("FROM")
                || text.contains('(')
                || second.starts_with(|c: char| c.is_ascii_digit() || c == '$')
        }
        "WITH" => has("FROM") || text.contains('('),
        "INSERT" | "MERGE" => has("INTO"),
        "DELETE" => has("FROM"),
        "UPDATE" => has("SET"),
        "TRUNCATE" | "LOCK" => has("TABLE"),
        "CREATE" | "ALTER" | "DROP" => OBJECTS.iter().any(|what| has(what)),
        "REFRESH" => has("MATERIALIZED"),
        "CALL" => text.contains('('),
        "COPY" => has("FROM") || has("TO"),
        "DO" => text.contains('$') || text.contains('\''),
        "GRANT" | "REVOKE" => has("TO") || has("FROM"),
        _ => return false,
    };
    // `Select a wallet from the list` is a sentence, and `Select * From wallets` is none.
    let is_shouted = first.chars().all(|char| char.is_ascii_uppercase());
    let has_sign = || {
        let is_small = first.chars().all(|char| char.is_ascii_lowercase());
        is_small || text.contains(['*', '=', '(', ';', '$'])
    };
    is_statement && (is_shouted || has_sign() && parse(&without_places(&text).0).is_some())
}
/// Whether a text is the beginning of a statement, which other code goes on with. Nobody writes a sentence like that.
pub(super) fn begins_sql(text: &str) -> bool {
    let text = without_comments(text);
    let words: Vec<&str> = text.split_whitespace().collect();
    let is_open = text.ends_with(char::is_whitespace);
    match words[..] {
        [
            "SELECT" | "INSERT" | "UPDATE" | "DELETE" | "MERGE" | "TRUNCATE" | "CREATE" | "ALTER"
            | "DROP",
        ] => is_open,
        ["SELECT" | "WITH", second, ..] => !second.starts_with('/'),
        ["INSERT" | "MERGE", second, ..] => second == "INTO",
        ["DELETE", second, ..] => second == "FROM",
        // The name of a table, and maybe a short one for it
        ["UPDATE" | "TRUNCATE", second, ..] => words.len() < 4 && !second.starts_with('/'),
        ["CREATE" | "ALTER" | "DROP", second, ..] => OBJECTS.contains(&second),
        _ => false,
    }
}
fn without_comments(text: &str) -> String {
    let mut whole = String::new();
    let mut rest = text;
    while let Some((before, after)) = rest.split_once("/*") {
        whole.push_str(before);
        whole.push(' ');
        rest = after.split_once("*/").map_or("", |(_, after)| after);
    }
    whole.push_str(rest);
    let lines = whole.split('\n').map(|line| line.split("--").next().unwrap_or_default());
    lines.collect::<Vec<_>>().join("\n")
}
/// PostgreSQL first, and then what others write, such as `?` for a value.
fn parse(text: &str) -> Option<Vec<Statement>> {
    let dialects: [&dyn Dialect; 3] =
        [&PostgreSqlDialect {}, &GenericDialect {}, &SQLiteDialect {}];
    let mut parsed =
        dialects.into_iter().filter_map(|dialect| Parser::parse_sql(dialect, text).ok());
    parsed.find(|statements| !statements.is_empty())
}

/// The statements in a text. `{}` and `{name}` are places that `format!` fills in, when it `is_format`.
pub(super) fn statements(known: &Known, text: &str, is_format: bool) -> Vec<Node> {
    let (readable, is_dynamic) = match is_format {
        true => without_places(text),
        false => (text.to_owned(), false),
    };
    let mut nodes: Vec<Node> = match parse(&readable) {
        Some(statements) => {
            statements.iter().map(|statement| self::statement(known, statement)).collect()
        }
        None => vec![Node::new(NodeKind::Unseen, phrases::SQL_UNCLEAR).code(compact(text))],
    };
    if is_dynamic && let Some(first) = nodes.first_mut() {
        let note = Node::new(NodeKind::Unseen, phrases::SQL_AT_RUNTIME);
        *first = std::mem::replace(first, note.clone()).inside(None, vec![note]);
    }
    nodes
}
/// Makes names of the places that `format!` fills in, so that the rest can be read.
fn without_places(text: &str) -> (String, bool) {
    let (mut out, mut rest, mut is_dynamic) = (String::new(), text, false);
    while let Some(start) = rest.find(['{', '}']) {
        out.push_str(&rest[..start]);
        let tail = &rest[start..];
        if let Some(after) = tail.strip_prefix("{{").or_else(|| tail.strip_prefix("}}")) {
            out.push(tail.chars().next().unwrap_or_default());
            rest = after;
            continue;
        }
        // A sentence can have one that nothing closes.
        let Some(end) = tail.find('}').filter(|_| tail.starts_with('{')) else {
            rest = tail;
            break;
        };
        let name = tail[1..end].split(':').next().unwrap_or_default().trim();
        // As a name in quotes, it fits wherever a table, a column or a value does.
        out.push_str(&format!("\"{{{name}}}\""));
        is_dynamic = true;
        rest = &tail[end + 1..];
    }
    out.push_str(rest);
    (out, is_dynamic)
}

fn statement(known: &Known, statement: &Statement) -> Node {
    match statement {
        Statement::Query(query) => {
            let clauses = self::query(known, query);
            let tables = tables_of(query);
            let title = match tables.is_empty() {
                true => phrases::SQL_OTHER.into(),
                false => phrases::SQL_READ.with([("tables", all(&tables))]),
            };
            linked(known, Node::new(NodeKind::Sql, title), &tables, "reads").inside(None, clauses)
        }
        Statement::Insert(insert) => self::insert(known, insert),
        Statement::Update(update) => self::update(known, update),
        Statement::Delete(delete) => {
            let from = match &delete.from {
                FromTable::WithFromKeyword(from) | FromTable::WithoutKeyword(from) => from,
            };
            let table = from.first().map(|table| table_name(&table.relation)).unwrap_or_default();
            let mut clauses = vec![];
            for table in delete.using.iter().flatten() {
                add_table(known, table, true, &mut clauses);
            }
            clauses.extend(where_(known, delete.selection.as_ref()));
            clauses.extend(returning(delete.returning.as_deref()));
            written(known, phrases::SQL_DELETE, &table, "destroys").inside(None, clauses)
        }
        // The whole statement is shown, with all of its tables.
        other => Node {
            writes: relations(other),
            ..Node::new(NodeKind::Sql, phrases::SQL_OTHER).code(shown(other))
        },
    }
}
fn shown(part: impl Display) -> String {
    compact(&part.to_string().replace("\"{", "{").replace("}\"", "}"))
}
fn clause(title: Phrase, code: impl Display) -> Node {
    Node::new(NodeKind::Clause, title).code(shown(code))
}
fn list(parts: impl IntoIterator<Item = impl Display>) -> String {
    parts.into_iter().map(|part| part.to_string()).collect::<Vec<_>>().join(", ")
}
fn written(known: &Known, title: Phrase, table: &str, label: &'static str) -> Node {
    let title = title.with([("table", table.into())]);
    let node = Node { writes: vec![table.to_owned()], ..Node::new(NodeKind::Sql, title) };
    linked(known, node, &[table.to_owned()], label)
}
/// Links the resources that keep their records in the tables.
fn linked(known: &Known, node: Node, tables: &[String], label: &'static str) -> Node {
    let links = tables.iter().filter_map(|table| known.of_table(table, label)).collect();
    Node { links, ..node }
}

/// The names of tables without those that the query makes itself.
fn tables_of(query: &Query) -> Vec<String> {
    relations(query)
}
fn relations(part: &impl Visit) -> Vec<String> {
    struct Tables {
        found: Vec<String>,
        own: Vec<String>,
    }
    impl Visitor for Tables {
        type Break = ();
        fn pre_visit_relation(&mut self, name: &ObjectName) -> ControlFlow<()> {
            let name = plain(name);
            if !self.found.contains(&name) {
                self.found.push(name);
            }
            ControlFlow::Continue(())
        }
        fn pre_visit_query(&mut self, query: &Query) -> ControlFlow<()> {
            let made = query.with.iter().flat_map(|with| &with.cte_tables);
            self.own.extend(made.map(|made| made.alias.name.value.clone()));
            ControlFlow::Continue(())
        }
    }
    let mut tables = Tables { found: vec![], own: vec![] };
    let _ = part.visit(&mut tables);
    tables.found.retain(|table| !tables.own.contains(table));
    tables.found
}
fn plain(name: &ObjectName) -> String {
    let parts = name.0.iter().map(|part| match part.as_ident() {
        Some(ident) => ident.value.clone(),
        None => part.to_string(),
    });
    parts.collect::<Vec<_>>().join(".")
}
fn table_name(table: &TableFactor) -> String {
    match table {
        TableFactor::Table { name, .. } => plain(name),
        TableFactor::Derived { alias, .. } => {
            alias.as_ref().map(|alias| alias.name.value.clone()).unwrap_or_default()
        }
        other => shown(other),
    }
}

fn query(known: &Known, query: &Query) -> Vec<Node> {
    let mut nodes = vec![];
    for made in query.with.iter().flat_map(|with| &with.cte_tables) {
        let title = phrases::SQL_FIRST.with([("name", made.alias.name.value.as_str().into())]);
        nodes
            .push(Node::new(NodeKind::Clause, title).inside(None, self::query(known, &made.query)));
    }
    body(known, &query.body, &mut nodes);
    if let Some(order) = &query.order_by {
        nodes.push(match &order.kind {
            OrderByKind::Expressions(by) => clause(phrases::SQL_SORT, list(by)),
            OrderByKind::All(_) => clause(phrases::SQL_SORT, "all"),
        });
    }
    match &query.limit_clause {
        Some(LimitClause::LimitOffset { limit, offset, .. }) => {
            nodes.extend(limit.as_ref().map(|limit| clause(phrases::SQL_LIMIT, limit)));
            nodes.extend(offset.as_ref().map(|offset| clause(phrases::SQL_OFFSET, &offset.value)));
        }
        Some(LimitClause::OffsetCommaLimit { offset, limit }) => {
            nodes.push(clause(phrases::SQL_OFFSET, offset));
            nodes.push(clause(phrases::SQL_LIMIT, limit));
        }
        None => {}
    }
    if let Some(fetch) = &query.fetch {
        nodes.extend(fetch.quantity.as_ref().map(|limit| clause(phrases::SQL_LIMIT, limit)));
    }
    if !query.locks.is_empty() {
        let locks = query.locks.iter().map(ToString::to_string).collect::<Vec<_>>().join(" ");
        nodes.push(clause(phrases::SQL_LOCK, locks));
    }
    nodes
}
fn body(known: &Known, body: &SetExpr, nodes: &mut Vec<Node>) {
    match body {
        SetExpr::Select(select) => self::select(known, select, nodes),
        SetExpr::Query(inner) => nodes.extend(query(known, inner)),
        SetExpr::SetOperation { op, set_quantifier, left, right } => {
            self::body(known, left, nodes);
            let mut others = vec![];
            self::body(known, right, &mut others);
            let how = format!("{op} {set_quantifier}");
            nodes.push(clause(phrases::SQL_COMBINE, how.trim()).inside(None, others));
        }
        SetExpr::Values(values) => nodes.push(clause(phrases::SQL_VALUES, values)),
        SetExpr::Insert(statement) | SetExpr::Update(statement) | SetExpr::Delete(statement) => {
            nodes.push(self::statement(known, statement));
        }
        other => nodes.push(clause(phrases::SQL_OTHER, other)),
    }
}
fn select(known: &Known, select: &Select, nodes: &mut Vec<Node>) {
    let mut is_first = true;
    for table in &select.from {
        add_table(known, table, !is_first, nodes);
        is_first = false;
    }
    nodes.extend(where_(known, select.selection.as_ref()));
    match &select.group_by {
        GroupByExpr::Expressions(by, _) if by.is_empty() => {}
        GroupByExpr::Expressions(by, _) => nodes.push(clause(phrases::SQL_GROUP, list(by))),
        all @ GroupByExpr::All(_) => nodes.push(clause(phrases::SQL_GROUP, all)),
    }
    nodes.extend(select.having.as_ref().map(|having| clause(phrases::SQL_HAVING, having)));
    let distinct =
        select.distinct.as_ref().map(|distinct| format!("{distinct} ")).unwrap_or_default();
    nodes.push(clause(phrases::SQL_TAKE, format!("{distinct}{}", list(&select.projection))));
}
/// The joins of a table, and the table itself when it `is_joined` or is a query.
fn add_table(known: &Known, table: &TableWithJoins, is_joined: bool, nodes: &mut Vec<Node>) {
    let joined = |title: Phrase, relation: &TableFactor| {
        // With the short name that the conditions use
        let (name, alias) = (table_name(relation), alias(relation));
        let name = match alias.filter(|alias| *alias != name) {
            Some(alias) => format!("{name} {alias}"),
            None => name,
        };
        let node = Node::new(NodeKind::Clause, title.with([("table", name.into())]));
        match relation {
            TableFactor::Derived { subquery, .. } => node.inside(None, query(known, subquery)),
            _ => node,
        }
    };
    if is_joined || matches!(table.relation, TableFactor::Derived { .. }) {
        nodes.push(joined(phrases::SQL_JOIN, &table.relation));
    } else {
        nodes.push(clause(phrases::SQL_FROM, &table.relation));
    }
    for join in &table.joins {
        let title = match &join.join_operator {
            JoinOperator::Left(_)
            | JoinOperator::LeftOuter(_)
            | JoinOperator::FullOuter(_)
            | JoinOperator::OuterApply => phrases::SQL_LEFT_JOIN,
            _ => phrases::SQL_JOIN,
        };
        let on = constraint(&join.join_operator);
        nodes.push(joined(title, &join.relation).code(on.map(shown).unwrap_or_default()));
    }
}
fn alias(table: &TableFactor) -> Option<String> {
    match table {
        TableFactor::Table { alias, .. } => alias.as_ref().map(|alias| alias.name.value.clone()),
        _ => None,
    }
}
fn constraint(join: &JoinOperator) -> Option<String> {
    use sqlparser::ast::JoinConstraint;
    let constraint = match join {
        JoinOperator::Join(on)
        | JoinOperator::Inner(on)
        | JoinOperator::Left(on)
        | JoinOperator::LeftOuter(on)
        | JoinOperator::Right(on)
        | JoinOperator::RightOuter(on)
        | JoinOperator::FullOuter(on) => on,
        _ => return None,
    };
    match constraint {
        JoinConstraint::On(on) => Some(on.to_string()),
        JoinConstraint::Using(names) => Some(list(names)),
        _ => None,
    }
}
/// Every part of a condition that has to hold is a line of its own.
fn where_(known: &Known, condition: Option<&Expr>) -> Vec<Node> {
    fn split<'a>(expr: &'a Expr, parts: &mut Vec<&'a Expr>) {
        use sqlparser::ast::BinaryOperator;
        match expr {
            Expr::BinaryOp { left, op: BinaryOperator::And, right } => {
                split(left, parts);
                split(right, parts);
            }
            Expr::Nested(inner)
                if matches!(&**inner, Expr::BinaryOp { op: BinaryOperator::And, .. }) =>
            {
                split(inner, parts);
            }
            expr => parts.push(expr),
        }
    }
    let mut parts = vec![];
    condition.into_iter().for_each(|condition| split(condition, &mut parts));
    let node = |part: &Expr| match part {
        Expr::Exists { subquery, negated } => {
            let not = if *negated { "NOT EXISTS" } else { "EXISTS" };
            let tables = tables_of(subquery).join(", ");
            let node = clause(phrases::SQL_WHERE, format!("{not} ({tables})"));
            node.inside(None, query(known, subquery))
        }
        Expr::In { expr, target: InTarget::Subquery(subquery), negated, .. } => {
            let not = if *negated { "NOT IN" } else { "IN" };
            let tables = tables_of(subquery).join(", ");
            let node = clause(phrases::SQL_WHERE, format!("{expr} {not} ({tables})"));
            node.inside(None, query(known, subquery))
        }
        part => clause(phrases::SQL_WHERE, part),
    };
    parts.into_iter().map(node).collect()
}
fn returning<T: Display>(items: Option<&[T]>) -> Option<Node> {
    items.filter(|items| !items.is_empty()).map(|items| clause(phrases::SQL_RETURNING, list(items)))
}

fn insert(known: &Known, insert: &Insert) -> Node {
    let table = match &insert.table {
        TableObject::TableName(name) => plain(name),
        other => shown(other),
    };
    let mut clauses = vec![];
    let columns = list(&insert.columns);
    if !columns.is_empty() {
        clauses.push(clause(phrases::SQL_SET, columns));
    }
    if let Some(source) = &insert.source {
        clauses.extend(query(known, source));
    }
    if let Some(OnInsert::OnConflict(conflict)) = &insert.on {
        let target = match &conflict.conflict_target {
            Some(ConflictTarget::Columns { columns, .. }) => list(columns),
            Some(ConflictTarget::OnConstraint(name)) => name.to_string(),
            None => String::new(),
        };
        clauses.push(match &conflict.action {
            OnConflictAction::DoNothing => clause(phrases::SQL_CONFLICT_NOTHING, target),
            OnConflictAction::DoUpdate(update) => {
                let mut inside: Vec<Node> =
                    update.assignments.iter().map(|set| clause(phrases::SQL_SET, set)).collect();
                inside.extend(where_(known, update.selection.as_ref()));
                clause(phrases::SQL_CONFLICT, target).inside(None, inside)
            }
        });
    }
    clauses.extend(returning(insert.returning.as_deref()));
    written(known, phrases::SQL_INSERT, &table, "creates").inside(None, clauses)
}
fn update(known: &Known, update: &Update) -> Node {
    let table = table_name(&update.table.relation);
    let mut clauses = vec![];
    if let Some(UpdateTableFromKind::BeforeSet(from) | UpdateTableFromKind::AfterSet(from)) =
        &update.from
    {
        for table in from {
            add_table(known, table, true, &mut clauses);
        }
    }
    clauses.extend(where_(known, update.selection.as_ref()));
    clauses.extend(update.assignments.iter().map(|set| clause(phrases::SQL_SET, set)));
    clauses.extend(returning(update.returning.as_deref()));
    written(known, phrases::SQL_UPDATE, &table, "updates").inside(None, clauses)
}
