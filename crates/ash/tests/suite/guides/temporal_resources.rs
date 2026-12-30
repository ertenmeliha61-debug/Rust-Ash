//! `documentation/topics/advanced/temporal-resources.md` and `usage-rules/temporal.md`

use super::*;
use ash::UtcDateTime;
use ash::resource::ResourceDsl;
use ash::resource::change::Change;
use ash::value::{Bounds, Range};

struct Slugify;
impl Change for Slugify {
    fn temporal_safe(&self) -> bool {
        true
    }
    fn change(&self, changeset: Changeset, _: &Context) -> Changeset {
        let slug = changeset.get_attribute("plan").to_string().to_lowercase();
        changeset.change_attribute("slug", slug)
    }
}
struct FromAPackage;
impl Change for FromAPackage {}

resource! {
    pub Subscription, domain: Guides, data_layer: Ets;
    ets { private? true }
    temporal {
        strategy :context
        attribute :valid_at
        // the wall-clock time each version was written
        recorded_at :recorded_at
    }
    attributes {
        attribute :id, :integer, primary_key?: true, allow_nil?: false, public?: true
        attribute :plan, :string, public?: true
        attribute :slug, :string
        attribute :activated_at, :utc_datetime_usec, public?: true
        attribute :changed_at, :utc_datetime_usec
        attribute :tier_id, :integer, public?: true
        attribute :owner_id, :integer, public?: true
        create_timestamp :inserted_at
    }
    relationships {
        belongs_to :tier, Tier {
            source_attribute :tier_id
            destination_attribute :id
            temporal_keys {:valid_at, :valid_at}
            define_attribute? false
        }
    }
    calculations {
        calculate :active, :boolean, expr(activated_at < now())
        calculate :age, :boolean, expr(activated_at < ago(10, :day))
    }
    aggregates { first :tier_name, :tier, :name }
    identities { identity :unique_plan, [:plan], pre_check_with: Guides }
    actions {
        // `valid_at` is intentionally NOT in `accept` - see "Writing".
        defaults [:read, :destroy, create: [:id, :plan, :activated_at, :tier_id, :owner_id]]
        update :change_plan {
            accept [:plan]
            change Slugify
            change set_attribute(:changed_at, Value::now)
            require_atomic? false
        }
        update :unsafe_change { change |changeset, _| changeset  require_atomic? false }
        update :unsafe_hook { change after_action(|_, record, _| Ok(record)) }
        update :from_a_package { change FromAPackage  require_atomic? false }
        read :unsafe_preparation { prepare before_action(|query, _| query) }
        create :unsafe_validation { validate |_, _| Ok(()) }
    }
}
resource! {
    pub Tier, domain: Guides, data_layer: Ets;
    ets { private? true }
    temporal { attribute :valid_at }
    attributes {
        attribute :id, :integer, primary_key?: true, allow_nil?: false, public?: true
        attribute :name, :string, public?: true
    }
    relationships {
        has_many :subscriptions, Subscription { temporal_keys {:valid_at, :valid_at} }
    }
    actions {
        defaults [:read, create: :*, update: :*]
        destroy :destroy {
            primary? true
            change cascade_destroy(:subscriptions)
            require_atomic? false
        }
    }
}

fn utc(date: &str) -> UtcDateTime {
    format!("{date}T00:00:00Z").parse().unwrap()
}
fn new(id: i64, plan: &str, date: &str) -> Record {
    let opts = opts! { as_of: utc(date) };
    ash::create(
        Changeset::for_create(Subscription, "create", map! { id: id, plan: plan }, opts),
        (),
    )
    .unwrap()
}
fn change_plan(subscription: &Record, plan: &str, opts: Opts) -> Result<Record> {
    let input = map! { plan: plan };
    ash::update(Changeset::for_update(subscription, "change_plan", input, opts), ())
}
fn plans(date: &str) -> Vec<Value> {
    read_sorted(Query::new(Subscription).as_of(utc(date)), "plan")
}
fn period(record: &Record) -> Range {
    match &record["valid_at"] {
        Value::Range(range) => (**range).clone(),
        other => panic!("not a range: {other:?}"),
    }
}

#[test]
fn definitions() {
    let period = Subscription::resource().attribute("valid_at").unwrap();
    assert!(period.generated && period.always_select && !period.allow_nil);
    // Selecting something else does not leave it out
    new(1, "bronze", "2026-01-01");
    let selected = ash::read_one(Query::new(Subscription).select(&["plan"]), ()).unwrap().unwrap();
    assert!(!selected["valid_at"].is_nil());
    // Never put the period attribute into an action's input
    let input = map! { id: 2, valid_at: Range::new(utc("2026-01-01"), ()) };
    assert!(!Changeset::for_create(Subscription, "create", input, ()).valid);

    // Any other data layer, and any other period, is refused
    let temporal = |dsl: ResourceDsl| -> String {
        let resource = dsl.build().and_then(|resource| resource.verify().map(|_| resource));
        resource.map(|_| String::new()).unwrap_or_else(|error| error.to_string())
    };
    resource! {
        pub OnSimple, domain: Guides;
        temporal { attribute :valid_at }
        attributes { uuid_primary_key :id }
    }
    assert!(!temporal(OnSimple::dsl()).is_empty());
    resource! {
        pub OverDates, domain: Guides, data_layer: Ets;
        temporal { attribute :valid_at }
        attributes {
            uuid_primary_key :id
            attribute :valid_at, :range {
                allow_nil? false
                constraints [
                    inner_type: :date, lower: [inclusive?: true], upper: [inclusive?: false]
                ]
            }
        }
    }
    assert!(!temporal(OverDates::dsl()).is_empty());
}
#[test]
fn reading_as_of() {
    let bronze = new(1, "bronze", "2026-01-01");
    let gold = change_plan(&bronze, "gold", opts! { as_of: utc("2026-03-01") }).unwrap();
    // time travel: the subscription as it was on Jan 15
    let query = Query::new(Subscription).filter(expr!(id == 1)).as_of(utc("2026-01-15"));
    assert_eq!(read(query, "plan"), texts(["bronze"]));
    // `as_of` is accepted anywhere `tenant` is
    let january = opts! { as_of: utc("2026-01-15") };
    assert_eq!(ash::get(Subscription, 1, january.clone()).unwrap()["plan"], "bronze".into());
    assert_eq!(ash::read(Subscription, january).unwrap()[0]["plan"], "bronze".into());
    // Leave out `as_of`, and you're reading now: exactly one row per `id`
    assert_eq!(read(Subscription, "plan"), texts(["gold"]));
    assert_eq!(plans("2025-12-31"), []);
    // Every read is a single instant
    let range = Range::new(utc("2026-01-01"), utc("2026-02-01"));
    let error = ash::read(Query::new(Subscription).as_of(range), ()).unwrap_err();
    assert!(error.has_kind(ErrorKind::AsOfNotAnInstant), "{error}");
    // A record keeps the instant it was written at
    assert_eq!(ash::reload(&gold, ()).unwrap()["plan"], "gold".into());
    let early = Query::new(Subscription).as_of(utc("2026-01-15"));
    let early = ash::read_one(early, ()).unwrap().unwrap();
    assert_eq!(ash::reload(&early, ()).unwrap()["plan"], "bronze".into());
}
#[test]
fn now_is_anchored() {
    let activated = map! { id: 1, plan: "a", activated_at: utc("2026-02-01") };
    let opts = opts! { as_of: utc("2026-01-01") };
    ash::create(Changeset::for_create(Subscription, "create", activated, opts), ()).unwrap();
    for (date, active, old) in
        [("2026-01-15", false, false), ("2026-02-05", true, false), ("2026-03-01", true, true)]
    {
        let query = Query::new(Subscription).as_of(utc(date)).load(["active", "age"]);
        let subscription = ash::read_one(query, ()).unwrap().unwrap();
        assert_eq!(subscription["active"], active.into(), "{date}");
        assert_eq!(subscription["age"], old.into(), "{date}");
        let filtered = Query::new(Subscription).as_of(utc(date));
        assert_eq!(read(filtered.filter(expr!(activated_at < now())), "id").len(), active as usize);
    }
}
#[test]
fn updates_split_the_period() {
    let before = UtcDateTime::now();
    let bronze = new(1, "bronze", "2026-01-01");
    assert_eq!(period(&bronze), Range::new(utc("2026-01-01"), ()));
    // Defaults share the instant of the write, and `recorded_at` is the actual time
    assert_eq!(bronze["inserted_at"], utc("2026-01-01").into());
    assert!(bronze["recorded_at"] >= Value::from(before - jiff::SignedDuration::from_secs(1)));

    // "as of" March 1, change the plan: history before March 1 is preserved
    let gold = change_plan(&bronze, "Gold", opts! { as_of: utc("2026-03-01") }).unwrap();
    assert_eq!(period(&gold), Range::new(utc("2026-03-01"), ()));
    assert_eq!((&gold["slug"], &gold["changed_at"]), (&"gold".into(), &utc("2026-03-01").into()));
    assert_eq!((plans("2026-02-28"), plans("2026-03-01")), (texts(["bronze"]), texts(["Gold"])));
    // A split at an earlier instant only goes to the end of the version
    let silver = change_plan(&bronze, "silver", opts! { as_of: utc("2026-02-01") }).unwrap();
    assert_eq!(period(&silver), Range::new(utc("2026-02-01"), utc("2026-03-01")));
    // At the exact instant a version began, the update is an ordinary overwrite
    change_plan(&bronze, "iron", opts! { as_of: utc("2026-02-01") }).unwrap();
    assert_eq!(plans("2026-02-01"), texts(["iron"]));
    assert_eq!(plans("2026-01-31"), texts(["bronze"]));

    // Without `as_of` the write happens now, even on an older version
    change_plan(&bronze, "platinum", Opts::new()).unwrap();
    assert_eq!(read(Subscription, "plan"), texts(["platinum"]));
    assert_eq!(plans("2026-03-02"), texts(["Gold"]));
    // To write at the record's instant, pass it
    let as_of = gold.get_metadata("as_of").unwrap().clone();
    change_plan(&gold, "copper", opts! { as_of: as_of }).unwrap();
    assert_eq!(plans("2026-03-02"), texts(["copper"]));
}
#[test]
fn destroys_end_validity() {
    let subscription = new(1, "bronze", "2026-01-01");
    let destroy = |date: &str| {
        let opts = opts! { as_of: utc(date) };
        ash::destroy(Changeset::for_destroy(&subscription, "destroy", (), opts), ())
    };
    destroy("2026-03-01").unwrap();
    assert_eq!((plans("2026-02-28"), plans("2026-03-01")), (texts(["bronze"]), vec![]));

    // There is no version that is valid then
    assert!(destroy("2026-04-01").unwrap_err().has_kind(ErrorKind::StaleRecord));
    let update = change_plan(&subscription, "gold", opts! { as_of: utc("2026-04-01") });
    assert!(update.unwrap_err().has_kind(ErrorKind::StaleRecord));
    // To bring it back, create it again
    new(1, "gold", "2026-05-01");
    assert_eq!((plans("2026-04-01"), plans("2026-05-01")), (vec![], texts(["gold"])));
    // At the exact instant the version began, it is removed entirely
    destroy("2026-01-01").unwrap();
    assert_eq!(plans("2026-01-15"), []);
}
#[test]
fn writing_over_a_period() {
    // a trial for the first half of 2027 only
    let trial = Range {
        lower: Some(utc("2027-01-01").into()),
        upper: Some(utc("2027-07-01").into()),
        ..Range::new((), ()).with_bounds(Bounds::parse("[)").unwrap())
    };
    let opts = opts! { as_of: trial.clone() };
    let changeset =
        Changeset::for_create(Subscription, "create", map! { id: 2, plan: "trial" }, opts);
    let created = ash::create(changeset, ()).unwrap();
    assert_eq!(period(&created), trial);
    assert_eq!((plans("2027-03-01"), plans("2027-07-01")), (texts(["trial"]), vec![]));
    let march = Range::new(utc("2027-03-01"), utc("2027-04-01"));
    change_plan(&created, "gold", opts! { as_of: march }).unwrap();
    let plans = ["2027-02-01", "2027-03-15", "2027-05-01"].map(plans);
    assert_eq!(plans, ["trial", "gold", "trial"].map(|plan| texts([plan])));
}
#[test]
fn scheduling_ahead() {
    let subscription = new(1, "bronze", "2026-01-01");
    let next_year = utc("2099-01-01");
    // splits into [2026-01-01, 2099-01-01) and [2099-01-01, ∞)
    change_plan(&subscription, "gold", opts! { as_of: next_year }).unwrap();
    assert_eq!(read(Subscription, "plan"), texts(["bronze"]));
    assert_eq!(plans("2099-01-01"), texts(["gold"]));
    // A create overlaps any later version of the record
    let opts = opts! { as_of: utc("2025-01-01") };
    let input = map! { id: 1, plan: "silver" };
    assert!(ash::create(Changeset::for_create(Subscription, "create", input, opts), ()).is_err());
}
#[test]
fn related_records_of_the_same_moment() {
    let tier = map! { id: 7, name: "basic" };
    let as_of = |date: &str| opts! { as_of: utc(date) };
    let tier = ash::create(Changeset::for_create(Tier, "create", tier, as_of("2026-01-01")), ());
    let tier = tier.unwrap();
    let renamed = map! { name: "premium" };
    let renamed = Changeset::for_update(&tier, "update", renamed, as_of("2026-03-01"));
    ash::update(renamed, ()).unwrap();
    let input = map! { id: 1, plan: "a", tier_id: 7 };
    ash::create(Changeset::for_create(Subscription, "create", input, as_of("2026-01-01")), ())
        .unwrap();

    for (date, name) in [("2026-02-01", "basic"), ("2026-03-01", "premium")] {
        let query = Query::new(Subscription).as_of(utc(date)).load(["tier", "tier_name"]);
        let subscription = ash::read_one(query, ()).unwrap().unwrap();
        assert_eq!(subscription.related("tier").unwrap()["name"], name.into());
        assert_eq!(subscription["tier_name"], name.into());
        let query = Query::new(Subscription).as_of(utc(date)).filter(expr!(tier.name == ^name));
        assert_eq!(read(query, "id").len(), 1);
    }
    // Cascade in the application
    let destroy = Changeset::for_destroy(&tier, "destroy", (), as_of("2026-04-01"));
    ash::destroy(destroy, ()).unwrap();
    assert_eq!((plans("2026-03-31"), plans("2026-04-01")), (texts(["a"]), vec![]));
}
resource! {
    /// Not temporal itself, but related to something that is.
    pub Offer, domain: Guides, data_layer: Ets;
    ets { private? true }
    attributes { uuid_primary_key :id }
    relationships { belongs_to :tier, Tier { attribute_type :integer  temporal_keys {nil, :valid_at} } }
    calculations {
        calculate :title, :string, expr("offer of " <> tier.name)
        calculate :basic, :boolean, expr(exists(tier, name == "basic"))
    }
    aggregates { first :tier_name, :tier, :name  count :basic_tiers, :tier { filter expr(name == "basic") } }
    actions { defaults [:read] }
}
#[test]
fn temporal_data_of_other_resources() {
    let as_of = |date: &str| opts! { as_of: utc(date) };
    for (id, before, after) in [(1, "basic", "premium"), (2, "economy", "economy")] {
        let tier = Changeset::for_create(
            Tier,
            "create",
            map! { id: id, name: before },
            as_of("2026-01-01"),
        );
        let tier = ash::create(tier, ()).unwrap();
        let renamed = map! { name: after };
        let renamed = Changeset::for_update(&tier, "update", renamed, as_of("2026-03-01"));
        ash::update(renamed, ()).unwrap();
        create(Offer, map! { tier_id: id });
    }
    let first = |date: &str| {
        let query =
            Query::new(Offer).as_of(utc(date)).sort([("tier.name", ash::sort::SortOrder::Desc)]);
        let offers = ash::read(query, ()).unwrap();
        let ids: Vec<_> = offers.iter().map(|offer| offer["tier_id"].clone()).collect();
        assert_eq!(offers.len(), 2);
        ids[0].clone()
    };
    assert_eq!((first("2026-02-01"), first("2026-03-01")), (2.into(), 1.into()));
    for (date, name) in [("2026-02-01", "basic"), ("2026-03-01", "premium")] {
        let query = Query::new(Offer).as_of(utc(date)).filter(expr!(tier.name == ^name));
        let query = query.load(["tier", "title", "basic", "tier_name", "basic_tiers"]);
        let offer = ash::read_one(query, ()).unwrap().unwrap();
        assert_eq!(offer.related("tier").unwrap()["name"], name.into());
        assert_eq!(offer["title"], format!("offer of {name}").into());
        assert_eq!(offer["tier_name"], name.into());
        assert_eq!(offer["basic"], (name == "basic").into());
        assert_eq!(offer["basic_tiers"], i64::from(name == "basic").into());
    }
}
#[test]
fn identities_are_unique_at_every_instant() {
    let first = new(1, "bronze", "2026-01-01");
    let create = |id: i64, date: &str| {
        let opts = opts! { as_of: utc(date) };
        let input = map! { id: id, plan: "bronze" };
        ash::create(Changeset::for_create(Subscription, "create", input, opts), ())
    };
    let error = create(2, "2026-02-01").unwrap_err();
    assert!(error.to_string().contains("has already been taken"), "{error}");
    change_plan(&first, "gold", opts! { as_of: utc("2026-03-01") }).unwrap();
    create(2, "2026-03-01").unwrap();
    assert_eq!(plans("2026-03-01"), texts(["bronze", "gold"]));
}

mod authorization {
    use super::*;

    resource! {
        pub User, domain: Guides, data_layer: Ets;
        ets { private? true }
        temporal { attribute :valid_at }
        attributes {
            attribute :id, :integer, primary_key?: true, allow_nil?: false, public?: true
            attribute :role, :atom, public?: true
        }
        actions { defaults [:read, create: :*, update: :*] }
    }
    resource! {
        pub Document, domain: Guides, data_layer: Ets, authorizers: [PolicyAuthorizer];
        ets { private? true }
        temporal { attribute :valid_at }
        attributes {
            attribute :id, :integer, primary_key?: true, allow_nil?: false, public?: true
            attribute :owner_id, :integer, public?: true
        }
        actions { defaults [:read, create: :*, update: :*] }
        policies {
            policy action_type(:read) {
                authorize_if actor_attribute_equals(:role, :admin)
                authorize_if expr(owner_id == ^actor(:id))
            }
            policy action_type([:create, :update]) { authorize_if always() }
        }
    }

    #[test]
    fn actors_are_taken_as_they_are() {
        let as_of = |date: &str| opts! { as_of: utc(date) };
        let user = map! { id: 1, role: atom!("member") };
        let user =
            ash::create(Changeset::for_create(User, "create", user, as_of("2026-01-01")), ());
        let promoted = map! { role: atom!("admin") };
        let promoted =
            Changeset::for_update(user.unwrap(), "update", promoted, as_of("2026-03-01"));
        ash::update(promoted, ()).unwrap();
        let document = map! { id: 1, owner_id: 1 };
        let document = Changeset::for_create(Document, "create", document, as_of("2026-01-01"));
        let document = ash::create(document, ()).unwrap();
        let sold = map! { owner_id: 2 };
        let sold = Changeset::for_update(&document, "update", sold, as_of("2026-02-01"));
        ash::update(sold, ()).unwrap();

        // load the actor AS OF the same instant as the query
        let actor = |date: &str| ash::get(User, 1, as_of(date)).unwrap();
        let visible = |actor: Record, date: &str| {
            ash::read(Query::new(Document).as_of(utc(date)), opts! { actor: actor }).unwrap().len()
        };
        assert_eq!(visible(actor("2026-01-15"), "2026-01-15"), 1);
        assert_eq!(visible(actor("2026-02-15"), "2026-02-15"), 0);
        assert_eq!(visible(actor("2026-03-15"), "2026-02-15"), 1);
    }
}

#[test]
fn safety() {
    let subscription = new(1, "bronze", "2026-01-01");
    let update = |action: &str| ash::update_input(&subscription, (), opts! { action: action });
    for action in ["unsafe_change", "unsafe_hook", "from_a_package"] {
        let error = update(action).unwrap_err();
        assert!(error.has_kind(ErrorKind::NotTemporalSafe), "{action}: {error}");
    }
    let query = Query::new(Subscription).for_read("unsafe_preparation", (), ());
    assert!(ash::read(query, ()).unwrap_err().has_kind(ErrorKind::NotTemporalSafe));
    let create = Changeset::for_create(Subscription, "unsafe_validation", (), ());
    assert!(create.to_error().unwrap().has_kind(ErrorKind::NotTemporalSafe));
}
