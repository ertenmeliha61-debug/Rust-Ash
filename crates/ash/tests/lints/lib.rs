//! What the macros expand to must not trigger lints in the code that uses them. This crate only has
//! to compile, also with `cargo clippy --example lints`.

#![deny(warnings, missing_docs, unused, missing_debug_implementations, unreachable_pub)]
#![deny(missing_copy_implementations, trivial_casts, trivial_numeric_casts, unused_qualifications)]
#![deny(clippy::all, clippy::pedantic, clippy::nursery)]

use ash::prelude::*;

/// Definitions in a module, with everything the documentation shows.
pub mod blog {
    use ash::notifier::pub_sub::{Broker, Payload};
    use ash::policy::{PolicyState, SimpleCheck};
    use ash::prelude::*;
    use ash::reactor::{Compensation, Guard};

    enum_type! {
        /// Whether a post is visible.
        pub Status { :draft, published: "Visible to everyone", archived: [label: "Old"] }
    }
    new_type! {
        /// Somewhere to send mail.
        pub Email, subtype_of: :string, constraints: [match: r"@"]
    }
    typed_struct! {
        /// An amount.
        pub Money {
            field :amount, :decimal, allow_nil?: false
            field :currency, :string, default: "EUR"
        }
    }
    signals! {
        /// What happens to posts.
        pub BlogSignals {
            signal :post_created { phase :after_transaction  argument :id, :uuid, allow_nil?: false }
        }
    }

    resource! {
        /// Somebody who writes.
        pub Author, domain: Blog, data_layer: Ets;
        attributes {
            uuid_primary_key :id
            attribute :name, :string, public?: true
            attribute :email, Email, public?: true
            attribute :fee, Money, public?: true
        }
        relationships { has_many :posts, Post }
        aggregates { count :post_count, :posts }
        actions { defaults [:read, :destroy, create: :*, update: :*] }
    }
    resource! {
        /// An address inside of something else.
        pub Address, data_layer: :embedded;
        attributes { attribute :city, :string, public?: true }
    }
    resource_fragment! {
        /// Who may do what.
        pub PostPolicies, of: Post;
        policies {
            bypass actor_attribute_equals(:admin, true) { authorize_if always() }
            policy [action_type(:update), changing_attributes([:title])] {
                description "Only authors"
                forbid_unless relates_to_actor_via(:author)
                authorize_if always()
            }
            policy action_type(:read) { authorize_if expr(author_id == ^actor(:id)) }
            policy always() { authorize_if matches("allowed", |_actor, _context| true)  forbid_if Nobody }
        }
        field_policies { field_policy :* { authorize_if always() } }
        code_interface { define :fragment_search, action: :search, args: [:text], type: :read }
    }
    resource! {
        /// Something to read.
        pub Post, domain: Blog, data_layer: Ets, authorizers: [PolicyAuthorizer], fragments: [PostPolicies];

        resource { description "A blog post"  base_filter expr(is_nil(archived_at))  plural_name :posts }
        ets { private? true }
        attributes {
            uuid_primary_key :id
            attribute :title, :string { allow_nil? false  public? true  constraints [max_length: 100] }
            attribute :status, Status, default: :draft, public?: true
            attribute :tags, {:array, :string}, default: []
            attribute :score, :integer { default 0 }
            attribute :address, Address
            attribute :archived_at, :utc_datetime, default: Value::now
            timestamps()
        }
        relationships { belongs_to :author, Author { allow_nil? false  public? true } }
        calculations {
            calculate :title_length, :integer, expr(string_length(title))
            calculate :matches, :boolean, expr(contains(title, ^arg(:text))) { argument :text, :string }
            calculate :nothing, :string, |records, _context| Ok(vec![Value::Nil; records.len()])
        }
        identities { identity :unique_title, [:title, :author_id], pre_check_with: Blog }
        actions {
            defaults [:read, :destroy, create: :*, update: [:title]]
            create :publish {
                accept [:title]
                argument :notify, :boolean { default false }
                validate present(:title)
                validate compare(:score, greater_than: 0) { where [changing(:score)]  message "no" }
                change set_attribute(:status, :published)
                change |changeset, _context| changeset.force_change_attribute("score", 1)
                change after_action(|_changeset, record, _context| Ok(record))
                emit BlogSignals, :post_created, fields: [:id]
            }
            read :search {
                argument :text, :string, allow_nil?: false
                filter expr(contains(title, ^arg(:text)))
                prepare build(sort: [title: :asc], load: [:author])
                prepare |query, _context| query.limit(10)
                pagination offset?: true, default_limit: 20, countable: true
            }
            update :archive {
                accept []
                require_atomic? false
                change atomic_update(:score, expr(score + 1))
            }
            action :ping, :string {
                argument :name, :string
                run |input, _context| Ok(format!("pong {}", input.get_argument("name")))
            }
            action :register, :struct { argument :name, :string  run reactor(Register) }
        }
        code_interface {
            define :publish, args: [:title, {:optional, :notify}]
            define :get_post, action: :read, get_by: [:id]
            define :find_post, action: :read, get_by_identity: :unique_title, not_found_error?: false
            define :search, args: [:text] { custom_input :limit, :integer, allow_nil?: true }
            define :archive
            define :destroy
            define :ping, namespace: :admin
            define_calculation :title_length, args: [{:ref, :title}]
        }
        pub_sub { module Silent  prefix "post"  publish :publish, ["published", :id] }
    }

    #[derive(Clone, Copy, Debug)]
    struct Silent;
    impl Broker for Silent {
        fn broadcast(&self, _: &str, _: &str, _: Payload, _: Option<Atom>) {}
    }

    domain_fragment! {
        /// The part about authors.
        pub Authors, of: Blog;
        resources {
            resource Author {
                define :list_authors, action: :read
                define :hire, action: :create, args: [:name], namespace: :staff
            }
        }
    }
    domain! {
        /// Everything about posts.
        pub Blog, fragments: [Authors];
        domain { description "The blog" }
        authorization { authorize :by_default  require_actor? false }
        resources {
            resource Post {
                define :list_posts, action: :read
                define :get_post_by_id, action: :read, get_by: [:id]
                define :archive_post, action: :archive, type: :update
                define :delete_post, action: :destroy
            }
        }
    }

    reactor! {
        /// Creates an author and a post.
        pub Register;
        ash { default_domain Blog }
        input :name { transform |name| name.to_string().to_lowercase() }
        input :fail, default: false
        create :author, Author {
            inputs %{name: input(:name)}
            inputs %{email: value("ada@example.com")} { transform |inputs| inputs }
        }
        step :check {
            argument :fail, input(:fail)
            wait_for :author
            run |arguments| if arguments["fail"].is_truthy() { Err("no".into()) } else { Ok(5) }
            compensate |_error| Ok(Compensation::Fail)
            undo || Ok(())
            guard |_arguments, _context| Guard::Continue
            where |_arguments| true
            max_retries 3
        }
        map :posts {
            source value([1, 2])
            create :post, Post, :publish {
                inputs %{title: element(:posts), author_id: result(:author, [:id])}
                authorize? false
            }
        }
        switch :size {
            on result(:check)
            matches? Value::is_nil { flunk :nothing, "nothing" }
            default { template :text { argument :x, input(:name)  template "{x}" } }
        }
        return :author
    }

    /// A check that looks at nothing.
    #[derive(Clone, Copy, Debug)]
    pub struct Nobody;
    impl SimpleCheck for Nobody {
        fn describe(&self) -> String {
            "nobody".into()
        }
        fn matches(&self, _: &Value, _: &PolicyState) -> Result<bool> {
            Ok(false)
        }
    }
}

/// Values of all kinds in expressions and load statements.
#[must_use]
pub fn values(name: &str, number: i64, flag: bool, list: &[String], record: &Record) -> Vec<Expr> {
    let owned = name.to_owned();
    let atom = Atom::new(name);
    let value = Value::from(number);
    let optional = Some(number);
    let reference = &number;
    let numbers = vec![1, 2, 3];
    let id = record["id"].clone();
    let inner = expr!(score > ^number);
    let expressions = vec![
        expr!(title == ^name and score > ^number and hidden == ^flag),
        expr!(title in ^list or title in ^numbers),
        expr!(title == ^owned or title == ^atom or score == ^value),
        expr!(score == ^optional or score == ^reference or id == ^id),
        expr!(^inner and score < ^(number + 1)),
        expr!(author.id == ^record["author_id"]),
        expr!(exists(comments, likes > ^number) and count(comments) > 1),
        expr!(if score > 10 { "good" } else { "bad" }),
        expr!(cond { score > 10 => "good", true => "bad" }),
        expr!(%{total: score + 1, name: ^owned}),
        expr!(inserted_at > ago(7, :day) and type(score, :float) > 1.5),
        expr!(~D[2020-01-31] < day and metadata[:key][0] == 1),
        expr!(lazy(now) == day),
        expr!(^ref(atom) == 1 and ^actor(:id) == author_id and "#{first} #{last}" == ^name),
        expr!(status == :open and not is_nil(title)),
    ];
    // Everything can still be used afterwards.
    drop((owned, value, numbers, id, inner));
    expressions
}
fn now() -> Value {
    Value::now()
}
/// Load statements with values from outside.
#[must_use]
pub fn loads(suffix: &str, amount: i64) -> LoadStatement {
    let query = blog::Post::query();
    load![author, posts: [author: [name]], shout: { suffix: suffix }, more: { by: amount }, comments: (query)]
}
/// Input and options.
///
/// # Errors
///
/// When the post can not be created.
pub fn calls(user: &Record, title: &str) -> Result<Value> {
    let options = opts! { actor: user, authorize: false, load: ["author"] };
    let post = blog::Post::publish(title, None, map! { score: 1 }, options)?;
    blog::Blog::archive_post(&post, (), ())?;
    drop(blog::BlogStaff::hire("Ada", (), ())?);
    drop(blog::PostAdmin::ping((), ())?);
    let context = kw! { a: 1, b: list![1, "x", atom!("y")] };
    drop(context);
    blog::Register::run(map! { name: title }, ())
}
