//! Hidden attributes that something else needs.

use super::*;
use ash::context::CalculationContext;
use ash::data_layer::ets::Ets;
use ash::load::LoadStatement;
use ash::policy::*;
use ash::resource::BulkStrategy;
use ash::resource::calculation::Calculation;

domain! { pub Domain; resources { resource Person  resource Note } }

struct Shout(&'static str);
impl Calculation for Shout {
    fn load(&self, _: &Query, _: &CalculationContext) -> LoadStatement {
        self.0.into()
    }
    fn calculate(&self, records: &[Record], _: &CalculationContext) -> Result<Option<Vec<Value>>> {
        let shout = |record: &Record| record[self.0].to_string().to_uppercase().into();
        Ok(Some(records.iter().map(shout).collect()))
    }
}

resource! {
    pub Person, domain: Domain, data_layer: Ets;
    ets { private? true  transaction_group :policy_dependencies }
    attributes {
        integer_primary_key :id, writable?: true, public?: true
        attribute :name, :string, public?: true
    }
    actions { defaults [:read, create: :*] }
}
resource! {
    /// Only the reviewer sees who has written a note, and its text.
    pub Note, domain: Domain, data_layer: Ets, authorizers: [PolicyAuthorizer];
    ets { private? true  transaction_group :policy_dependencies }
    attributes {
        integer_primary_key :id, writable?: true, public?: true
        attribute :text, :string, public?: true
        attribute :mood, :string, public?: true
        attribute :reviewer, :string, public?: true
    }
    relationships { belongs_to :author, Person, public?: true, attribute_type: :integer }
    calculations {
        calculate :loud, :string, (Shout("text")) { public? true }
        calculate :loud_mood, :string, (Shout("mood")) { public? true }
    }
    actions { defaults [:read, :destroy, create: :*, update: :*] }
    policies { policy always() { authorize_if always() } }
    field_policies {
        field_policy [:text, :author_id] { authorize_if expr(reviewer == ^actor(:id)) }
        field_policy :mood { authorize_if never() }
        field_policy :* { authorize_if always() }
    }
}

fn notes() {
    seed(Person, map! { id: 1, name: "Ann" });
    for (id, reviewer) in [(1, "me"), (2, "other")] {
        let note = map! { id: id, text: "x", mood: "y", reviewer: reviewer, author_id: 1 };
        seed(Note, note);
    }
}
fn me() -> Opts {
    opts! { actor: map! { id: "me" } }
}
fn name_of_author(note: &Record) -> Value {
    note.value("author").as_record().map_or(Value::Nil, |author| author.value("name"))
}

#[test]
fn what_calculations_load_is_hidden() {
    notes();
    let query = Query::new(Note).select(&["id"]).load(["loud", "loud_mood"]).sort(["id"]);
    let found = ash::read(query, me()).unwrap().into_records();
    assert_eq!(found[0]["text"], "x".into());
    assert!(found[1]["text"].is_forbidden_field());
    for note in &found {
        assert_eq!((&note["loud"], &note["loud_mood"]), (&"X".into(), &"Y".into()));
        assert!(note["mood"].is_forbidden_field());
        assert!(note["reviewer"].is_not_loaded());
    }
    let query = Query::new(Note).select(&["id"]).load(["loud"]);
    let all = ash::read(query, opts! { authorize: false }).unwrap().into_records();
    assert!(all.iter().all(|note| note["text"] == "x".into()));
}

#[test]
fn what_relationships_need_is_hidden() {
    notes();
    let query = Query::new(Note).select(&["id"]).load(["author"]).sort(["id"]);
    let found = ash::read(query, me()).unwrap().into_records();
    assert_eq!(found[0]["author_id"], 1.into());
    assert!(found[1]["author_id"].is_forbidden_field());
    assert!(found.iter().all(|note| name_of_author(note) == "Ann".into()));
}

#[test]
fn relationships_with_a_hidden_source_can_be_loaded_after_every_kind_of_write() {
    notes();
    let load = || LoadStatement::from(["author", "loud"]);
    let check = |note: &Record| {
        assert_eq!(name_of_author(note), "Ann".into());
        assert_eq!(note["loud"], "X".into());
        assert!(note["author_id"].is_forbidden_field());
    };
    let note = || ash::get(Note, 2, opts! { authorize: false }).unwrap();
    for upgrade in [true, false] {
        let opts = me().load(load()).atomic_upgrade(upgrade);
        check(&ash::update_input(&note(), map! { mood: "z" }, opts).unwrap());
    }
    for strategy in [BulkStrategy::Atomic, BulkStrategy::AtomicBatches, BulkStrategy::Stream] {
        let opts =
            || me().load(load()).strategy(&[strategy]).return_records(true).return_errors(true);
        let query = Query::new(Note).filter(expr!(id == 2));
        let result = ash::bulk_update(query.clone(), "update", map! { mood: "z" }, opts());
        assert_eq!(result.errors.unwrap_or_default(), [], "{strategy:?}");
        check(&result.records.unwrap()[0]);
        let result = ash::bulk_destroy(query, "destroy", map! {}, opts());
        assert_eq!(result.errors.unwrap_or_default(), [], "{strategy:?}");
        check(&result.records.unwrap()[0]);
        seed(Note, map! { id: 2, text: "x", mood: "y", reviewer: "other", author_id: 1 });
    }
    let input = map! { id: 3, text: "x", reviewer: "other", author_id: 1 };
    check(&ash::create_input(Note, input, me().load(load())).unwrap());
}

#[test]
fn what_is_hidden_can_be_loaded_again() {
    notes();
    let found = ash::read(Query::new(Note).sort(["id"]), me()).unwrap().into_records();
    assert!(found[1]["author_id"].is_forbidden_field());
    for reuse in [false, true] {
        for notes in [vec![found[1].clone()], found.clone()] {
            let loaded = ash::load(notes, ["author", "loud"], me().reuse_values(reuse)).unwrap();
            for note in &loaded {
                assert_eq!(name_of_author(note), "Ann".into());
                assert_eq!(note["loud"], "X".into());
                assert_eq!(note["author_id"].is_forbidden_field(), note["id"] == 2.into());
            }
        }
    }
}

/// Also when the query is authorized before, and read without authorization.
#[test]
fn an_authorized_query_hides_them() {
    notes();
    let query = Query::new(Note).select(&["id"]).load(["loud"]).sort(["id"]);
    let query = query.for_read("read", map! {}, me());
    let actor: Value = map! { id: "me" }.into();
    let opts = opts! { alter_source: true, run_queries: false };
    let authorized = ash::can::authorize(query.into(), Domain::domain(), actor, opts).unwrap();
    let ash::can::Authorization::Yes(altered) = authorized else { panic!("{authorized:?}") };
    let query = altered.subject.unwrap().into_query().unwrap();
    let found = ash::read(query, opts! { authorize: false }).unwrap().into_records();
    assert_eq!(found[0]["text"], "x".into());
    assert!(found[1]["text"].is_forbidden_field());
}
