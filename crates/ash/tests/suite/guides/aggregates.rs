//! `documentation/topics/resources/aggregates.md`

use super::*;
use ash::query::AggregateOpts;
use ash::resource::AggregateKind;

resource! {
    pub User, domain: Guides, data_layer: Ets;
    ets { private? true }
    actions { defaults [:read] }
    attributes { uuid_primary_key :id  attribute :name, :string }
    relationships {
        has_many :posts, Post
        has_many :redeems, Redeem
    }
    aggregates {
        count :count_of_posts, :posts { filter expr(published == true) }
        first :first_title, :posts, :title { sort title: :asc }
        list :titles, :posts, :title { sort title: :desc }
        sum :total_likes, :posts, :likes
        max :most_likes, :posts, :likes
        min :fewest_likes, :posts, :likes
        avg :average_likes, :posts, :likes
        exists :has_posts, :posts
        // Without a relationship
        count :matching_profiles_count, Profile { filter expr(name == parent(name)) }
        sum :total_report_score, Report, :score { filter expr(author_name == parent(name)) }
        exists :has_active_profile, Profile { filter expr(active == true) }
        sum :saved_money, [:redeems, :deal], :amount {
            // Where the `redeems` are `redeemed`
            join_filter :redeems, expr(redeemed == true)
            // Where the `redeems.deal.active` == `redeems.require_active`
            join_filter [:redeems, :deal], expr(active == parent(require_active))
        }
    }
    calculations {
        calculate :profile_summary, :map, expr(%{
            matching_profiles: count(Profile, filter: expr(name == parent(name))),
            total_reports: count(Report, filter: expr(author_name == parent(name)))
        })
    }
}
resource! {
    pub Post, domain: Guides, data_layer: Ets;
    ets { private? true }
    actions { defaults [:read] }
    attributes {
        uuid_primary_key :id
        attribute :title, :string
        attribute :published, :boolean, default: true
        attribute :likes, :integer
    }
    relationships { belongs_to :user, User }
}
resource! {
    pub Profile, domain: Guides, data_layer: Ets;
    ets { private? true }
    actions { defaults [:read] }
    attributes {
        uuid_primary_key :id
        attribute :name, :string
        attribute :active, :boolean, default: false
    }
}
resource! {
    pub Report, domain: Guides, data_layer: Ets;
    ets { private? true }
    actions { defaults [:read] }
    attributes {
        uuid_primary_key :id
        attribute :author_name, :string
        attribute :score, :integer
    }
}
resource! {
    pub Deal, domain: Guides, data_layer: Ets;
    ets { private? true }
    actions { defaults [:read] }
    attributes {
        uuid_primary_key :id
        attribute :amount, :integer
        attribute :active, :boolean
    }
}
resource! {
    pub Redeem, domain: Guides, data_layer: Ets;
    ets { private? true }
    actions { defaults [:read] }
    attributes {
        uuid_primary_key :id
        attribute :redeemed, :boolean
        attribute :require_active, :boolean
    }
    relationships {
        belongs_to :user, User
        belongs_to :deal, Deal
    }
}

fn users() -> Query {
    Query::new(User::resource())
}
/// Fred has two published posts and a draft, George has one post.
fn seed() -> [Record; 2] {
    let [fred, george] = ["fred", "george"].map(|name| create(User, map! { name: name }));
    for (user, title, published, likes) in [
        (&fred, "a", true, 1),
        (&fred, "b", true, 2),
        (&fred, "c", false, 6),
        (&george, "d", true, 3),
    ] {
        let user_id = user["id"].clone();
        create(Post, map! { user_id: user_id, title: title, published: published, likes: likes });
    }
    [fred, george]
}

#[test]
fn of_relationships() {
    let [fred, _] = seed();
    let query = users().load("count_of_posts").sort("name");
    assert_eq!(read(query, "count_of_posts"), [2.into(), 1.into()]);
    assert_eq!(read(users().filter(expr!(count_of_posts > 1)), "name"), texts(["fred"]));
    let sorted = users().sort([("count_of_posts", ash::sort::SortOrder::Asc)]);
    assert_eq!(read(sorted, "name"), texts(["george", "fred"]));

    let all = [
        "first_title",
        "titles",
        "total_likes",
        "most_likes",
        "fewest_likes",
        "average_likes",
        "has_posts",
    ];
    let fred = ash::load(fred, all, ()).unwrap();
    assert_eq!(fred["first_title"], "a".into());
    assert_eq!(fred["titles"], list!["c", "b", "a"]);
    assert_eq!(fred["total_likes"], 9.into());
    assert_eq!(fred["most_likes"], 6.into());
    assert_eq!(fred["fewest_likes"], 1.into());
    assert_eq!(fred["average_likes"], 3.0.into());
    assert_eq!(fred["has_posts"], true.into());
}
#[test]
fn of_resources() {
    let [fred, george] = seed();
    create(Profile, map! { name: "fred" });
    create(Profile, map! { name: "george" });
    create(Profile, map! { name: "fred" });
    create(Report, map! { author_name: "fred", score: 3 });
    create(Report, map! { author_name: "fred", score: 4 });
    let load =
        ["matching_profiles_count", "total_report_score", "has_active_profile", "profile_summary"];
    let fred = ash::load(fred, load, ()).unwrap();
    assert_eq!(fred["matching_profiles_count"], 2.into());
    assert_eq!(fred["total_report_score"], 7.into());
    assert_eq!(fred["has_active_profile"], false.into());
    assert_eq!(fred["profile_summary"], map! { matching_profiles: 2, total_reports: 2 }.into());
    create(Profile, map! { active: true });
    let george = ash::load(george, load, ()).unwrap();
    assert_eq!(george["matching_profiles_count"], 1.into());
    assert_eq!(george["total_report_score"], Value::Nil);
    assert_eq!(george["has_active_profile"], true.into());
}
#[test]
fn of_queries() {
    let [fred, _] = seed();
    create(Profile, map! { name: "fred" });
    let published = false;
    let options = kw! { query: kw! { filter: kw! { published: published } } };
    let query = users()
        .filter(expr!(id == ^fred["id"].clone()))
        .aggregate(
            "count_of_drafts",
            AggregateKind::Count,
            &["posts"],
            AggregateOpts::from_keyword(&options).unwrap(),
        )
        .aggregate(
            "matching_profiles",
            AggregateKind::Count,
            &[],
            AggregateOpts {
                resource: Some(Profile::resource()),
                filter: Some(expr!(name == parent(name))),
                ..Default::default()
            },
        );
    let fred = ash::read_one(query, ()).unwrap().unwrap();
    for name in ["count_of_drafts", "matching_profiles"] {
        assert_eq!(fred.aggregates.get(&name.into()), Some(&1.into()), "{name}");
    }
}
#[test]
fn join_filters() {
    let [fred, _] = seed();
    for (amount, active, redeemed, require_active) in [
        (1, true, true, true),
        (2, false, true, true),
        (4, false, true, false),
        (8, true, false, true),
    ] {
        let deal = create(Deal, map! { amount: amount, active: active });
        create(
            Redeem,
            map! {
                user_id: fred["id"].clone(),
                deal_id: deal["id"].clone(),
                redeemed: redeemed,
                require_active: require_active,
            },
        );
    }
    assert_eq!(ash::load(fred, "saved_money", ()).unwrap()["saved_money"], 5.into());
}
