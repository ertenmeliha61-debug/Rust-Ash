//! The SQL for some expressions, to see that it is simple where it can be.

use super::*;
use crate::Postgres;
use ash::prelude::*;
use ash::types::builtin::{EncryptionKey, encryption_keys};

domain! { pub Shop; resources { allow_unregistered? true } }
resource! {
    pub Item, domain: Shop, data_layer: Postgres;
    postgres { table "items" }
    attributes {
        uuid_primary_key :id
        attribute :name, :string, source: :"the name"
        attribute :mail, :ci_string
        attribute :count, :integer
        attribute :price, :decimal
        attribute :flag, :boolean
        attribute :tags, {:array, :string}
        attribute :meta, :map
        attribute :at, :utc_datetime
        attribute :secret, :encrypted, sensitive?: true, constraints: [
            keys: (encryption_keys("expr.tests", || vec![EncryptionKey::aes_256("a", [1; 32])])),
        ]
    }
    relationships {
        belongs_to :shop, Seller
        has_many :parts, Item, destination_attribute: :whole_id
        belongs_to :whole, Item
        many_to_many :buyers, Seller {
            through Sale
            source_attribute_on_join_resource :item_id
            destination_attribute_on_join_resource :seller_id
        }
        has_many :rival_parts, Item, through: [:shop, :items, :parts]
        has_many :cheaper, Item { destination_attribute :whole_id  filter expr(price < parent(price)) }
        has_one :newest, Item { destination_attribute :whole_id  sort [at: :desc] }
        has_many :few, Item { destination_attribute :whole_id  limit 3 }
        has_many :all, Item { no_attributes? true }
        belongs_to :elsewhere, Elsewhere
        belongs_to :in_memory, InMemory
        has_many :hooked, Hooked, destination_attribute: :id
    }
    calculations {
        calculate :double, :integer, expr(count * 2)
        calculate :shop_name, :string, expr(shop.name || "none")
        calculate :part, :string, expr(parts.name)
    }
    actions { defaults [:read] }
}
resource! {
    pub Seller, domain: Shop, data_layer: Postgres;
    postgres { table "sellers"  schema "sales" }
    resource { base_filter expr(not closed) }
    attributes {
        uuid_primary_key :id
        attribute :name, :string
        attribute :closed, :boolean
    }
    relationships { has_many :items, Item, destination_attribute: :shop_id }
    actions { defaults [:read] }
}
resource! {
    pub Sale, domain: Shop, data_layer: Postgres;
    postgres { table "sales" }
    attributes { uuid_primary_key :id  attribute :item_id, :uuid  attribute :seller_id, :uuid }
    actions { defaults [:read] }
}
resource! {
    pub Elsewhere, domain: Shop, data_layer: Postgres;
    postgres { table "elsewhere"  repo :other }
    attributes { uuid_primary_key :id }
    actions { defaults [:read] }
}
resource! {
    pub InMemory, domain: Shop, data_layer: Ets;
    attributes { uuid_primary_key :id }
    actions { defaults [:read] }
}
resource! {
    pub Hooked, domain: Shop, data_layer: Postgres, primary_read_warning?: false;
    postgres { table "hooked" }
    attributes { uuid_primary_key :id }
    actions { read :read { primary? true  prepare |query, _| query.before_action(|query| query) } }
}

fn translate(expr: Expr) -> Translated<String> {
    let filter = Filter::parse(Item::resource(), expr).map_err(|error| error.to_string())?;
    let mut params = vec![];
    let translator = Translator::new(Item::resource(), &mut params);
    let sql = translator.for_reader(Reader::default()).filter(&filter)?;
    Ok(sql.map(|(sql, _)| sql).unwrap_or_default())
}
fn sql(expr: Expr) -> String {
    translate(expr).unwrap()
}

#[test]
fn simple_filters_can_use_indexes() {
    assert_eq!(sql(expr!(name == "a")), r#"(t0."the name" = $1)"#);
    assert_eq!(sql(expr!(mail == "a")), r#"(t0."mail"::citext = $1::citext)"#);
    assert_eq!(
        sql(expr!(count > 1 and count <= 5)),
        r#"((t0."count" > $1) AND (t0."count" <= $2))"#
    );
    assert_eq!(sql(expr!(count in [1, 2])), r#"(t0."count" = ANY($1::bigint[]))"#);
    assert_eq!(sql(expr!(flag or is_nil(name))), r#"(t0."flag" OR (t0."the name" IS NULL))"#);
    assert_eq!(sql(expr!(count > 1.5)), r#"(t0."count" > $1)"#);
    assert_eq!(sql(expr!(true)), "");
}

#[test]
fn related_records_are_looked_up_in_the_same_statement() {
    // With the schema and the base filter of the shop.
    let shop = r#""sales"."sellers" AS r1"#;
    let on = r#"(t0."shop_id" = r1."id") AND (NOT r1."closed")"#;
    // Without a shop, nothing is equal to its name, so PostgreSQL can start at the shops.
    let inner = format!(r#"EXISTS (SELECT 1 FROM {shop} WHERE ({on} AND (r1."name" = $1)))"#);
    assert_eq!(sql(expr!(shop.name == "a")), inner);
    let outer = format!(
        r#"EXISTS (SELECT 1 FROM (SELECT 1) AS "one" LEFT JOIN {shop} ON ({on}) WHERE (r1."name" IS NULL))"#
    );
    assert_eq!(sql(expr!(is_nil(shop.name))), outer);
    // Conditions about the same path are about the same record. Others stay outside.
    let both = format!(
        r#"((t0."count" = $2) AND EXISTS (SELECT 1 FROM {shop} WHERE ({on} AND (r1."name" = $1) AND (r1."name" <> $3))))"#
    );
    assert_eq!(sql(expr!(shop.name == "a" and count == 1 and shop.name != "b")), both);
}
#[test]
fn exists_is_correlated_with_the_record_around_it() {
    let parts = r#"EXISTS (SELECT 1 FROM "items" AS r1 WHERE ((t0."id" = r1."whole_id") AND "#;
    assert_eq!(sql(expr!(exists(parts, count > 1))), format!(r#"{parts}(r1."count" > $1)))"#));
    let count = format!(r#"{parts}(r1."count" > t0."count")))"#);
    assert_eq!(sql(expr!(exists(parts, count > parent(count)))), count);
    // The parent of what is at a path.
    let nested = sql(expr!(whole.exists(parts, count > parent(count))));
    assert!(
        nested.contains(r#"FROM "items" AS r1 WHERE ((t0."whole_id" = r1."id") AND EXISTS"#),
        "{nested}"
    );
    assert!(nested.contains(r#"FROM "items" AS r2 WHERE ((r1."id" = r2."whole_id")"#), "{nested}");
    assert!(nested.contains(r#"(r2."count" > r1."count")"#), "{nested}");
}
#[test]
fn only_records_that_a_condition_needs_are_joined_on_the_inside() {
    let is_outer = |expr: Expr| sql(expr).contains("LEFT JOIN");
    for needs_it in [
        expr!(whole.flag),
        expr!(not whole.flag),
        expr!(whole.count > count),
        expr!(not (whole.count in [1, 2])),
        expr!(whole.exists(parts, flag)),
        expr!(whole.flag and is_nil(whole.count)),
    ] {
        assert!(!is_outer(needs_it.clone()), "{needs_it:?}");
    }
    for can_do_without in [
        expr!(is_nil(whole.flag)),
        expr!(whole.flag or flag),
        expr!(not (whole.flag and flag)),
        expr!(not whole.exists(parts, flag)),
        // There, it is `false`, and not `nil`.
        expr!(whole.exists(parts, flag) == false),
        expr!(not(whole.exists(parts, flag) != false)),
        expr!(is_distinct_from(whole.count, 1)),
        expr!((whole.count || 1) == 1),
    ] {
        assert!(is_outer(can_do_without.clone()), "{can_do_without:?}");
    }
}
#[test]
fn a_missing_record_is_no_combination_of_missing_and_other_records() {
    // Both tables are joined at once, so that a sale without its buyer does not count.
    let buyers = r#"LEFT JOIN ("sales" AS r1 CROSS JOIN "sales"."sellers" AS r2) ON ((t0."id" = r1."item_id") AND (r1."seller_id" = r2."id") AND (NOT r2."closed"))"#;
    let filter = sql(expr!(is_nil(buyers.name)));
    assert!(filter.contains(buyers), "{filter}");
    let through = sql(expr!(is_nil(rival_parts.name)));
    let tables = r#"LEFT JOIN ("sales"."sellers" AS r1 CROSS JOIN "items" AS r2 CROSS JOIN "items" AS r3) ON"#;
    assert!(through.contains(tables), "{through}");
}
#[test]
fn values_of_related_records_are_queries() {
    let sort = |expr: Expr| {
        let query = ash::Query::new(Item).sort((expr, ash::sort::SortOrder::Asc));
        let mut params = vec![];
        let translator = Translator::new(Item::resource(), &mut params);
        translator.for_reader(Reader::default()).sort(&query.sort).map(|(sql, _)| sql.clause())
    };
    let name = r#"(SELECT r1."name" FROM (SELECT 1) AS "one" LEFT JOIN "sales"."sellers" AS r1 ON ((t0."shop_id" = r1."id") AND (NOT r1."closed")) LIMIT 1) ASC NULLS LAST"#;
    assert_eq!(sort(expr!(shop.name)).unwrap(), name);
    assert!(sort(expr!(parts.name)).unwrap_err().contains("can be many records"));
    // The calculation of a record that does not exist is `nil`.
    let of_whole = sql(expr!(whole.shop_name == "none"));
    assert!(of_whole.contains(r#"(CASE WHEN (r1."id" IS NOT NULL) THEN "#), "{of_whole}");
}

#[test]
fn relationships_that_sql_can_not_follow_are_refused() {
    let refused = |expr: Expr, reason: &str| {
        for expr in [expr.clone(), expr.clone().not(), expr.or(expr!(flag))] {
            let error = translate(expr).unwrap_err();
            assert!(error.contains(reason), "{error}");
        }
    };
    refused(expr!(exists(newest, flag)), "only has some of the records");
    refused(expr!(exists(few, flag)), "only has some of the records");
    refused(expr!(exists(all, flag)), "has no attributes");
    refused(expr!(few.count == 1), "not filterable");
    refused(expr!(exists(elsewhere, true)), "not in the same database");
    refused(expr!(exists(in_memory, true)), "not in the same database");
    refused(expr!(exists(hooked, true)), "Hooked with hooks");
    refused(expr!(part == "a"), "can be many records");
    refused(expr!(parent(flag)), "`parent` outside of");
    refused(expr!(whole.exists(parts, flag == parent(buyers.closed))), "can be many records");
    assert!(translate(expr!(exists(parts, flag == parent(buyers.closed)))).is_ok());
    // Nobody knows who the statement is for.
    let filter = Filter::parse(Item::resource(), expr!(shop.name == "a")).unwrap();
    let error = Translator::new(Item::resource(), &mut vec![]).filter(&filter).unwrap_err();
    assert!(error.contains("without knowing who"), "{error}");
    let index = Translator::for_index(Item::resource(), &mut vec![]).filter(&filter).unwrap_err();
    assert!(index.contains("the condition of an index"), "{index}");
}

#[test]
fn nil_is_kept_apart_from_false_inside_of_not() {
    assert_eq!(sql(expr!(not(count == 1))), r#"(NOT (t0."count" = $1))"#);
    let both =
        r#"(NOT (CASE (t0."count" = $1) WHEN TRUE THEN t0."flag" WHEN FALSE THEN FALSE END))"#;
    assert_eq!(sql(expr!(not (count == 1 and flag))), both);
    let either = r#"(NOT (CASE WHEN (t0."count" = $1) THEN TRUE ELSE t0."flag" END))"#;
    assert_eq!(sql(expr!(not (count == 1 or flag))), either);
    // What can not be `nil` needs no detour.
    let nils = r#"(NOT ((t0."count" IS NULL) AND t0."flag"))"#;
    assert_eq!(sql(expr!(not (is_nil(count) and flag))), nils);
    let empty: Vec<i32> = vec![];
    assert_eq!(sql(expr!(count in ^(empty.clone()) or flag)), r#"(FALSE OR t0."flag")"#);
    let nothing = r#"(NOT (t0."count" IS NULL AND NULL))"#;
    assert_eq!(sql(Expr::field("count").is_in(empty).not()), nothing);
}

#[test]
fn conditions_that_can_fail_are_guarded_by_the_others() {
    let guarded = r#"((t0."count" <> $1) AND (CASE WHEN (t0."count" <> $1) THEN "#;
    let sql = sql(expr!(count != 0 and 10 / count > 1));
    assert!(sql.starts_with(guarded), "{sql}");
}

#[test]
fn long_chains_and_deep_expressions_work() {
    let name = |index: usize| expr!(name == ^index.to_string() and flag);
    let chain = (0..5000).map(name).reduce(Expr::or).unwrap();
    assert!(sql(chain.clone()).len() > 5000);
    assert!(sql(chain.not()).len() > 5000);
    let deep = (0..2000).fold(expr!(flag), |expr, _| expr!(count == 1).and(expr).not());
    let filter = Filter { resource: Item::resource(), expression: Some(deep) };
    let mut params = vec![];
    // The names are not resolved here, which is refused in the end.
    assert!(Translator::new(Item::resource(), &mut params).filter(&filter).is_err());
}

#[test]
fn what_has_no_translation_is_refused_as_a_whole() {
    let refused = |expr: Expr, reason: &str| {
        let error = translate(expr).unwrap_err();
        assert!(error.contains(reason), "{error}");
    };
    refused(expr!(flag and string_position(name, "a") == 1), "string_position");
    refused(expr!(flag or not (string_split(name, ",") == ["a"])), "string_split");
    refused(expr!(meta > %{a: 1}), "`>` for a jsonb");
    refused(expr!(tags < ["a"]), "`<` for a text[]");
    refused(expr!(at + 1 == 2), "timestamp + bigint");
    refused(expr!(name + 1 == 2), "text + bigint");
    refused(expr!(name == flag), "a text with a boolean");
    refused(expr!(tags == 1), "a text[] with a value of the kind integer");
    refused(expr!((name or flag) == true), "the value of `or` with a text");
}

#[test]
fn encrypted_values_are_only_checked_for_nil() {
    assert_eq!(sql(expr!(is_nil(secret))), r#"(t0."secret" IS NULL)"#);
    let text = Expr::call("type", vec![Expr::field("secret"), Value::from("string").into()]);
    for expr in [expr!(secret == "x"), expr!(not(secret == name)), text.eq("x")] {
        let filter = Filter::parse(Item::resource(), expr);
        // Ash refuses most of these itself.
        let sql = filter.map(|f| Translator::new(f.resource, &mut vec![]).filter(&f));
        assert!(!matches!(sql, Ok(Ok(_))), "{sql:?}");
    }
}
