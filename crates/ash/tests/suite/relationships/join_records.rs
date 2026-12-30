//! Many to many relationships that refer to the join record of each related record with
//! `parent(join_relationship.field)`.

use ash::data_layer::Feature;
use ash::data_layer::mnesia::Mnesia;
use ash::prelude::*;
use std::any::Any;

/// The same resources and test for a data layer.
macro_rules! test_with {
    ($module:ident, $data_layer:ident, { $($section:tt)* }, $start:expr) => {
        mod $module {
            use super::*;

            domain! {
                pub JoinDomain;
                resources { allow_unregistered? true }
            }
            resource! {
                pub JoinPost, domain: JoinDomain, data_layer: $data_layer;
                $($section)*
                actions { defaults [:read] }
                attributes { uuid_primary_key :id  attribute :level, :integer, default: 2 }
                relationships {
                    has_many :post_tags, JoinPostTag, destination_attribute: :post_id
                    many_to_many :tags, JoinTag {
                        through JoinPostTag
                        join_relationship :post_tags
                        source_attribute_on_join_resource :post_id
                        destination_attribute_on_join_resource :tag_id
                        sort [{calc(parent(post_tags.position)), :desc}]
                    }
                    many_to_many :visible_tags, JoinTag {
                        through JoinPostTag
                        join_relationship :post_tags
                        source_attribute_on_join_resource :post_id
                        destination_attribute_on_join_resource :tag_id
                        filter expr(parent(post_tags.hidden) == false and level <= parent(level))
                        sort [:name]
                    }
                }
            }
            resource! {
                pub JoinTag, domain: JoinDomain, data_layer: $data_layer;
                $($section)*
                actions { defaults [:read] }
                attributes {
                    uuid_primary_key :id
                    attribute :name, :string
                    attribute :level, :integer, default: 1
                }
            }
            resource! {
                pub JoinPostTag, domain: JoinDomain, data_layer: $data_layer;
                $($section)*
                actions { defaults [:read] }
                attributes {
                    attribute :position, :integer
                    attribute :hidden, :boolean, default: false
                }
                relationships {
                    belongs_to :post, JoinPost, primary_key?: true, allow_nil?: false
                    belongs_to :tag, JoinTag, primary_key?: true, allow_nil?: false
                }
            }

            #[test]
            fn of_each_related_record() {
                let start: fn(&[Resource]) -> Box<dyn Any> = $start;
                let resources = [JoinPost::resource(), JoinTag::resource(), JoinPostTag::resource()];
                let _store = start(&resources);
                check(resources);
            }
        }
    };
}

test_with!(ets, Ets, { ets { private? true } }, |_| Box::new(()));
// Without lateral joins
test_with!(mnesia, Mnesia, {}, |resources| {
    let guard = crate::mnesia_data_layer::STORE.read();
    Mnesia::start(None, resources).unwrap();
    Box::new(guard)
});

fn seed(resource: Resource, input: Map) -> Record {
    ash::seed::seed(resource, input, ()).unwrap()
}
fn names(post: &Record, relationship: &str, load: impl Into<LoadStatement>) -> Vec<String> {
    let post = ash::load(post.clone(), load, ()).unwrap();
    post.related_list(relationship).iter().map(|tag| tag["name"].to_string()).collect()
}

fn check([post, tag, post_tag]: [Resource; 3]) {
    let [a, b] = [map! {}, map! { level: 3 }].map(|input| seed(post, input));
    for (name, level, position) in [("x", 1, 1), ("y", 1, 2), ("z", 3, 3)] {
        let tag_record = seed(tag, map! { name: name, level: level });
        for (record, position, hidden) in [(&a, position, name == "x"), (&b, -position, false)] {
            let ids = map! { post_id: record["id"].clone(), tag_id: tag_record["id"].clone() };
            seed(post_tag, ids.with("position", position).with("hidden", hidden));
        }
    }
    assert_eq!(names(&a, "tags", "tags"), ["z", "y", "x"]);
    assert_eq!(names(&b, "tags", "tags"), ["x", "y", "z"]);
    assert_eq!(names(&a, "visible_tags", "visible_tags"), ["y"]);
    assert_eq!(names(&b, "visible_tags", "visible_tags"), ["x", "y", "z"]);

    if ash::data_layer::can(tag, Feature::Distinct) {
        let distinct = Query::new(tag).distinct("level");
        assert_eq!(names(&a, "tags", ("tags", distinct)), ["z", "y"]);
    }
    // Limits apply to each post after sorting
    let limited = Query::new(tag).limit(1).offset(1);
    assert_eq!(names(&a, "tags", ("tags", limited.clone())), ["y"]);
    let posts = ash::load(vec![a, b], ("tags", limited), ()).unwrap();
    assert!(posts.iter().all(|post| post.related_list("tags")[0]["name"] == "y".into()));
    let tag = &posts[0].related_list("tags")[0];
    assert!(!tag.metadata.has_name("__join_record__"));
}
