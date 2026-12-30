//! Policies of related resources.

use super::*;

/// Posts with authors that can not always be read.
macro_rules! posts {
    ($module:ident { $($policy:tt)* } { $($options:tt)* }) => {
        mod $module {
            use super::*;

            resource! {
                pub Author, domain: Guides, data_layer: Ets, authorizers: [PolicyAuthorizer];
                ets { private? true }
                actions { defaults [:read] }
                attributes { uuid_primary_key :id  attribute :active, :boolean, default: true }
                policies { policy action_type(:read) { $($policy)* } }
            }
            resource! {
                pub Post, domain: Guides, data_layer: Ets;
                ets { private? true }
                actions { defaults [:read] }
                attributes { uuid_primary_key :id }
                relationships { belongs_to :author, Author { allow_nil? false  $($options)* } }
            }
            /// The author of a post, as loaded for nobody in particular.
            pub fn author(active: bool) -> Result<Value> {
                let author = create(Author, map! { active: active });
                create(Post, map! { author_id: author["id"].clone() });
                let query = Query::new(Post::resource()).load("author");
                Ok(ash::read_one(query, ())?.unwrap()["author"].clone())
            }
        }
    };
}
posts! { filtered { authorize_unless expr(active == false) } {} }
posts! { strict { access_type :strict  authorize_if actor_present() } {} }
posts! {
    forbidden_field { access_type :strict  authorize_if actor_present() }
        { allow_forbidden_field? true }
}
posts! {
    with_error { access_type :filter  authorize_unless expr(active == false) }
        { allow_forbidden_field? true  authorize_read_with :error }
}

#[test]
fn filters_hide_related_records() {
    assert!(filtered::author(false).unwrap().is_nil());
}
#[test]
fn filters_keep_the_others() {
    assert!(filtered::author(true).unwrap().as_record().is_some());
}
#[test]
fn strict_policies_forbid_the_entire_request() {
    assert_forbidden(strict::author(true));
}
#[test]
fn allow_forbidden_field() {
    assert!(forbidden_field::author(true).unwrap().is_forbidden_field());
}
#[test]
fn authorize_read_with_error() {
    assert!(with_error::author(false).unwrap().is_forbidden_field());
}
#[test]
fn authorize_read_with_error_for_visible_records() {
    assert!(with_error::author(true).unwrap().as_record().is_some());
}

resource! {
    pub Post, domain: Guides, data_layer: Ets, authorizers: [PolicyAuthorizer];
    ets { private? true }
    actions {
        default_accept :*
        defaults [:read, create: :*]
        read :published { filter expr(published == true) }
        read :needs_argument { argument :x, :string, allow_nil?: false }
    }
    attributes {
        uuid_primary_key :id
        attribute :public, :boolean, default: false
        attribute :published, :boolean, default: false
    }
    relationships {
        belongs_to :author, User
        has_many :comments, Comment
    }
    policies {
        policy action_type(:read) {
            authorize_if expr(public == true)
            authorize_if relates_to_actor_via(:author)
        }
    }
}
resource! {
    pub Comment, domain: Guides, data_layer: Ets, authorizers: [PolicyAuthorizer];
    ets { private? true }
    actions {
        default_accept [:text]
        defaults [:read, :destroy, update: [:text]]
        read :of_published {}
        read :loaded {}
    }
    attributes { uuid_primary_key :id  attribute :text, :string }
    relationships {
        belongs_to :post, Post
        has_many :replies, Reply
    }
    policies {
        policy action([:read, :update, :destroy]) {
            // Already authorized via the post, no need to build the post query
            authorize_if accessing_from(Post, :comments)
            // Comments are readable if the actor can read the post they belong to
            authorize_if can_read(:post)
        }
        policy action(:of_published) { authorize_if can_read(:post, action: :published) }
    }
}
resource! {
    pub Reply, domain: Guides, data_layer: Ets, authorizers: [PolicyAuthorizer];
    ets { private? true }
    actions { defaults [:read] }
    attributes { uuid_primary_key :id  attribute :text, :string }
    relationships { belongs_to :comment, Comment }
    policies { policy action_type(:read) { authorize_if can_read(:comment) } }
}

#[test]
fn can_read() {
    let author = user(map! {});
    let mut comments = vec![];
    for (text, public, published) in
        [("public", true, false), ("own", false, true), ("both", true, true)]
    {
        let author_id = if public { Value::Nil } else { author["id"].clone() };
        let post =
            create(Post, map! { public: public, published: published, author_id: author_id });
        let comment = create(Comment, map! { text: text, post_id: post["id"].clone() });
        create(Reply, map! { text: text, comment_id: comment["id"].clone() });
        comments.push(comment);
    }
    create(Comment, map! { text: "without a post" });
    let nobody = user(map! {});
    let comments_of = |action: &str| Query::new(Comment::resource()).for_read(action, (), ());
    assert_eq!(visible(comments_of("read"), "text", &author), texts(["both", "own", "public"]));
    assert_eq!(visible(comments_of("read"), "text", &nobody), texts(["both", "public"]));
    // With another action, whose filter is included
    let published = |actor| visible(comments_of("of_published"), "text", actor);
    assert_eq!(published(&author), texts(["both", "own"]));
    assert_eq!(published(&nobody), texts(["both"]));
    // It can be chained
    assert_eq!(visible(Reply, "text", &nobody), texts(["both", "public"]));

    // The original record is checked for updates and destroys.
    let update = |comment: &Record, actor: &Record| {
        ash::update_input(comment, map! { text: "changed" }, opts! { actor: actor })
    };
    update(&comments[0], &nobody).unwrap();
    assert_forbidden(update(&comments[1], &nobody));
    update(&comments[1], &author).unwrap();
    assert_forbidden(ash::destroy(&comments[1], opts! { actor: &nobody }));
}

#[test]
fn accessing_from() {
    let author = user(map! {});
    let post = create(Post, map! { author_id: author["id"].clone() });
    create(Comment, map! { text: "a", post_id: post["id"].clone() });
    // The post was given by somebody who can see it, so its comments are visible.
    let nobody = user(map! {});
    let loaded = ash::load(post, "comments", opts! { actor: &nobody }).unwrap();
    assert_eq!(loaded.related_list("comments").len(), 1);
    assert!(visible(Comment, "text", &nobody).is_empty());
}
