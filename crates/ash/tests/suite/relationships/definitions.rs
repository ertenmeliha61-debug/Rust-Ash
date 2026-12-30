//! What a relationship can be defined with: read actions and their arguments, filters, offsets and
//! functions.

use super::*;
use crate::support::{assert_error, id, see, seen};
use ash::resource::manual::{
    ManualRelationship, ManualRelationshipContext, RelatedByKey, RelatedRecords, relationship_key,
};

domain! { pub DefDomain; resources { allow_unregistered? true } }

resource! {
    pub DefComment, domain: DefDomain, data_layer: Ets;
    ets { private? true }
    actions {
        default_accept :*
        defaults [:read, :destroy, create: :*, update: :*]
        read :list_min_priority {
            argument :min_priority, :integer, allow_nil?: false, default: 10
            filter expr(priority >= ^arg(:min_priority))
        }
    }
    attributes {
        uuid_primary_key :id
        attribute :post_id, :uuid, public?: true
        attribute :content, :string, public?: true
        attribute :priority, :integer, public?: true
    }
}

/// The comments that say meow. Tells whether the likes of the posts were selected.
struct MeowComments {
    select_likes: bool,
}
impl ManualRelationship for MeowComments {
    fn select(&self) -> Option<Vec<Atom>> {
        Some(self.select_likes.then_some(atom!("likes")).into_iter().collect())
    }
    fn load(
        &self,
        posts: &[Record],
        context: &ManualRelationshipContext,
    ) -> Result<RelatedRecords> {
        let selected = posts.iter().all(|post| !post["likes"].is_not_loaded());
        see(format!("likes: {selected}"));
        comments_of(posts, context, expr!(content == "meow")).map(Into::into)
    }
}
fn comments_of(
    posts: &[Record],
    context: &ManualRelationshipContext,
    filter: Expr,
) -> Result<RelatedByKey> {
    let ids: Vec<Value> = posts.iter().map(relationship_key).collect();
    let query = context.query.clone().filter(expr!(post_id in ^ids)).filter(filter);
    let mut related = RelatedByKey::new();
    for comment in ash::read(query, context.to_opts())?.into_records() {
        related.entry(comment.value("post_id")).or_default().push(comment);
    }
    Ok(related)
}
resource! {
    pub DefPost, domain: DefDomain, data_layer: Ets;
    ets { private? true }
    actions {
        default_accept :*
        defaults [:read, :destroy, create: :*, update: :*]
        read :with_min_priority_comments {
            argument :min_priority, :integer, allow_nil?: false
            prepare |query, _| query.load("comments_with_min_priority")
        }
        update :add_comment {
            require_atomic? false
            accept []
            argument :comment, :map, allow_nil?: false
            change manage_relationship(:comment, :comments, on_no_match: :create, on_match: :update)
        }
        update :delete_comment {
            require_atomic? false
            accept []
            argument :comment, :map, allow_nil?: false
            change manage_relationship(:comment, :comments, on_no_match: :error, on_match: :destroy)
        }
        update :update_prioritized_comment {
            require_atomic? false
            accept []
            argument :comment, :map, allow_nil?: false
            change manage_relationship(:comment, :prioritized_comments,
                eager_validate_with: DefDomain, on_no_match: :error, on_match: :update)
        }
    }
    attributes {
        uuid_primary_key :id
        attribute :title, :string, public?: true
        attribute :group, :string, public?: true
        attribute :likes, :integer, public?: true
    }
    calculations {
        calculate :titled_after_parent?, :boolean, expr(title == parent(name))
        calculate :popular?, :boolean, expr(likes > 10)
    }
    relationships {
        has_many :comments, DefComment, destination_attribute: :post_id, public?: true
        has_many :meow_comments, DefComment { manual (MeowComments { select_likes: true }) }
        has_many :meow_comments_no_likes, DefComment {
            manual (MeowComments { select_likes: false })
        }
        has_many :inline_comments, DefComment {
            manual |posts, context| {
                assert!(posts.iter().all(|post| !post["likes"].is_not_loaded()));
                comments_of(posts, context, true.into())
            }
        }
        has_one :second_top_comment, DefComment {
            destination_attribute :post_id
            sort priority: :desc
            offset 1
        }
        has_many :comments_after_top, DefComment {
            destination_attribute :post_id
            sort priority: :desc
            offset 1
            limit 2
        }
        has_many :comments_with_min_priority, DefComment {
            destination_attribute :post_id
            filter expr(priority >= ^arg(:min_priority))
        }
        has_many :prioritized_comments, DefComment {
            destination_attribute :post_id
            read_action :list_min_priority
            read_action_arguments %{min_priority: 50}
        }
    }
}
resource! {
    pub DefPostView, domain: DefDomain, data_layer: Ets;
    ets { private? true }
    actions { default_accept :*  defaults [:read, create: :*] }
    attributes { uuid_primary_key :id }
    relationships {
        belongs_to :user, DefUser, public?: true
        belongs_to :last_post, DefPost, public?: true
    }
}
resource! {
    pub DefUser, domain: DefDomain, data_layer: Ets;
    ets { private? true }
    actions { default_accept :*  defaults [:read, create: :*] }
    attributes {
        uuid_primary_key :id
        attribute :name, :string, public?: true
        attribute :group, :string, public?: true
    }
    relationships {
        has_one :post_view, DefPostView, destination_attribute: :user_id
        has_many :unread_posts, DefPost {
            source_attribute :group
            destination_attribute :group
            filter expr(id != parent(post_view.last_post.id))
        }
        has_many :posts_with_popular_comments, DefPost {
            source_attribute :group
            destination_attribute :group
            filter expr(exists(comments, priority > parent(likes)))
        }
        has_many :posts_with_comments_named_after_user, DefPost {
            source_attribute :group
            destination_attribute :group
            filter expr(exists(comments, content == parent(parent(name))))
        }
        has_many :posts_with_popular_comment_count, DefPost {
            source_attribute :group
            destination_attribute :group
            filter expr(count(comments, query: [filter: expr(priority > parent(likes))]) > 0)
        }
        has_many :popular_posts, DefPost {
            source_attribute :group
            destination_attribute :group
            filter expr(popular?)
        }
        has_many :posts_titled_after_user_first, DefPost {
            source_attribute :group
            destination_attribute :group
            sort titled_after_parent?: :desc, title: :asc
        }
    }
}

fn post(input: Map) -> Record {
    create(DefPost::resource(), input)
}
/// A post with comments of these priorities.
fn prioritized(title: &str, priorities: &[i64]) -> Record {
    let post = post(map! { title: title });
    for priority in priorities {
        let content = format!("comment {priority}");
        let input = map! { post_id: id(&post), content: content, priority: *priority };
        create(DefComment::resource(), input);
    }
    post
}
fn update(post: &Record, action: &str, comment: impl Into<Value>) -> Record {
    let changeset = Changeset::for_update(post, action, map! { comment: comment.into() }, ());
    ash::update(changeset, ()).unwrap()
}

#[test]
fn managed_records_are_returned() {
    let post = post(map! { title: "buz" });
    let post = update(&post, "add_comment", map! { content: "foo" });
    assert_eq!(post.related_list("comments").len(), 1);
    let post = update(&post, "add_comment", map! { content: "bar" });
    assert_eq!(post.related_list("comments").len(), 2);
    let post = update(&post, "delete_comment", post.related_list("comments").remove(0));
    assert_eq!(post.related_list("comments").len(), 1);
}

#[test]
fn manual_relationships_select_what_they_need() {
    let post = post(map! { title: "buz", likes: 1337 });
    update(&post, "add_comment", map! { content: "bar" });
    for count in 1..=2 {
        update(&post, "add_comment", map! { content: "meow" });
        seen();
        let loaded = |relationship: &str| {
            let posts = read(DefPost::query().select(&[]).load(relationship));
            posts[0].related_list(relationship).len()
        };
        assert_eq!(loaded("meow_comments"), count);
        assert_eq!(seen(), ["likes: true"]);
        assert_eq!(loaded("meow_comments_no_likes"), count);
        assert_eq!(seen(), ["likes: false"]);
        assert_eq!(loaded("inline_comments"), count + 1);
    }
    let without = super::definitions::post(map! { title: "other" });
    let loaded = ash::load(vec![without, post], "meow_comments", ()).unwrap();
    let counts: Vec<_> = loaded.iter().map(|p| p.related_list("meow_comments").len()).collect();
    assert_eq!(counts, [0, 2]);
}

#[test]
fn manual_relationships_can_not_be_limited() {
    let post = post(map! { title: "buz" });
    let load = ("meow_comments", DefComment::query().limit(1));
    let error = assert_error(ash::load(post, load, ()), "Invalid query");
    assert_eq!(error.class(), ErrorClass::Invalid);
}

#[test]
fn parent_through_relationships() {
    let user = create(DefUser::resource(), map! { name: "My Name", group: "a" });
    let posts = ["Read 1", "Read 2", "Unread"].map(|t| post(map! { title: t, group: "a" }));
    let input = map! { user_id: id(&user), last_post_id: id(&posts[1]) };
    create(DefPostView::resource(), input);
    let user = load(&user, "unread_posts");
    assert_eq!(related(&user, "unread_posts", "title"), list!["Read 1", "Unread"]);
}

#[test]
fn parent_in_filters_and_sorts() {
    let user = create(DefUser::resource(), map! { name: "b", group: "g" });
    let posts = ["a", "b", "c"].map(|title| post(map! { title: title, group: "g", likes: 20 }));
    for (post, content, priority) in [(&posts[0], "b", 10), (&posts[1], "x", 30)] {
        let input = map! { post_id: id(post), content: content, priority: priority };
        create(DefComment::resource(), input);
    }
    let titles =
        |relationship: &str| values(&load(&user, relationship).related_list(relationship), "title");
    assert_eq!(titles("posts_with_popular_comments"), list!["b"]);
    assert_eq!(titles("posts_with_popular_comment_count"), list!["b"]);
    assert_eq!(titles("posts_with_comments_named_after_user"), list!["a"]);
    assert_eq!(titles("posts_titled_after_user_first"), list!["b", "a", "c"]);
    assert_eq!(titles("popular_posts").as_list().unwrap().len(), 3);

    // Expressions that the actor happens to have are not a part of the filter.
    let actor = map! { id: 1, saved_expression: expr!(parent(parent(name))) };
    let load = ["posts_with_popular_comment_count", "popular_posts"];
    let user = ash::load(user.clone(), load, opts! { actor: actor }).unwrap();
    assert_eq!(related(&user, "posts_with_popular_comment_count", "title"), list!["b"]);
    assert_eq!(user.related_list("popular_posts").len(), 3);
}

/// An inner `parent(..)` is about the record inside of `exists(..)` or an aggregate.
#[test]
fn which_relationships_refer_to_their_source() {
    use ash::actions::read::relationships::has_parent_expr;
    for (name, expected) in [
        ("unread_posts", true),
        ("posts_with_popular_comments", false),
        ("posts_with_comments_named_after_user", true),
        ("posts_with_popular_comment_count", false),
        ("posts_titled_after_user_first", true),
        ("popular_posts", false),
    ] {
        let relationship = DefUser::resource().relationship(name).unwrap();
        assert_eq!(has_parent_expr(relationship), expected, "{name}");
    }
}

mod read_action_arguments {
    use super::*;

    #[test]
    fn override_the_defaults() {
        let post = prioritized("post", &[10, 50, 90]);
        let query = DefComment::query().for_read("list_min_priority", (), ());
        assert_eq!(read(query).len(), 3);
        let loaded = load(&post, "prioritized_comments");
        assert_eq!(related(&loaded, "prioritized_comments", "priority"), list![50, 90]);
        let query = DefComment::query().set_argument("min_priority", 90);
        let loaded = load(&post, ("prioritized_comments", query));
        assert_eq!(related(&loaded, "prioritized_comments", "priority"), list![90]);
    }

    #[test]
    fn are_used_in_filters() {
        let matching = prioritized("matching", &[50]);
        prioritized("other", &[10]);
        let filter = expr!(exists(prioritized_comments, priority == 50));
        assert_eq!(values(&read(DefPost::query().filter(filter)), "id"), list![id(&matching)]);
        let filter = expr!(exists(prioritized_comments, priority == 10));
        assert_eq!(read(DefPost::query().filter(filter)).len(), 0);
    }

    #[test]
    fn are_used_to_validate_input() {
        let post = prioritized("post", &[50]);
        let comment = read(DefComment::query()).remove(0);
        let input = map! { id: id(&comment), content: "updated", priority: 90 };
        update(&post, "update_prioritized_comment", input);
        let comment = ash::reload(&comment, ()).unwrap();
        assert_eq!(comment["content"], "updated".into());
        assert_eq!(comment["priority"], 90.into());
    }
}

#[test]
fn filters_can_use_arguments_of_the_action() {
    let post = prioritized("post", &[10, 50, 90]);
    let priorities = |min_priority: i64| {
        let args = map! { min_priority: min_priority };
        let query = DefPost::query().for_read("with_min_priority_comments", args, ());
        let post = read(query.filter(expr!(id == ^id(&post)))).remove(0);
        related(&post, "comments_with_min_priority", "priority")
    };
    assert_eq!(priorities(50), list![50, 90]);
    assert_eq!(priorities(100), list![]);
    assert_eq!(priorities(1), list![10, 50, 90]);
}

#[test]
fn offsets_and_limits() {
    let first = prioritized("first", &[70, 80, 90, 60, 100]);
    let second = prioritized("second", &[1, 2]);
    let load = ["second_top_comment", "comments_after_top"];
    let posts = ash::load(vec![first, second], load, ()).unwrap();
    assert_eq!(posts[0]["second_top_comment"].field("priority"), 90.into());
    assert_eq!(posts[1]["second_top_comment"].field("priority"), 1.into());
    let priorities = |post: &Record| values(&post.related_list("comments_after_top"), "priority");
    assert_eq!(priorities(&posts[0]), list![90, 80]);
    assert_eq!(priorities(&posts[1]), list![1]);
}
