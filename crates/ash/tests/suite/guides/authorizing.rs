//! `documentation/how-to/authorize-access-to-resources.livemd` and `usage-rules/authorization.md`

use super::*;
use ash::policy::*;

domain! {
    pub Tweets, validate_config_inclusion?: false;
    resources {
        resource Tweet {
            define :create_tweet, action: :create, args: [:text]
            define :update_tweet, action: :update, args: [:text]
            define :list_tweets, action: :read
            define :get_tweet, action: :read, get_by: [:id]
        }
        resource User { define :create_user, action: :create }
    }
}
resource! {
    pub User, domain: Tweets, data_layer: Ets;
    ets { private? true }
    actions { defaults [:read, create: [:admin?]] }
    attributes {
        uuid_primary_key :id
        attribute :admin?, :boolean { allow_nil? false  default false }
    }
}
resource! {
    pub Tweet, domain: Tweets, data_layer: Ets, authorizers: [PolicyAuthorizer];
    ets { private? true }
    attributes {
        uuid_primary_key :id
        attribute :text, :string {
            allow_nil? false
            constraints max_length: 144
            public? true
        }
        attribute :hidden?, :boolean {
            allow_nil? false
            default false
            public? true
        }
        attribute :private_note, :string {
            sensitive? true
            public? true
        }
    }
    calculations {
        calculate :tweet_length, :integer, expr(string_length(text)) { public? true }
    }
    relationships { belongs_to :user, User, allow_nil?: false }
    actions {
        defaults [:read, update: [:text, :hidden?, :private_note]]
        create :create {
            primary? true
            accept [:text, :hidden?, :private_note]
            change relate_actor(:user)
        }
    }
    policies {
        policy action_type(:read) {
            description "If a tweet is hidden, only the author can read it. Otherwise, anyone can."
            // first check this. If true, then this policy passes
            authorize_if relates_to_actor_via(:user)
            // then check this. If true, then this policy fails
            forbid_if expr(hidden? == true)
            // otherwise, this policy passes
            authorize_if always()
        }
        policy action_type(:create) {
            description "Anyone can create a tweet"
            authorize_if always()
        }
        policy action_type(:update) {
            description "Only an admin or the user who tweeted can edit their tweet"
            authorize_if actor_attribute_equals(:admin?, true)
            authorize_if relates_to_actor_via(:user)
            // otherwise, there is nothing left to check and no decision, so *this policy fails*
        }
    }
    field_policies {
        field_policy [:text, :tweet_length] {
            description "Public tweet fields are visible"
            authorize_if always()
        }
        field_policy [:hidden?, :private_note] {
            description "hidden? and private_note are only visible to the author"
            authorize_if relates_to_actor_via(:user)
        }
    }
}

fn users() -> [Record; 2] {
    [(), ()].map(|_| Tweets::create_user((), ()).unwrap())
}

#[test]
fn forbidden_things_are_errors() {
    let [user, other_user] = users();
    let tweet = Tweets::create_tweet("hello world!", (), opts! { actor: &user }).unwrap();
    let error = Tweets::update_tweet(&tweet, "Goodbye world", (), opts! { actor: other_user });
    assert_eq!(error.unwrap_err().class(), ErrorClass::Forbidden);
    let admin = Tweets::create_user(map! { "admin?": true }, ()).unwrap();
    let tweet = Tweets::update_tweet(&tweet, "Goodbye world", (), opts! { actor: admin }).unwrap();
    assert_eq!(tweet["text"], "Goodbye world".into());
}

#[test]
fn policies_filter_reads() {
    let [user, other_user] = users();
    let tweet = |hidden: bool, actor: &Record| {
        let params = map! { "hidden?": hidden };
        Tweets::create_tweet("hello world!", params, opts! { actor: actor }).unwrap()
    };
    let my_hidden_tweet = tweet(true, &user);
    let other_users_hidden_tweet = tweet(true, &other_user);
    let my_tweet = tweet(false, &user);
    let other_users_tweet = tweet(false, &other_user);
    let tweets = Tweets::list_tweets((), opts! { actor: &user }).unwrap();
    let can_see = |tweet: &Record| tweets.iter().any(|seen| seen["id"] == tweet["id"]);
    // I see my own hidden tweets, and other users non-hidden tweets
    assert!(can_see(&my_hidden_tweet) && can_see(&my_tweet) && can_see(&other_users_tweet));
    // but not other users hidden tweets
    assert!(!can_see(&other_users_hidden_tweet));
}

#[test]
fn hidden_fields() {
    let [user, other_user] = users();
    let params = map! { private_note: "you can't see this!" };
    let tweet = Tweets::create_tweet("hi", params, opts! { actor: &other_user }).unwrap();
    let get = |actor: &Record| {
        let opts = opts! { actor: actor, load: "tweet_length" };
        Tweets::get_tweet(tweet["id"].clone(), (), opts).unwrap()
    };
    assert!(get(&user)["private_note"].is_forbidden_field());
    let shown = format!("{:?}", get(&user)["private_note"]);
    assert!(shown.starts_with("#Ash.ForbiddenField<"), "{shown}");
    assert_eq!(get(&user)["tweet_length"], 2.into());
    assert_eq!(get(&other_user)["private_note"], "you can't see this!".into());
}

#[test]
fn a_chart_of_the_policies() {
    let expected = r#"flowchart TB
subgraph at least one policy applies
direction TB
at_least_one_policy["action.type == :read
or action.type == :create
or action.type == :update"]
end
at_least_one_policy--False-->Forbidden
at_least_one_policy--True-->0_conditions
subgraph Policy 1[If a tweet is hidden, only the author can read it. Otherwise, anyone can.]
direction TB
0_conditions{"action.type == :read"}
0_checks_0{"record.user == actor"}
0_checks_1{"hidden? == true"}
end
0_conditions--True-->0_checks_0
0_conditions--False-->1_conditions
0_checks_0--True-->1_conditions
0_checks_0--False-->0_checks_1
0_checks_1--True-->Forbidden
0_checks_1--False-->1_conditions
subgraph Policy 2[Anyone can create a tweet]
direction TB
1_conditions{"action.type == :create"}
end
subgraph Policy 3[Only an admin or the user who tweeted can edit their tweet]
direction TB
2_conditions{"action.type == :update"}
2_checks_0{"actor.admin? == true"}
2_checks_1{"record.user == actor"}
end
2_conditions--True-->2_checks_0
2_conditions--False-->Authorized
2_checks_0--True-->Authorized
2_checks_0--False-->2_checks_1
2_checks_1--True-->Authorized
2_checks_1--False-->Forbidden
subgraph results[Results]
Authorized([Authorized])
Forbidden([Forbidden])
end
1_conditions--Or-->2_conditions"#;
    assert_eq!(chart::mermaid(Tweet::resource()), expected);
}

/// The actor has a role, `:admin` if there is none given.
#[derive(Default)]
struct ActorHasRole {
    role: Option<Atom>,
}
impl SimpleCheck for ActorHasRole {
    fn opts(&self) -> Keyword {
        kw! { role: self.role }
    }
    fn describe(&self) -> String {
        format!("actor has role {:?}", self.role)
    }
    fn matches(&self, actor: &Value, _: &PolicyState) -> Result<bool> {
        Ok(actor.field("role") == self.role.unwrap_or(atom!("admin")).into())
    }
}
struct VisibleToUserLevel;
impl FilterCheck for VisibleToUserLevel {
    fn filter(&self, _: &Value, _: &PolicyState) -> Result<Expr> {
        Ok(expr!(visibility_level <= ^actor(:user_level)))
    }
}

macro_rules! posts {
    ($name:ident { $($policies:tt)* }) => {
        resource! {
            pub $name, domain: Guides, data_layer: Ets, authorizers: [PolicyAuthorizer];
            ets { private? true }
            actions { default_accept :*  defaults [:read, create: :*, update: :*] }
            attributes {
                uuid_primary_key :id
                attribute :visibility_level, :integer, default: 0, public?: true
                attribute :public, :boolean, default: false, public?: true
            }
            relationships { belongs_to :owner, User { public? true } }
            policies { $($policies)* }
        }
    };
}
posts! {
    WithChecks {
        policy action_type(:read) {
            authorize_if (ActorHasRole { role: Some(atom!("manager")) })
            authorize_if VisibleToUserLevel
        }
        policy action_type(:create) { authorize_if (ActorHasRole::default()) }
    }
}
posts! {
    Basic {
        policy action_type(:read) {
            // Authorize if record is public
            authorize_if expr(public == true)
            // Authorize if actor is the owner
            authorize_if relates_to_actor_via(:owner)
        }
        policy action_type(:create) {
            // Only allow active users to create records
            forbid_unless actor_attribute_equals(:active, true)
            // Ensure the record being created relates to the actor
            authorize_if relating_to_actor(:owner)
        }
    }
}
posts! {
    Either {
        policy action_type(:update) {
            authorize_if actor_attribute_equals(:admin?, true)
            authorize_if relates_to_actor_via(:owner)
        }
    }
}
posts! {
    Both {
        policy action_type(:update) {
            forbid_unless actor_attribute_equals(:admin?, true)
            authorize_if relates_to_actor_via(:owner)
        }
    }
}
posts! {
    // Each policy must pass independently
    BothInTwo {
        policy action_type(:update) { authorize_if actor_attribute_equals(:admin?, true) }
        policy action_type(:update) { authorize_if relates_to_actor_via(:owner) }
    }
}
posts! {
    BothInOne {
        policy action_type(:update) {
            authorize_if expr(^actor(:admin?) == true and owner_id == ^actor(:id))
        }
    }
}

#[test]
fn basics() {
    let [owner, _] = users();
    let actor = |active: bool| map! { id: owner["id"].clone(), active: active };
    let input = || map! { owner_id: owner["id"].clone() };
    let create =
        |input: Map, active| ash::create_input(Basic, input, opts! { actor: actor(active) });
    create(input(), true).unwrap();
    assert!(create(input(), false).is_err());
    assert!(create(map! {}, true).is_err());
    ash::seed::seed(Basic, map! { public: true }, ()).unwrap();
    assert_eq!(ash::count(Basic, opts! { actor: actor(true) }).unwrap(), 2);
    assert_eq!(ash::count(Basic, ()).unwrap(), 1);
}

#[test]
fn requiring_both_conditions() {
    let [actor, other] = users();
    let can = |resource: Resource, admin: bool, owns: bool| {
        let owner_id = if owns { &actor } else { &other }["id"].clone();
        let post = ash::seed::seed(resource, map! { owner_id: owner_id }, ()).unwrap();
        let actor = map! { id: actor["id"].clone(), "admin?": admin };
        ash::can((&post, "update"), actor, ()).unwrap()
    };
    for (admin, owns) in [(true, true), (true, false), (false, true), (false, false)] {
        assert_eq!(can(Either::resource(), admin, owns), admin || owns);
        for resource in [Both::resource(), BothInTwo::resource(), BothInOne::resource()] {
            assert_eq!(can(resource, admin, owns), admin && owns, "{resource:?}");
        }
    }
}

#[test]
fn custom_checks() {
    for level in 0..3 {
        ash::seed::seed(WithChecks, map! { visibility_level: level }, ()).unwrap();
    }
    let count = |actor: Map| ash::count(WithChecks, opts! { actor: actor }).unwrap();
    assert_eq!(count(map! { user_level: 1 }), 2);
    assert_eq!(count(map! { user_level: 0, role: atom!("manager") }), 3);
    let can =
        |role: &str| ash::can((WithChecks, "create"), map! { role: Atom::new(role) }, ()).unwrap();
    assert!(can("admin") && !can("manager"));
}
