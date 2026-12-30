//! Defaults and effects of options of the DSL that have no test of their own elsewhere.

use crate::support::{assert_error, clear, id, see, seen, stored};
use ash::page::PageOpts;
use ash::prelude::*;
use ash::resource::*;
use std::sync::atomic::{AtomicI64, Ordering};

domain! { OptDomain; resources { allow_unregistered? true } }

fn create(resource: impl Into<Resource>, input: Map) -> Record {
    ash::create_input(resource.into(), input, ()).unwrap()
}

// ------------------------------------------------------------------------------------- Defaults

#[test]
fn defaults_are_the_documented_ones() {
    let attribute = Attribute::new("a", "string");
    assert!(attribute.allow_nil && attribute.writable && attribute.select_by_default);
    assert!(attribute.sortable && attribute.filterable == Filterable::Yes);
    assert!(!(attribute.sensitive || attribute.always_select || attribute.primary_key));
    assert!(!(attribute.generated || attribute.public || attribute.match_other_defaults));

    for type_ in [
        RelationshipType::HasOne,
        RelationshipType::HasMany,
        RelationshipType::BelongsTo,
        RelationshipType::ManyToMany,
    ] {
        let relationship = Relationship::new(type_, "r", None);
        assert!(relationship.allow_nil && relationship.validate_destination_attribute);
        assert!(relationship.writable && relationship.filterable && relationship.sortable);
        assert!(relationship.define_attribute);
        assert!(!(relationship.public || relationship.from_many || relationship.primary_key));
        assert!(!(relationship.could_be_related_at_creation || relationship.no_attributes));
        assert!(!(relationship.allow_forbidden_field || relationship.attribute_always_select));
        assert_eq!(relationship.attribute_type, TypeRef::from("uuid"));
    }

    for type_ in [
        ActionType::Create,
        ActionType::Read,
        ActionType::Update,
        ActionType::Destroy,
        ActionType::Action,
    ] {
        let action = Action::new(type_, "a");
        assert!(action.public && action.require_atomic);
        assert_eq!(action.multitenancy, MultitenancyMode::Enforce);
        assert_eq!(action.skip_unknown_inputs, Accept::Names(vec![]));
        assert!(!(action.primary || action.upsert || action.return_skipped_upsert));
        assert!(!(action.allow_post_action_authorization || action.delay_global_validations));
        assert!(!(action.skip_global_validations || action.atomic_upgrade || action.soft));
        assert!(!(action.get || action.allow_nil));
    }
    let pagination = Pagination::default();
    assert_eq!((pagination.countable, pagination.max_page_size), (Countable::Yes, Some(250)));
    assert!(pagination.required && pagination.via_data_layer.is_none());
    assert!(!(pagination.keyset || pagination.offset || pagination.paginate_by_default));

    let argument = Argument::new("a", "string");
    assert!(argument.allow_nil && argument.public && !argument.sensitive && !argument.allow_expr);
    assert!(Metadata::new("m", "string").allow_nil);
    let count = AggregateDef::new("c", AggregateKind::Count, AggregateTarget::Relationship(vec![]));
    assert!(count.authorize && count.sortable && count.filterable == Filterable::Yes);
    assert!(!(count.public || count.sensitive || count.uniq || count.include_nil));
    let expr = calculation::builtins::Expression { expr: 1.into() };
    let calculation = CalculationDef::new("c", "integer", expr);
    assert!(calculation.allow_nil && calculation.field && calculation.sortable);
    assert!(calculation.filterable == Filterable::Yes && calculation.multitenancy.is_none());
    assert!(!(calculation.public || calculation.sensitive));
    assert!(!(calculation.authorize || calculation.async_));
    let identity = Identity::new("i", &["a"]);
    assert!(identity.nils_distinct);
    assert!(!(identity.eager_check || identity.pre_check || identity.all_tenants));
    let interface = Interface::new("i");
    assert!(interface.not_found_error && interface.require_reference && !interface.get);
    assert_eq!(interface.functions.len(), 5);
    let resource = ResourceDsl::new("DslOptionsTest.Defaults");
    assert!(resource.inspect_private_fields && resource.require_primary_key);
    assert!(resource.define_interface && resource.validate_domain_inclusion);
    assert_eq!(Temporal::default().attribute, "valid_at");
    let multitenancy = Multitenancy::default();
    assert!(multitenancy.strategy == MultitenancyStrategy::Context && !multitenancy.global);

    let create = ChangeDef::new(change::change_fn(|changeset, _| changeset));
    assert_eq!(create.on, [ActionType::Create, ActionType::Update]);
    let validation = ValidationDef::new(validation::validation_fn(|_, _| Ok(())));
    assert_eq!(validation.on, [ActionType::Create, ActionType::Update]);
    assert!(!(validation.before_action || validation.only_when_valid || validation.always_atomic));
    let preparation = PreparationDef::new(preparation::preparation_fn(|query, _| query));
    assert_eq!(preparation.on, [ActionType::Read]);
}

// ----------------------------------------------------------------------------------- Attributes

fn next_number() -> i64 {
    static NUMBER: AtomicI64 = AtomicI64::new(1);
    NUMBER.fetch_add(1, Ordering::Relaxed)
}
resource! {
    OptPost, domain: OptDomain, data_layer: Ets;
    ets { private? true }
    actions { defaults [:read, create: :*, update: :*] }
    attributes {
        uuid_primary_key :id
        attribute :title, :string, public?: true
        attribute :kept, :string, public?: true, always_select?: true
        attribute :big, :string, public?: true, select_by_default?: false
        attribute :sequence, :integer, allow_nil?: false, generated?: true, public?: true
        attribute :first, :integer, default: next_number, update_default: next_number,
            match_other_defaults?: true
        attribute :second, :integer, default: next_number, update_default: next_number,
            match_other_defaults?: true
        attribute :other, :integer, default: next_number, update_default: next_number
    }
    relationships {
        belongs_to :author, OptAuthor { public? true  attribute_always_select? true }
        belongs_to :reviewer, OptAuthor { public? true }
    }
}
resource! {
    OptAuthor, domain: OptDomain, data_layer: Ets;
    ets { private? true }
    actions { defaults [:read, create: :*] }
    attributes { uuid_primary_key :id  attribute :name, :string, public?: true }
}

#[test]
fn what_is_selected() {
    let author = id(&create(OptAuthor, map! {}));
    let input = map! {
        title: "a", kept: "b", big: "c", author_id: author.clone(), reviewer_id: author
    };
    create(OptPost, input);
    let selected = |query: Query| -> Vec<Atom> {
        let post = ash::read_one(query, ()).unwrap().unwrap();
        let names = ["title", "kept", "big", "author_id", "reviewer_id"];
        names.iter().filter(|name| !post[**name].is_not_loaded()).map(|n| Atom::new(n)).collect()
    };
    let atoms = |names: &[&str]| -> Vec<Atom> { names.iter().map(|n| Atom::new(n)).collect() };
    assert_eq!(selected(OptPost::query()), atoms(&["title", "kept", "author_id", "reviewer_id"]));
    let title = OptPost::query().select(&["title"]);
    assert_eq!(selected(title), atoms(&["title", "kept", "author_id"]));
    let deselected = OptPost::query().deselect(&["title", "kept", "reviewer_id"]);
    assert_eq!(selected(deselected), atoms(&["kept", "author_id"]));
    let everything = OptPost::query().ensure_selected(&["big"]);
    assert_eq!(selected(everything).len(), 5);
}

#[test]
fn generated_attributes_are_not_required() {
    let changeset = Changeset::for_create(OptPost, "create", (), ());
    assert!(changeset.valid, "{:?}", changeset.errors);
    ash::create(changeset, ()).unwrap();
}

#[test]
fn lazy_defaults_can_be_shared() {
    let post = create(OptPost, map! {});
    assert_eq!(post["first"], post["second"]);
    assert_ne!(post["first"], post["other"]);
    let updated = ash::update_input(&post, map! { title: "x" }, ()).unwrap();
    assert_ne!(updated["first"], post["first"]);
    assert_eq!(updated["first"], updated["second"]);
    assert_ne!(updated["first"], updated["other"]);
    let result = ash::bulk_create(
        [map! {}, map! {}],
        OptPost::resource(),
        "create",
        opts! { return_records: true },
    );
    for post in result.records.unwrap() {
        assert_eq!(post["first"], post["second"]);
        assert_ne!(post["first"], post["other"]);
    }
}

// -------------------------------------------------------------------------------- Relationships

resource! {
    OptMember, domain: OptDomain, data_layer: Ets, authorizers: [PolicyAuthorizer];
    ets { private? true }
    actions {
        default_accept :*
        defaults [:destroy, create: :*, update: :*]
        read :read {
            primary? true
            prepare before_action(|query, _| { see(show_context(&query.context)); query })
        }
    }
    attributes {
        uuid_primary_key :id
        attribute :team_id, :uuid, public?: true
        attribute :secret, :boolean, default: false, public?: true
    }
    changes {
        change |changeset: Changeset, _| { see(show_context(&changeset.context)); changeset }
    }
    policies {
        policy action_type(:read) { authorize_if expr(not secret) }
        policy always() { authorize_if always() }
    }
}
fn show_context(context: &Map) -> String {
    context.get_atom("via").map(Value::to_string).unwrap_or_default()
}
resource! {
    OptTeam, domain: OptDomain, data_layer: Ets;
    ets { private? true }
    actions {
        defaults [:read, create: [:id]]
        create :replace_members {
            accept [:id]
            argument :members, {:array, :map}
            change manage_relationship(:members, type: :direct_control)
        }
        create :replace_known_members {
            accept [:id]
            argument :known_members, {:array, :map}
            change manage_relationship(:known_members, type: :direct_control)
        }
    }
    attributes { attribute :id, :uuid, primary_key?: true, allow_nil?: false, public?: true }
    relationships {
        has_many :members, OptMember {
            destination_attribute :team_id
            relationship_context %{via: "members"}
        }
        has_many :known_members, OptMember {
            destination_attribute :team_id
            could_be_related_at_creation? true
        }
        has_many :visible_members, OptMember { destination_attribute :team_id }
        has_many :all_members, OptMember {
            destination_attribute :team_id
            authorize_read_with :error
        }
        has_many :nonsense, OptMember {
            destination_attribute :nope
            validate_destination_attribute? false
        }
    }
}

#[test]
fn a_context_is_added_to_everything_related() {
    let team = create(OptTeam, map! { id: ash::uuid::generate() });
    seen();
    ash::load(team, "members", ()).unwrap();
    assert_eq!(seen(), ["members"]);
    let input = map! { id: ash::uuid::generate(), members: list![map! {}] };
    ash::create(Changeset::for_create(OptTeam, "replace_members", input, ()), ()).unwrap();
    assert!(seen().contains(&"members".to_owned()));
}

#[test]
fn records_can_be_related_at_creation() {
    for (action, argument, remaining) in
        [("replace_members", "members", 1), ("replace_known_members", "known_members", 0)]
    {
        let team = ash::uuid::generate();
        let member = create(OptMember, map! { team_id: team.clone() });
        let input = map! { id: team, (argument): list![] };
        let changeset = Changeset::for_create(OptTeam, action, input, ());
        ash::create(changeset, ()).unwrap();
        let members = stored(OptMember::resource());
        assert_eq!(members.iter().filter(|m| m["id"] == member["id"]).count(), remaining);
        clear(OptMember::resource());
    }
}

#[test]
fn hidden_records_can_be_an_error() {
    let team = create(OptTeam, map! { id: ash::uuid::generate() });
    for secret in [true, false] {
        create(OptMember, map! { team_id: id(&team), secret: secret });
    }
    let opts = opts! { authorize: true };
    let loaded = ash::load(team.clone(), "visible_members", opts.clone()).unwrap();
    assert_eq!(loaded.related_list("visible_members").len(), 1);
    let error = ash::load(team, "all_members", opts).unwrap_err();
    assert_eq!(error.class(), ErrorClass::Forbidden);
}

#[test]
fn the_destination_attribute_does_not_have_to_exist() {
    OptTeam::resource().verify().unwrap();
}

resource! {
    OptJoin, domain: OptDomain, data_layer: Ets;
    ets { private? true }
    attributes { uuid_primary_key :id  attribute :a_id, :uuid  attribute :b_id, :uuid }
}
resource! {
    OptJoined, domain: OptDomain, data_layer: Ets;
    ets { private? true }
    attributes { uuid_primary_key :id }
    relationships {
        many_to_many :others, OptJoined {
            through OptJoin
            source_attribute_on_join_resource :a_id
            destination_attribute_on_join_resource :b_id
            not_found_message "nobody"
            violation_message "still there"
        }
    }
}

#[test]
fn messages_are_also_used_for_the_join_relationship() {
    let join = OptJoined::resource().relationship("others_join_assoc").unwrap();
    assert_eq!(join.not_found_message.as_deref(), Some("nobody"));
    assert_eq!(join.violation_message.as_deref(), Some("still there"));
    assert!(!join.public);
}

// -------------------------------------------------------------------------------------- Actions

resource! {
    OptArticle, domain: OptDomain, data_layer: Ets;
    ets { private? true }
    actions {
        default_accept :*
        defaults [:read, create: :*, update: :*]
        create :draft { allow_nil_input [:title] }
        create :titled {
            allow_nil_input [:title]
            change before_action(|changeset, _| {
                changeset.force_change_attribute("title", "Untitled")
            })
        }
        create :late {
            delay_global_validations? true
            change before_action(|changeset, _| changeset.force_change_attribute("rank", 1),
                prepend?: true)
        }
        create :skipping {
            upsert? true
            upsert_identity :title
            upsert_condition expr(rank < upsert_conflict(:rank))
            return_skipped_upsert? true
        }
        read :by_rank { pagination keyset?: true, offset?: true, stable_sort: [rank: :desc] }
        read :sometimes { pagination offset?: true, required?: false, default_limit: 1 }
        read :by_default {
            pagination {
                offset? true
                required? false
                default_limit 1
                paginate_by_default? true
            }
        }
    }
    attributes {
        uuid_primary_key :id
        attribute :title, :string, allow_nil?: false, public?: true
        attribute :rank, :integer, default: 0, public?: true
    }
    identities { identity :title, [:title], pre_check?: true }
    validations {
        validate compare(:rank, greater_than: 0) { on [:create]  where [action_is(:late)] }
    }
    code_interface {
        define :article, action: :read, functions: [:action]
        define :rename_all, action: :update, require_reference?: false
    }
}
/// Would not compile if `define :article` made more than the function that runs the action.
#[allow(dead_code)]
impl OptArticle {
    fn can_article() {}
    fn query_to_article() {}
}

#[test]
fn required_values_can_be_added_later() {
    let changeset = |action| Changeset::for_create(OptArticle, action, (), ());
    assert!(!changeset("create").valid);
    assert!(changeset("draft").valid);
    let error = ash::create(changeset("draft"), ()).unwrap_err();
    assert!(error.has_kind(ErrorKind::Required), "{error}");
    assert_eq!(ash::create(changeset("titled"), ()).unwrap()["title"], "Untitled".into());
}

#[test]
fn global_validations_can_be_delayed() {
    let changeset = Changeset::for_create(OptArticle, "late", map! { title: "late" }, ());
    assert!(changeset.valid, "{:?}", changeset.errors);
    // The hook is run first
    assert_eq!(ash::create(changeset, ()).unwrap()["rank"], 1.into());
}

#[test]
fn skipped_upserts_can_return_the_existing_record() {
    let article = create(OptArticle, map! { title: "a", rank: 5 });
    let upsert = |rank: i64| {
        let input = map! { title: "a", rank: rank };
        ash::create(Changeset::for_create(OptArticle, "skipping", input, ()), ()).unwrap()
    };
    let skipped = upsert(1);
    assert_eq!((&skipped["id"], &skipped["rank"]), (&article["id"], &5.into()));
    let updated = upsert(6);
    assert_eq!((&updated["id"], &updated["rank"]), (&article["id"], &6.into()));
}

#[test]
fn pages_have_a_stable_order() {
    for rank in [2, 3, 1] {
        create(OptArticle, map! { title: rank.to_string(), rank: rank });
    }
    let ranks = |page: PageOpts| -> Vec<Value> {
        let opts = opts! { action: "by_rank", page: page };
        let records = ash::read(OptArticle, opts).unwrap().into_records();
        records.iter().map(|record| record.value("rank")).collect()
    };
    let page = || PageOpts { limit: Some(2), ..Default::default() };
    assert_eq!(ranks(page()), [3.into(), 2.into()]);
    assert_eq!(ranks(PageOpts { offset: Some(2), ..page() }), [1.into()]);
}

#[test]
fn some_actions_paginate_by_default() {
    for title in ["a", "b"] {
        create(OptArticle, map! { title: title });
    }
    let count = |action: &str| {
        ash::read(OptArticle, opts! { action: action }).unwrap().into_records().len()
    };
    assert_eq!(count("sometimes"), 2);
    assert_eq!(count("by_default"), 1);
}

// ------------------------------------------------------------------------------ Code interfaces

#[test]
fn interfaces_without_a_reference_run_on_a_query() {
    for title in ["a", "b", "c"] {
        create(OptArticle, map! { title: title });
    }
    let result = OptArticle::rename_all(map! { rank: 7 }, ()).unwrap();
    assert!(result.is_success(), "{:?}", result.errors);
    let ranks = |rank: i64| {
        stored(OptArticle::resource()).iter().filter(|a| a["rank"] == Value::from(rank)).count()
    };
    assert_eq!(ranks(7), 3);
    let query = OptArticle::query().filter(expr!(title == "a"));
    OptArticle::rename_all(map! { rank: 8 }, opts! { query: query }).unwrap();
    assert_eq!((ranks(7), ranks(8)), (2, 1));
    assert_eq!(OptArticle::article((), ()).unwrap().len(), 3);
}

resource! {
    OptGreeting, domain: OptDomain, data_layer: Ets;
    ets { private? true }
    attributes { uuid_primary_key :id  attribute :name, :string, default: "nobody" }
    calculations {
        calculate :greeting, :string, expr(^arg(:word) <> " " <> name) {
            argument :word, :string, default: "Hi"
        }
    }
    code_interface {
        define_calculation :greet, calculation: :greeting,
            args: [{:optional, {:ref, :name}}, {:optional, :word}]
        define_calculation :shout, calculation: :greeting,
            args: [{:ref, :name}, {:optional, :word, "HEY"}]
    }
}

#[test]
fn optional_arguments_of_calculations_have_defaults() {
    let text = |value: &str| Some(Value::from(value));
    assert_eq!(OptGreeting::greet(None, None, ()).unwrap(), "Hi nobody".into());
    assert_eq!(OptGreeting::greet(text("Ann"), text("Yo"), ()).unwrap(), "Yo Ann".into());
    assert_eq!(OptGreeting::shout("Ann", None, ()).unwrap(), "HEY Ann".into());
    assert_eq!(OptGreeting::shout("Ann", text("Yo"), ()).unwrap(), "Yo Ann".into());
}

resource! {
    OptSilent, domain: OptDomain, data_layer: Ets;
    ets { private? true }
    actions { defaults [:read] }
    attributes { uuid_primary_key :id }
    code_interface { define? false  define :read }
}
/// Would not compile if the interface was defined.
#[allow(dead_code)]
impl OptSilent {
    fn read() {}
}

#[test]
fn interfaces_can_be_left_undefined() {
    let resource = OptSilent::resource();
    assert!(!resource.define_interface());
    assert_eq!(resource.dsl.interfaces.len(), 1);
}

// ------------------------------------------------------------------------------------- Settings

resource! {
    OptChecked, domain: OptDomain, data_layer: Ets;
    ets { private? true }
    resource { atomic_validation_default_target_attribute :title }
    actions {
        defaults [:read, create: :*]
        update :check { validate attribute_equals(:title, "good") }
    }
    attributes { uuid_primary_key :id  attribute :title, :string, public?: true }
}

#[test]
fn atomic_validations_use_the_target_attribute() {
    let query = || OptChecked::query();
    let action = OptChecked::resource().action("check").unwrap();
    let ash::types::Atomic::Atomic(changeset) =
        Changeset::fully_atomic(OptChecked::resource(), action, (), ()).unwrap()
    else {
        panic!("the action is atomic")
    };
    assert_eq!(changeset.atomics.iter().map(|(name, _)| *name).collect::<Vec<_>>(), ["title"]);
    create(OptChecked, map! { title: "bad" });
    let result = ash::bulk_update(query(), "check", (), opts! { return_errors: true });
    let error = result.errors.unwrap().remove(0);
    assert_error::<()>(Err(error), "must equal \"good\"");
}

// ------------------------------------------------------------- Examples of the DSL reference

mod examples {
    use super::*;
    use ash::resource::change::Change;
    use ash::signals::Delivery;

    signals! {
        ShopSignals {
            signal :order_placed { argument :order_id, :uuid }
            signal :order_status_changed {
                argument :order_id, :uuid
                argument :previous_status, :atom
                argument :changed_by, :uuid
            }
            signal :order_shipped { phase :after_transaction }
        }
    }
    struct Slugify {
        attribute: Atom,
    }
    impl Change for Slugify {
        fn change(&self, changeset: Changeset, _: &Context) -> Changeset {
            let slug = |value: Value| Value::from(value.to_string().replace(' ', "-"));
            changeset.update_change(self.attribute, slug)
        }
    }
    struct JobDelivery {
        queue: &'static str,
    }
    impl Delivery for JobDelivery {
        fn key(&self) -> Value {
            Value::from(self.queue)
        }
        fn deliver(
            &self,
            _: &[ash::value::StructValue],
            _: &[std::sync::Arc<SignalListener>],
            _: &ash::signals::DeliveryContext,
        ) -> Result<()> {
            Ok(())
        }
    }

    resource! {
        Artist, domain: OptDomain, data_layer: Ets;
        ets { private? true }
        attributes { uuid_primary_key :id  attribute :name, :string, public?: true }
        actions { defaults [:read, create: :*] }
    }
    resource! {
        Order, domain: OptDomain, data_layer: Ets;
        resource {
            description "A description of this resource"
            base_filter expr(is_nil(deleted_at))
        }
        ets { private? true }
        attributes {
            uuid_primary_key :id
            attribute :email, :string {
                public? true
                constraints match: r"^[a-zA-Z0-9_.+-]+@[a-zA-Z0-9-]+\.[a-zA-Z0-9-.]+$"
            }
            attribute :status, :atom {
                public? true
                default :draft
                constraints [
                    one_of: [:draft, :placed, :shipped]
                ]
            }
            attribute :first_name, :string, public?: true
            attribute :last_name, :string, public?: true
            attribute :points, :integer, public?: true
            attribute :deleted_at, :utc_datetime_usec
        }
        relationships {
            belongs_to :artist, Artist {
                source_attribute :artist_id,
                public? true
            }
        }
        calculations {
            calculate :full_name, :string, expr(first_name <> " " <> last_name), allow_nil?: false
            calculate :retried, :string, expr(^arg(:retries)) {
                argument :params, :map { default %{} }
                argument :retries, :integer { allow_nil? false  default 3 }
            }
        }
        aggregates {
            first :first_name_of_artists, Artist, :name { sort [:name] }
            count :named_artists, Artist { filter [name: "x"] }
        }
        pipelines {
            pipeline :change_state {
                description "Changes the state"
                validate changing(:status)
                change set_attribute(:points, 0)
            }
        }
        actions {
            read :read { primary? true }
            read :mine { filter [email: ^actor(:email)] }
            create :register, primary?: true, accept: [:first_name, :email, :artist_id, :points]
            create :place {
                accept [:email]
                change (Slugify { attribute: atom!("first_name") }), where: present(:email)
                emit ShopSignals, :order_placed, fields: [order_id: :id]
            }
            update :change_status {
                require_atomic? false
                accept [:status]
                pipe_through [:change_state], where: attribute_equals(:email, "a@b.cd")
                emit ShopSignals, :order_status_changed,
                    fields: [order_id: :id],
                    values: [previous_status: previous(:status), changed_by: actor(:id)],
                    where: [changing(:status)]
                emit ShopSignals, :order_shipped, phase: :after_transaction,
                    description: "When the order leaves."
            }
            destroy :archive {
                // The identities are checked in a hook.
                require_atomic? false
                change set_attribute(:deleted_at, Value::now)
                soft? true
            }
            action :top_emails, {:array, :string} {
                argument :limit, :integer, default: 10, allow_nil?: false
                run |input, _context| {
                    let limit: i64 = ash::from_value(&input.get_argument("limit"))?;
                    Ok((1..=limit).map(|n| format!("{n}@x.yz")).collect::<Vec<_>>())
                }
            }
            action :send_receipt { argument :signal, :map  run |_, _| Ok(()) }
        }
        changes { change set_context(%{some: :context}) }
        preparations { prepare set_context(%{some: :context}) }
        validations { validate present([:first_name, :last_name, :email], at_least: 1) }
        identities {
            identity :full_name, [:first_name, :last_name], pre_check?: true
            identity :email, [:email], pre_check?: true
        }
        signals_in {
            from ShopSignals {
                on :order_placed, :send_receipt, delivery: (JobDelivery { queue: "mailers" })
            }
        }
        code_interface {
            define :register {
                args [:artist]
                custom_input :artist, :struct {
                    transform to: :artist_id, using: |artist| Ok(artist.field("id"))
                    constraints instance_of: Artist
                }
            }
            define :register_with_points {
                action :register
                args [:points]
                custom_input :points, :string {
                    transform {
                        to :points
                        using parse
                    }
                }
            }
            define :get_order_by_email, action: :read, get_by: [:email], get?: true
        }
    }
    fn parse(points: Value) -> Result<Value> {
        points.to_string().trim().parse::<i64>().map(Value::from).map_err(|e| e.to_string().into())
    }

    #[test]
    fn work_as_written() {
        Order::resource().verify().unwrap();
        let ann = create(Artist, map! { name: "Ann" });
        let input = map! { email: "a@b.cd" };
        let order = Order::register(&ann, input.clone(), ()).unwrap();
        assert_eq!(order["artist_id"], ann["id"]);
        let error = Order::register("Ann", map! { email: "b@b.cd" }, ()).unwrap_err();
        assert!(error.has_kind(ErrorKind::InvalidCustomInput), "{error}");
        let error = Order::register(&ann, input, ()).unwrap_err();
        assert_error::<()>(Err(error), "has already been taken");
        let with_points =
            |points: &str| Order::register_with_points(points, map! { first_name: points }, ());
        assert_eq!(with_points(" 5 ").unwrap()["points"], 5.into());
        assert_error(with_points("many"), "invalid digit");

        let found = Order::get_order_by_email("a@b.cd", (), ()).unwrap();
        assert_eq!(found["id"], order["id"]);
        let opts = opts! { action: "mine", actor: map! { email: "a@b.cd" } };
        assert_eq!(ash::read(Order, opts).unwrap().len(), 1);
        let update = |status: &str| {
            let input = map! { status: Atom::new(status) };
            let opts = opts! { action: "change_status" };
            ash::update_input(&found, input, opts)
        };
        assert_eq!(update("placed").unwrap()["points"], 0.into());
        assert_error(update("draft"), "must be changing");
        let archived = ash::destroy(Changeset::for_destroy(&found, "archive", (), ()), ());
        archived.unwrap();
        assert_eq!(ash::count(Order, ()).unwrap(), 1);
        assert_eq!(Order::resource().pipeline("change_state").unwrap().steps.len(), 2);

        let input = ActionInput::for_action(Order::resource(), "top_emails", map! { limit: 2 }, ());
        assert_eq!(ash::run_action(input, ()).unwrap(), list!["1@x.yz", "2@x.yz"]);
    }
}

mod base_filters {
    use super::*;
    use ash::resource::BulkStrategy;

    resource! {
        Shelf, domain: OptDomain, data_layer: Ets;
        ets { private? true }
        attributes { uuid_primary_key :id }
        relationships {
            has_many :books, Book
            has_one :last_book, Book { sort title: :desc }
            many_to_many :readers, Reader { through Book }
        }
        aggregates {
            count :book_count, :books
            exists :has_books, :books
            list :titles, :books, :title { sort title: :asc }
            count :all_books, Book { filter expr(shelf_id == parent(id)) }
        }
        calculations {
            calculate :has_any, :boolean, expr(exists(books, true))
            calculate :has_unrelated, :boolean, expr(exists(Book, shelf_id == parent(id)))
            calculate :inline_count, :integer, expr(count(books))
        }
        actions { defaults [:read, create: []] }
    }
    resource! {
        Reader, domain: OptDomain, data_layer: Ets;
        ets { private? true }
        attributes { uuid_primary_key :id }
        actions { defaults [:read, create: []] }
    }
    resource! {
        /// Books that were thrown away are still there, but nobody sees them.
        Book, domain: OptDomain, data_layer: Ets;
        resource { base_filter expr(is_nil(removed_at)) }
        ets { private? true }
        attributes {
            uuid_primary_key :id
            attribute :title, :string, public?: true
            attribute :removed_at, :utc_datetime_usec
        }
        identities { identity :title, [:title], pre_check?: true }
        relationships {
            belongs_to :shelf, Shelf, public?: true
            belongs_to :reader, Reader, public?: true
        }
        actions {
            defaults [:read, create: :*, update: :*]
            destroy :remove {
                primary? true
                soft? true
                require_atomic? false
                change set_attribute(:removed_at, Value::now)
            }
        }
    }

    #[test]
    fn hide_records_everywhere() {
        let (shelf, reader) = (create(Shelf, map! {}), create(Reader, map! {}));
        let book = |title: &str| {
            let input = map! { title: title, shelf_id: id(&shelf), reader_id: id(&reader) };
            create(Book, input)
        };
        let (a, b) = (book("a"), book("b"));
        ash::destroy(&b, ()).unwrap();
        assert_eq!(stored(Book::resource()).len(), 2);

        assert_eq!(ash::count(Book, ()).unwrap(), 1);
        assert_eq!(ash::read(Book, ()).unwrap()[0]["id"], a["id"]);
        let error = ash::get(Book, id(&b), ()).unwrap_err();
        assert!(error.has_kind(ErrorKind::NotFound), "{error}");
        ash::get(Book, map! { title: "a" }, ()).unwrap();
        ash::get(Book, map! { title: "b" }, ()).unwrap_err();
        let load = ash::load![
            books,
            last_book,
            readers,
            book_count,
            has_books,
            titles,
            all_books,
            has_any,
            has_unrelated,
            inline_count
        ];
        let seen = |shelf: &Record| ash::load(shelf.clone(), load.clone(), ()).unwrap();
        let loaded = seen(&shelf);
        assert_eq!(loaded.related_list("books").len(), 1);
        assert_eq!(loaded.related("last_book").unwrap()["title"], "a".into());
        assert_eq!(loaded.related_list("readers").len(), 1);
        for name in ["book_count", "all_books", "inline_count"] {
            assert_eq!(loaded[name], 1.into(), "{name}");
        }
        assert_eq!(loaded["titles"], list!["a"]);

        // The title is free again, and an upsert does not find the old book
        let new = Changeset::for_create(Book, "create", map! { title: "b" }, ());
        let opts = opts! { upsert: true, upsert_identity: "title" };
        assert_ne!(ash::create(new, opts).unwrap()["id"], b["id"]);

        let opts = || opts! { strategy: &[BulkStrategy::Atomic, BulkStrategy::Stream] };
        let result = ash::bulk_destroy(Book::query(), "remove", (), opts());
        assert!(result.is_success(), "{:?}", result.errors);
        let loaded = seen(&shelf);
        assert!(loaded.related("last_book").is_none() && loaded["titles"] == list![]);
        for name in ["has_books", "has_any", "has_unrelated"] {
            assert_eq!(loaded[name], false.into(), "{name}");
        }
        assert!(loaded.related_list("readers").is_empty());
        assert!(!ash::exists(Shelf::query().filter(expr!(books.title == "a")), ()).unwrap());
    }
}
