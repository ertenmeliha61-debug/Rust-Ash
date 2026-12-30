//! What manual relationships can return.

use super::*;
use ash::resource::manual::{
    ManualRelationshipContext, RelatedByKey, RelatedRecords, relationship_key,
};

domain! { ManualDomain; resources { allow_unregistered? true } }

resource! {
    ManualComment, domain: ManualDomain, data_layer: Ets;
    ets { private? true }
    actions { defaults [:read, create: :*] }
    attributes {
        uuid_primary_key :id
        attribute :number, :string, allow_nil?: false, public?: true
    }
}

/// Returns what is in the context of the query: a list in the order of the posts, or a map by the
/// key of the post.
fn from_context(_: &[Record], context: &ManualRelationshipContext) -> Result<RelatedRecords> {
    let records = |value: &Value| -> Vec<Record> {
        value.as_list().unwrap().iter().map(|v| v.as_record().unwrap().clone()).collect()
    };
    Ok(match context.source_context.get_atom("load_result").unwrap() {
        Value::Map(by_key) => by_key
            .iter()
            .map(|(key, related)| (key.clone(), records(related)))
            .collect::<RelatedByKey>()
            .into(),
        in_order => in_order.as_list().unwrap().iter().map(records).collect::<Vec<_>>().into(),
    })
}
macro_rules! posts {
    ($name:ident, $($attributes:tt)*) => {
        resource! {
            $name, domain: ManualDomain, data_layer: Ets;
            ets { private? true }
            actions { defaults [:read, create: :*] }
            attributes { $($attributes)* }
            relationships {
                has_many :comments, ManualComment { public? true  manual from_context }
                has_one :comment, ManualComment { public? true  manual from_context }
            }
        }
    };
}
posts!(ManualPost, attribute :number, :string, allow_nil?: false, primary_key?: true, public?: true);
posts!(ManualCiPost, attribute :number, :ci_string, allow_nil?: false, primary_key?: true, public?: true);
posts!(
    ManualPostOfTwoKeys,
    attribute :number, :string, allow_nil?: false, primary_key?: true, public?: true
    attribute :number2, :string, allow_nil?: false, primary_key?: true, public?: true
);
posts!(
    ManualCiPostOfTwoKeys,
    attribute :number, :ci_string, allow_nil?: false, primary_key?: true, public?: true
    attribute :number2, :ci_string, allow_nil?: false, primary_key?: true, public?: true
);

/// The number of the comment for each post. `ByKey` leaves out what it does not mention.
enum Results {
    InOrder(&'static [Option<&'static str>]),
    ByKey(&'static [(&'static str, Option<&'static str>)]),
}
use Results::{ByKey, InOrder};

#[test]
fn results_are_in_order_or_by_key() {
    let none: &[Option<&str>] = &[None, None, None];
    let cases: &[(&[&str], Results, &[Option<&str>])] = &[
        (&["0"], ByKey(&[("0", Some("0"))]), &[Some("0")]),
        (&["0"], InOrder(&[Some("0")]), &[Some("0")]),
        (&["0"], ByKey(&[("0", None)]), &[None]),
        (&["0"], InOrder(&[None]), &[None]),
        (&["0"], ByKey(&[]), &[None]),
        (&["0"], InOrder(&[]), &[None]),
        (
            &["0", "1", "2"],
            ByKey(&[("2", Some("2")), ("0", Some("0")), ("1", Some("1"))]),
            &[Some("0"), Some("1"), Some("2")],
        ),
        (
            &["0", "1", "2"],
            InOrder(&[Some("0"), Some("1"), Some("2")]),
            &[Some("0"), Some("1"), Some("2")],
        ),
        (&["0", "1", "2"], ByKey(&[("0", None), ("1", None), ("2", None)]), none),
        (&["0", "1", "2"], InOrder(&[None, None, None]), none),
        (&["0", "1", "2"], ByKey(&[]), none),
        (&["0", "1", "2"], InOrder(&[]), none),
        (
            &["0", "1", "2"],
            ByKey(&[("0", Some("0")), ("1", None), ("2", Some("2"))]),
            &[Some("0"), None, Some("2")],
        ),
        (&["0", "1", "2"], InOrder(&[Some("0"), None, Some("2")]), &[Some("0"), None, Some("2")]),
        (&["0", "1", "2"], ByKey(&[("0", Some("0")), ("2", None)]), &[Some("0"), None, None]),
        // More results than posts, and less
        (&["0"], InOrder(&[Some("0"), Some("1")]), &[Some("0")]),
        (&["0", "1", "2"], InOrder(&[Some("0"), Some("1")]), &[Some("0"), Some("1"), None]),
    ];
    let comments = |number: &Option<&str>| {
        let comment = |number: &&str| create(ManualComment::resource(), map! { number: *number });
        Value::list(number.iter().map(comment))
    };
    for (resource, keys) in [
        (ManualPost::resource(), 1),
        (ManualCiPost::resource(), 1),
        (ManualPostOfTwoKeys::resource(), 2),
        (ManualCiPostOfTwoKeys::resource(), 2),
    ] {
        let input = |number: &str| match keys {
            1 => map! { number: number },
            _ => map! { number: number, number2: number },
        };
        for (posts, results, expected) in cases {
            crate::support::clear(resource);
            let posts: Vec<Record> = posts
                .iter()
                .map(|number| ash::seed::seed(resource, input(number), ()).unwrap())
                .collect();
            let result = match results {
                InOrder(results) => Value::list(results.iter().map(comments)),
                ByKey(results) => {
                    let mut by_key = Map::new();
                    for (post, comment) in *results {
                        let key = match keys {
                            1 => Value::from(*post),
                            _ => Value::map(input(post)),
                        };
                        by_key.insert(key, comments(comment));
                    }
                    Value::map(by_key)
                }
            };
            let opts = opts! { context: map! { load_result: result } };
            let loaded = ash::load(posts, ["comments", "comment"], opts).unwrap();
            let numbers = |record: Option<&Record>| record.map(|r| r["number"].to_string());
            for (post, expected) in loaded.iter().zip(*expected) {
                let expected = expected.map(str::to_owned);
                assert_eq!(numbers(post.related("comment")), expected);
                assert!(post.related_list("comments").len() <= 1);
                assert_eq!(numbers(post.related_list("comments").first()), expected);
            }
        }
    }
}

#[test]
fn the_primary_key_is_the_key_of_a_result() {
    let post =
        ash::seed::seed(ManualPostOfTwoKeys, map! { number: "a", number2: "b" }, ()).unwrap();
    assert_eq!(relationship_key(&post), Value::map(map! { number: "a", number2: "b" }));
    let post = ash::seed::seed(ManualPost, map! { number: "a" }, ()).unwrap();
    assert_eq!(relationship_key(&post), "a".into());
}
