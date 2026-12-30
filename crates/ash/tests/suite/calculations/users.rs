//! Calculations of users, their friends and their roles.

use super::{Each, calculated, sorted, text};
use crate::support::id;
use crate::support::{assert_error, see, seen};
use ash::CalculationContext;
use ash::changeset::{ManageOpts, ManageType};
use ash::prelude::*;
use ash::resource::ActionType;
use ash::resource::calculation::Calculation;
use ash::sort::SortOrder;

domain! {
    pub CalcDomain;
    resources {
        resource CalcFriendLink
        resource CalcRole
        resource CalcUser
        resource CalcActor
        resource CalcProduct
        resource CalcWarranty
        resource CalcContextPost
    }
}
resource! {
    pub CalcFriendLink, domain: CalcDomain, data_layer: Ets;
    ets { private? true }
    actions { default_accept :*  defaults [:read, :destroy, create: :*, update: :*] }
    relationships {
        belongs_to :source, CalcUser { public? true  allow_nil? false  primary_key? true }
        belongs_to :target, CalcUser { public? true  allow_nil? false  primary_key? true }
    }
}
resource! {
    pub CalcRole, domain: CalcDomain, data_layer: Ets;
    ets { private? true }
    actions {
        default_accept :*
        defaults [:read, :destroy, create: :*, update: :*]
        read :by_user_name {
            argument :user_name, :string, allow_nil?: false
            filter expr(user_name == ^arg(:user_name))
        }
    }
    aggregates {
        first :user_is_active, :user, :is_active { public? true  default false }
        list :names, :user, :first_name { public? true }
    }
    attributes {
        uuid_primary_key :id
        attribute :name, :string, public?: true
        attribute :is_active, :boolean { public? true  allow_nil? false  default false }
    }
    calculations {
        calculate :active, :boolean, expr(is_active and user_is_active), public?: true
        calculate :has_user, :boolean, (Each {
            load: || "user".into(),
            run: |role, _| (!role["user"].is_nil()).into(),
        })
        calculate :user_is_active_with_calc, :boolean, expr(user.is_active or false)
        calculate :user_name, :string, expr(if is_nil(^actor(:id)) { "no actor" } else { at(names, 0) })
        calculate :active_string, :string, expr("Is active: #{is_active}")
    }
    relationships { belongs_to :user, CalcUser { public? true } }
}
resource! {
    pub CalcBio, embedded: true;
    attributes { attribute :greeting, :string, public?: true }
    calculations {
        calculate :say_hello, :string, expr(greeting <> " " <> ^arg(:to)) {
            public? true
            argument :to, :string, allow_nil?: false
        }
    }
}
resource! {
    pub CalcUser, domain: CalcDomain, data_layer: Ets;
    ets { private? true }
    actions {
        default_accept :*
        defaults [:read, :destroy, create: :*, update: :*]
        read :paginated { pagination { keyset? true  default_limit 10 } }
        read :start_conversations {
            argument :with, :string
            prepare build(load: [said_hello_to: {%{first_name: arg(:with)}, [:full_name]}])
        }
    }
    attributes {
        uuid_primary_key :id
        attribute :first_name, :string, public?: true
        attribute :last_name, :string, public?: true
        attribute :prefix, :string, public?: true
        attribute :special, :boolean, public?: true
        attribute :is_active, :boolean, public?: true
        attribute :bio, CalcBio, public?: true
        attribute :year_of_birth, :integer, public?: true
    }
    changes {
        change |changeset, _| if changeset.action_type == ActionType::Create {
            changeset.after_action(|_, record: Record| {
                Ok(record.with_metadata(map! { example_metadata: "example metadata" }))
            })
        } else {
            changeset
        }
    }
    calculations {
        calculate :say_hello_to_fred, :string, (SaysHello { to: "Fred" }), public?: true
        calculate :say_hello_to_george, :string, (SaysHello { to: "George" }), public?: true
        calculate :bio_greeting, :string, expr(bio[:greeting])
        calculate :example_metadata, :string, (Each {
            load: LoadStatement::default,
            run: |user, _| user.get_metadata("example_metadata").cloned().unwrap_or_default(),
        }), public?: true
        calculate :metadata_plus_metadata, :string, (Joined {
            keys: &["example_metadata", "example_metadata"],
            separator: "",
        }), public?: true
        calculate :active, :boolean, expr(is_active), public?: true
        calculate :full_name, :string, (Concat { keys: &["first_name", "last_name"] }) {
            public? true
            load [:first_name, :last_name]
            argument :separator, :string, default: " ", allow_expr?: true,
                constraints: [allow_empty?: true, trim?: false]
        }
        calculate :full_name_with_select, :string, (Joined {
            keys: &["first_name", "last_name"],
            separator: " ",
        }), public?: true
        calculate :full_name_with_select_plus_something, :string,
            expr(full_name_with_select <> "_something"), public?: true
        calculate :best_friends_best_friends_first_name, :string, (Each {
            load: || ("best_friend", "best_friends_first_name").into(),
            run: |user, _| {
                let name = user["best_friend"].field("best_friends_first_name");
                format!("bf: {}", text(&name)).into()
            },
        }), public?: true
        calculate :best_friends_first_name_plus_stuff, :string, (Each {
            load: || "best_friends_first_name".into(),
            run: |user, _| {
                user["best_friends_first_name"].as_str().map(|name| format!("{name} stuff")).into()
            },
        }), public?: true
        calculate :best_friends_first_name_that_fails, :string, (Each {
            load: || "best_friend".into(),
            run: |user, _| user["best_friend"].field("first_name"),
        }), public?: true
        calculate :full_name_plus_first_name, :string, (Joined {
            keys: &["full_name_with_select", "first_name"],
            separator: " ",
        }), public?: true
        calculate :full_name_plus_full_name, :string, (Joined {
            keys: &["full_name", "full_name"],
            separator: " ",
        }), public?: true
        calculate :full_name_plus_full_name_plus_full_name, :string, (Joined {
            keys: &["full_name", "full_name_plus_full_name"],
            separator: " ",
        }), public?: true
        calculate :slug, :string, expr(full_name <> "123"), public?: true
        calculate :friends_names, :string, (Each {
            load: || {
                let friends = CalcUser::query().load(["full_name", "prefix"]).limit(5);
                ("friends", friends).into()
            },
            run: |user, _| {
                let name = |friend: Record| match friend["prefix"].as_str() {
                    Some(prefix) => format!("{prefix} {}", text(&friend["full_name"])),
                    None => text(&friend["full_name"]).to_string(),
                };
                let names: Vec<_> = user.related_list("friends").into_iter().map(name).collect();
                names.join(" | ").into()
            },
        }), public?: true
        calculate :expr_full_name, :string, expr(first_name <> " " <> last_name), public?: true
        calculate :string_join_full_name, :string, expr(string_join([first_name, last_name], " ")),
            public?: true
        calculate :string_join_full_name_ci, :ci_string,
            expr(string_join([first_name, last_name], ci(" "))), public?: true
        calculate :best_friends_name, :string, (Each {
            load: || ("best_friend", "full_name").into(),
            run: |user, _| user["best_friend"].field("full_name"),
        }), public?: true
        calculate :best_friends_name_different, :string, (Each {
            load: || {
                let full_name = LoadStatement::from([("full_name", map! { separator: ":" })]);
                ("best_friend", full_name).into()
            },
            run: |user, _| user["best_friend"].field("full_name"),
        }), public?: true
        calculate :names_of_best_friends_of_me, :string, NamesOfBestFriendsOfMe {
            public? true
            argument :only_special, :boolean, default: false
        }
        calculate :name_with_users_name, :string, (Each {
            load: || "full_name".into(),
            run: |user, context| {
                let actor = context.base.actor();
                let (first, last) = (actor.field("first_name"), actor.field("last_name"));
                format!("{} {} {}", text(&user["full_name"]), text(&first), text(&last)).into()
            },
        }), public?: true
        calculate :full_name_with_salutation, :string,
            expr(^arg(:salutation) <> " " <> conditional_full_name) {
            argument :salutation, :string, allow_nil?: false
            public? true
        }
        calculate :email_salutation, :string, expr(
            if is_nil(^arg(:salutation)) {
                "Hello,"
            } else {
                full_name_with_salutation(salutation: ^arg(:salutation)) <> ","
            }
        ) {
            argument :salutation, :string
        }
        calculate :conditional_full_name, :string, expr(
            if(
                not is_nil(first_name) and not is_nil(last_name),
                first_name <> " " <> last_name,
                "(none)"
            )
        ), public?: true
        calculate :conditional_full_name_cond, :string, expr(cond {
            not is_nil(first_name) and not is_nil(last_name) => first_name <> " " <> last_name,
            not is_nil(first_name) => first_name,
            true => "(none)"
        }), public?: true
        calculate :role_user_name_from_agg, :string, expr(role_user_name), public?: true
        calculate :roles_have_user, :boolean, (Each {
            load: || ("roles", "has_user").into(),
            run: |user, _| {
                user.related_list("roles").iter().all(|role| role["has_user"].is_truthy()).into()
            },
        }), public?: true
        calculate :dummy_calc, :string, |users, _| {
            see("dummy_calc");
            Ok(vec!["foo".into(); users.len()])
        }, public?: true
        calculate :dummy_calc2, :string, (Each {
            load: || "dummy_calc".into(),
            run: |_, _| "bar".into(),
        }), public?: true
        calculate :said_hello_to, :struct, (Each {
            load: LoadStatement::default,
            run: |_, context| {
                let fields = map! { first_name: context.arg("first_name") };
                Record::build(CalcUser::resource(), fields).into()
            },
        }) {
            public? true
            argument :first_name, :string
            constraints instance_of: CalcUser
        }
        calculate :yob_string, :string, expr("Born in: " <> year_of_birth)
        calculate :non_field_full_name, :string, expr(first_name <> " " <> last_name) {
            public? true
            field? false
        }
    }
    aggregates {
        first :best_friends_first_name, :best_friend, :first_name, public?: true
        first :role_user_name, :roles, :user_name, public?: true
    }
    relationships {
        belongs_to :best_friend, CalcUser, public?: true
        has_many :best_friends_of_me, CalcUser { public? true  destination_attribute :best_friend_id }
        has_many :roles, CalcRole { public? true  destination_attribute :user_id }
        many_to_many :friends, CalcUser {
            public? true
            through CalcFriendLink
            destination_attribute_on_join_resource :target_id
            source_attribute_on_join_resource :source_id
        }
        has_many :source_friend_links, CalcFriendLink {
            public? true
            destination_attribute :source_id
        }
        has_many :friends_named_zach, CalcUser {
            public? true
            through [:source_friend_links, :target]
            filter expr(first_name == "zach")
        }
        has_many :friends_named_brian, CalcUser {
            public? true
            through [:source_friend_links, :target]
            filter expr(first_name == "brian")
        }
    }
    code_interface { define :start_conversations, args: [:with] }
}
resource! {
    pub CalcActor, domain: CalcDomain, data_layer: Ets;
    ets { private? true }
    actions { default_accept :*  defaults [:read, :destroy, create: :*, update: :*] }
    attributes { uuid_primary_key :id }
    calculations {
        calculate :active, :boolean, (Each {
            load: || LoadStatement::from([("user", "active"), ("role", "active")]),
            run: |actor, _| match actor.related("role") {
                Some(role) => role.value("active"),
                None => actor["user"].field("active"),
            },
        }), public?: true
    }
    relationships {
        belongs_to :user, CalcUser, public?: true
        belongs_to :role, CalcRole, public?: true
    }
}
resource! {
    pub CalcProduct, domain: CalcDomain, data_layer: Ets;
    ets { private? true }
    actions {
        default_accept :*
        defaults [:read, :destroy, update: :*]
        create :create { primary? true  accept [:name, :user_id] }
    }
    preparations {
        prepare |query, _| query.before_action(|query| {
            see("product_read");
            query
        })
    }
    attributes { uuid_primary_key :id  attribute :name, :string }
    relationships { belongs_to :user, CalcUser }
}
resource! {
    pub CalcWarranty, domain: CalcDomain, data_layer: Ets;
    ets { private? true }
    actions {
        default_accept :*
        defaults [:read, :destroy, update: :*]
        create :create { primary? true  accept [:product_id] }
    }
    attributes { uuid_primary_key :id }
    calculations {
        calculate :user_first_name, :string, (Each {
            load: || {
                let user = LoadStatement::from(("user", "first_name"));
                ("product", user).into()
            },
            run: |warranty, context| {
                let user = warranty["product"].field("user");
                if context.arg("assert_strict?").is_truthy() {
                    assert!(user.field("last_name").is_not_loaded());
                }
                user.field("first_name")
            },
        }) {
            argument :assert_strict?, :boolean, default: false
            public? true
        }
        calculate :reversed_user_first_name, :string, (Each {
            load: || "user_first_name".into(),
            run: |warranty, _| {
                text(&warranty["user_first_name"]).chars().rev().collect::<String>().into()
            },
        }), public?: true
    }
    relationships { belongs_to :product, CalcProduct }
}
resource! {
    pub CalcContextPost, domain: CalcDomain, data_layer: Ets;
    ets { private? true }
    actions {
        defaults [:read, create: :*]
        read :context_read {
            prepare |query, _| query.put_context("preparation_time", "preparation time")
            prepare |query, _| query.before_transaction(|query| {
                Ok(query.put_context("before_transaction", "before transaction"))
            })
        }
    }
    attributes { uuid_primary_key :id  attribute :title, :string, public?: true }
    calculations {
        calculate :query_contexts, :map, (Each {
            load: LoadStatement::default,
            run: |_, context| {
                let context = &context.base.source_context;
                map! {
                    preparation_time: context.get_atom("preparation_time").cloned(),
                    before_transaction: context.get_atom("before_transaction").cloned(),
                }.into()
            },
        }), public?: true
    }
}

/// Loads the greeting of the bio for someone.
struct SaysHello {
    to: &'static str,
}
impl Calculation for SaysHello {
    fn load(&self, _: &Query, _: &CalculationContext) -> LoadStatement {
        ("bio", LoadStatement::from([("say_hello", map! { to: self.to })])).into()
    }
    fn calculate(&self, users: &[Record], _: &CalculationContext) -> Result<Option<Vec<Value>>> {
        Ok(Some(users.iter().map(|user| user["bio"].field("say_hello")).collect()))
    }
}

fn join(record: &Record, keys: &[&str], separator: &str) -> Value {
    let values: Vec<_> = keys.iter().map(|key| record.value(*key).to_string()).collect();
    values.join(separator).into()
}

/// Joins fields with the separator of the arguments.
struct Concat {
    keys: &'static [&'static str],
}
impl Calculation for Concat {
    fn calculate(&self, users: &[Record], ctx: &CalculationContext) -> Result<Option<Vec<Value>>> {
        let separator = ctx.arg("separator");
        Ok(Some(users.iter().map(|user| join(user, self.keys, text(&separator))).collect()))
    }
    fn expression(&self, context: &CalculationContext) -> Expr {
        let keys: Vec<Value> = self.keys.iter().map(|key| Expr::field(*key).into()).collect();
        expr!(string_join(^keys, ^context.arg("separator")))
    }
    fn has_expression(&self) -> bool {
        true
    }
}

/// Loads fields and joins them.
struct Joined {
    keys: &'static [&'static str],
    separator: &'static str,
}
impl Calculation for Joined {
    fn load(&self, _: &Query, _: &CalculationContext) -> LoadStatement {
        self.keys.to_vec().into()
    }
    fn calculate(&self, users: &[Record], _: &CalculationContext) -> Result<Option<Vec<Value>>> {
        Ok(Some(users.iter().map(|user| join(user, self.keys, self.separator)).collect()))
    }
}

struct NamesOfBestFriendsOfMe;
impl Calculation for NamesOfBestFriendsOfMe {
    fn load(&self, _: &Query, context: &CalculationContext) -> LoadStatement {
        if context.arg("only_special").is_truthy() {
            let query = CalcUser::query().filter(expr!(special == true)).load("full_name");
            ("best_friends_of_me", query).into()
        } else {
            ("best_friends_of_me", "full_name").into()
        }
    }
    fn calculate(&self, users: &[Record], _: &CalculationContext) -> Result<Option<Vec<Value>>> {
        let names = |user: &Record| {
            let names = sorted(user.related_list("best_friends_of_me"), "full_name");
            names.as_list().unwrap().iter().map(text).collect::<Vec<_>>().join(" - ").into()
        };
        Ok(Some(users.iter().map(names).collect()))
    }
}

struct Setup {
    zach: Record,
    brian: Record,
    admin: Record,
    actor: Record,
}
fn create(resource: Resource, input: Map) -> Record {
    ash::create_input(resource, input, ()).unwrap()
}
fn setup() -> Setup {
    let user = CalcUser::resource();
    let bio = map! { greeting: "Yo! " };
    let names = map! { first_name: "zach", last_name: "daniel", bio: bio, year_of_birth: 1990 };
    let zach = create(user, names);
    let admin = create(CalcRole::resource(), map! { name: "admin" });
    let normie = create(CalcRole::resource(), map! { name: "normie" });
    let ids = map! { user_id: id(&zach), role_id: id(&admin) };
    let actor = create(CalcActor::resource(), ids);
    let names = map! { first_name: "brian", last_name: "cranston" };
    let changeset = Changeset::for_create(user, "create", names, ())
        .manage_relationship("best_friend", &zach, manage(ManageType::AppendAndRemove))
        .manage_relationship("friends", &zach, manage(ManageType::AppendAndRemove));
    let brian = ash::create(changeset, ()).unwrap();
    create(CalcActor::resource(), map! { user_id: id(&brian), role_id: id(&normie) });
    seen();
    Setup { zach, brian, admin, actor }
}
fn create_bob() {
    create(CalcUser::resource(), map! { first_name: "bob" });
}
fn users(load: impl Into<LoadStatement>) -> Vec<Record> {
    ash::read(CalcUser::query().load(load), ()).unwrap().into_records()
}
fn manage(type_: ManageType) -> ManageOpts {
    ManageOpts::of_type(type_)
}
fn append(record: &Record, relationship: &str, related: &Record, opts: Opts) -> Record {
    let changeset = Changeset::for_update(record, "update", (), opts.clone()).manage_relationship(
        relationship,
        related,
        manage(ManageType::Append),
    );
    ash::update(changeset, opts).unwrap()
}

#[test]
fn filters_can_use_calculations_of_to_one_relationships() {
    setup();
    let query = CalcRole::query().filter(expr!(user_is_active_with_calc == true));
    assert_eq!(ash::read(query, ()).unwrap().len(), 0);
    assert_eq!(ash::read(CalcRole::query().load("has_user"), ()).unwrap().len(), 2);
}

#[test]
fn arguments_have_defaults_and_can_be_given() {
    setup();
    assert_eq!(sorted(users("full_name"), "full_name"), list!["brian cranston", "zach daniel"]);
    let load = LoadStatement::from([("full_name", map! { separator: " - " })]);
    let expected = list!["brian - cranston", "zach - daniel"];
    assert_eq!(sorted(users(load.clone()), "full_name"), expected);

    let query = CalcUser::query().select(&["first_name"]).load(load);
    let users = ash::read(query, ()).unwrap().into_records();
    assert_eq!(sorted(users.clone(), "full_name"), expected);
    assert!(users[0]["last_name"].is_not_loaded());

    let load = LoadStatement::from([("full_name", map! { separator: map! { foo: "bar" } })]);
    assert!(!CalcUser::query().load(load).valid);
}

#[test]
fn arguments_can_be_expressions() {
    let Setup { zach, .. } = setup();
    let filter = expr!(full_name(separator: first_name) == "zachzachdaniel");
    let users = ash::read(CalcUser::query().filter(filter), ()).unwrap();
    assert_eq!(users.len(), 1);
    assert_eq!(id(&users[0]), id(&zach));
}

#[test]
fn dependencies_are_loaded() {
    let Setup { zach, brian, .. } = setup();
    let slug = ash::load(zach.clone(), "slug", ()).unwrap();
    assert_eq!(slug["slug"], "zach daniel123".into());
    assert!(slug["full_name"].is_not_loaded());

    let named = ash::load(zach, "name_with_users_name", opts! { actor: &brian }).unwrap();
    assert_eq!(named["name_with_users_name"], "zach daniel brian cranston".into());

    let field = "full_name_plus_full_name";
    let expected = list!["brian cranston brian cranston", "zach daniel zach daniel"];
    assert_eq!(sorted(users(field), field), expected);
    assert_eq!(sorted(users(["full_name", field]), field), expected);
    let field = "full_name_plus_full_name_plus_full_name";
    let expected = list![
        "brian cranston brian cranston brian cranston",
        "zach daniel zach daniel zach daniel",
    ];
    assert_eq!(sorted(users(field), field), expected);

    let field = "full_name_plus_first_name";
    let query = CalcUser::query().select(&[]).load(field);
    let users = ash::read(query, ()).unwrap().into_records();
    assert_eq!(sorted(users, field), list!["brian cranston brian", "zach daniel zach"]);
}

#[test]
fn dependencies_are_loaded_again_unless_values_are_reused() {
    setup();
    let load = |opts: Opts| {
        let mut users = users(["full_name", "full_name_plus_full_name"]);
        for user in &mut users {
            let more = format!("{} more", text(&user["full_name"]));
            user.put("full_name", more);
        }
        sorted(
            ash::load(users, "full_name_plus_full_name", opts).unwrap(),
            "full_name_plus_full_name",
        )
    };
    let expected = list!["brian cranston brian cranston", "zach daniel zach daniel"];
    assert_eq!(load(opts! {}), expected);
}

#[test]
fn shared_dependencies_run_once() {
    setup();
    let users = users(());
    let opts = opts! { actor: map! {}, authorize: false };
    ash::load(users.clone(), ["dummy_calc", "dummy_calc2"], opts).unwrap();
    assert_eq!(seen(), ["dummy_calc"]);

    let users = ash::load(users, "dummy_calc", ()).unwrap();
    let users = ash::load(users, "dummy_calc2", opts! { reuse_values: true }).unwrap();
    assert_eq!(seen(), ["dummy_calc"]);
    assert!(users.iter().all(|user| user["dummy_calc2"] == "bar".into()));
}

#[test]
fn values_are_reused_when_asked_for() {
    let Setup { zach, .. } = setup();
    let load = |greeting: Value| {
        let mut user: Record = zach.clone();
        let mut bio = user["bio"].as_record().unwrap().clone();
        bio.put("greeting", greeting);
        user.put("bio", bio);
        let user = ash::load(user, "bio_greeting", opts! { reuse_values: true }).unwrap();
        user.value("bio_greeting")
    };
    assert_eq!(load("A new value!".into()), "A new value!".into());
    let not_loaded = zach["best_friend"].clone();
    assert!(not_loaded.is_not_loaded());
    assert_eq!(load(not_loaded), "Yo!".into());

    let zach = zach.with("first_name", "george");
    let opts = opts! { reuse_values: true };
    let user = ash::load(zach, "string_join_full_name", opts).unwrap();
    assert_eq!(user["string_join_full_name"], "george daniel".into());
}

#[test]
fn dependencies_can_be_in_related_records() {
    setup();
    let load = ["best_friends_name", "best_friends_name_different"];
    let nil = || Value::Nil;
    assert_eq!(
        sorted(users("best_friends_name"), "best_friends_name"),
        list![nil(), "zach daniel"]
    );
    let all = users(load);
    assert_eq!(sorted(all.clone(), load[0]), list![nil(), "zach daniel"]);
    assert_eq!(sorted(all, load[1]), list![nil(), "zach:daniel"]);

    let also = LoadStatement::from("best_friends_name").merge(("best_friend", "full_name").into());
    let all = users(also);
    assert_eq!(sorted(all.clone(), "best_friends_name"), list![nil(), "zach daniel"]);
    let friends: Vec<_> = all.iter().filter_map(|user| user.related("best_friend")).collect();
    assert_eq!(friends[0]["full_name"], "zach daniel".into());

    let nested = LoadStatement::from(["id", load[0], load[1]]).merge(("best_friend", "id").into());
    let friends = users(("best_friends_of_me", nested));
    let friends: Vec<Record> =
        friends.iter().flat_map(|user| user.related_list("best_friends_of_me")).collect();
    assert_eq!(friends.len(), 1);
    assert_eq!(friends[0][load[0]], "zach daniel".into());
    assert_eq!(friends[0][load[1]], "zach:daniel".into());
}

#[test]
fn values_that_were_not_loaded_are_no_results() {
    setup();
    let result = ash::read(CalcUser::query().load("best_friends_first_name_that_fails"), ());
    assert_error(
        result,
        "Invalid return from calculation, expected a value, got `%Ash.NotLoaded{}`",
    );
}

#[test]
fn dependencies_can_be_aggregates() {
    setup();
    let field = "best_friends_first_name_plus_stuff";
    assert_eq!(sorted(users(field), field), list![Value::Nil, "zach stuff"]);
    let field = "best_friends_best_friends_first_name";
    assert_eq!(sorted(users(field), field), list!["bf: ", "bf: "]);
    let friend = LoadStatement::from(("best_friend", "first_name"));
    let load = LoadStatement::from(field).merge(("best_friend", friend).into());
    assert_eq!(sorted(users(load), field), list!["bf: ", "bf: "]);

    let query = CalcActor::query().load("active");
    let actors = ash::read(query, opts! { authorize: true }).unwrap().into_records();
    assert_eq!(sorted(actors, "active"), list![false, false]);
}

#[test]
fn dependencies_can_be_relationships() {
    let Setup { zach, brian, admin, .. } = setup();
    append(&admin, "user", &zach, opts! {});
    let users = users(("roles", "has_user"));
    let roles: Vec<Record> = users.iter().flat_map(|user| user.related_list("roles")).collect();
    assert_eq!(roles.len(), 1);
    assert_eq!(roles[0]["has_user"], true.into());
    let user = ash::load(zach, "roles_have_user", ()).unwrap();
    assert_eq!(user["roles_have_user"], true.into());
    let user = ash::load(brian, "friends_names", ()).unwrap();
    assert_eq!(user["friends_names"], "zach daniel".into());
}

#[test]
fn expressions_can_be_added_to_queries() {
    setup();
    let concat = Concat { keys: &["first_name", "last_name"] };
    let args = map! { separator: " o.o " };
    let query = CalcUser::query().calculate("full_name", "string", concat, args);
    let users = ash::read(query, ()).unwrap();
    let mut names: Vec<Value> = users.iter().map(|user| calculated(user, "full_name")).collect();
    names.sort();
    let names = Value::from(names);
    assert_eq!(names, list!["brian o.o cranston", "zach o.o daniel"]);
}

#[test]
fn calculations_can_be_sorted_on() {
    setup();
    let names = |order| {
        let query = CalcUser::query().load("expr_full_name").sort([("expr_full_name", order)]);
        let users = ash::read(query, ()).unwrap();
        users.iter().map(|user| user.value("expr_full_name")).collect::<Value>()
    };
    assert_eq!(names(SortOrder::Asc), list!["brian cranston", "zach daniel"]);
    assert_eq!(names(SortOrder::Desc), list!["zach daniel", "brian cranston"]);

    let field = "full_name_with_salutation";
    let args = map! { salutation: "Mr" };
    let query = CalcUser::query()
        .for_read("paginated", (), ())
        .load(LoadStatement::from([(field, args.clone())]))
        .sort([(field, args, SortOrder::Asc)]);
    let users = ash::read(query, ()).unwrap();
    assert!(users.page().is_some());
    let names: Value = users.iter().map(|user| user.value(field)).collect();
    assert_eq!(names, list!["Mr brian cranston", "Mr zach daniel"]);
}

#[test]
fn conditions() {
    setup();
    create_bob();
    let names = |field: &str| sorted(users(field), field);
    assert_eq!(names("conditional_full_name"), list!["(none)", "brian cranston", "zach daniel"]);
    assert_eq!(names("conditional_full_name_cond"), list!["bob", "brian cranston", "zach daniel"]);
    assert_eq!(names("string_join_full_name"), list!["bob", "brian cranston", "zach daniel"]);
    let ci = names("string_join_full_name_ci");
    assert_eq!(
        ci.as_list().unwrap().iter().map(Value::to_string).collect::<Vec<_>>(),
        ["bob", "brian cranston", "zach daniel"]
    );

    let load = LoadStatement::from([("email_salutation", map! { salutation: "Hi" })]);
    let expected = list!["Hi (none),", "Hi brian cranston,", "Hi zach daniel,"];
    assert_eq!(sorted(users(load), "email_salutation"), expected);
    assert_eq!(names("email_salutation"), list!["Hello,", "Hello,", "Hello,"]);
}

#[test]
fn different_dependencies_on_a_relationship_do_not_collide() {
    let Setup { zach, .. } = setup();
    let names = map! { first_name: "chidi", last_name: "anagonye", special: true };
    let changeset = Changeset::for_create(CalcUser::resource(), "create", names, ())
        .manage_relationship("best_friend", &zach, manage(ManageType::AppendAndRemove));
    ash::create(changeset, ()).unwrap();
    let name = "names_of_best_friends_of_me";
    for load in [LoadStatement::default(), "best_friends_of_me".into()] {
        let friends_loaded = !load.is_empty();
        let query = CalcUser::query()
            .filter(expr!(id == ^id(&zach)))
            .load(load)
            .load_calculation_as(name, "special_names", map! { only_special: true }, ())
            .load_calculation_as(name, name, (), ());
        let user = ash::read_one(query, ()).unwrap().unwrap();
        assert_eq!(calculated(&user, name), "brian cranston - chidi anagonye".into());
        assert_eq!(calculated(&user, "special_names"), "chidi anagonye".into());
        assert_eq!(user["best_friends_of_me"].is_not_loaded(), !friends_loaded);
        if friends_loaded {
            assert_eq!(user.related_list("best_friends_of_me").len(), 2);
        }
    }
}

#[test]
fn the_actor_is_passed_on_to_aggregated_calculations() {
    let Setup { zach, admin, actor, .. } = setup();
    append(&admin, "user", &zach, opts! { actor: &actor });
    let opts = opts! { actor: &actor };
    let query = CalcRole::query()
        .for_read("by_user_name", map! { user_name: "zach" }, opts.clone())
        .load("user_name");
    let roles = ash::read(query, ()).unwrap();
    assert_eq!(roles.len(), 1);
    assert_eq!(roles[0]["user_name"], "zach".into());

    let query = CalcUser::query().select(&[]).load(["role_user_name", "role_user_name_from_agg"]);
    let users = ash::read(query, opts).unwrap();
    let user = users.iter().find(|user| id(user) == id(&zach)).unwrap();
    assert_eq!(user["role_user_name"], "zach".into());
    assert_eq!(user["role_user_name_from_agg"], "zach".into());

    let roles = ash::read(CalcRole::query().load("user_name"), ()).unwrap();
    assert!(roles.iter().all(|role| role["user_name"] == "no actor".into()));
}

#[test]
fn conflicting_loads_through_attributes() {
    let Setup { zach, .. } = setup();
    let user = ash::load(zach, ["say_hello_to_fred", "say_hello_to_george"], ()).unwrap();
    assert_eq!(user["say_hello_to_fred"], "Yo! Fred".into());
    assert_eq!(user["say_hello_to_george"], "Yo! George".into());
    assert!(user["bio"].field("say_hello").is_not_loaded());
}

#[test]
fn expressions_can_depend_on_runtime_calculations() {
    let Setup { zach, .. } = setup();
    let field = "full_name_with_select_plus_something";
    let user = ash::load(zach.clone(), field, ()).unwrap();
    assert_eq!(user[field], "zach daniel_something".into());
    let user = ash::load(zach, "metadata_plus_metadata", ()).unwrap();
    assert_eq!(user["metadata_plus_metadata"], "example metadataexample metadata".into());
    let user = ash::update_input(&user, map! { first_name: "something new" }, ()).unwrap();
    assert_eq!(user.get_metadata("example_metadata"), Some(&"example metadata".into()));
}

#[test]
fn dependencies_through_private_relationships() {
    let Setup { zach, .. } = setup();
    let product = create(CalcProduct::resource(), map! { name: "SuperFoo", user_id: id(&zach) });
    let warranty = create(CalcWarranty::resource(), map! { product_id: id(&product) });
    let load = |load: LoadStatement, opts: Opts| ash::load(warranty.clone(), load, opts).unwrap();
    assert_eq!(load("user_first_name".into(), opts! {})["user_first_name"], "zach".into());
    let reversed = load("reversed_user_first_name".into(), opts! {});
    assert_eq!(reversed["reversed_user_first_name"], "hcaz".into());

    let strict = LoadStatement::from([("user_first_name", map! { "assert_strict?": true })]);
    load(strict.clone(), opts! {});

    seen();
    let warranty = warranty.clone().with("product", product);
    ash::load(warranty.clone(), strict.clone(), opts! { reuse_values: false }).unwrap();
    assert_eq!(seen(), ["product_read"]);
    ash::load(warranty, strict, opts! { reuse_values: true }).unwrap();
    assert_eq!(seen(), Vec::<String>::new());
}

#[test]
fn loads_through_calculations_with_arguments() {
    setup();
    let args = map! { first_name: "Rebecca" };
    let load = LoadStatement::from(("said_hello_to", (args, "full_name_with_select".into())));
    let users = CalcUser::start_conversations("Rebecca", (), opts! { load: load }).unwrap();
    let other = &users[0]["said_hello_to"];
    assert_eq!(other.field("full_name"), "Rebecca ".into());
    assert_eq!(other.field("full_name_with_select"), "Rebecca ".into());
}

#[test]
fn values_are_converted_to_text() {
    let Setup { zach, admin, .. } = setup();
    let user = ash::load(zach, "yob_string", ()).unwrap();
    assert_eq!(user["yob_string"], "Born in: 1990".into());
    let role = ash::load(admin, "active_string", ()).unwrap();
    assert_eq!(role["active_string"], "Is active: false".into());
}

#[test]
fn through_relationships_with_filters() {
    let Setup { zach, brian, .. } = setup();
    let changeset = Changeset::for_update(&zach, "update", (), ())
        .manage_relationship("best_friend", &brian, manage(ManageType::AppendAndRemove))
        .manage_relationship("friends", &brian, manage(ManageType::AppendAndRemove));
    let zach = ash::update(changeset, ()).unwrap();
    let fields = ["friends_named_zach", "friends_named_brian"];
    let zach = ash::load(zach, fields, ()).unwrap();
    let brian = ash::load(brian, fields, ()).unwrap();
    assert_eq!(zach.related_list(fields[0]).len(), 0);
    assert_eq!(brian.related_list(fields[1]).len(), 0);
    assert_eq!(zach.related_list(fields[1])[0]["first_name"], "brian".into());
    let zach = brian.related_list(fields[0]).remove(0);
    assert_eq!(zach["first_name"], "zach".into());
    let zach = ash::load(zach, "best_friends_name", ()).unwrap();
    assert_eq!(zach["best_friends_name"], "brian cranston".into());
}

#[test]
fn context_of_the_query_is_passed_on() {
    create(CalcContextPost::resource(), map! { title: "First Post" });
    let opts = opts! { authorize: false };
    let query = CalcContextPost::query().for_read("context_read", (), opts).load("query_contexts");
    let post = ash::read_one(query, ()).unwrap().unwrap();
    let contexts = &post["query_contexts"];
    assert_eq!(contexts.field("preparation_time"), "preparation time".into());
    assert_eq!(contexts.field("before_transaction"), "before transaction".into());
}

mod calculations_that_are_no_fields {
    use super::*;

    #[test]
    fn are_loaded_into_the_calculations() {
        let Setup { zach, .. } = setup();
        let name = "non_field_full_name";
        assert!(zach.get(name).is_none());
        let loaded =
            |user: &Record| ash::load::loaded(&user.into(), &name.into(), &Default::default());
        assert!(!loaded(&zach));
        let user = ash::load(zach.clone(), name, ()).unwrap();
        assert!(loaded(&user));
        assert!(user.get(name).is_none());
        assert_eq!(calculated(&user, name), "zach daniel".into());
        assert!(users(name).iter().all(|user| calculated(user, name).as_str().is_some()));
    }

    #[test]
    fn can_be_calculated() {
        let Setup { zach, .. } = setup();
        let name = "non_field_full_name";
        assert_eq!(
            ash::calculate(CalcUser::resource(), name, opts! { record: zach.clone() }).unwrap(),
            "zach daniel".into()
        );
        let refs = map! { first_name: "zach", last_name: "daniel" };
        let result = ash::calculate(CalcUser::resource(), name, opts! { refs: refs });
        assert_eq!(result.unwrap(), "zach daniel".into());
    }
}
