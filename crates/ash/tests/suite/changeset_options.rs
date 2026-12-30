//! Settings of resources, actions and options that decide how a changeset is built: the time a
//! write applies to, upsert fields, identities, and when changes and validations run.

use ash::prelude::*;
use ash::resource::UpsertFields;
use ash::resource::change::{AtomicChange, Change};
use ash::resource::validation::{SubjectKind, Validation};
use ash::tracer::simple::{Simple, Span, gather_spans};
use ash::tracer::{SpanType, TracerRef};
use ash::types::Atomic;
use ash::value::{Range, iso8601};
use ash::{AsOf, SubjectRef};
use chrono::{DateTime, Utc};

domain! {
    pub TestDomain, name: "ChangesetOptionsTest.Domain", validate_config_inclusion?: false;
    resources { allow_unregistered? true }
}

/// Only works atomically, or refuses to.
struct AtomicOnly {
    possible: bool,
}
impl Change for AtomicOnly {
    fn name(&self) -> Atom {
        atom!("AtomicOnly")
    }
    fn has_change(&self) -> bool {
        false
    }
    fn is_atomic(&self) -> bool {
        true
    }
    fn atomic(&self, _: &Changeset, _: &Context) -> Result<Atomic<AtomicChange>> {
        Ok(match self.possible {
            true => Atomic::Atomic(AtomicChange::set("title", expr!(title <> "!"))),
            false => Atomic::NotAtomic("it is not possible".into()),
        })
    }
}
/// Fails for titles that are too long. The message says at which time it ran.
struct ShortTitle;
impl Validation for ShortTitle {
    fn supports(&self) -> Vec<SubjectKind> {
        vec![SubjectKind::Changeset]
    }
    fn validate(&self, subject: SubjectRef<'_>, _: &Context) -> Result<()> {
        let changeset = subject.as_changeset().unwrap();
        match changeset.get_attribute("title").as_str() {
            Some(title) if title.len() > 5 => {
                Err(AshError::invalid_attribute("title", format!("in {:?}", changeset.phase)))
            }
            _ => Ok(()),
        }
    }
}

resource! {
    pub Versioned, name: "ChangesetOptionsTest.Versioned", domain: TestDomain, data_layer: Ets;
    ets { private? true }
    temporal { attribute :valid_at  recorded_at :noted_at }
    actions { defaults [:read, :destroy, create: [:id, :name], update: [:name]] }
    attributes {
        attribute :id, :integer, primary_key?: true, allow_nil?: false, public?: true
        attribute :name, :string, public?: true
        create_timestamp :inserted_at
        update_timestamp :updated_at
        attribute :noted_at, :utc_datetime_usec {
            allow_nil? false
            default Value::now
            update_default Value::now
        }
    }
}
resource! {
    pub Thing, name: "ChangesetOptionsTest.Thing", domain: TestDomain, data_layer: Ets;
    ets { private? true }
    actions {
        defaults [:read, :destroy, create: [:name], update: [:name]]
        action :reveal_as_of, :utc_datetime_usec {
            allow_nil? true
            run |_input, context| Ok(context.as_of.clone().map(Value::from))
        }
    }
    attributes {
        uuid_primary_key :id
        attribute :name, :string, public?: true
        create_timestamp :inserted_at
    }
}
resource! {
    pub Contact, name: "ChangesetOptionsTest.Contact", domain: TestDomain, data_layer: Ets;
    ets { private? true }
    actions { default_accept :*  defaults [:read, :destroy, create: :*, update: :*] }
    attributes {
        attribute :email, :ci_string, primary_key?: true, allow_nil?: false, public?: true
        attribute :name, :string, public?: true
        attribute :note, :string, public?: true
    }
}
resource! {
    pub Member, name: "ChangesetOptionsTest.Member", domain: TestDomain, data_layer: Ets;
    ets { private? true }
    actions { default_accept :*  defaults [:read, :destroy, create: :*, update: :*] }
    identities { identity :unique_email, [:email], pre_check?: false }
    attributes {
        uuid_primary_key :id
        attribute :email, :ci_string, allow_nil?: false, public?: true
        attribute :name, :string, public?: true
        attribute :note, :string, public?: true
    }
}
resource! {
    pub KeyOnlyTag, name: "ChangesetOptionsTest.KeyOnlyTag", domain: TestDomain, data_layer: Ets;
    ets { private? true }
    actions { default_accept :*  defaults [:read, :destroy, create: :*] }
    attributes { attribute :name, :string, primary_key?: true, allow_nil?: false, public?: true }
}
resource! {
    pub Post, name: "ChangesetOptionsTest.Post", domain: TestDomain, data_layer: Ets;
    ets { private? true }
    actions {
        default_accept :*
        defaults [:read, :destroy, create: :*, update: :*]
        create :publish { change set_attribute(:url, "x")  validate present(:title) }
        update :always_atomic { require_atomic? false  change (AtomicOnly { possible: true }) }
        update :impossible { require_atomic? false  change (AtomicOnly { possible: false }) }
        update :impossible_always {
            require_atomic? false
            change (AtomicOnly { possible: false }), always_atomic?: true
        }
        create :create_atomically { change set_attribute(:title, "a"), always_atomic?: true }
    }
    identities {
        identity :unique_title, [:title] {
            eager_check_with TestDomain
            field_names [:title, :slug]
        }
        identity :unique_url, [:url], pre_check_with: TestDomain
        identity :unique_uniq_nil, [:uniq_nil] {
            eager_check_with TestDomain
            nils_distinct? false
        }
    }
    attributes {
        uuid_primary_key :id
        attribute :title, :string, allow_nil?: false, public?: true
        attribute :url, :string, public?: true
        attribute :uniq_nil, :string, public?: true
    }
}
resource! {
    pub Validated, name: "ChangesetOptionsTest.Validated", domain: TestDomain, data_layer: Ets;
    ets { private? true }
    actions {
        default_accept :*
        defaults [:read, :destroy, create: :*, update: :*]
        create :delayed { delay_global_validations? true }
        create :skipped { skip_global_validations? true }
        create :with_change {
            change |changeset, _context| changeset.add_error("stop")
            change |_changeset, _context| -> Changeset { panic!("runs for invalid changesets") } {
                only_when_valid? true
            }
        }
    }
    validations { validate ShortTitle }
    attributes {
        uuid_primary_key :id
        attribute :title, :string, public?: true
    }
}

fn at(text: &str) -> DateTime<Utc> {
    iso8601::parse_datetime(text).unwrap()
}
fn create(changeset: Changeset) -> Record {
    ash::create(changeset, ()).unwrap()
}
fn text(value: Value) -> String {
    value.to_string()
}

mod as_of {
    use super::*;

    fn instant() -> DateTime<Utc> {
        at("2020-06-15T12:00:00.000000Z")
    }
    fn new(opts: Opts) -> Changeset {
        Changeset::for_create(Versioned, "create", map! { id: 1, name: "a" }, opts)
    }

    #[test]
    fn is_shared_with_nested_actions() {
        let changeset = Changeset::new(Versioned).as_of(instant());
        assert_eq!(changeset.as_of, Some(AsOf::Instant(instant())));
        assert_eq!(changeset.private.as_of, Some(AsOf::Instant(instant())));
        let shared = map! { as_of: instant() };
        assert_eq!(changeset.context.get_atom("shared"), Some(&shared.into()));
        assert_eq!(Changeset::new(Thing).as_of, None);

        // A shared instant is taken over.
        let changeset =
            Changeset::new(Versioned).set_context(map! { shared: map! { as_of: instant() } });
        assert_eq!(changeset.as_of, Some(AsOf::Instant(instant())));
    }

    #[test]
    fn a_range_is_only_shared_as_the_instant_it_starts_at() {
        let range = Range::new(instant(), ());
        let changeset = Changeset::new(Versioned).as_of(range.clone());
        assert_eq!(changeset.as_of, Some(AsOf::Range(range)));
        let shared = map! { as_of: instant() };
        assert_eq!(changeset.context.get_atom("shared"), Some(&shared.into()));
        assert_eq!(changeset.build_context().as_of, Some(AsOf::Instant(instant())));
    }

    #[test]
    fn is_an_option() {
        assert_eq!(new(opts! { as_of: instant() }).as_of, Some(AsOf::Instant(instant())));
        let input = ActionInput::for_action(Thing, "reveal_as_of", (), opts! { as_of: instant() });
        assert_eq!(input.as_of, Some(AsOf::Instant(instant())));
        assert_eq!(ash::run_action(input, ()).unwrap(), Value::from(instant()));
        let input = ActionInput::for_action(Thing, "reveal_as_of", (), ());
        let result = ash::run_action(input, opts! { as_of: instant() });
        assert_eq!(result.unwrap(), Value::from(instant()));
        let input = ActionInput::for_action(Thing, "reveal_as_of", (), ());
        assert_eq!(ash::run_action(input, ()).unwrap(), Value::Nil);
    }

    #[test]
    fn can_not_be_changed_once_the_changeset_was_built() {
        let refused = |result: Result<()>| {
            let error = result.unwrap_err();
            let [inner] = error.errors() else { panic!("{error}") };
            assert_eq!(inner.kind(), ErrorKind::OptionAlreadySet, "{error}");
        };
        let given = || opts! { as_of: instant() };
        let names = || -> Vec<Value> {
            let records = ash::read(Query::new(Versioned), ()).unwrap().into_records();
            records.iter().map(|record| record.value("name")).collect()
        };
        refused(ash::create(new(().into()), given()).map(drop));
        assert_eq!(names(), []);
        let record = create(new(opts! { as_of: at("2020-01-01T00:00:00Z") }));
        let update =
            |opts: Opts| Changeset::for_update(&record, "update", map! { name: "b" }, opts);
        refused(ash::update(update(().into()), given()).map(drop));
        let destroy = |opts: Opts| Changeset::for_destroy(&record, "destroy", (), opts);
        refused(ash::destroy(destroy(().into()), given()).map(drop));
        assert_eq!(names(), [record.value("name")]);

        let created = ash::create(
            Changeset::for_create(Versioned, "create", map! { id: 2 }, given()),
            given(),
        );
        assert!(text(created.unwrap().value("valid_at")).contains("2020-06-15"));
        ash::destroy(ash::get(Versioned, 2, ()).unwrap(), ()).unwrap();
        let updated = ash::update(update(given()), given()).unwrap();
        let period = updated.value("valid_at");
        assert!(text(period.clone()).contains("2020-06-15"), "{period:?}");
        ash::destroy(destroy(given()), given()).unwrap();
        assert_eq!(names(), []);
    }

    #[test]
    fn timestamps_are_the_time_the_write_applies_to() {
        let opts = opts! { as_of: instant() };
        let thing = create(Changeset::for_create(Thing, "create", map! { name: "x" }, opts));
        assert_eq!(thing.value("inserted_at"), Value::from(instant()));
        let before = Value::from(ash::temporal::utc_now());
        let thing = create(Changeset::for_create(Thing, "create", map! { name: "x" }, ()));
        assert!(thing.value("inserted_at") >= before);
    }

    #[test]
    fn recorded_at_is_the_time_of_the_write_itself() {
        let before = Value::from(ash::temporal::utc_now());
        let record = create(new(opts! { as_of: instant() }));
        assert_eq!(record.value("inserted_at"), Value::from(instant()));
        assert!(record.value("noted_at") >= before);

        let later = at("2021-06-15T12:00:00.000000Z");
        for opts in [opts! {}, opts! { atomic_upgrade: false }] {
            let changeset = Changeset::for_update(
                &record,
                "update",
                map! { name: "b" },
                opts! { as_of: later },
            );
            let updated = ash::update(changeset, opts).unwrap();
            assert_eq!(updated.value("updated_at"), Value::from(later));
            assert!(updated.value("noted_at") >= before, "{:?}", updated.value("noted_at"));
        }
    }

    #[test]
    fn a_write_without_a_time_takes_one_instant() {
        let record = create(new(().into()));
        let now = record.value("inserted_at");
        assert_eq!(record.value("updated_at"), now);
        assert_eq!(record.value("noted_at"), now);
        let Value::Range(period) = record.value("valid_at") else { panic!("{record:?}") };
        assert_eq!(period.lower, Some(now));
    }
}

mod upsert_fields {
    use super::*;

    fn names(fields: &UpsertFields, keys: &[&str]) -> Vec<String> {
        let keys: Vec<Atom> = keys.iter().map(|key| Atom::new(key)).collect();
        let fields = Changeset::expand_upsert_fields(fields, Member::resource(), &keys);
        fields.iter().map(Atom::to_string).collect()
    }
    fn email(record: &Record) -> String {
        text(record.value("email"))
    }

    #[test]
    fn wildcards_leave_out_the_keys() {
        assert_eq!(names(&UpsertFields::ReplaceAll, &["email"]), ["id", "name", "note"]);
        assert!(names(&UpsertFields::ReplaceAll, &[]).contains(&"email".to_owned()));
        let except = UpsertFields::ReplaceAllExcept(vec![atom!("note")]);
        assert_eq!(names(&except, &["email"]), ["id", "name"]);
        let given = vec![atom!("email"), atom!("name")];
        assert_eq!(names(&UpsertFields::Replace(given.clone()), &["email"]), ["email", "name"]);
        assert_eq!(names(&UpsertFields::Fields(given), &["email"]), ["email", "name"]);
    }

    #[test]
    fn the_key_is_kept_unless_it_is_given() {
        let new = |email: &str, name: &str, opts: Opts| {
            let params = map! { email: email, name: name, note: name };
            Changeset::for_create(Contact, "create", params, opts)
        };
        let upsert = |fields: UpsertFields| Opts::new().upsert(true).upsert_fields(fields);
        create(new("Alice@Example.com", "Initial", ().into()));

        let all = Opts::new().upsert_fields(UpsertFields::ReplaceAll);
        let changeset = new("alice@example.com", "Updated", all);
        let updated = ash::create(changeset, Opts::new().upsert(true)).unwrap();
        assert_eq!(email(&updated), "Alice@Example.com");
        assert_eq!(updated.value("name"), Value::from("Updated"));

        let except = upsert(UpsertFields::ReplaceAllExcept(vec![atom!("note")]));
        let changeset = new("ALICE@example.com", "Again", ().into());
        let updated = ash::create(changeset, except).unwrap();
        assert_eq!(email(&updated), "Alice@Example.com");
        assert_eq!(updated.value("name"), Value::from("Again"));
        assert_eq!(updated.value("note"), Value::from("Updated"));

        let explicit = upsert(UpsertFields::Fields(vec![atom!("email"), atom!("name")]));
        let changeset = new("alice@example.com", "Explicit", ().into());
        let updated = ash::create(changeset, explicit).unwrap();
        assert_eq!(email(&updated), "alice@example.com");
        assert_eq!(updated.value("name"), Value::from("Explicit"));
    }

    #[test]
    fn an_identity_given_later_changes_the_keys() {
        let new = |email: &str, name: &str, opts: Opts| {
            let params = map! { email: email, name: name, note: name };
            Changeset::for_create(Member, "create", params, opts)
        };
        let created = create(new("Carol@Example.com", "Initial", ().into()));
        let except = UpsertFields::ReplaceAllExcept(vec![atom!("id"), atom!("note")]);
        let changeset = new("carol@example.com", "Updated", Opts::new().upsert_fields(except));
        let upsert = opts! { upsert: true, upsert_identity: "unique_email" };
        let updated = ash::create(changeset, upsert).unwrap();
        assert_eq!(updated.value("id"), created.value("id"));
        assert_eq!(email(&updated), "Carol@Example.com");
        assert_eq!(updated.value("name"), Value::from("Updated"));
        assert_eq!(updated.value("note"), Value::from("Initial"));
    }

    #[test]
    fn there_may_be_none_left() {
        let new = || Changeset::for_create(KeyOnlyTag, "create", map! { name: "elixir" }, ());
        create(new());
        let upsert = Opts::new().upsert(true).upsert_fields(UpsertFields::ReplaceAll);
        let record = ash::create(new(), upsert.clone()).unwrap();
        assert_eq!(record.value("name"), Value::from("elixir"));
        let opts = upsert.return_records(true);
        let result = ash::bulk_create([map! { name: "elixir" }], KeyOnlyTag, "create", opts);
        assert_eq!(result.records.unwrap()[0].value("name"), Value::from("elixir"));
    }
}

mod identities {
    use super::*;

    fn new(params: Map) -> Changeset {
        Changeset::for_create(Post, "create", params, ())
    }
    #[track_caller]
    fn assert_taken(changeset: &Changeset, fields: &[&str]) {
        let [error] = &changeset.errors[..] else { panic!("{:?}", changeset.errors) };
        assert_eq!(error.kind(), ErrorKind::InvalidChanges);
        assert_eq!(error.get_message(), Some("has already been taken"));
        let fields: Vec<Value> = fields.iter().map(|f| Atom::new(f).into()).collect();
        assert_eq!(error.get("fields"), Some(&fields.into()));
    }

    #[test]
    fn are_checked_while_building() {
        create(new(map! { title: "fred", uniq_nil: "foo" }));
        assert_taken(&new(map! { title: "fred", uniq_nil: "bar" }), &["title", "slug"]);
        assert!(new(map! { title: "george", uniq_nil: "bar" }).valid);
    }

    #[test]
    fn nil_is_a_value_unless_nils_are_distinct() {
        let post = create(new(map! { title: "a" }));
        assert_taken(&new(map! { title: "b" }), &["uniq_nil"]);
        // An update that does not change the identity is fine.
        assert!(Changeset::for_update(&post, "update", map! { url: "x" }, ()).valid);
    }

    #[test]
    fn are_checked_before_the_action() {
        create(new(map! { title: "fred", url: "google.com", uniq_nil: "foo" }));
        let changeset = new(map! { title: "george", url: "google.com", uniq_nil: "bar" });
        assert!(changeset.valid);
        let error = ash::create(changeset, ()).unwrap_err().to_string();
        assert!(error.contains("url: has already been taken"), "{error}");
        create(new(map! { title: "george", url: "example.com", uniq_nil: "bar" }));
    }
}

mod changes_and_validations {
    use super::*;

    fn new(action: &str, title: &str) -> Changeset {
        Changeset::for_create(Validated, action, map! { title: title }, ())
    }

    #[test]
    fn global_validations_can_be_delayed_or_skipped() {
        let changeset = new("create", "too long");
        assert!(changeset.errors[0].to_string().contains("in Pending"), "{:?}", changeset.errors);
        let changeset = new("delayed", "too long");
        assert!(changeset.valid);
        let error = ash::create(changeset, ()).unwrap_err().to_string();
        assert!(error.contains("in BeforeAction"), "{error}");
        create(new("delayed", "short"));
        create(new("skipped", "too long"));
    }

    #[test]
    fn only_when_valid() {
        assert_eq!(new("with_change", "a").errors.len(), 1);
    }

    #[test]
    fn changes_that_only_work_atomically() {
        let post = create(Changeset::for_create(Post, "create", map! { title: "a" }, ()));
        let changeset = Changeset::for_update(&post, "always_atomic", (), ());
        assert!(changeset.valid && changeset.atomics.len() == 1, "{changeset:?}");
        let updated = ash::update(changeset, ()).unwrap();
        assert_eq!(updated.value("title"), Value::from("a!"));

        let message = |action: &str| {
            let changeset = Changeset::for_update(&post, action, (), ());
            changeset.errors[0].to_string()
        };
        let expected = "Change AtomicOnly must be atomic, but could not be done atomically: it is \
                        not possible";
        assert!(message("impossible").contains(expected), "{}", message("impossible"));
        let expected = "Change AtomicOnly was configured with `always_atomic?` to `true`, but \
                        could not be done atomically: it is not possible";
        let text = message("impossible_always");
        assert!(text.contains(expected), "{text}");

        let changeset = Changeset::for_create(Post, "create_atomically", (), ());
        assert!(changeset.errors.iter().any(|e| e.kind() == ErrorKind::CanNotBeAtomic));
    }
}

#[test]
fn building_and_running_is_traced() {
    let opts = Opts::new().tracer(TracerRef::new(Simple));
    let changeset = Changeset::for_create(Post, "publish", map! { title: "a" }, opts)
        .before_action(|changeset| changeset)
        .after_action(|_, record| Ok(record))
        .before_transaction(Ok)
        .after_transaction(|_, result| result);
    create(changeset);

    fn all<'a>(spans: &'a [Span], found: &mut Vec<&'a Span>) {
        for span in spans {
            found.push(span);
            all(&span.spans, found);
        }
    }
    let gathered = gather_spans();
    let mut spans = vec![];
    all(&gathered, &mut spans);
    let named = |type_: SpanType, name: &str| {
        spans.iter().any(|span| span.type_ == type_ && span.name.contains(name))
    };
    assert!(named(SpanType::Changeset, "changeset:") && named(SpanType::Changeset, ":publish"));
    assert!(named(SpanType::Change, "change: Ash.Resource.Change.SetAttribute"));
    assert!(named(SpanType::Validation, "validate: Ash.Resource.Validation.Present"));
    assert!(named(SpanType::BeforeAction, "before_action"));
    assert!(named(SpanType::AfterAction, "after_action"));
    assert!(named(SpanType::BeforeTransaction, "before_transaction"));
    assert!(named(SpanType::AfterTransaction, "after_transaction"));
    let change = spans.iter().find(|span| span.type_ == SpanType::Change).unwrap();
    assert_eq!(change.metadata.get_atom("action"), Some(&atom!("publish").into()));
}

#[test]
fn accessed_fields() {
    use ash::query::FieldKind;
    let changeset = Changeset::new(Contact).select(&["name"]);
    let accessed = changeset.accessing(&[FieldKind::Attribute], true);
    assert_eq!(accessed, [atom!("name")]);
}
