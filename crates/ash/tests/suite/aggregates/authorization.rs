//! What aggregates see of records that the actor may not read.

use super::*;
use crate::support::id;
use ash::BulkStatus;
use ash::page::PageOpts;
use ash::policy::{Check, CheckOutcome, PolicyState};
use ash::query::Combination;
use ash::resource::BulkStrategy;
use ash::resource::calculation::Calculation;
use ash::sort::{SortInput, SortOrder};

domain! { pub AggAuthDomain; resources { allow_unregistered? true } }
domain! {
    pub AggAlwaysDomain;
    resources { allow_unregistered? true }
    authorization { authorize :always }
}

/// Passes an admin outright. Otherwise it can only be decided for the records, and none passes.
struct KeepsNone;
impl Check for KeepsNone {
    fn describe(&self) -> String {
        "admins, or none of the records".into()
    }
    fn strict_check(&self, actor: &Value, _: &PolicyState) -> Result<CheckOutcome> {
        let admin = actor.field("admin").is_truthy();
        Ok(if admin { true.into() } else { CheckOutcome::Unknown })
    }
    fn check(&self, _: &Value, _: Vec<Record>, _: &Map, _: &PolicyState) -> Result<Vec<Record>> {
        Ok(vec![])
    }
}
/// Has no expression, but loads the aggregate it returns.
struct LoadedNotesCount;
impl Calculation for LoadedNotesCount {
    fn load(&self, _: &Query, _: &ash::CalculationContext) -> LoadStatement {
        "notes_count".into()
    }
    fn calculate(
        &self,
        docs: &[Record],
        _: &ash::CalculationContext,
    ) -> Result<Option<Vec<Value>>> {
        Ok(Some(docs.iter().map(|doc| doc.value("notes_count")).collect()))
    }
}

resource! {
    pub AggGroup, domain: AggAuthDomain, data_layer: Ets, authorizers: [PolicyAuthorizer];
    ets { private? true }
    actions { defaults [:read, create: [:name]] }
    policies { policy always() { authorize_if always() } }
    attributes { uuid_primary_key :id  attribute :name, :string, public?: true }
    relationships { has_many :orgs, AggOrg, destination_attribute: :group_id, public?: true }
    aggregates {
        sum :total_secrets, :orgs, :secrets_count, public?: true
        count :docs_of_orgs_with_notes, [:orgs, :docs] {
            public? true
            join_filter :orgs, expr(docs_with_notes > 0)
        }
    }
}
resource! {
    pub AggOrg, domain: AggAuthDomain, data_layer: Ets, authorizers: [PolicyAuthorizer];
    ets { private? true }
    actions {
        defaults [:read, create: [:name, :owner, :code, :group_id]]
        read :by_owner { argument :owner, :string, allow_nil?: false }
        read :by_context
    }
    policies {
        policy action([:read, :create]) { authorize_if always() }
        policy action(:by_owner) { authorize_if expr(owner == ^arg(:owner)) }
        policy action(:by_context) { authorize_if expr(owner == ^context(:owner)) }
    }
    field_policies {
        field_policy :code { forbid_if always() }
        field_policy :* { authorize_if always() }
    }
    attributes {
        uuid_primary_key :id
        attribute :name, :string, public?: true
        attribute :owner, :string, public?: true
        attribute :code, :string, public?: true
    }
    relationships {
        belongs_to :group, AggGroup, public?: true
        has_many :secrets, AggSecret, destination_attribute: :org_id, public?: true
        has_many :docs, AggDoc, destination_attribute: :org_id, public?: true
    }
    aggregates {
        count :secrets_count, :secrets, public?: true
        count :secret_parts_count, [:secrets, :parts], public?: true
        count :all_secrets_count, AggSecret, public?: true
        count :docs_with_notes, :docs, public?: true, filter: expr(notes_count > 0)
        sum :loaded_notes_total, :docs, :loaded_notes_count, public?: true
        sum :hidden_notes_total, :docs, :hidden_notes_count, public?: true
        first :doc_with_most_notes, :docs, :title, public?: true,
            sort: [notes_count: :desc, title: :asc]
        first :doc_with_best_notes_score, :docs, :title, public?: true,
            sort: [notes_score: :desc, title: :asc]
    }
}
resource! {
    pub AggSecret, domain: AggAuthDomain, data_layer: Ets, authorizers: [PolicyAuthorizer];
    ets { private? true }
    actions { defaults [:read, create: [:org_id]] }
    policies {
        policy action_type(:read) { access_type :runtime  authorize_if KeepsNone }
        policy action_type(:create) { authorize_if always() }
    }
    attributes { uuid_primary_key :id }
    relationships {
        belongs_to :org, AggOrg, public?: true
        has_many :parts, AggPart, destination_attribute: :secret_id, public?: true
    }
}
resource! {
    pub AggPart, domain: AggAuthDomain, data_layer: Ets;
    ets { private? true }
    actions { defaults [:read, create: [:secret_id]] }
    attributes { uuid_primary_key :id }
    relationships { belongs_to :secret, AggSecret, public?: true }
}
resource! {
    pub AggMixed, domain: AggAuthDomain, data_layer: Ets, authorizers: [PolicyAuthorizer];
    ets { private? true }
    actions { defaults [:read, create: [:name]] }
    policies {
        policy action_type(:read) { authorize_if expr(name != "filtered") }
        policy action_type(:read) { access_type :runtime  authorize_if KeepsNone }
        policy action_type(:create) { authorize_if always() }
    }
    attributes { uuid_primary_key :id  attribute :name, :string, public?: true }
}
resource! {
    pub AggOwned, domain: AggAuthDomain, data_layer: Ets, authorizers: [PolicyAuthorizer];
    ets { private? true }
    actions {
        defaults [create: [:name, :owner_id]]
        read :read { primary? true  pagination offset?: true, required?: false }
        read :own_or_shared {
            pagination offset?: true, required?: false, countable: :by_default
        }
    }
    policies {
        policy action(:read) {
            access_type :runtime
            authorize_if expr(owner_id == ^actor(:id))
        }
        policy action(:own_or_shared) {
            access_type :runtime
            authorize_if expr(owner_id == ^actor(:id))
            authorize_if expr(name == "shared")
        }
        policy action_type(:create) { authorize_if always() }
    }
    attributes {
        uuid_primary_key :id
        attribute :name, :string, public?: true
        attribute :owner_id, :uuid, public?: true
    }
}
resource! {
    pub AggDoc, domain: AggAuthDomain, data_layer: Ets, authorizers: [PolicyAuthorizer];
    ets { private? true }
    actions { defaults [:read, :destroy, create: [:title, :org_id], update: [:title]] }
    policies { policy always() { authorize_if always() } }
    field_policies {
        field_policy :hidden_notes_count { forbid_if always() }
        field_policy :* { authorize_if always() }
    }
    attributes { uuid_primary_key :id  attribute :title, :string, public?: true }
    relationships {
        belongs_to :org, AggOrg, public?: true
        has_many :notes, AggNote, destination_attribute: :doc_id, public?: true
        has_many :notes_through_action, AggNote {
            destination_attribute :doc_id
            public? true
            read_action :relationship_read
        }
    }
    calculations {
        calculate :notes_score, :integer, expr(notes_count * 2), public?: true
        calculate :loaded_notes_count, :integer, LoadedNotesCount, public?: true
        calculate :hidden_notes_count, :integer, LoadedNotesCount, public?: true
        calculate :note_bodies, :string, expr(string_join([first_note_body], ",")), public?: true
        calculate :notes_summary, :map, expr(%{count: notes_count}), public?: true
    }
    aggregates {
        count :notes_count, :notes, public?: true
        first :first_note_body, :notes, :body, public?: true
        count :notes_count_other_action, :notes_through_action {
            public? true
            read_action :aggregate_read
        }
        count :attachments_count, [:notes_through_action, :attachments], public?: true
    }
}
resource! {
    pub AggNote, domain: AggAuthDomain, data_layer: Ets, authorizers: [PolicyAuthorizer];
    ets { private? true }
    actions {
        defaults [:read, create: [:body, :owner_id, :doc_id]]
        read :relationship_read
        read :aggregate_read
    }
    policies {
        policy action_type(:read) { authorize_if expr(owner_id == ^actor(:id)) }
        policy action_type(:create) { authorize_if always() }
    }
    attributes {
        uuid_primary_key :id
        attribute :body, :string, public?: true
        attribute :owner_id, :uuid, public?: true
    }
    relationships {
        belongs_to :doc, AggDoc, public?: true
        has_many :attachments, AggAttachment, destination_attribute: :note_id, public?: true
    }
    aggregates {
        count :all_notes_count, AggNote, public?: true
        count :all_memos_count, AggMemo, public?: true
    }
}
resource! {
    pub AggMemo, domain: AggAuthDomain, data_layer: Ets, authorizers: [PolicyAuthorizer];
    ets { private? true }
    actions { defaults [:read, create: [:body]] }
    policies {
        policy action_type(:read) { authorize_if expr(body != "draft") }
        policy action_type(:create) { authorize_if always() }
    }
    attributes { uuid_primary_key :id  attribute :body, :string, public?: true }
}
resource! {
    pub AggAttachment, domain: AggAuthDomain, data_layer: Ets, authorizers: [PolicyAuthorizer];
    ets { private? true }
    actions { defaults [:read, create: [:note_id]] }
    policies { policy always() { authorize_if always() } }
    attributes { uuid_primary_key :id }
    relationships { belongs_to :note, AggNote, public?: true }
}
resource! {
    pub AggPage, domain: AggAlwaysDomain, data_layer: Ets;
    ets { private? true }
    actions { defaults [:read, create: [:title]] }
    attributes { uuid_primary_key :id  attribute :title, :string, public?: true }
    calculations {
        calculate :title_length, :integer, expr(string_length(title)), public?: true
    }
}

/// A group with an org, which has three secrets, a doc without notes and a doc with a note. Only
/// the owner can read the note, which has an attachment.
struct Setup {
    group: Value,
    org: Value,
    doc: Value,
    owner: Value,
    other: Value,
}
impl Setup {
    fn new() -> Self {
        let user = || Value::from(map! { id: ash::uuid::generate() });
        let (owner, other) = (user(), user());
        let group = id(&create(AggGroup::resource(), map! { name: "group" }));
        let input = map! { name: "org", owner: "o", code: "c", group_id: group.clone() };
        let org = id(&create(AggOrg::resource(), input));
        for _ in 0..3 {
            create(AggSecret::resource(), map! { org_id: org.clone() });
        }
        let doc = |title: &str| {
            id(&create(AggDoc::resource(), map! { title: title, org_id: org.clone() }))
        };
        doc("a doc without notes");
        let doc = doc("doc");
        let input = map! { body: "note", owner_id: owner.field("id"), doc_id: doc.clone() };
        let note = create(AggNote::resource(), input);
        create(AggAttachment::resource(), map! { note_id: id(&note) });
        Setup { group, org, doc, owner, other }
    }
    fn group(&self) -> Query {
        AggGroup::query().filter(expr!(id == ^self.group.clone()))
    }
    fn org(&self) -> Query {
        AggOrg::query().filter(expr!(id == ^self.org.clone()))
    }
    fn doc(&self) -> Query {
        AggDoc::query().filter(expr!(id == ^self.doc.clone()))
    }
    fn docs(&self) -> Query {
        AggDoc::query().filter(expr!(org_id == ^self.org.clone()))
    }
    /// What the owner of the note, and someone else, get for a field of the record.
    fn seen(&self, query: Query, field: &str) -> [Value; 2] {
        [&self.owner, &self.other].map(|actor| {
            let query = query.clone().load(field);
            ash::read_one(query, opts! { actor: actor.clone() }).unwrap().unwrap().value(field)
        })
    }
    /// How many records the owner of the note, and someone else, find.
    fn found(&self, query: Query) -> [usize; 2] {
        [&self.owner, &self.other]
            .map(|actor| ash::read(query.clone(), opts! { actor: actor.clone() }).unwrap().len())
    }
    /// The titles of the docs that the owner of the note, and someone else, find.
    fn titles(&self, query: Query) -> [Value; 2] {
        [&self.owner, &self.other].map(|actor| {
            let docs = ash::read(query.clone(), opts! { actor: actor.clone() }).unwrap();
            docs.iter().map(|doc| doc.value("title")).collect()
        })
    }
    /// What the owner of the note, and someone else, get for an aggregate of a query.
    fn aggregated(&self, query: Query, kind: AggregateKind, options: AggregateOpts) -> [Value; 2] {
        [&self.owner, &self.other].map(|actor| {
            let opts = opts! { actor: actor.clone() };
            aggregate(query.clone(), kind.clone(), options.clone(), opts).unwrap()
        })
    }
}
fn actor() -> Opts {
    opts! { actor: map! { id: 1 } }
}
#[track_caller]
fn assert_forbidden<T: std::fmt::Debug>(result: Result<T>) {
    assert_eq!(result.unwrap_err().class(), ErrorClass::Forbidden);
}
fn filtered(filter: Expr) -> AggregateOpts {
    AggregateOpts { query: Some(Box::new(AggDoc::query().filter(filter))), ..Default::default() }
}
fn by_notes(field: &str) -> SortInput {
    [(field, SortOrder::Desc), ("title", SortOrder::Asc)].into()
}
const ONE_NONE: [Value; 2] = [Value::Int(1), Value::Int(0)];

/// Aggregates have to read without the runtime checks, so they are refused.
mod runtime_checks {
    use super::*;

    #[test]
    fn everything_that_uses_such_an_aggregate_is_forbidden() {
        let setup = Setup::new();
        assert_eq!(ash::read(AggSecret::query(), actor()).unwrap().len(), 0);
        for query in [
            setup.org().load("secrets_count"),
            setup.org().load("secret_parts_count"),
            setup.org().load("all_secrets_count"),
            setup.group().load("total_secrets"),
            setup.group().sort("total_secrets"),
            setup.group().filter(expr!(total_secrets > 0)),
        ] {
            assert_forbidden(ash::read(query, actor()));
        }
        assert_forbidden(ash::sum(setup.org(), "secrets_count", actor()));
        assert_forbidden(ash::sum(setup.org(), "secret_parts_count", actor()));
        assert_forbidden(ash::sum(setup.org(), "all_secrets_count", actor()));
        assert_forbidden(ash::sum(setup.group(), "total_secrets", actor()));
    }

    /// Whether the error says that the policies could not be decided before the read.
    fn must_pass_strict_check<T: std::fmt::Debug>(result: Result<T>) -> bool {
        let error = result.unwrap_err();
        error.errors()[0].get("must_pass_strict_check?") == Some(&true.into())
    }

    #[test]
    fn aggregates_of_the_resource_itself() {
        Setup::new();
        let secrets = AggSecret::query;
        assert!(must_pass_strict_check(ash::count(secrets(), actor())));
        assert!(must_pass_strict_check(ash::exists(secrets(), actor())));
        let list = aggregate(secrets(), AggregateKind::List, of_field("id"), actor());
        assert!(must_pass_strict_check(list));

        for name in ["kept", "kept", "filtered"] {
            create(AggMixed::resource(), map! { name: name });
        }
        assert_eq!(ash::read(AggMixed::query(), actor()).unwrap().len(), 0);
        assert!(must_pass_strict_check(ash::count(AggMixed::query(), actor())));
        let admin = opts! { actor: map! { id: 1, admin: true } };
        assert_eq!(ash::count(AggMixed::query(), admin.clone()).unwrap(), 2);
        assert_eq!(ash::count(secrets(), admin).unwrap(), 3);
        assert_eq!(ash::count(secrets(), trusted()).unwrap(), 3);
    }

    #[test]
    fn policies_that_are_filters_after_all() {
        let setup = Setup::new();
        for (name, owner) in
            [("mine", &setup.owner), ("shared", &setup.other), ("theirs", &setup.other)]
        {
            create(AggOwned::resource(), map! { name: name, owner_id: owner.field("id") });
        }
        let opts = || opts! { actor: setup.owner.clone() };
        let query = AggOwned::query;
        assert_eq!(ash::count(query(), opts()).unwrap(), 1);
        assert!(ash::exists(query(), opts()).unwrap());
        let names = aggregate(query(), AggregateKind::List, of_field("name"), opts());
        assert_eq!(names.unwrap(), list!["mine"]);
        let page = |query: Query, opts: Opts, page: PageOpts| {
            let page = ash::read(query, opts.page(page)).unwrap().into_page().unwrap();
            (page.len(), page.count)
        };
        let limit = PageOpts::new().limit(10);
        assert_eq!(page(query(), opts(), limit.clone().count(true)), (1, Some(1)));

        // The records decide when either of two checks is enough.
        let query = || AggOwned::query().for_read("own_or_shared", (), ());
        assert_eq!(ash::read(query(), opts()).unwrap().len(), 2);
        assert!(must_pass_strict_check(ash::count(query(), opts())));
        assert!(must_pass_strict_check(ash::exists(query(), opts())));
        assert_eq!(page(query(), opts(), limit.clone()), (2, None));
        assert_eq!(page(query(), opts(), limit.clone().count(true)), (2, None));
        assert_eq!(page(query(), trusted(), limit), (3, Some(3)));
    }
}

mod aggregates_in_aggregates {
    use super::*;

    #[test]
    fn in_filters() {
        let setup = Setup::new();
        assert_eq!(setup.seen(setup.org(), "docs_with_notes"), ONE_NONE);
        assert_eq!(setup.found(setup.org().filter(expr!(docs_with_notes > 0))), [1, 0]);
        let sum = setup.aggregated(setup.org(), AggregateKind::Sum, of_field("docs_with_notes"));
        assert_eq!(sum, ONE_NONE);
        for filter in [expr!(notes_count > 0), expr!(1 in [notes_count])] {
            let options = filtered(filter);
            let query =
                setup.org().aggregate("n", AggregateKind::Count, &["docs"], options.clone());
            let counts = [&setup.owner, &setup.other].map(|actor| {
                let opts = opts! { actor: actor.clone() };
                aggregated(&ash::read_one(query.clone(), opts).unwrap().unwrap(), "n")
            });
            assert_eq!(counts, ONE_NONE);
            assert_eq!(setup.aggregated(setup.doc(), AggregateKind::Count, options), ONE_NONE);
        }
    }

    #[test]
    fn in_sorts() {
        let setup = Setup::new();
        let expected = ["doc".into(), "a doc without notes".into()];
        assert_eq!(setup.seen(setup.org(), "doc_with_most_notes"), expected);
        assert_eq!(setup.seen(setup.org(), "doc_with_best_notes_score"), expected);
        let query = setup.org().load("doc_with_best_notes_score");
        let org = ash::read_one(query, trusted()).unwrap().unwrap();
        assert_eq!(org["doc_with_best_notes_score"], "doc".into());
        assert_eq!(setup.found(setup.org().filter(expr!(doc_with_most_notes == "doc"))), [1, 0]);
    }

    #[test]
    fn in_join_filters() {
        let setup = Setup::new();
        let counts = setup.seen(setup.group(), "docs_of_orgs_with_notes");
        assert_eq!(counts, [2.into(), 0.into()]);
    }
}

mod aggregates_in_expressions {
    use super::*;

    #[test]
    fn in_lists_and_maps() {
        let setup = Setup::new();
        assert_eq!(setup.found(setup.doc().filter(expr!(1 in [notes_count]))), [1, 0]);
        assert_eq!(setup.seen(setup.doc(), "note_bodies"), ["note".into(), "".into()]);
        let summaries = setup.seen(setup.doc(), "notes_summary");
        assert_eq!(summaries, [1, 0].map(|count| map! { count: count }.into()));
    }

    /// Whether two texts are the same, as a custom expression.
    struct Same;
    impl ash::expr::CustomExpression for Same {
        fn name(&self) -> Atom {
            atom!("aggregates_same")
        }
        fn arguments(&self) -> Vec<Vec<(TypeRef, ash::Keyword)>> {
            vec![vec![("string".into(), kw! {}), ("string".into(), kw! {})]]
        }
        fn expression(&self, _: Atom, arguments: &[Expr]) -> Option<Expr> {
            let [left, right] = arguments else { return None };
            Some(expr!(fragment(|args: &[Value]| args[0] == args[1], ^left, ^right)))
        }
    }

    #[test]
    fn in_custom_expressions() {
        static REGISTER: std::sync::Once = std::sync::Once::new();
        REGISTER.call_once(|| {
            ash::config::update(|config| config.custom_expressions.push(&Same));
        });
        let setup = Setup::new();
        let filter = expr!(aggregates_same(first_note_body, "note"));
        assert_eq!(setup.found(setup.doc().filter(filter)), [1, 0]);
    }

    #[test]
    fn of_unrelated_records() {
        let setup = Setup::new();
        let draft = map! {
            body: "draft", owner_id: setup.owner.field("id"), doc_id: setup.doc.clone(),
        };
        create(AggNote::resource(), draft);
        create(AggMemo::resource(), map! { body: "memo" });
        for filter in [
            expr!(all_memos_count == 1 and all_notes_count == 2),
            expr!(all_notes_count == 2 and all_memos_count == 1),
        ] {
            assert_eq!(setup.found(AggNote::query().filter(filter)), [2, 0]);
        }
    }

    #[test]
    fn in_distinct() {
        let setup = Setup::new();
        assert_eq!(setup.found(setup.docs().distinct("notes_count")), [2, 1]);
        let query = setup.docs().distinct("org_id").distinct_sort(by_notes("notes_count"));
        assert_eq!(setup.titles(query), [list!["doc"], list!["a doc without notes"]]);
    }
}

mod combinations {
    use super::*;

    fn filters() -> [Expr; 3] {
        [expr!(notes_count == 1), expr!(count(notes) == 1), expr!(notes_score == 2)]
    }
    fn first(setup: &Setup, sort: impl Into<SortInput>) -> Query {
        let filter = expr!(org_id == ^setup.org.clone());
        AggDoc::query().combination_of(vec![Combination::base().filter(filter).sort(sort).limit(1)])
    }

    #[test]
    fn filters_and_sorts() {
        let setup = Setup::new();
        for filter in filters() {
            let base = Combination::base().filter(filter);
            assert_eq!(setup.found(setup.doc().combination_of(vec![base])), [1, 0]);
        }
        for field in ["notes_count", "notes_score"] {
            let titles = setup.titles(first(&setup, by_notes(field)));
            assert_eq!(titles, [list!["doc"], list!["a doc without notes"]]);
        }
        for sort in [SortInput::from("-notes_count,title"), ["-notes_score", "title"].into()] {
            let titles = setup.titles(first(&setup, sort));
            assert_eq!(titles, [list!["doc"], list!["a doc without notes"]]);
        }
        let docs = ash::read(first(&setup, by_notes("notes_count")), trusted()).unwrap();
        assert_eq!(docs[0]["title"], "doc".into());
        let (title, id) = (("title", SortOrder::Asc), ("id", SortOrder::Asc));
        for sort in [SortInput::from("title"), ["title"].into(), title.into(), [title, id].into()] {
            let query = setup.doc().combination_of(vec![Combination::base().sort(sort)]);
            let opts = || opts! { actor: setup.owner.clone() };
            assert_eq!(ash::read(query.clone(), opts()).unwrap().len(), 1);
            assert_eq!(ash::count(query, opts()).unwrap(), 1);
        }
    }

    #[test]
    fn calculations() {
        let setup = Setup::new();
        let calculation = ash::expr::calc(expr!(notes_count), Some("integer".into())).unwrap();
        let base = Combination::base().calculate("notes", calculation);
        let query = setup.doc().combination_of(vec![base]);
        let counts = [&setup.owner, &setup.other].map(|actor| {
            let docs = ash::read(query.clone(), opts! { actor: actor.clone() }).unwrap();
            docs[0].calculations.get_name("notes").cloned().unwrap()
        });
        assert_eq!(counts, ONE_NONE);
    }

    fn bulk_opts(actor: &Value) -> Opts {
        opts! {
            actor: actor.clone(), strategy: &[BulkStrategy::Atomic], return_records: true,
            return_errors: true,
        }
    }
    fn updated(query: Query, actor: &Value) -> Vec<Value> {
        let input = map! { title: "a doc that is updated" };
        let result = ash::bulk_update(query, "update", input, bulk_opts(actor));
        assert_eq!(result.status, BulkStatus::Success, "{:?}", result.errors);
        result.records.unwrap().iter().map(id).collect()
    }
    fn destroyed(query: Query, actor: &Value) -> Vec<Value> {
        let result = ash::bulk_destroy(query, "destroy", (), bulk_opts(actor));
        assert_eq!(result.status, BulkStatus::Success, "{:?}", result.errors);
        result.records.unwrap().iter().map(id).collect()
    }

    #[test]
    fn bulk_actions_choose_records_by_what_can_be_read() {
        let setup = Setup::new();
        let sorted = setup.docs().sort(by_notes("notes_count")).limit(1);
        for query in
            [sorted, first(&setup, by_notes("notes_count")), first(&setup, by_notes("notes_score"))]
        {
            let chosen = updated(query, &setup.other);
            assert_eq!(chosen.len(), 1);
            assert_ne!(chosen[0], setup.doc);
        }
        let sorted = setup.docs().sort(by_notes("notes_count")).limit(1);
        assert_eq!(updated(sorted.clone(), &setup.owner), std::slice::from_ref(&setup.doc));
        for filter in filters() {
            let base = Combination::base().filter(filter);
            let query = setup.doc().combination_of(vec![base]);
            assert_eq!(updated(query.clone(), &setup.other), []);
            assert_eq!(destroyed(query.clone(), &setup.other), []);
            assert_eq!(updated(query, &setup.owner), std::slice::from_ref(&setup.doc));
        }
        let setup = Setup::new();
        let sorted = setup.docs().sort(by_notes("notes_count")).limit(1);
        let chosen = destroyed(sorted, &setup.other);
        assert_eq!(chosen.len(), 1);
        assert_ne!(chosen[0], setup.doc);
    }
}

mod fields {
    use super::*;

    #[test]
    fn calculations_that_load_are_loaded_as_the_actor() {
        let setup = Setup::new();
        assert_eq!(setup.seen(setup.doc(), "loaded_notes_count"), ONE_NONE);
        assert_eq!(setup.seen(setup.org(), "loaded_notes_total"), ONE_NONE);
        let query = setup.org().load("loaded_notes_total");
        let org = ash::read_one(query, trusted()).unwrap().unwrap();
        assert_eq!(org["loaded_notes_total"], 1.into());
        let sum = setup.aggregated(setup.doc(), AggregateKind::Sum, of_field("loaded_notes_count"));
        assert_eq!(sum, ONE_NONE);
        assert_eq!(ash::sum(setup.doc(), "loaded_notes_count", trusted()).unwrap(), 1.into());
    }

    #[test]
    fn field_policies_do_not_apply_to_aggregated_fields() {
        let setup = Setup::new();
        assert!(setup.seen(setup.doc(), "hidden_notes_count")[0].is_forbidden_field());
        for kind in [AggregateKind::Sum, AggregateKind::Max] {
            let values = setup.aggregated(setup.doc(), kind, of_field("hidden_notes_count"));
            assert_eq!(values, ONE_NONE);
        }
        assert_eq!(setup.seen(setup.org(), "hidden_notes_total"), ONE_NONE);
    }

    #[test]
    fn in_a_domain_that_always_authorizes() {
        ash::create_input(AggPage::resource(), map! { title: "abc" }, ()).unwrap();
        assert_eq!(ash::sum(AggPage::query(), "title_length", ()).unwrap(), 3.into());
        assert_eq!(ash::max(AggPage::query(), "title_length", ()).unwrap(), 3.into());
    }
}

#[test]
fn read_actions_of_aggregates_and_relationships() {
    let setup = Setup::new();
    assert_eq!(setup.seen(setup.doc(), "notes_count_other_action"), ONE_NONE);
    assert_eq!(setup.seen(setup.doc(), "attachments_count"), ONE_NONE);
}

#[test]
fn queries_of_aggregates_are_authorized_like_the_main_query() {
    let setup = Setup::new();
    let with_query =
        |query: Query| AggregateOpts { query: Some(Box::new(query)), ..Default::default() };
    let named = || with_query(AggOrg::query().filter_input(map! { name: "org" }));
    for query in [
        setup.org().for_read("by_owner", map! { owner: "o" }, ()),
        setup.org().for_read("by_context", (), ()).set_context(map! { owner: "o" }),
    ] {
        assert_eq!(ash::count(query.clone(), actor()).unwrap(), 1);
        let count = aggregate(query, AggregateKind::Count, named(), actor());
        assert_eq!(count.unwrap(), 1.into());
    }
    let forbidden = || map! { code: "c" };
    assert_eq!(ash::count(setup.org().filter_input(forbidden()), actor()).unwrap(), 0);
    let options = with_query(AggOrg::query().filter_input(forbidden()));
    let count = aggregate(setup.org(), AggregateKind::Count, options, actor());
    assert_eq!(count.unwrap(), 0.into());
}
