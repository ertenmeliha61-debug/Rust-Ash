//! `documentation/topics/resources/relationships.md` and `usage-rules/relationships.md`, except for
//! managing relationships

use super::*;
use ash::query::QueryPart;
use ash::resource::manual::{ManualRelationship, ManualRelationshipContext, RelatedRecords};
use std::collections::HashMap;

resource! {
    pub User, domain: Guides, data_layer: Ets;
    ets { private? true }
    actions { defaults [:read] }
    attributes {
        uuid_primary_key :id
        attribute :name, :string
        attribute :number, :integer
    }
    relationships {
        has_one :profile, Profile
        has_many :tweets, Tweet
        has_one :latest_tweet, Tweet { sort inserted_at: :desc }
        has_many :follows, Follow, destination_attribute: :followed_id
        many_to_many :followers, User {
            through Follow
            source_attribute_on_join_resource :followed_id
            destination_attribute_on_join_resource :follower_id
        }
    }
    aggregates { count :follower_count, :followers }
}
resource! {
    pub Profile, domain: Guides, data_layer: Ets;
    ets { private? true }
    actions { defaults [:read, create: :*] }
    attributes { uuid_primary_key :id }
    relationships { belongs_to :user, User { public? true } }
    identities {
        // Creates a unique constraint on the `user_id` foreign key
        identity :user_id, [:user_id], pre_check?: true
    }
}
resource! {
    pub Follow, domain: Guides, data_layer: Ets;
    ets { private? true }
    actions { defaults [:read] }
    relationships {
        belongs_to :followed, User, primary_key?: true, allow_nil?: false
        belongs_to :follower, User, primary_key?: true, allow_nil?: false
    }
}
new_type! { pub OwnerNumber, subtype_of: :integer }
resource! {
    pub Tweet, domain: Guides, data_layer: Ets;
    ets { private? true }
    actions { defaults [:read, create: :*] }
    attributes {
        uuid_primary_key :id
        attribute :body, :string
        attribute :inserted_at, :integer
        attribute :owner_foo, OwnerNumber
    }
    relationships {
        belongs_to :user, User
        belongs_to :editor, User {
            source_attribute :edited_by
            destination_attribute :number
            attribute_type :integer
            attribute_writable? false
            attribute_public? true
        }
        // With an attribute of its own
        belongs_to :owner, User {
            define_attribute? false
            source_attribute :owner_foo
            destination_attribute :number
        }
        many_to_many :hashtags, Hashtag {
            through TweetHashtag
            source_attribute_on_join_resource :tweet_id
            destination_attribute_on_join_resource :hashtag_id
        }
    }
}
resource! {
    pub Hashtag, domain: Guides, data_layer: Ets;
    ets { private? true }
    actions { defaults [:read] }
    attributes { uuid_primary_key :id  attribute :name, :string }
}
resource! {
    pub TweetHashtag, domain: Guides, data_layer: Ets;
    ets { private? true }
    relationships {
        belongs_to :tweet, Tweet, primary_key?: true, allow_nil?: false
        belongs_to :hashtag, Hashtag, primary_key?: true, allow_nil?: false
    }
    actions { defaults [:read, :destroy, create: :*, update: :*] }
}

fn id(record: &Record) -> Value {
    record["id"].clone()
}
fn user(name: &str) -> Record {
    create(User, map! { name: name })
}
/// `follower` follows `followed`.
fn follow(follower: &Record, followed: &Record) {
    create(Follow, map! { follower_id: id(follower), followed_id: id(followed) });
}
/// A field of the related records, sorted.
fn related(record: &Record, relationship: &str, field: &str) -> Vec<Value> {
    let related = record.related_list(relationship);
    let mut values: Vec<Value> = related.iter().map(|record| record.value(field)).collect();
    values.sort();
    values
}

#[test]
fn defaults() {
    let tweet = Tweet::resource();
    let attribute = |name: &str| tweet.attribute(Atom::new(name)).unwrap();
    let user = tweet.relationship("user").unwrap();
    assert_eq!([user.source_attribute(), user.destination_attribute()], ["user_id", "id"]);
    assert_eq!(attribute("user_id").type_, TypeRef::from("uuid"));
    assert!(attribute("user_id").writable && !attribute("user_id").public);
    let edited_by = attribute("edited_by");
    assert_eq!(edited_by.type_, TypeRef::from("integer"));
    assert!(!edited_by.writable && edited_by.public);
    let profile = User::resource().relationship("profile").unwrap();
    assert_eq!([profile.source_attribute(), profile.destination_attribute()], ["id", "user_id"]);
    assert_eq!(TweetHashtag::resource().primary_key(), ["tweet_id", "hashtag_id"]);
}

#[test]
fn belongs_to() {
    let zach = create(User, map! { number: 7 });
    let tweet = create(Tweet, map! { user_id: id(&zach), edited_by: 7, owner_foo: 7 });
    let tweet = ash::load(tweet, ["user", "editor", "owner"], ()).unwrap();
    for name in ["user", "editor", "owner"] {
        assert_eq!(tweet.related(name).unwrap(), &zach, "{name}");
    }
}

#[test]
fn has_one() {
    let zach = user("zach");
    let input = || map! { user_id: id(&zach) };
    ash::create_input(Profile, input(), ()).unwrap();
    assert!(ash::create_input(Profile, input(), ()).is_err());
    for (body, time) in [("a", 1), ("c", 3), ("b", 2)] {
        create(Tweet, map! { user_id: id(&zach), body: body, inserted_at: time });
    }
    let zach = ash::get(User, &zach["id"], opts! { load: ["latest_tweet", "profile"] }).unwrap();
    assert_eq!(zach.related("latest_tweet").unwrap()["body"], "c".into());
    assert!(zach.related("profile").is_some());
}

#[test]
fn many_to_many() {
    let tweets = ["a", "b"].map(|body| create(Tweet, map! { body: body }));
    let tags = ["x", "y"].map(|name| create(Hashtag, map! { name: name }));
    for (tweet, tag) in [(0, 0), (0, 1), (1, 1)] {
        let input = map! { tweet_id: id(&tweets[tweet]), hashtag_id: id(&tags[tag]) };
        create(TweetHashtag, input);
    }
    let loaded = ash::load(tweets.to_vec(), "hashtags", ()).unwrap();
    assert_eq!(related(&loaded[0], "hashtags", "name"), texts(["x", "y"]));
    assert_eq!(related(&loaded[1], "hashtags", "name"), texts(["y"]));
    let query = Query::new(Tweet).filter(expr!(hashtags.name == "x"));
    assert_eq!(read(query, "body"), texts(["a"]));
}

#[test]
fn loading() {
    let [a, b, c] = ["a", "b", "c"].map(user);
    follow(&b, &a);
    follow(&c, &a);
    follow(&c, &b);
    create(Tweet, map! { user_id: id(&b), body: "hi" });

    let loaded = ash::load(a.clone(), "tweets", ()).unwrap();
    assert_eq!(loaded.related_list("tweets"), []);
    let users = ash::load(vec![a.clone(), b.clone()], ["tweets", "followers"], ()).unwrap();
    assert_eq!(related(&users[1], "tweets", "body"), texts(["hi"]));
    assert_eq!(related(&users[0], "followers", "name"), texts(["b", "c"]));
    let users = ash::read(Query::new(User).load("tweets"), ()).unwrap();
    assert!(users.iter().all(|user| user.is_loaded("tweets")));

    // Nested
    let nested = ash::load(a.clone(), load![followers: [tweets, followers]], ()).unwrap();
    let followers = nested.related_list("followers");
    let b_loaded = followers.iter().find(|user| user["id"] == b["id"]).unwrap();
    assert_eq!(related(b_loaded, "tweets", "body"), texts(["hi"]));
    assert_eq!(related(b_loaded, "followers", "name"), texts(["c"]));

    // With a query
    let followers = Query::new(User).sort([("follower_count", ash::sort::SortOrder::Desc)]);
    let loaded = ash::load(a.clone(), load![followers: (followers.clone())], ()).unwrap();
    let names: Vec<Value> =
        loaded.related_list("followers").iter().map(|user| user["name"].clone()).collect();
    assert_eq!(names, texts(["b", "c"]));
    let loaded = ash::load(a.clone(), ("followers", followers.load("followers")), ()).unwrap();
    assert!(loaded.related_list("followers")[0].is_loaded("followers"));

    // The later query takes precedence, but nested loads are combined
    let named = |name: &str| Query::new(User).filter(expr!(name == ^name));
    let query = Query::new(User)
        .load(("followers", named("b").load("tweets")))
        .load(("followers", named("c").load("profile")))
        .filter(expr!(name == "a"));
    let a = ash::read_one(query, ()).unwrap().unwrap();
    let followers = a.related_list("followers");
    assert_eq!(related(&a, "followers", "name"), texts(["c"]));
    assert!(followers[0].is_loaded("tweets") && followers[0].is_loaded("profile"));
}

#[test]
fn strict_loads() {
    let zach = user("zach");
    create(Tweet, map! { user_id: id(&zach), body: "hi", inserted_at: 1 });
    let load = load![tweets: [body]];
    let query = Query::new(User).load_with(load.clone(), true);
    for user in [
        ash::read_one(query, ()).unwrap().unwrap(),
        ash::load(zach.clone(), load, opts! { strict: true }).unwrap(),
    ] {
        let tweet = &user.related_list("tweets")[0];
        assert_eq!(tweet["body"], "hi".into());
        assert!(tweet["inserted_at"].is_not_loaded());
    }
    // Create, update and destroy actions accept it as well
    let options = opts! { load: load![user: [name]], strict: true };
    let profile = ash::create_input(Profile, map! { user_id: id(&zach) }, options).unwrap();
    let user = profile.related("user").unwrap();
    assert_eq!(user["name"], "zach".into());
    assert!(user["number"].is_not_loaded());
}

// Through other relationships

resource! {
    pub Post, domain: Guides, data_layer: Ets;
    ets { private? true }
    actions { defaults [:read] }
    attributes { uuid_primary_key :id  attribute :title, :string  attribute :score, :integer }
    relationships {
        // The intermediate relationship to the join resource
        has_many :post_links, PostLink { destination_attribute :source_id }
        // A through relationship that follows post_links -> destination
        has_many :linked_posts, Post { through [:post_links, :destination] }
        has_one :first_linked_post, Post {
            through [:post_links, :destination]
            sort title: :asc
        }
        // Paths can go through other paths
        has_many :linked_twice, Post { through [:linked_posts, :linked_posts] }
    }
    aggregates {
        count :link_count, :linked_posts
        max :best_link, :linked_posts, :score
    }
}
resource! {
    pub PostLink, domain: Guides, data_layer: Ets, authorizers: [PolicyAuthorizer];
    ets { private? true }
    actions { defaults [:read] }
    attributes { uuid_primary_key :id  attribute :secret, :boolean, default: false }
    relationships {
        belongs_to :source, Post
        belongs_to :destination, Post
    }
    policies { policy always() { authorize_if expr(not secret) } }
}

#[test]
fn through_relationships() {
    let post = |title: &str, score: i64| create(Post, map! { title: title, score: score });
    let [a, b, c, d] = [("a", 1), ("b", 2), ("c", 3), ("d", 4)].map(|(t, s)| post(t, s));
    for (source, destination, secret) in
        [(&a, &c, false), (&a, &b, false), (&a, &d, true), (&b, &d, false)]
    {
        let input = map! { source_id: id(source), destination_id: id(destination), secret: secret };
        create(PostLink, input);
    }
    let all = ["linked_posts", "first_linked_post", "linked_twice", "link_count", "best_link"];
    let loaded = ash::load(a.clone(), all, opts! { authorize: false }).unwrap();
    assert_eq!(related(&loaded, "linked_posts", "title"), texts(["b", "c", "d"]));
    assert_eq!(loaded.related("first_linked_post").unwrap(), &b);
    assert_eq!(related(&loaded, "linked_twice", "title"), texts(["d"]));
    assert_eq!([&loaded["link_count"], &loaded["best_link"]], [&3.into(), &4.into()]);
    // Records that can not be read on the way are left out
    let loaded = ash::load(a, "linked_posts", opts! { authorize: true }).unwrap();
    assert_eq!(related(&loaded, "linked_posts", "title"), texts(["b", "c"]));

    let query = Query::new(Post).filter(expr!(linked_posts.title == "d")).sort("title");
    assert_eq!(read(query, "title"), texts(["a", "b"]));
}

#[test]
fn through_relationships_can_not_be_managed() {
    resource! {
        pub Managing, domain: Guides, data_layer: Ets;
        attributes { uuid_primary_key :id }
        relationships {
            has_many :links, PostLink, destination_attribute: :source_id
            has_many :linked, Post { through [:links, :destination] }
        }
        actions {
            update :update {
                argument :linked, {:array, :uuid}
                change manage_relationship(:linked, type: :append)
            }
        }
    }
    let error = Managing::resource().verify().unwrap_err();
    assert!(error.to_string().contains("has a through path"), "{error}");
}

// Without attributes

resource! {
    pub Issue, domain: Guides, data_layer: Ets;
    ets { private? true }
    actions { defaults [:read] }
    attributes { uuid_primary_key :id  attribute :priority, :integer }
    relationships {
        has_many :higher_priority_tickets, Issue {
            no_attributes? true
            // `parent` puts the expression on this resource, so this is "tickets with priority
            // higher than this ticket"
            filter expr(priority > parent(priority))
        }
    }
}
resource! {
    pub Organization, domain: Guides, data_layer: Ets;
    ets { private? true }
    actions { defaults [:read] }
    attributes { uuid_primary_key :id }
    relationships { has_many :employees, Employee, no_attributes?: true }
}
resource! {
    pub Employee, domain: Guides, data_layer: Ets;
    ets { private? true }
    actions { defaults [:read] }
    attributes { uuid_primary_key :id  attribute :name, :string }
    multitenancy { strategy :context }
}

#[test]
fn no_attributes() {
    let issues = [1, 2, 3].map(|priority| create(Issue, map! { priority: priority }));
    let issues = ash::load(issues.to_vec(), "higher_priority_tickets", ()).unwrap();
    let found = |index: usize| related(&issues[index], "higher_priority_tickets", "priority");
    assert_eq!([found(0), found(1), found(2)], [vec![2.into(), 3.into()], vec![3.into()], vec![]]);

    let organization = create(Organization, map! {});
    for (name, tenant) in [("Ann", "org_1"), ("Bob", "org_2")] {
        ash::seed::seed(Employee, map! { name: name }, opts! { tenant: tenant }).unwrap();
    }
    let organization = ash::load(organization, "employees", opts! { tenant: "org_1" }).unwrap();
    assert_eq!(related(&organization, "employees", "name"), texts(["Ann"]));
}

// Manual relationships

resource! {
    pub Representative, domain: Guides, data_layer: Ets;
    ets { private? true }
    actions { defaults [:read] }
    attributes { uuid_primary_key :id  attribute :priority_threshold, :integer }
    relationships {
        has_many :tickets, Ticket
        has_many :tickets_above_threshold, Ticket { manual TicketsAboveThreshold }
        has_many :sorted_elsewhere, Ticket { manual {FromAnotherSource, priorities: vec![3, 9, 5]} }
    }
}
resource! {
    pub Ticket, domain: Guides, data_layer: Ets;
    ets { private? true }
    actions { defaults [:read] }
    attributes {
        uuid_primary_key :id
        attribute :priority, :integer
        attribute :subject, :string
    }
    relationships { belongs_to :representative, Representative }
}
struct TicketsAboveThreshold;
impl ManualRelationship for TicketsAboveThreshold {
    fn load(
        &self,
        records: &[Record],
        context: &ManualRelationshipContext,
    ) -> Result<RelatedRecords> {
        // Use existing records to limit results
        let ids: Vec<Value> = records.iter().map(id).collect();
        let query = (context.query.clone())
            // Otherwise it would not be there in strict loads
            .ensure_selected(&["representative_id"])
            .filter(expr!(representative_id in ^ids))
            .filter(expr!(priority > representative.priority_threshold));
        let mut tickets: HashMap<Value, Vec<Record>> = HashMap::new();
        for ticket in ash::read(query, context.to_opts())? {
            tickets.entry(ticket["representative_id"].clone()).or_default().push(ticket);
        }
        // Return the tickets to relate to each representative in `records`
        let of = |record: &Record| tickets.remove(&record["id"]).unwrap_or_default();
        Ok(records.iter().map(of).collect::<Vec<_>>().into())
    }
}
/// Records that do not come from a data layer, and are already sorted.
struct FromAnotherSource {
    priorities: Vec<i64>,
}
impl ManualRelationship for FromAnotherSource {
    fn load(
        &self,
        records: &[Record],
        context: &ManualRelationshipContext,
    ) -> Result<RelatedRecords> {
        // Unset the sort, which was applied already, and apply the rest of the query in memory
        let query = context.query.clone().unset(&[QueryPart::Sort]);
        let related = |_: &Record| {
            let data = self
                .priorities
                .iter()
                .map(|priority| Record::build(Ticket::resource(), map! { priority: *priority }));
            query.apply_to(data.collect(), context.to_opts())
        };
        Ok(records.iter().map(related).collect::<Result<Vec<_>>>()?.into())
    }
}

#[test]
fn manual_relationships() {
    let representatives =
        [1, 5].map(|threshold| create(Representative, map! { priority_threshold: threshold }));
    for (representative, priority) in [(0, 1), (0, 2), (0, 7), (1, 4), (1, 6)] {
        let representative = id(&representatives[representative]);
        create(
            Ticket,
            map! { priority: priority, representative_id: representative, subject: "a" },
        );
    }
    let load = |load: LoadStatement, options: Opts| {
        let loaded = ash::load(representatives.to_vec(), load, options).unwrap();
        ["tickets_above_threshold", "sorted_elsewhere"].map(|name| {
            loaded.iter().map(|record| related(record, name, "priority")).collect::<Vec<_>>()
        })
    };
    let expected = [vec![2.into(), 7.into()], vec![6.into()]];
    assert_eq!(load("tickets_above_threshold".into(), opts! {})[0], expected);
    let strict = load![tickets_above_threshold: [id, priority]];
    assert_eq!(load(strict.clone(), opts! { strict: true })[0], expected);
    let query = Query::new(Ticket).filter(expr!(priority > 2));
    let filtered = load(("tickets_above_threshold", query.clone()).into(), opts! {});
    assert_eq!(filtered[0], [vec![7.into()], vec![6.into()]]);

    let query = Query::new(Ticket).filter(expr!(priority > 4)).sort("priority");
    let filtered = load(("sorted_elsewhere", query.clone()).into(), opts! {});
    assert_eq!(filtered[1], [vec![5.into(), 9.into()], vec![5.into(), 9.into()]]);
    let limited = ("sorted_elsewhere", query.limit(1));
    let error = ash::load(representatives.to_vec(), limited, ()).unwrap_err();
    assert!(error.has_kind(ErrorKind::InvalidLoadQuery), "{error}");
}

// The rules

resource! {
    pub Blogpost, domain: Guides, data_layer: Ets;
    ets { private? true }
    actions { defaults [:read] }
    attributes { uuid_primary_key :id  attribute :title, :string }
    relationships {
        has_many :comments, Comment { filter expr(is_approved == true)  sort number: :desc }
        many_to_many :tags, Hashtag {
            through BlogpostTag
            source_attribute_on_join_resource :post_id
            destination_attribute_on_join_resource :tag_id
        }
    }
}
resource! {
    pub Comment, domain: Guides, data_layer: Ets;
    ets { private? true }
    actions { defaults [:read] }
    attributes {
        uuid_primary_key :id
        attribute :number, :integer
        attribute :is_approved, :boolean, default: true
    }
    relationships { belongs_to :blogpost, Blogpost { allow_nil? false } }
}
resource! {
    pub BlogpostTag, domain: Guides, data_layer: Ets;
    ets { private? true }
    attributes {
        uuid_primary_key :id
        // Add additional attributes if you need metadata on the relationship
        attribute :added_at, :utc_datetime_usec { default Value::now }
    }
    relationships {
        belongs_to :post, Blogpost, primary_key?: true, allow_nil?: false
        belongs_to :tag, Hashtag, primary_key?: true, allow_nil?: false
    }
    actions { defaults [:read, :destroy, create: :*, update: :*] }
}

#[test]
fn filters_and_metadata() {
    let post = create(Blogpost, map! { title: "a" });
    for number in 0..10 {
        let approved = number % 2 == 0;
        create(Comment, map! { blogpost_id: id(&post), number: number, is_approved: approved });
    }
    let numbers = |load: LoadStatement| {
        let post = ash::load(post.clone(), load, ()).unwrap();
        let comments = post.related_list("comments");
        comments.iter().map(|comment| comment["number"].as_int().unwrap()).collect::<Vec<_>>()
    };
    assert_eq!(numbers("comments".into()), [8, 6, 4, 2, 0]);
    let query = Query::new(Comment).filter(expr!(number > 2)).limit(2);
    assert_eq!(numbers(load![comments: (query)]), [8, 6]);

    let tag = create(Hashtag, map! { name: "x" });
    let link = create(BlogpostTag, map! { post_id: id(&post), tag_id: id(&tag) });
    assert!(!link["added_at"].is_nil());
    let post = ash::load(post, "tags", ()).unwrap();
    assert_eq!(related(&post, "tags", "name"), texts(["x"]));
}
