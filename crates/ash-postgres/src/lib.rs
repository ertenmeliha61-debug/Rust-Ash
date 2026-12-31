//! A PostgreSQL data layer for Ash, the counterpart of the Elixir package AshPostgres.
//!
//! ```no_run
//! use ash::prelude::*;
//! use ash_postgres::{Postgres, Repo};
//!
//! resource! {
//!     pub Post, domain: Blog, data_layer: Postgres;
//!     postgres { table "posts" }
//!     attributes {
//!         uuid_primary_key :id
//!         attribute :title, :string, public?: true, allow_nil?: false
//!     }
//!     identities { identity :unique_title, [:title] }
//!     actions { defaults [:read, :destroy, create: :*, update: :*] }
//! }
//! domain! { pub Blog; resources { resource Post } }
//!
//! fn main() -> ash::Result<()> {
//!     Repo::connect("postgres://localhost/blog")?.start();
//!     let post = ash::create_input(Post, map! { title: "Hello" }, ())?;
//!     assert_eq!(ash::read(Post, ())?.into_records(), [post]);
//!     Ok(())
//! }
//! ```
//!
//! The section `postgres` of a resource has these options:
//!
//! * `table`: the name of the table. Required.
//! * `schema`: the schema of the table. Without it, PostgreSQL looks for the table in its
//!   `search_path`.
//! * `repo`: the name that the [database](Repo) was started with. Defaults to `:default`.
//! * `identity_index_names`: the names of the unique indexes of identities, as in
//!   `[unique_title: "posts_title_key"]`. The default is `{table}_{identity}_index`. A violation of
//!   the index is reported as an error of the identity.
//! * `constraints`: what to report when any other constraint is violated, as in
//!   `[score_is_positive: [fields: [:score], message: "must be positive"]]`. The ones with the names
//!   that PostgreSQL gives them, such as `posts_score_check`, are known.
//! * `migrate?`: whether [migrations] are generated for the table. Defaults to true.
//! * `references`: the foreign keys of `belongs_to` relationships in [migrations], as in
//!   `[author: [on_delete: :delete]]`. `on_delete` is `:nothing`, `:restrict`, `:delete` or `:nilify`,
//!   and `on_update` has `:update` instead of `:delete`. `ignore?: true` leaves the foreign key out.
//!
//! What is supported, and where the results differ from those of other data layers, is described in
//! `docs/postgres.md`.
//!
//! [`Postgres::query`] and [`Postgres::execute`] run a statement of your own in the transaction of the
//! action that calls them.
//!
//! # Async programs
//!
//! All calls block the thread, like in all of Ash. Directly in async code, [`Repo::connect`],
//! [migrations] and actions panic with "Ash was called from async code", before anything is done. Make
//! them in a thread for blocking code:
//!
//! ```no_run
//! # use ash::prelude::*;
//! # use ash_postgres::{Postgres, Repo};
//! # resource! {
//! #     pub Post, domain: Blog, data_layer: Postgres;
//! #     postgres { table "posts" }
//! #     attributes { uuid_primary_key :id  attribute :title, :string, public?: true }
//! #     actions { defaults [:read, create: :*] }
//! # }
//! # domain! { pub Blog; resources { resource Post } }
//! use tokio::task::spawn_blocking;
//!
//! #[tokio::main]
//! async fn main() -> std::result::Result<(), Box<dyn std::error::Error>> {
//!     let connect = || Repo::connect("postgres://localhost/blog").map(Repo::start);
//!     spawn_blocking(connect).await??;
//!     let posts = spawn_blocking(|| ash::read(Post, ())).await??;
//!     println!("{} posts", posts.into_records().len());
//!     Ok(())
//! }
//! ```
//!
//! The first `?` is for a panic in the closure, the second one for the error of Ash. Put calls that
//! belong together into one closure, above all a transaction. The guide `docs/async.md` explains the
//! rest: what a closure does not inherit, async code in hooks, and limits.

mod changes;
mod error;
mod expr;
pub mod migrations;
mod order;
mod param;
mod query;
mod repo;
mod solve;
mod sql;
mod table;
mod transaction;
mod types;
mod write;

pub use repo::{Connection, ConnectionError, Manager, Repo};
pub use table::CreateTable;

use ash::data_layer::*;
use ash::error::Result;
use ash::query::{Aggregate, QueryCalculation};
use ash::resource::verifiers::Verifier;
use ash::resource::{Extension, Identity, SectionSpec};
use ash::sort::Sort;
use ash::types::{ConstraintKind, ConstraintSpec};
use ash::{AshError, Atom, Changeset, Domain, Expr, Filter, Map, Record, Resource, Value};
use query::PostgresQuery;
use transaction::Scope;
use types::SqlType;

/// The data layer. See the [crate documentation](self).
pub struct Postgres;

impl Postgres {
    /// The name of the table of a resource.
    pub fn table(resource: Resource) -> Result<String> {
        let table = resource.section_option("postgres", "table");
        match table.and_then(Value::as_text).filter(|name| !name.is_empty()) {
            Some(name) => Ok(name.to_owned()),
            None => Err(resource.error(
                &["postgres", "table"],
                "Must configure a table, as in `postgres { table \"posts\" }`",
            )),
        }
    }
    /// The schema of the table, unless it is found by the `search_path`.
    pub fn schema(resource: Resource) -> Option<String> {
        resource.section_option("postgres", "schema").and_then(Value::as_text).map(str::to_owned)
    }
    /// The name of the [database](Repo) of a resource.
    pub fn repo(resource: Resource) -> Atom {
        let repo = resource.section_option("postgres", "repo").and_then(Value::as_atom);
        repo.unwrap_or_else(|| Atom::new(repo::DEFAULT))
    }
}

struct VerifyTable;
impl Verifier for VerifyTable {
    fn name(&self) -> Atom {
        Atom::new("AshPostgres.Verifiers.VerifyTable")
    }
    fn verify(&self, resource: Resource) -> Result<()> {
        Postgres::table(resource)?;
        for attribute in resource.attributes() {
            if SqlType::of(attribute).is_none() {
                return Err(table::not_storable(resource, attribute));
            }
        }
        let calculated = |key: &&Atom| resource.attribute(**key).is_none();
        for identity in resource.identities() {
            if let Some(key) = identity.keys.iter().find(calculated) {
                return Err(resource.error(
                    &["identities", &identity.name],
                    format!("`{key}` is not an attribute, so no unique index can enforce it"),
                ));
            }
        }
        write::check_definition(resource)
    }
}

fn change(query: DlQuery, f: impl FnOnce(&mut PostgresQuery) -> Result<()>) -> DlResult<DlQuery> {
    let mut query: PostgresQuery = query.take();
    // Nothing was sent to the database yet.
    f(&mut query).map_err(|error| DlError { error, no_rollback: true })?;
    Ok(DlQuery::new(query))
}

impl DataLayer for Postgres {
    fn name(&self) -> Atom {
        Atom::new("AshPostgres.DataLayer")
    }
    fn can(&self, resource: Resource, feature: Feature<'_>) -> bool {
        match feature {
            Feature::Read
            | Feature::Create
            | Feature::Select
            | Feature::Limit
            | Feature::Offset
            | Feature::Filter
            | Feature::BooleanFilter
            | Feature::NestedExpressions
            | Feature::FilterOperator(_)
            | Feature::FilterCustomExpression
            | Feature::Sort
            | Feature::Distinct
            | Feature::DistinctSort
            | Feature::AtomicCreate
            | Feature::AtomicUpdate
            | Feature::AtomicUpsert
            | Feature::ChangesetFilter
            | Feature::ExprError
            | Feature::RequiredError
            | Feature::Upsert
            | Feature::BulkCreate
            | Feature::Transact
            | Feature::Timeout
            | Feature::Calculate
            | Feature::ExpressionCalculation
            | Feature::ExpressionCalculationSort
            | Feature::CompositePrimaryKey
            | Feature::QueryAggregate(_) => true,
            // A call from async code stays in its thread, where it panics. In a thread of Ash, nobody
            // would notice that async code waits for it.
            Feature::AsyncEngine => !repo::is_in_async_code(),
            Feature::FilterExists | Feature::ExistsUnrelated | Feature::ThroughRelationship => true,
            // Which of them have no translation is only known for the whole query. Loaded ones are
            // computed in memory then.
            Feature::Aggregate(_)
            | Feature::AggregateRelationship(_)
            | Feature::AggregateUnrelated
            | Feature::AggregateFilter
            | Feature::AggregateSort => true,
            Feature::LateralJoin(resources) => query::can_join_laterally(resource, resources),
            // Ash reads what is in another database itself.
            Feature::Join(other) => expr::can_join(resource, other),
            Feature::FilterRelationship(relationship) => {
                expr::can_filter_by(resource, relationship)
            }
            // A record without a primary key can not be found again.
            Feature::Update | Feature::Destroy | Feature::UpdateQuery | Feature::DestroyQuery => {
                !resource.primary_key().is_empty()
            }
            // The ones without a translation are only refused in filters and sorts. Calculations and
            // atomics can use them, because they can be evaluated in memory.
            Feature::FilterFunction(_) => true,
            Feature::SortType(type_) => {
                let type_ =
                    SqlType::of_storage(&ash::types::storage_type(type_, &Default::default()));
                type_.is_some_and(|type_| type_.is_ordered())
            }
            Feature::Lock(lock) => query::lock_clause(lock).is_some(),
            _ => false,
        }
    }
    fn section_specs(&self) -> Vec<SectionSpec> {
        let option = ConstraintSpec::new;
        let names = "The names of the unique indexes of identities. Defaults to \
                     `{table}_{identity}_index`.";
        let fields = ConstraintKind::WrapList(Box::new(ConstraintKind::Atom));
        let constraint = vec![
            option("fields", fields, "The attributes that a violation is an error of."),
            option("message", ConstraintKind::String, "The message of the error."),
        ];
        let constraints = "What to report for violations of constraints, by their names.";
        vec![
            SectionSpec::new("postgres")
                .option(
                    option("table", ConstraintKind::String, "The name of the table.").required(),
                )
                .option(option(
                    "schema",
                    ConstraintKind::String,
                    "The schema of the table. Without it, the table is found by the `search_path`.",
                ))
                .option(
                    option("repo", ConstraintKind::Atom, "The name of the database, see `Repo`.")
                        .default(Value::atom(repo::DEFAULT)),
                )
                .option(option("identity_index_names", ConstraintKind::KeywordList, names))
                .option(option("constraints", ConstraintKind::EachKeys(constraint), constraints))
                .option(migrations::migrate_option())
                .option(migrations::references_option()),
        ]
    }
    fn verifiers(&self) -> Vec<&'static dyn Verifier> {
        vec![&VerifyTable, &migrations::VerifyReferences]
    }
    fn extension(&self) -> Option<&'static dyn Extension> {
        Some(&migrations::Tasks)
    }
    fn source(&self, resource: Resource) -> String {
        Postgres::table(resource).unwrap_or_default()
    }

    fn resource_to_query(&self, resource: Resource, domain: Option<Domain>) -> DlQuery {
        DlQuery::new(PostgresQuery::new(resource, domain))
    }
    fn filter(&self, query: DlQuery, filter: &Filter, _: Resource) -> DlResult<DlQuery> {
        change(query, |query| query.filter(filter))
    }
    fn sort(&self, query: DlQuery, sort: &Sort, _: Resource) -> DlResult<DlQuery> {
        change(query, |query| query.sort(sort))
    }
    fn distinct(&self, query: DlQuery, distinct: &Sort, _: Resource) -> DlResult<DlQuery> {
        change(query, |query| query.distinct(distinct))
    }
    fn distinct_sort(&self, query: DlQuery, sort: &Sort, _: Resource) -> DlResult<DlQuery> {
        change(query, |query| {
            query.distinct_sort(sort);
            Ok(())
        })
    }
    fn limit(&self, query: DlQuery, limit: usize, _: Resource) -> DlResult<DlQuery> {
        change(query, |query| {
            query.limit(limit);
            Ok(())
        })
    }
    fn offset(&self, query: DlQuery, offset: usize, _: Resource) -> DlResult<DlQuery> {
        change(query, |query| {
            query.offset(offset);
            Ok(())
        })
    }
    fn select(&self, query: DlQuery, select: &[Atom], _: Resource) -> DlResult<DlQuery> {
        change(query, |query| {
            query.select(select);
            Ok(())
        })
    }
    fn lock(&self, query: DlQuery, lock: &LockType, _: Resource) -> DlResult<DlQuery> {
        change(query, |query| query.lock(lock))
    }
    fn set_context(&self, _: Resource, query: DlQuery, context: &Map) -> DlResult<DlQuery> {
        change(query, |query| {
            query.set_context(context);
            Ok(())
        })
    }
    fn add_aggregates(
        &self,
        query: DlQuery,
        aggregates: Vec<Aggregate>,
        _: Resource,
    ) -> DlResult<DlQuery> {
        change(query, |query| {
            query.load_aggregates(aggregates);
            Ok(())
        })
    }
    fn add_calculations(
        &self,
        query: DlQuery,
        calculations: Vec<(QueryCalculation, Expr)>,
        _: Resource,
    ) -> DlResult<DlQuery> {
        change(query, |query| {
            query.calculate(calculations);
            Ok(())
        })
    }
    fn run_query(&self, query: DlQuery, _: Resource) -> DlResult<Vec<Record>> {
        Ok(query.get::<PostgresQuery>().run()?)
    }
    fn run_aggregate_query(
        &self,
        query: DlQuery,
        aggregates: &[Aggregate],
        _: Resource,
    ) -> DlResult<Map> {
        Ok(query.get::<PostgresQuery>().aggregate(aggregates)?)
    }
    fn run_query_with_lateral_join(
        &self,
        query: DlQuery,
        root_data: &[Record],
        _: Resource,
        path: &[LateralJoinLink],
    ) -> DlResult<Vec<Record>> {
        Ok(query.get::<PostgresQuery>().run_with_lateral_join(root_data, path)?)
    }
    /// Expressions without a record only need the database for what is written in SQL.
    fn calculate(&self, resource: Resource, exprs: &[Expr], context: &Map) -> DlResult<Vec<Value>> {
        if exprs.iter().any(expr::uses_sql) {
            let get = |name: &str| context.get_name(Atom::new(name)).cloned().unwrap_or_default();
            let (actor, tenant) = (get("actor").into_option(), get("tenant").into_option());
            let reader = memory::Reader { actor, tenant, ..Default::default() };
            return Ok(solve::calculate(resource, exprs, reader)?);
        }
        Ok(memory::calculate(resource, exprs, context)?)
    }

    fn create(&self, resource: Resource, changeset: &Changeset) -> DlResult<Record> {
        write::create(resource, changeset)
    }
    fn upsert(
        &self,
        resource: Resource,
        changeset: &Changeset,
        keys: &[Atom],
        identity: Option<&Identity>,
    ) -> DlResult<Upserted> {
        write::upsert(resource, changeset, keys, identity)
    }
    fn update(&self, resource: Resource, changeset: &Changeset) -> DlResult<Record> {
        write::update(resource, changeset)
    }
    fn destroy(&self, resource: Resource, changeset: &Changeset) -> DlResult<()> {
        write::destroy(resource, changeset)
    }
    fn bulk_create(
        &self,
        resource: Resource,
        changesets: Vec<Changeset>,
        options: &BulkCreateOptions,
    ) -> DlResult<BulkWrite> {
        write::bulk_create(resource, changesets, options)
    }
    fn update_query(
        &self,
        query: DlQuery,
        changeset: &Changeset,
        _: Resource,
        options: &BulkUpdateOptions,
    ) -> DlResult<BulkWrite> {
        write::update_query(query.take::<PostgresQuery>().of_itself()?, changeset, options)
    }

    fn destroy_query(
        &self,
        query: DlQuery,
        changeset: &Changeset,
        _: Resource,
        options: &BulkUpdateOptions,
    ) -> DlResult<BulkWrite> {
        write::destroy_query(query.take::<PostgresQuery>().of_itself()?, changeset, options)
    }

    /// Runs `body` in a transaction, or in a savepoint when there is one already.
    fn transaction(
        &self,
        resource: Resource,
        body: TransactionBody<'_>,
        timeout: Option<u64>,
        reason: &TransactionReason,
    ) -> Result<()> {
        transaction::run(resource, Postgres::repo(resource), body, timeout, reason)
    }
    fn in_transaction(&self, resource: Resource) -> bool {
        Scope::current(Postgres::repo(resource)).is_some()
    }
    fn rollback(&self, resource: Resource, error: &AshError) {
        if let Some(scope) = Scope::current(Postgres::repo(resource)) {
            scope.give_up(error.clone());
        }
    }
    fn transaction_failure(&self, resource: Resource) -> Option<AshError> {
        Scope::current(Postgres::repo(resource))?.failure()
    }
    fn share_transactions(&self, resource: Resource, other: Resource) -> bool {
        Postgres::repo(resource) == Postgres::repo(other)
    }

    /// A write is a single statement, or starts a transaction itself.
    fn prefer_transaction(&self, _: Resource) -> bool {
        false
    }
    fn prefer_transaction_for_atomic_updates(&self, _: Resource) -> bool {
        false
    }
    fn prefer_lateral_join_for_many_to_many(&self) -> bool {
        false
    }
}

/// Runs the examples of the guide.
#[cfg(doctest)]
#[doc = include_str!("../../../docs/async.md")]
struct AsyncGuide;
