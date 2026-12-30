//! A network of friends, whose policies depend on each other: policies of the domain, related
//! policies in filters and aggregates, manual relationships and runtime checks.

use super::*;
use ash::data_layer::ets::Ets;
use ash::expr::RefField;
use ash::policy::*;
use ash::query::{Aggregate, AggregateOpts, QueryCalculation};
use ash::resource::manual::{ManualRelationship, ManualRelationshipContext, RelatedRecords};
use ash::resource::{AggregateKind, BulkStrategy};
use std::cell::{Cell, RefCell};

domain! {
    pub Domain;
    resources { resource User  resource FriendLink  resource Post  resource Comment  resource Bio }
    policies {
        policy always() {
            access_type :strict
            authorize_unless actor_attribute_equals(:forbidden_by_domain, true)
        }
    }
}

/// The friends of users, from both sides of the links.
struct Friends;
impl ManualRelationship for Friends {
    fn load(
        &self,
        users: &[Record],
        context: &ManualRelationshipContext,
    ) -> Result<RelatedRecords> {
        let id = |user: &Record| user.value("id");
        let user_ids = Value::list(users.iter().map(id));
        let filter = expr!(source_id in ^user_ids.clone() or destination_id in ^user_ids);
        let trusted = || opts! { authorize: false };
        let links = ash::read(Query::from(FriendLink).filter(filter), trusted())?;
        let pairs: Vec<(Value, Value)> = links
            .iter()
            .flat_map(|link| {
                let (source, destination) = (link.value("source_id"), link.value("destination_id"));
                [(source.clone(), destination.clone()), (destination, source)]
            })
            .collect();
        let ids = Value::list(pairs.iter().map(|(_, friend)| friend.clone()));
        let found: Vec<Record> =
            ash::read(context.query.clone().filter(expr!(id in ^ids)), trusted())?
                .into_iter()
                .collect();
        Ok(users
            .iter()
            .map(|user| {
                let of_user = |friend: &&Record| pairs.contains(&(id(user), id(friend)));
                found.iter().filter(of_user).cloned().collect::<Vec<_>>()
            })
            .collect::<Vec<_>>()
            .into())
    }
}

/// The first of the friends, by name.
struct BestFriend;
impl ManualRelationship for BestFriend {
    fn load(
        &self,
        users: &[Record],
        context: &ManualRelationshipContext,
    ) -> Result<RelatedRecords> {
        let RelatedRecords::InOrder(mut friends) = Friends.load(users, context)? else {
            unreachable!("`Friends` returns the friends in order")
        };
        for friends in &mut friends {
            friends.sort_by_key(|friend| friend.value("name"));
            friends.truncate(1);
        }
        Ok(friends.into())
    }
}

resource! {
    pub User, domain: Domain, data_layer: Ets, authorizers: [PolicyAuthorizer];
    ets { private? true }
    policies {
        policy action_type(:read) {
            forbid_if selecting(:private_email)
            authorize_if always()
        }
        policy action(:always_forbid) { access_type :strict  forbid_if always() }
        policy action_type([:create, :update]) { authorize_if always() }
    }
    attributes {
        uuid_primary_key :id
        attribute :name, :string, public?: true, allow_nil?: false
        attribute :private_email, :string, public?: true
        attribute :forbidden_by_domain, :boolean, default: false
    }
    actions {
        default_accept :*
        defaults [:read, update: :*]
        read :always_forbid {}
        create :create {
            primary? true
            argument :bio_text, :string
            change manage_relationship(:bio_text, :bio, type: :create, value_is_key: :text)
        }
        update :set_bio {
            require_atomic? false
            argument :bio, :string, allow_nil?: false
            change manage_relationship(:bio, type: :direct_control, value_is_key: :text)
        }
    }
    aggregates { first :bio_text, :bio, :text { public? true } }
    relationships {
        has_many :posts, Post, destination_attribute: :author_id, public?: true
        has_many :friends, User { public? true  manual Friends }
        has_one :best_friend, User { public? true  manual BestFriend }
        has_one :bio, Bio, public?: true
    }
}

resource! {
    pub Bio, domain: Domain, data_layer: Ets, authorizers: [PolicyAuthorizer];
    ets { private? true }
    policies { policy always() { authorize_if accessing_from(User, :bio) } }
    attributes {
        uuid_primary_key :id
        attribute :text, :string, public?: true, allow_nil?: false
    }
    actions {
        default_accept :*
        defaults [:read, :destroy, create: :*, update: :*]
    }
    relationships { belongs_to :user, User, public?: true }
}

resource! {
    pub FriendLink, domain: Domain, data_layer: Ets, authorizers: [PolicyAuthorizer];
    ets { private? true }
    policies {
        policy action_type(:create) {
            authorize_if relating_to_actor(:source)
            authorize_if relating_to_actor(:destination)
        }
        policy action_type(:read) {
            authorize_if relates_to_actor_via(:source)
            authorize_if relates_to_actor_via(:destination)
        }
    }
    actions { default_accept :*  defaults [:read, create: :*] }
    relationships {
        belongs_to :source, User, public?: true, allow_nil?: false, primary_key?: true
        belongs_to :destination, User, public?: true, allow_nil?: false, primary_key?: true
    }
}

resource! {
    pub Post, domain: Domain, data_layer: Ets, authorizers: [PolicyAuthorizer];
    ets { private? true }
    policies {
        bypass actor_attribute_equals(:super_user, true) { authorize_if always() }
        policy [action_type(:read)] {
            authorize_if action(:erasable)
            authorize_if relates_to_actor_via(:author)
            authorize_if relates_to_actor_via([:author, :friends])
        }
        policy action_type(:create) { authorize_if always() }
        policy action([:erase, :erasable]) { authorize_if expr(has_context) }
        policy action([:update, :destroy]) { authorize_if relates_to_actor_via(:author) }
    }
    attributes {
        uuid_primary_key :id
        attribute :text, :string, public?: true, allow_nil?: false
    }
    actions {
        default_accept :*
        defaults [:read, :destroy, update: :*]
        create :create { primary? true  accept [:text]  change relate_actor(:author) }
        read :erasable {}
        update :erase { change set_attribute(:text, "[deleted]") }
    }
    aggregates {
        count :count_of_comments, :comments { public? true }
        count :always_forbidden_comments, :comments { public? true  read_action :always_forbid }
        count :always_forbidden_author, :author { public? true  read_action :always_forbid }
        count :count_of_commenters, [:comments, :author] { public? true  uniq? true }
    }
    calculations {
        calculate :count_of_comments_calc, :integer, expr(count_of_comments) { public? true }
        calculate :has_context, :boolean,
            expr(id == ^context(:post_id) and author_id == ^actor(:id))
    }
    relationships {
        belongs_to :author, User, public?: true
        belongs_to :forbidden_field_author, User {
            source_attribute :author_id
            define_attribute? false
            authorize_read_with :error
            allow_forbidden_field? true
        }
        has_many :comments, Comment, public?: true
    }
}

/// Runs an action of its own to find out whether the post is visible.
struct CanSeePost;
impl Check for CanSeePost {
    fn describe(&self) -> String {
        "can view the related post".into()
    }
    fn strict_check(&self, actor: &Value, state: &PolicyState) -> Result<CheckOutcome> {
        let Some(changeset) = state.changeset() else { return Ok(CheckOutcome::Unknown) };
        let post = expr!(id == ^changeset.get_argument("post_id"));
        let opts = opts! { actor: actor.clone(), authorize: true };
        Ok(ash::read_one(Query::from(Post).filter(post), opts)?.is_some().into())
    }
}

thread_local! {
    static CHECKED: RefCell<Vec<usize>> = const { RefCell::new(vec![]) };
    static FAIL_CHECK: Cell<bool> = const { Cell::new(false) };
}
struct RuntimeCheck;
impl Check for RuntimeCheck {
    fn describe(&self) -> String {
        "remembers when it is called".into()
    }
    fn strict_check(&self, _: &Value, _: &PolicyState) -> Result<CheckOutcome> {
        Ok(CheckOutcome::Unknown)
    }
    fn check(
        &self,
        _: &Value,
        items: Vec<Record>,
        _: &Map,
        _: &PolicyState,
    ) -> Result<Vec<Record>> {
        CHECKED.with_borrow_mut(|checked| checked.push(items.len()));
        Ok(if FAIL_CHECK.get() { vec![] } else { items })
    }
}

resource! {
    pub Comment, domain: Domain, data_layer: Ets, authorizers: [PolicyAuthorizer];
    ets { private? true }
    policies {
        policy action_type(:read) {
            authorize_if relates_to_actor_via(:author)
            authorize_if relates_to_actor_via([:author, :friends])
        }
        policy action(:always_forbid) { access_type :strict  forbid_if always() }
        policy action_type(:create) {
            access_type :runtime
            forbid_unless relating_to_actor(:author)
            authorize_if CanSeePost
        }
        policy action(:read_with_runtime_check) {
            access_type :runtime
            authorize_if RuntimeCheck
        }
    }
    attributes {
        uuid_primary_key :id
        attribute :text, :string, public?: true, allow_nil?: false
    }
    actions {
        default_accept :*
        defaults [:read]
        read :always_forbid {}
        create :create {
            primary? true
            accept [:text]
            argument :post_id, :uuid, allow_nil?: false
            change manage_relationship(:post_id, :post, type: :append_and_remove)
            change relate_actor(:author)
        }
        read :read_with_runtime_check {}
    }
    relationships {
        belongs_to :author, User, public?: true
        belongs_to :post, Post, public?: true
    }
}

const MINE: &str = "comment by me on my own post";
const FRIENDS: &str = "comment by my friend on my post";
const HIDDEN: &str = "comment by a friend of a friend on my post";

/// `me` and `my_friend` are friends, and `my_friend` and `stranger`. Each of them wrote a post.
struct Network {
    me: Record,
    my_friend: Record,
    stranger: Record,
    post_by_me: Record,
    post_by_my_friend: Record,
}
impl Network {
    fn new() -> Self {
        let user = |name: &str| {
            seed(
                User,
                map! { name: name, private_email: "secret", bio_text: format!("bio of {name}") },
            )
        };
        let (me, my_friend, stranger) = (user("me"), user("my friend"), user("stranger"));
        for (source, destination) in [(&me, &my_friend), (&my_friend, &stranger)] {
            let input = map! {
                source_id: source.value("id"), destination_id: destination.value("id")
            };
            ash::create_input(FriendLink, input, opts! { actor: source }).unwrap();
        }
        let post = |author: &Record, text: &str| {
            ash::create_input(Post, map! { text: text }, opts! { actor: author }).unwrap()
        };
        let post_by_me = post(&me, "post by me");
        let post_by_my_friend = post(&my_friend, "post by my friend");
        let post_by_stranger = post(&stranger, "post by stranger");
        let network = Network { me, my_friend, stranger, post_by_me, post_by_my_friend };
        network.comment(&network.post_by_me, &network.me, MINE);
        network.comment(&network.post_by_me, &network.my_friend, FRIENDS);
        network.comment(&network.post_by_me, &network.stranger, HIDDEN);
        network.comment(&post_by_stranger, &network.stranger, "comment on their own post");
        network.comment(&network.post_by_my_friend, &network.stranger, "comment on friend's post");
        network
    }
    fn comment(&self, post: &Record, author: &Record, text: &str) -> Record {
        let input = map! { post_id: post.value("id"), text: text };
        ash::create_input(Comment, input, opts! { actor: author, authorize: false }).unwrap()
    }
    fn as_me(&self) -> Opts {
        opts! { actor: &self.me }
    }
    fn read(&self, query: impl Into<Query>) -> Vec<Record> {
        ash::read(query, self.as_me()).unwrap().into_iter().collect()
    }
    fn my_post(&self) -> Query {
        Query::from(Post).filter(expr!(id == ^self.post_by_me.value("id")))
    }
}
/// Asks for the posts that match in every way there is.
#[track_caller]
fn assert_finds(network: &Network, query: Query, expected: &[&str]) {
    let me = || network.as_me();
    let context = format!("{query:?}");
    assert_eq!(texts(&network.read(query.clone())), expected, "{context}");
    assert_eq!(ash::count(query.clone(), me()).unwrap(), expected.len(), "{context}");
    assert_eq!(ash::exists(query.clone(), me()).unwrap(), !expected.is_empty(), "{context}");
    let mut listed = ash::list(query.clone(), "text", me()).unwrap();
    listed.sort();
    assert_eq!(listed, expected.iter().map(|text| Value::from(*text)).collect::<Vec<_>>());
    let count = aggregate(query, AggregateOpts::new(), AggregateKind::Count, network);
    assert_eq!(count, expected.len().into(), "{context}");
}
fn texts(records: &[Record]) -> Vec<String> {
    let mut texts: Vec<String> = records.iter().map(|r| r["text"].to_string()).collect();
    texts.sort();
    texts
}

#[test]
fn reads_are_limited() {
    let network = Network::new();
    assert_eq!(texts(&network.read(Post)), ["post by me", "post by my friend"]);
    assert_eq!(texts(&network.read(Comment)), [MINE, FRIENDS]);
}

#[test]
fn policies_of_the_domain() {
    let network = Network::new();
    let actor = network.me.with("forbidden_by_domain", true);
    let error = assert_forbidden(ash::read(Post, opts! { actor: &actor }));
    let text = report::report(&error);
    let line = "authorize unless: actor.forbidden_by_domain == true | ✓ | ⬇";
    assert!(text.contains(line), "{text}");
}

#[test]
fn comments_of_others_on_their_posts() {
    let network = Network::new();
    let comment = |author: &Record| {
        let input = map! { post_id: network.post_by_me.value("id"), text: "hi" };
        ash::create_input(Comment, input, opts! { actor: author })
    };
    comment(&network.my_friend).unwrap();
    assert_forbidden(comment(&network.stranger));
}

#[test]
fn filters_only_see_what_the_actor_can_read() {
    let network = Network::new();
    let matching = |text: &str| map! { comments: map! { text: text } };
    let trusted = Query::from(Post).filter(expr!(comments.text == ^HIDDEN));
    assert_eq!(ash::read(trusted, opts! { authorize: false }).unwrap().len(), 1);
    for (text, expected) in [(HIDDEN, &[][..]), (MINE, &["post by me"])] {
        let inputs = [
            Query::from(Post).filter_input(matching(text)),
            Query::from(Post).filter_input(expr!(exists(comments, text == ^text))),
            Query::from(Post).filter_input(expr!(%{text: comments.text} == %{text: ^text})),
            Query::from(Post).filter_input(expr!(%{"text" => comments.text} == %{"text" => ^text})),
        ];
        for query in inputs {
            assert_finds(&network, query, expected);
        }
    }
    let any_comment = Query::from(Post).filter_input(expr!(exists(comments, true)));
    assert_eq!(texts(&network.read(any_comment)), ["post by me"]);
}

#[test]
fn manual_relationships() {
    let network = Network::new();
    let query = Query::from(User).select(&["name"]).load(("friends", ["name"])).sort("name");
    let friends = |user: Record| {
        let friends = user.related_list("friends").into_iter();
        let mut names: Vec<String> = friends.map(|friend| friend["name"].to_string()).collect();
        names.sort();
        names
    };
    let friends: Vec<Vec<String>> = network.read(query).into_iter().map(friends).collect();
    assert_eq!(friends, [vec!["my friend"], vec!["me", "stranger"], vec!["my friend"]]);

    let query = Query::from(User).filter(expr!(best_friend.name == "me"));
    let users = network.read(query.deselect(&["private_email"]).load("best_friend"));
    assert_eq!(users.len(), 1);
    assert_eq!(users[0].related("best_friend").unwrap()["name"], "me".into());
}

#[test]
fn relationships_that_are_forbidden() {
    let network = Network::new();
    let query = Query::from(Post).load("forbidden_field_author");
    let posts = network.read(query);
    assert_eq!(posts.len(), 2);
    assert!(posts.iter().all(|post| post["forbidden_field_author"].is_forbidden_field()));
    let forbidden = || Query::from(User).for_read("always_forbid", map! {}, ());
    let post = || network.post_by_me.clone();
    for load in [
        ash::load![comments: [], forbidden_field_author: (forbidden())],
        ash::load![forbidden_field_author: (forbidden()), comments: []],
    ] {
        let post = ash::load(post(), load, network.as_me()).unwrap();
        assert!(!post.related_list("comments").is_empty());
        assert!(post["forbidden_field_author"].is_forbidden_field());
    }
    assert_forbidden(ash::load(post(), ("author", forbidden()), network.as_me()));
    let query = Query::from(Post).load(("author", forbidden()));
    assert_forbidden(ash::read(query, network.as_me()));
}

#[test]
fn loaded_aggregates() {
    let network = Network::new();
    let load = |fields: &[&str], opts: Opts| {
        let query = network.my_post().load(fields.to_vec());
        ash::read_one(query, opts).unwrap().unwrap()
    };
    let counts = &["count_of_comments", "count_of_comments_calc", "count_of_commenters"];
    let mine = load(counts, network.as_me());
    let all = load(counts, opts! { authorize: false });
    for count in counts {
        assert_eq!((&mine[count], &all[count]), (&2.into(), &3.into()), "{count}");
    }
    let forbidden = &["always_forbidden_comments", "always_forbidden_author"];
    let post = load(forbidden, network.as_me());
    assert!(forbidden.iter().all(|count| post[count] == 0.into()));

    let sorted = Query::from(Post).load("count_of_comments_calc").sort("-count_of_comments_calc");
    let counts: Vec<Value> =
        network.read(sorted).iter().map(|post| post.value("count_of_comments_calc")).collect();
    assert_eq!(counts, [2.into(), 0.into()]);
}

#[test]
fn aggregates_in_filters_and_sorts() {
    let network = Network::new();
    for (count, posts) in [(3, &[][..]), (2, &["post by me"])] {
        for query in [
            Query::from(Post).filter_input(map! { count_of_comments: count }),
            Query::from(Post).filter_input(map! { count_of_comments_calc: count }),
            Query::from(Post).filter(expr!(count_of_comments == ^count)),
            Query::from(Post).filter(expr!(count_of_comments == ^count)).load("count_of_comments"),
        ] {
            assert_finds(&network, query, posts);
        }
    }
    // By number of all comments, the post of my friend would come first.
    for _ in 0..3 {
        network.comment(&network.post_by_my_friend, &network.stranger, "hidden");
    }
    let query = Query::from(Post).sort_input("-count_of_comments").limit(1);
    assert_eq!(texts(&network.read(query.clone())), ["post by me"]);
    assert_eq!(ash::list(query, "text", network.as_me()).unwrap(), ["post by me".into()]);
    let sorted = Query::from(Post).load("count_of_comments_calc").sort("-count_of_comments_calc");
    let counts: Vec<Value> =
        network.read(sorted).iter().map(|post| post.value("count_of_comments_calc")).collect();
    assert_eq!(counts, [2.into(), 0.into()]);
}

fn aggregate(query: Query, opts: AggregateOpts, kind: AggregateKind, network: &Network) -> Value {
    aggregate_with(query, opts, kind, network.as_me())
}
fn aggregate_with(query: Query, opts: AggregateOpts, kind: AggregateKind, as_: Opts) -> Value {
    let values = ash::aggregate(query, vec![("n".into(), kind, opts)], as_).unwrap();
    values.get_atom("n").cloned().unwrap()
}

#[test]
fn aggregates_over_aggregates() {
    let network = Network::new();
    let field = |name: &str| AggregateOpts {
        field: Some(RefField::Name(name.into())),
        ..Default::default()
    };
    for name in ["count_of_comments", "count_of_comments_calc"] {
        let run = |kind| aggregate(network.my_post(), field(name), kind, &network);
        assert_eq!(run(AggregateKind::Sum), 2.into(), "{name}");
        assert_eq!(run(AggregateKind::Max), 2.into(), "{name}");
        assert_eq!(run(AggregateKind::List), list![2], "{name}");
        assert_eq!(ash::sum(network.my_post(), name, network.as_me()).unwrap(), 2.into());
        let everything = opts! { authorize: false };
        let all = aggregate_with(network.my_post(), field(name), AggregateKind::Sum, everything);
        assert_eq!(all, 3.into(), "{name}");
    }

    // An aggregate that is only made for this one.
    let path = vec!["comments".into()];
    let texts = AggregateOpts::new().field("text");
    let texts = Aggregate::new(Post.into(), "texts", AggregateKind::List, path, texts).unwrap();
    let opts = AggregateOpts::new().field(RefField::Aggregate(texts.into()));
    let found = aggregate(network.my_post(), opts, AggregateKind::List, &network);
    let mut found: Vec<Value> = found.wrap_list().into_iter().flat_map(Value::wrap_list).collect();
    found.sort();
    assert_eq!(found, [MINE.into(), FRIENDS.into()]);

    let me = Query::from(User).filter(expr!(id == ^network.me.value("id"))).select(&["id"]);
    let expression = |text: &str| {
        let expr = expr!(count(comments, query: [filter: expr(text == ^text)]));
        let type_ = Some(TypeRef::from("integer"));
        let calculation = QueryCalculation::from_expr("matching", expr, type_, kw! {}).unwrap();
        AggregateOpts {
            field: Some(RefField::Calculation(calculation.into())),
            ..Default::default()
        }
    };
    for (opts, expected) in [
        (field("count_of_comments"), 2),
        (field("count_of_comments_calc"), 2),
        (expression(MINE), 1),
        (expression(HIDDEN), 0),
    ] {
        let query = me.clone().aggregate("n", AggregateKind::Sum, &["posts"], opts);
        let user = network.read(query).remove(0);
        assert_eq!(user.aggregates.get_name("n"), Some(&expected.into()));
    }

    // In a filter
    for (sum, expected) in [
        (expr!(sum(posts, field: :count_of_comments) == 2), 1),
        (expr!(sum(posts, field: :count_of_comments_calc) == 2), 1),
        (expr!(sum(posts, field: :count_of_comments_calc) == 3), 0),
    ] {
        let query = me.clone().filter(sum);
        assert_eq!(ash::count(query.clone(), network.as_me()).unwrap(), expected, "{query:?}");
    }
}

#[test]
fn aggregates_with_filters() {
    let network = Network::new();
    let count = |query: Query| {
        let opts = AggregateOpts { query: Some(Box::new(query)), ..Default::default() };
        aggregate(network.my_post(), opts, AggregateKind::Count, &network)
    };
    let by_count = |count: i64| Query::from(Post).filter(expr!(count_of_comments == ^count));
    assert_eq!((count(by_count(3)), count(by_count(2))), (0.into(), 1.into()));
    let opts = AggregateOpts::new().query(by_count(3));
    let everything = opts! { authorize: false };
    let all = aggregate_with(network.my_post(), opts, AggregateKind::Count, everything);
    assert_eq!(all, 1.into());
    let by_text =
        |text: &str| Query::from(Post).filter_input(map! { comments: map! { text: text } });
    assert_eq!((count(by_text(HIDDEN)), count(by_text(MINE))), (0.into(), 1.into()));
}

#[test]
fn bulk_actions() {
    let queries: [(fn() -> Query, usize); 4] = [
        (|| Query::from(Post).filter_input(map! { comments: map! { text: HIDDEN } }), 0),
        (|| Query::from(Post).filter_input(map! { comments: map! { text: MINE } }), 1),
        (|| Query::from(Post).filter_input(map! { count_of_comments: 3 }), 0),
        (|| Query::from(Post).filter_input(map! { count_of_comments: 2 }), 1),
    ];
    for (query, expected) in queries {
        let network = Network::new();
        let query = query().filter(expr!(id == ^network.post_by_me.value("id")));
        let opts = || network.as_me().strategy(&[BulkStrategy::Atomic]).return_records(true);
        let updated = ash::bulk_update(query.clone(), "update", map! { text: "x" }, opts());
        assert_eq!(updated.records.unwrap().len(), expected);
        let destroyed = ash::bulk_destroy(query, "destroy", map! {}, opts());
        assert_eq!(destroyed.records.unwrap().len(), expected);
    }
}

#[test]
fn loads_respect_accessing_from() {
    let network = Network::new();
    let load = |field: &str| {
        let me = ash::load(network.me.clone(), field, network.as_me()).unwrap();
        me.value(field)
    };
    assert_eq!(load("bio").field("text"), "bio of me".into());
    let opts = network.as_me().action("set_bio").select(&["name"]);
    ash::update_input(&network.me, map! { bio: "New bio!" }, opts).unwrap();
    assert_eq!(load("bio_text"), "New bio!".into());
    // In a filter, the relationship stands for the primary key of the related record.
    let having = |bio: Value| {
        let users = Query::from(User).filter(expr!(bio == ^bio)).deselect(&["private_email"]);
        network.read(users).len()
    };
    assert_eq!((having("New bio!".into()), having(load("bio").field("id"))), (0, 1));
    assert_forbidden(ash::read(Bio, network.as_me()));

    // The posts of users can be loaded without selecting what is forbidden.
    let users = network.read(Query::from(User).deselect(&["private_email"]));
    ash::load(users, "posts", network.as_me()).unwrap();
    assert_forbidden(ash::read(User, network.as_me()));
}

#[test]
fn runtime_checks() {
    let network = Network::new();
    let read = || {
        let query = Query::from(Comment)
            .for_read("read_with_runtime_check", map! {}, network.as_me())
            .filter(expr!(text == ^MINE));
        network.read(query).len()
    };
    assert_eq!(read(), 1);
    assert_eq!(CHECKED.take(), [1]);
    FAIL_CHECK.set(true);
    assert_eq!(read(), 0);
    assert_eq!(CHECKED.take(), [1]);
}

#[test]
fn calculations_get_the_context_and_the_actor() {
    let network = Network::new();
    let id = network.post_by_me.value("id");
    let opts = |action: &str| network.as_me().context(map! { post_id: id.clone() }).action(action);
    assert_eq!(ash::read(Post, opts("erasable")).unwrap().len(), 1);
    let erased = ash::update_input(&network.post_by_me, map! {}, opts("erase")).unwrap();
    assert_eq!(erased["text"], "[deleted]".into());
    let opts = network.as_me().action("erase");
    assert_forbidden(ash::update_input(&network.post_by_me, map! {}, opts));
}
