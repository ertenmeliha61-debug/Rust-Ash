//! `documentation/topics/resources/notifiers.md`

use super::*;
use ash::changeset::{ManageOpts, ManageType};
use ash::data_layer::{TransactionReason, transaction};
use ash::notifier::{Notification, Notifier};
use ash::resource::ActionType;
use std::cell::RefCell;

thread_local! {
    static LOG: RefCell<Vec<String>> = const { RefCell::new(vec![]) };
}
fn log(text: impl Into<String>) {
    LOG.with_borrow_mut(|log| log.push(text.into()));
}
/// What was logged while `f` ran.
fn logged<T>(f: impl FnOnce() -> T) -> (T, Vec<String>) {
    LOG.take();
    (f(), LOG.take())
}

struct ExampleNotifier;
impl Notifier for ExampleNotifier {
    fn notify(&self, notification: &Notification) {
        let (Some(resource), Some(action)) = (notification.resource, &notification.action) else {
            return;
        };
        if action.type_ != ActionType::Create {
            return;
        }
        match notification.actor.as_ref().filter(|actor| !actor.is_nil()) {
            Some(actor) => {
                log(format!("{} created a {}", actor.field("name"), resource.short_name()))
            }
            None => log(format!("A non-logged in user created a {}", resource.short_name())),
        }
    }
}
/// Only needed by one action.
struct Archiver;
impl Notifier for Archiver {
    fn notify(&self, notification: &Notification) {
        log(format!("archived {}", notification.data.as_ref().unwrap()["title"]));
    }
}
struct PostNotifier;
impl Notifier for PostNotifier {
    /// Request that the author and the number of comments are loaded before `notify` is called.
    fn load(&self, _: Resource, _: &Action) -> LoadStatement {
        ["author", "comment_count"].into()
    }
    fn notify(&self, notification: &Notification) {
        let post = notification.data.as_ref().unwrap();
        let author = post.related("author").map_or(Value::Nil, |author| author["name"].clone());
        log(format!("{author:?} has a post with {} comments", post["comment_count"]));
    }
}
/// Every change, with the resource and the type of the action.
struct Everything;
impl Notifier for Everything {
    fn notify(&self, notification: &Notification) {
        let type_ = notification.action.as_ref().unwrap().type_;
        log(format!("{type_:?} {}", notification.resource.unwrap().short_name()));
    }
}

resource! {
    pub Article, domain: Guides, data_layer: Ets, notifiers: [ExampleNotifier];
    ets { private? true }
    actions {
        default_accept [:title]
        defaults [:read, create: :*, update: :*]
        create :archived { notifiers [Archiver] }
    }
    attributes { uuid_primary_key :id  attribute :title, :string, public?: true }
}
resource! {
    pub Author, domain: Guides, data_layer: Ets;
    ets { private? true }
    actions { defaults [:read] }
    attributes { uuid_primary_key :id  attribute :name, :string }
}
resource! {
    pub Comment, domain: Guides, data_layer: Ets, simple_notifiers: [Everything];
    ets { private? true  transaction_group :guides_notifiers }
    actions { defaults [:read, update: :*] }
    attributes { uuid_primary_key :id }
    relationships { belongs_to :post, Post { public? true } }
}
resource! {
    pub PostLink, domain: Guides, data_layer: Ets, simple_notifiers: [Everything];
    ets { private? true  transaction_group :guides_notifiers }
    actions { defaults [:read, :destroy, create: :*] }
    attributes { uuid_primary_key :id }
    relationships {
        belongs_to :source, Post { public? true }
        belongs_to :destination, Post { public? true }
    }
}
resource! {
    pub Post, domain: Guides, data_layer: Ets, simple_notifiers: [Everything];
    ets { private? true  transaction_group :guides_notifiers }
    actions {
        default_accept [:title]
        defaults [:read, :destroy, create: :*]
        update :update { primary? true  require_atomic? false }
        create :announce { notifiers [PostNotifier] }
    }
    attributes { uuid_primary_key :id  attribute :title, :string, public?: true }
    relationships {
        belongs_to :author, Author
        has_many :comments, Comment
        many_to_many :related_posts, Post {
            through PostLink
            source_attribute_on_join_resource :source_id
            destination_attribute_on_join_resource :destination_id
        }
    }
    aggregates { count :comment_count, :comments }
    changes { change relate_actor(:author, allow_nil?: true), on: :create }
}

#[test]
fn creates() {
    let input = || map! { title: "a" };
    let (_, log) = logged(|| ash::create_input(Article, input(), ()).unwrap());
    assert_eq!(log, ["A non-logged in user created a article"]);
    let zach = create(Author, map! { name: "zach" });
    let (article, log) =
        logged(|| ash::create_input(Article, input(), opts! { actor: zach }).unwrap());
    assert_eq!(log, ["zach created a article"]);
    let update = || ash::update_input(&article, map! { title: "b" }, ()).unwrap();
    assert_eq!(logged(update).1, [] as [&str; 0]);
    let changeset = Changeset::for_create(Article, "archived", input(), ());
    let (_, mut log) = logged(|| ash::create(changeset, ()).unwrap());
    log.sort();
    assert_eq!(log, ["A non-logged in user created a article", "archived a"]);
}

#[test]
fn loading() {
    let zach = create(Author, map! { name: "zach" });
    let changeset = Changeset::for_create(Post, "announce", (), opts! { actor: zach });
    let (post, log) = logged(|| ash::create(changeset, ()).unwrap());
    assert!(log.contains(&"\"zach\" has a post with 0 comments".to_owned()), "{log:?}");
    assert!(post["comment_count"].is_not_loaded());
}

#[test]
fn several_changes() {
    let post = create(Post, map! { title: "a" });
    let related = [(); 5].map(|()| create(Post, map! {})["id"].clone());
    for id in &related[3..] {
        create(PostLink, map! { source_id: post["id"].clone(), destination_id: id });
    }
    let comment = create(Comment, map! {});
    let of_type = ManageOpts::of_type;
    let changeset = Changeset::for_update(&post, "update", (), ())
        .manage_relationship("related_posts", related[..3].to_vec(), of_type(ManageType::Append))
        .manage_relationship("related_posts", related[3..].to_vec(), of_type(ManageType::Remove))
        .manage_relationship("comments", [&comment["id"]], of_type(ManageType::Append));
    let (_, mut log) = logged(|| ash::update(changeset, ()).unwrap());
    log.sort();
    assert_eq!(
        log,
        [
            "Create post_link",
            "Create post_link",
            "Create post_link",
            "Destroy post_link",
            "Destroy post_link",
            "Update comment",
            "Update post",
        ]
    );
    let post = ash::load(post, ["related_posts", "comments"], ()).unwrap();
    assert_eq!(post.related_list("related_posts").len(), 3);
    assert_eq!(post.related_list("comments").len(), 1);
}

#[test]
fn in_a_transaction() {
    let resources = [Post::resource()];
    let run = |fail: bool| {
        transaction(&resources, None, &TransactionReason::custom(), || {
            let create = |title: &str| {
                let input = map! { title: title };
                let changeset = Changeset::for_create(Post, "create", input, ());
                ash::create_returning_notifications(changeset, opts! { return_notifications: true })
            };
            let (something, notifications1) = create("a")?;
            let (result, notifications2) = create("b")?;
            let options = opts! { return_notifications: true };
            let (_, notifications3) = ash::destroy_returning_notifications(something, options)?;
            if fail {
                return Err(AshError::unknown("something went wrong"));
            }
            Ok((result, [notifications1, notifications2, notifications3].concat()))
        })
    };
    let (result, log) = logged(|| run(false));
    assert_eq!(log, [] as [&str; 0]);
    let (post, notifications) = result.unwrap();
    assert_eq!(post["title"], "b".into());
    let (rest, log) = logged(|| ash::notifier::notify(notifications));
    assert!(rest.is_empty());
    assert_eq!(log, ["Create post", "Create post", "Destroy post"]);
    assert!(logged(|| run(true)).0.is_err());
    assert_eq!(read(Post, "title"), texts(["b"]));

    // Or let Ash take care of them
    let (_, log) = logged(|| {
        ash::transact(&resources, || {
            let post = ash::create_input(Post, map! { title: "c" }, ())?;
            assert_eq!(LOG.with_borrow(Vec::len), 0);
            Ok(post)
        })
    });
    assert_eq!(log, ["Create post"]);
}
