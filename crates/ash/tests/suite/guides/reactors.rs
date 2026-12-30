//! `documentation/topics/advanced/reactor.md`

use super::*;
use crate::support::{see, seen};
use ash::notifier::{Notification, Notifier};

struct Seen;
impl Notifier for Seen {
    fn notify(&self, notification: &Notification) {
        see(format!("notified {}", notification.action_name().unwrap()));
    }
}

domain! {
    pub Shop;
    resources {
        resource Customer
        resource Plan
        resource PaymentProvider
        resource Subscription
    }
}
resource! {
    pub Customer, domain: Shop, data_layer: Ets;
    ets { private? true }
    attributes {
        uuid_primary_key :id
        attribute :name, :string, public?: true
        attribute :email, :string, public?: true
    }
    actions { defaults [:read, :destroy, create: :*] }
}
resource! {
    pub Plan, domain: Shop, data_layer: Ets;
    ets { private? true }
    attributes {
        uuid_primary_key :id
        attribute :name, :string, public?: true
        attribute :price, :integer, public?: true
    }
    actions {
        defaults [:read, create: :*]
        read :get_plan_by_name {
            argument :name, :string, allow_nil?: false
            get? true
            filter expr(name == ^arg(:name))
        }
    }
}
resource! {
    pub PaymentProvider, domain: Shop;
    actions {
        action :take_payment, :map {
            primary? true
            argument :nonce, :string, allow_nil?: false
            argument :amount, :integer, allow_nil?: false
            run |input, _| {
                if input.arguments["nonce"] == "stolen".into() {
                    return Err("the card was refused".into());
                }
                Ok(map! { id: format!("paid {}", input.arguments["amount"]) })
            }
        }
    }
}
resource! {
    pub Subscription, domain: Shop, data_layer: Ets;
    ets { private? true }
    attributes {
        uuid_primary_key :id
        attribute :plan_id, :uuid, public?: true
        attribute :payment_provider_id, :string, public?: true
    }
    actions { defaults [:read, create: :*] }
}

reactor! {
    pub ExampleReactor;

    ash { default_domain Shop }

    input :customer_name
    input :customer_email
    input :plan_name
    input :payment_nonce

    create :create_customer, Customer {
        inputs %{name: input(:customer_name), email: input(:customer_email)}
    }
    read_one :get_plan, Plan, :get_plan_by_name {
        inputs %{name: input(:plan_name)}
        fail_on_not_found? true
    }
    action :take_payment, PaymentProvider {
        inputs %{
            nonce: input(:payment_nonce),
            amount: result(:get_plan, [:price])
        }
    }
    create :subscription, Subscription {
        inputs %{
            plan_id: result(:get_plan, [:id]),
            payment_provider_id: result(:take_payment, :id)
        }
    }
}

#[test]
fn signing_up() {
    let plan = create(Plan, map! { name: "pro", price: 10 });
    let inputs = |plan: &str, nonce: &str| {
        map! { customer_name: "Ada", customer_email: "a@b", plan_name: plan, payment_nonce: nonce }
    };
    let subscription = ExampleReactor::run(inputs("pro", "x"), ()).unwrap();
    assert_eq!(subscription.field("plan_id"), plan["id"]);
    assert_eq!(subscription.field("payment_provider_id"), "paid 10".into());
    assert_eq!(read(Customer, "name"), texts(["Ada"]));
    let error = ExampleReactor::run(inputs("free", "x"), ()).unwrap_err();
    assert!(error.has_kind(ErrorKind::NotFound), "{error}");
    let error = ExampleReactor::run(inputs("pro", "stolen"), ()).unwrap_err();
    assert!(error.to_string().contains("the card was refused"), "{error}");
}

mod blog {
    use super::*;
    use ash::FromValue;

    domain! {
        pub Blog;
        resources { resource Post  resource Author  resource Actions }
    }
    resource! {
        pub Post, domain: Blog, data_layer: Ets, simple_notifiers: [Seen];
        // Transactions, for the steps that need one
        ets { private? true  transaction_group :guides_reactors }
        attributes {
            uuid_primary_key :id
            attribute :title, :string, public?: true
            attribute :body, :string, public?: true
            attribute :author_id, :uuid, public?: true
        }
        actions {
            defaults [:read, :destroy, create: :*, update: :*]
            read :read_for_title {
                argument :title, :string
                prepare |query, _| { see(format!("read for {}", query.arguments["title"])); query }
            }
            update :undo_update {
                accept []
                require_atomic? false
                argument :changeset, :term
                change |changeset, _| {
                    match Changeset::from_value(changeset.get_argument("changeset")) {
                        Ok(original) => {
                            changeset.force_change_attribute("title", original.get_data("title"))
                        }
                        Err(error) => changeset.add_error(error),
                    }
                }
            }
            create :undo_destroy {
                accept []
                argument :record, :struct, constraints: [instance_of: Post]
                change |changeset, _| {
                    let record = changeset.get_argument("record");
                    ["id", "title"].iter().fold(changeset, |changeset, name| {
                        changeset.force_change_attribute(*name, record.field(*name))
                    })
                }
            }
        }
    }
    resource! {
        pub Author, domain: Blog, data_layer: Ets, simple_notifiers: [Seen];
        ets { private? true  transaction_group :guides_reactors }
        attributes {
            uuid_primary_key :id
            attribute :email, :ci_string, public?: true
            attribute :post_count, :integer, default: 0
        }
        actions {
            defaults [:read, create: :*]
            read :get_author_by_email {
                argument :email, :ci_string, allow_nil?: false
                get? true
                filter expr(email == ^arg(:email))
            }
            update :update_post_count {
                argument :fail, :boolean
                validate argument_does_not_equal(:fail, true)
                change atomic_update(:post_count, expr(post_count + 1))
            }
        }
    }
    // A fully valid resource in its entirety. Not all resources need to have state.
    resource! {
        pub Actions, domain: Blog;
        actions {
            action :create_post, :struct {
                constraints instance_of: Post

                argument :blog_title, :string, allow_nil?: false
                argument :blog_body, :string, allow_nil?: false
                argument :author_email, :ci_string, allow_nil?: false

                run reactor(CreatePost)
            }
            action :create_post_directly, :struct {
                constraints instance_of: Post
                transaction? true
                argument :blog_title, :string, allow_nil?: false
                argument :blog_body, :string, allow_nil?: false
                argument :author_email, :ci_string, allow_nil?: false
                run CreatePost
            }
        }
    }

    reactor! {
        pub CreatePost;
        input :blog_title
        input :blog_body
        input :author_email

        read_one :get_author, Author, :get_author_by_email {
            inputs %{email: input(:author_email)}
        }
        create :create_post, Post, :create {
            inputs %{
                title: input(:blog_title),
                body: input(:blog_body),
                author_id: result(:get_author, [:id])
            }
        }
        update :author_post_count, Author, :update_post_count {
            wait_for :create_post
            initial result(:get_author)
        }
        return :create_post
    }
    fn author() -> Record {
        create(Author, map! { email: "a@b" })
    }
    fn blog(title: &str) -> Map {
        map! { blog_title: title, blog_body: "b", author_email: "A@B" }
    }

    #[test]
    fn as_an_action() {
        let author = author();
        for action in ["create_post", "create_post_directly"] {
            let input = ActionInput::for_action(Actions, action, blog("a"), ());
            let post = ash::run_action(input, ()).unwrap();
            assert_eq!(post.field("author_id"), author["id"]);
            // Notifications are only sent once the reactor is complete
            let mut notified = seen();
            notified.sort();
            assert_eq!(notified, ["notified create", "notified update_post_count"]);
        }
        assert_eq!(read(Author, "post_count"), [2.into()]);
    }

    reactor! {
        pub GetPost;
        input :post_id
        get :get_post, Post, :read {
            by %{id: input(:post_id)}
            fail_on_not_found? true
        }
    }
    reactor! {
        pub GetForTitle;
        input :lookup_title
        input :action_title
        get :get_post, Post, :read_for_title {
            by %{title: input(:lookup_title)}
            inputs %{title: input(:action_title)}
        }
    }
    #[test]
    fn single_records() {
        let [first, _, _] = ["a", "b", "b"].map(|title| create(Post, map! { title: title }));
        let found = GetPost::run(map! { post_id: first["id"].clone() }, ()).unwrap();
        assert_eq!(found.field("title"), "a".into());
        let missing = GetPost::run(map! { post_id: ash::uuid::generate() }, ()).unwrap_err();
        assert!(missing.has_kind(ErrorKind::NotFound), "{missing}");

        let get =
            |lookup: &str| GetForTitle::run(map! { lookup_title: lookup, action_title: "x" }, ());
        assert_eq!(get("a").unwrap().field("id"), first["id"]);
        assert_eq!(seen(), ["read for x"]);
        assert_eq!(get("c").unwrap(), Value::Nil);
        assert!(get("b").unwrap_err().has_kind(ErrorKind::MultipleResults));
    }

    reactor! {
        pub FailingCreate;
        create :post, Post, :create {
            inputs %{title: value("new")}
            undo :always
            undo_action :destroy
        }
        flunk :fail, "no" { wait_for :post }
    }
    reactor! {
        pub FailingUpdate;
        input :post
        update :post, Post, :update {
            initial input(:post)
            inputs %{title: value("new")}
            undo :outside_transaction
            undo_action :undo_update
        }
        flunk :fail, "no" { wait_for :post }
    }
    reactor! {
        pub FailingDestroy;
        input :post
        destroy :post, Post, :destroy {
            initial input(:post)
            undo :always
            undo_action :undo_destroy
        }
        flunk :fail, "no" { wait_for :post }
    }
    reactor! {
        pub WithoutUndo;
        create :post, Post, :create { inputs %{title: value("left behind")} }
        flunk :fail, "no" { wait_for :post }
    }
    #[test]
    fn handling_failure() {
        let post = create(Post, map! { title: "old" });
        FailingCreate::run((), ()).unwrap_err();
        assert_eq!(read(Post, "title"), texts(["old"]));
        FailingUpdate::run(map! { post: &post }, ()).unwrap_err();
        assert_eq!(read(Post, "title"), texts(["old"]));
        FailingDestroy::run(map! { post: &post }, ()).unwrap_err();
        assert_eq!(read(Post, "id"), [post["id"].clone()]);
        WithoutUndo::run((), ()).unwrap_err();
        assert_eq!(read_sorted(Post, "title"), texts(["left behind", "old"]));
        assert_eq!(seen(), [""; 0]);
    }

    reactor! {
        pub CreatePostInTransaction;
        input :blog_title
        input :blog_body
        input :author_email
        input :fail, default: false

        read_one :get_author, Author, :get_author_by_email {
            inputs %{email: input(:author_email)}
        }
        transaction :create_post_transaction, [Post, Author] {
            create :create_post, Post, :create {
                inputs %{
                    title: input(:blog_title),
                    body: input(:blog_body),
                    author_id: result(:get_author, [:id])
                }
            }
            update :author_post_count, Author, :update_post_count {
                wait_for :create_post
                initial result(:get_author)
                inputs %{fail: input(:fail)}
            }
            return :create_post
        }
        return :create_post_transaction
    }
    #[test]
    fn transactions() {
        author();
        let post = CreatePostInTransaction::run(blog("a"), ()).unwrap();
        assert_eq!(post.field("title"), "a".into());
        assert_eq!(seen().len(), 2);
        CreatePostInTransaction::run(blog("b").with("fail", true), ()).unwrap_err();
        assert_eq!(read(Post, "title"), texts(["a"]));
        assert_eq!(read(Author, "post_count"), [1.into()]);
        assert_eq!(seen(), [""; 0]);
    }
}
