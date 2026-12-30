//! The statements for aggregates and lateral joins, to see that they read no more than they have to.

use super::lateral::keys_of;
use super::*;
use ash::actions::read::relationships::related_query;
use ash::data_layer::LateralJoinLink;
use ash::prelude::*;
use ash::query::AggregateOpts;

domain! { pub Blog; resources { allow_unregistered? true } }
resource! {
    pub Post, domain: Blog, data_layer: Postgres;
    postgres { table "posts" }
    attributes {
        uuid_primary_key :id
        attribute :title, :string, public?: true
        attribute :rank, :integer, public?: true
    }
    relationships {
        has_many :comments, Comment
        has_many :last_comments, Comment { sort [at: :desc]  limit 3 }
        has_many :better_comments, Comment { filter expr(score > parent(rank)) }
        many_to_many :tags, Tag {
            through PostTag
            source_attribute_on_join_resource :post_id
            destination_attribute_on_join_resource :tag_id
        }
        has_many :likes, Like, through: [:comments, :likes]
        belongs_to :author, Post
        has_many :by_author, Comment { sort [calc(parent(author.rank))]  limit 1 }
        has_many :by_rank, Comment { sort [calc(score - parent(rank))]  limit 1 }
        many_to_many :checked_tags, Tag {
            through PostTag
            source_attribute_on_join_resource :post_id
            destination_attribute_on_join_resource :tag_id
            filter expr(if(parent(rank) > 1, true, error(InvalidArgument, %{field: :rank})))
        }
    }
    aggregates {
        count :comment_count, :comments
        count :good_count, :comments { filter expr(score > 3) }
        max :best_score, :comments, :score
        first :last_text, :comments, :text { sort [at: :desc] }
        exists :has_likes, [:comments, :likes]
        count :like_count, :likes
    }
    actions { defaults [:read] }
}
resource! {
    pub Comment, domain: Blog, data_layer: Postgres;
    postgres { table "comments" }
    attributes {
        uuid_primary_key :id
        attribute :text, :string, public?: true
        attribute :score, :integer, public?: true
        attribute :at, :utc_datetime, public?: true
    }
    relationships { belongs_to :post, Post  has_many :likes, Like }
    actions { defaults [:read] }
}
resource! {
    pub Like, domain: Blog, data_layer: Postgres;
    postgres { table "likes" }
    attributes { uuid_primary_key :id }
    relationships { belongs_to :comment, Comment }
    actions { defaults [:read] }
}
resource! {
    pub Tag, domain: Blog, data_layer: Postgres;
    postgres { table "tags" }
    attributes { uuid_primary_key :id  attribute :name, :string, public?: true }
    actions { defaults [:read] }
}
resource! {
    pub PostTag, domain: Blog, data_layer: Postgres;
    postgres { table "post_tags" }
    attributes {
        attribute :post_id, :uuid, primary_key?: true, allow_nil?: false
        attribute :tag_id, :uuid, primary_key?: true, allow_nil?: false
    }
    actions { defaults [:read] }
}

const ID: &str = "6b2f5a0e-93c3-4a6f-8a52-000000000001";

fn postgres(query: Query) -> PostgresQuery {
    query.data_layer_query().unwrap().take()
}
/// The parts of a statement on lines of their own.
fn assert_statement(text: &str, lines: &[&str]) {
    assert_eq!(text, lines.join(" "));
}
/// The query for a relationship of a post, and the way there.
fn related(name: &str, query: Query) -> (PostgresQuery, Vec<Record>, Vec<LateralJoinLink>) {
    let posts = vec![Record::new(Post).with("id", ID)];
    let (_, query) =
        related_query(Atom::new(name), Some(&posts), Some(query), &Query::new(Post)).unwrap();
    let join = query.private.read.lateral_join.clone().expect("a lateral join");
    (postgres(query.select(&["id"])), posts, join.path.clone())
}
/// The statement that loads a relationship.
fn lateral(name: &str, query: Query) -> String {
    let (query, posts, path) = related(name, query);
    let keys = keys_of(Post.into(), &posts).unwrap().unwrap();
    query.joined(&path, keys).unwrap().unwrap().statement.text
}

#[test]
fn a_limit_applies_to_each_source_record() {
    assert_statement(
        &lateral("last_comments", Query::new(Comment)),
        &[
            r#"SELECT r1."id"::uuid, t0."id"::uuid FROM "posts" AS r1"#,
            r#"CROSS JOIN LATERAL (SELECT r2.*, r2."at" AS "ash_postgres.order_0""#,
            r#"FROM "comments" AS r2 WHERE (r1."id" = r2."post_id")"#,
            r#"ORDER BY r2."at" DESC NULLS FIRST LIMIT $2) AS t0"#,
            r#"WHERE r1."id" = ANY($1::uuid[])"#,
            r#"ORDER BY t0."ash_postgres.order_0" DESC NULLS FIRST"#,
        ],
    );
    assert_statement(
        &lateral("better_comments", Query::new(Comment).limit(2)),
        &[
            r#"SELECT r1."id"::uuid, t0."id"::uuid FROM "posts" AS r1"#,
            r#"CROSS JOIN LATERAL (SELECT r2.* FROM "comments" AS r2"#,
            r#"WHERE ((r1."id" = r2."post_id") AND (r2."score" > r1."rank")) LIMIT $2) AS t0"#,
            r#"WHERE r1."id" = ANY($1::uuid[])"#,
        ],
    );
}
#[test]
fn the_source_record_can_decide_about_the_order() {
    let text = lateral("by_rank", Query::new(Comment));
    let order = r#"ORDER BY ((r2."score")::numeric - (r1."rank")::numeric) ASC NULLS LAST LIMIT"#;
    assert!(text.contains(order), "{text}");
    let text = lateral("by_author", Query::new(Comment));
    let order = [
        r#"ORDER BY (SELECT r3."rank" FROM (SELECT 1) AS "one""#,
        r#"LEFT JOIN "posts" AS r3 ON (r1."author_id" = r3."id") LIMIT 1) ASC NULLS LAST LIMIT"#,
    ];
    assert!(text.contains(&order.join(" ")), "{text}");
}
#[test]
fn a_lateral_join_goes_over_other_resources() {
    assert_statement(
        &lateral("tags", Query::new(Tag).limit(2)),
        &[
            r#"SELECT r1."id"::uuid, t0."id"::uuid FROM "posts" AS r1"#,
            r#"CROSS JOIN LATERAL (SELECT r3.* FROM "post_tags" AS r2 CROSS JOIN "tags" AS r3"#,
            r#"WHERE ((r1."id" = r2."post_id") AND (r2."tag_id" = r3."id")) LIMIT $2) AS t0"#,
            r#"WHERE r1."id" = ANY($1::uuid[])"#,
        ],
    );
    // Several comments can lead to the same like, which is related once.
    assert_statement(
        &lateral("likes", Query::new(Like).limit(2)),
        &[
            r#"SELECT r1."id"::uuid, t0."id"::uuid FROM "posts" AS r1"#,
            r#"CROSS JOIN LATERAL (SELECT r3.* FROM "likes" AS r3"#,
            r#"WHERE EXISTS (SELECT 1 FROM "comments" AS r2"#,
            r#"WHERE ((r1."id" = r2."post_id") AND (r2."id" = r3."comment_id"))) LIMIT $2) AS t0"#,
            r#"WHERE r1."id" = ANY($1::uuid[])"#,
        ],
    );
}
#[test]
fn aggregates_are_subqueries_in_filters_and_sorts() {
    let query = Query::new(Post).filter(expr!(comment_count > 2)).sort("last_text");
    let query = postgres(query);
    assert_statement(
        &query.where_clause(),
        &[
            r#" WHERE ((SELECT (count(*))::bigint FROM (SELECT 1 FROM "comments" AS r1"#,
            r#"WHERE (t0."id" = r1."post_id")) AS "rows") > $1)"#,
        ],
    );
    // Only one record is read for it, when there is an index.
    assert_statement(
        &query.order,
        &[
            r#"(SELECT "rows".f0 FROM (SELECT r1."text" AS f0, r1."at" AS "ash_postgres.order_0""#,
            r#"FROM "comments" AS r1 WHERE (t0."id" = r1."post_id")) AS "rows""#,
            r#"WHERE "rows".f0 IS NOT NULL"#,
            r#"ORDER BY "rows"."ash_postgres.order_0" DESC NULLS FIRST LIMIT 1) ASC NULLS LAST"#,
        ],
    );
}
#[test]
fn aggregates_are_only_loaded_for_the_records_of_the_page() {
    let query = Query::new(Post).select(&["id"]).sort("title").limit(10);
    let query = query.load(["comment_count", "good_count", "best_score", "last_text", "has_likes"]);
    let query = query.aggregate("scores", AggregateKind::List, &["comments"], {
        AggregateOpts::new().field("score").sort("at")
    });
    assert_statement(
        &postgres(query).page().unwrap().0.text,
        &[
            r#"SELECT t0."id"::uuid, a0.c0, a0.c1, a0.c2, a0.c3,"#,
            r#"(SELECT "rows".f0 FROM (SELECT r1."text" AS f0, r1."at" AS "ash_postgres.order_0""#,
            r#"FROM "comments" AS r1 WHERE (t0."id" = r1."post_id")) AS "rows""#,
            r#"WHERE "rows".f0 IS NOT NULL"#,
            r#"ORDER BY "rows"."ash_postgres.order_0" DESC NULLS FIRST LIMIT 1)::text,"#,
            r#"EXISTS (SELECT 1 FROM "comments" AS r1 CROSS JOIN "likes" AS r2"#,
            r#"WHERE ((t0."id" = r1."post_id") AND (r1."id" = r2."comment_id")))::boolean"#,
            r#"FROM (SELECT t0.*, t0."title" AS "ash_postgres.order_0" FROM "posts" AS t0"#,
            r#"ORDER BY t0."title" ASC NULLS LAST LIMIT $2) AS t0"#,
            r#"LEFT JOIN LATERAL (SELECT (count(*))::bigint AS c0,"#,
            r#"(count(*) FILTER (WHERE "rows".w1))::bigint AS c1, (max("rows".f2))::bigint AS c2,"#,
            r#"(array_agg("rows".f3 ORDER BY "rows".o3_0 ASC NULLS LAST)"#,
            r#"FILTER (WHERE "rows".f3 IS NOT NULL))::bigint[] AS c3"#,
            r#"FROM (SELECT (r1."score" > $1) AS w1, r1."score" AS f2, r1."score" AS f3,"#,
            r#"r1."at" AS o3_0 FROM "comments" AS r1 WHERE (t0."id" = r1."post_id")) AS "rows")"#,
            r#"AS a0 ON TRUE ORDER BY t0."ash_postgres.order_0" ASC NULLS LAST"#,
        ],
    );
}

/// The reason why a query is refused before it reaches the database.
#[track_caller]
fn assert_refused<T>(result: Result<T>, reason: &str) {
    let Err(error) = result else { panic!("expected an error with {reason:?}") };
    assert!(error.to_string().contains(reason), "{error}");
}
fn raising() -> Expr {
    expr!(if(title == "a", true, error(InvalidArgument, %{field: :title})))
}

#[test]
fn a_query_about_a_parent_finds_nothing_without_it() {
    let mut query = PostgresQuery::new(Post.into(), None);
    let filter = Filter {
        resource: Post.into(),
        expression: Some(expr!(true).and(Expr::parent(expr!(rank)))),
    };
    query.filter(&filter).unwrap();
    assert_eq!(query.where_clause(), " WHERE FALSE");
    let reason = "`parent` outside of `exists`";
    assert_refused(query.run(), reason);
    assert_refused(query.aggregate(&[]), reason);
    assert_refused(query.of_itself(), reason);
}
#[test]
fn distinct_records_can_not_be_checked_in_memory() {
    let query = Query::new(Post).filter(raising()).distinct("title");
    assert_refused(postgres(query).run(), "`distinct` with a filter that raises errors");
}
/// Errors are raised in memory, where nobody knows which join record leads to a tag.
#[test]
fn errors_can_not_depend_on_the_parent_of_a_many_to_many_relationship() {
    let (query, posts, path) = related("checked_tags", Query::new(Tag).limit(1));
    assert_refused(query.run_with_lateral_join(&posts, &path), "for a many to many relationship");
}
#[test]
fn indexes_can_not_have_aggregates() {
    let filter = Filter::parse(Post.into(), expr!(comment_count > 1)).unwrap();
    let mut params = vec![];
    let reason = Translator::for_index(Post.into(), &mut params).filter(&filter).unwrap_err();
    assert!(reason.contains("in the condition of an index"), "{reason}");
}
