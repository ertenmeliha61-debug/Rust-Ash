//! Relationships that are loaded with something that applies to each source record. That the results
//! are the same as in memory is covered by the tests in `parity`.

use crate::support::*;
use ash::page::PageOpts;
use ash::prelude::*;
use ash::resource::manual::{ManualRelationshipContext, RelatedRecords};
use ash_postgres::Postgres;
use std::sync::{Mutex, MutexGuard, OnceLock, PoisonError};

domain! { pub Chat; resources { allow_unregistered? true } }

resource! {
    pub Room, domain: Chat, data_layer: Postgres;
    postgres { table "lateral_rooms"  repo :lateral }
    attributes {
        uuid_primary_key :id
        attribute :name, :string, public?: true
    }
    relationships {
        has_many :messages, Message, public?: true
        has_many :last_messages, Message { public? true  sort [number: :desc]  limit 3 }
        has_one :newest, Message { public? true  from_many? true  sort [number: :desc] }
    }
    aggregates {
        count :message_count, :messages
        count :even_count, :messages { filter expr(rem(number, 2) == 0) }
        max :highest, :messages, :number
        first :last_text, :messages, :text { sort [number: :desc] }
    }
    actions { defaults [:read, create: :*] }
}
resource! {
    pub Message, domain: Chat, data_layer: Postgres;
    postgres { table "lateral_messages"  repo :lateral }
    attributes {
        uuid_primary_key :id
        attribute :number, :integer, public?: true
        attribute :text, :string, public?: true
    }
    relationships { belongs_to :room, Room, public?: true, attribute_public?: true }
    actions {
        defaults [create: :*]
        read :read { primary? true  pagination offset?: true, keyset?: true, countable: true, required?: false }
    }
}

const ROOMS: usize = 40;
const MESSAGES: usize = 60;

/// Rooms with many messages, and an index that finds the last ones of a room.
/// Only one test uses them at a time, so that nobody else runs statements that are recorded.
fn rooms() -> Option<(Watched, MutexGuard<'static, ()>)> {
    static WATCHING: Mutex<()> = Mutex::new(());
    static STARTED: OnceLock<Watched> = OnceLock::new();
    if !start() {
        return None;
    }
    let watched = STARTED.get_or_init(|| {
        let watched = Watched::start("lateral");
        create_table(Room);
        create_table(Message);
        client()
            .batch_execute(&format!(
                "INSERT INTO lateral_rooms SELECT gen_random_uuid(), 'room ' || n
                 FROM generate_series(1, {ROOMS}) AS n;
                 INSERT INTO lateral_messages (id, number, text, room_id)
                 SELECT gen_random_uuid(), n, 'message ' || n, r.id
                 FROM lateral_rooms AS r, generate_series(1, {MESSAGES}) AS n;
                 CREATE INDEX ON lateral_messages (room_id, number);
                 ANALYZE lateral_rooms, lateral_messages;"
            ))
            .unwrap();
        watched
    });
    let guard = WATCHING.lock().unwrap_or_else(PoisonError::into_inner);
    Some((watched.clone(), guard))
}
fn read(query: Query) -> Vec<Record> {
    ash::read(query, ()).unwrap().into_records()
}
/// The statements that a read consists of.
fn watch(watched: &Watched, query: Query) -> (Vec<Record>, Vec<serde_json::Value>) {
    watched.take();
    let records = read(query);
    (records, watched.take())
}
fn numbers(record: &Record, relationship: &str) -> Vec<Value> {
    record.related_list(relationship).iter().map(|related| related.value("number")).collect()
}

#[test]
fn one_statement_reads_the_related_records_of_all_sources() {
    let Some((watched, _guard)) = rooms() else { return };
    let last = MESSAGES;
    for relationship in ["last_messages", "messages", "newest"] {
        for rooms in [2, ROOMS] {
            let related = match relationship {
                "messages" => Query::new(Message).sort("-number").limit(3).offset(1),
                _ => Query::new(Message),
            };
            let query = Query::new(Room).sort("name").limit(rooms).load((relationship, related));
            let (records, statements) = watch(&watched, query);
            assert_eq!(records.len(), rooms);
            let expected: Vec<Value> = match relationship {
                "last_messages" => (0..3).map(|n| (last - n).into()).collect(),
                "messages" => (1..4).map(|n| (last - n).into()).collect(),
                _ => vec![last.into()],
            };
            for record in &records {
                assert_eq!(numbers(record, relationship), expected);
            }
            // One for the rooms, and one for the messages, of which no more are read than needed.
            assert_eq!(statements.len(), 2, "{relationship} of {rooms}: {statements:#?}");
            let read: u64 =
                statements.iter().map(|statement| rows_read(statement, "lateral_messages")).sum();
            let per_room = if relationship == "newest" { 1 } else { 4 };
            assert!(read <= rooms as u64 * per_room, "{relationship} of {rooms}: {read}");
        }
    }
}
#[test]
fn a_page_of_each_source_reads_one_more_record() {
    let Some((watched, _guard)) = rooms() else { return };
    let messages = || Query::new(Message).sort("-number");
    let query = Query::new(Room).sort("name").limit(5);
    let page = PageOpts::new().limit(2).count(true);
    let (records, statements) = watch(&watched, query.load(("messages", messages().page(page))));
    for record in &records {
        let value = record.value("messages");
        let page = value.as_page().unwrap();
        assert_eq!((page.results.len(), page.count, page.more), (2, Some(MESSAGES), true));
    }
    // The count is an aggregate of the rooms.
    assert_eq!(statements.len(), 2, "{statements:#?}");
    // The index does not know the order of messages with the same number, so that it takes another
    // one to find out that there are none.
    let read = rows_read(&statements[1], "lateral_messages");
    assert!(read <= 5 * (2 + 1 + 1), "{read}");
}
/// Only with `limit(1)`, Ash reads all related records of a single source itself, like upstream.
#[test]
fn a_single_source_is_no_exception() {
    let Some((watched, _guard)) = rooms() else { return };
    let messages = Query::new(Message).sort("-number").limit(2);
    let query = Query::new(Room).sort("name").limit(1).load(["newest"]);
    let (records, statements) = watch(&watched, query.load(("messages", messages)));
    assert_eq!(numbers(&records[0], "messages"), [MESSAGES.into(), (MESSAGES - 1).into()]);
    assert_eq!(numbers(&records[0], "newest"), [MESSAGES.into()]);
    assert_eq!(statements.len(), 3, "{statements:#?}");
    let read: u64 = statements.iter().map(|one| rows_read(one, "lateral_messages")).sum();
    assert_eq!(read, 3, "{statements:#?}");
}
#[test]
fn aggregates_are_computed_for_the_page_with_the_same_statement() {
    let Some((watched, _guard)) = rooms() else { return };
    let fields = ["message_count", "even_count", "highest", "last_text"];
    let query = Query::new(Room).sort("name").limit(3).load(fields);
    let (records, statements) = watch(&watched, query);
    for record in &records {
        let found: Vec<Value> = fields.iter().map(|name| record.value(*name)).collect();
        let last = format!("message {MESSAGES}");
        let expected = [MESSAGES.into(), (MESSAGES / 2).into(), MESSAGES.into(), last.into()];
        assert_eq!(found, expected);
    }
    assert_eq!(statements.len(), 1, "{statements:#?}");
    // Three of them share one pass over the messages of a room. The last text needs one message.
    let read = rows_read(&statements[0], "lateral_messages");
    assert!(read <= 3 * (MESSAGES as u64 + 1), "{read}");
}
/// The keys are arrays, so that there can be more of them than parameters.
#[test]
fn there_can_be_any_number_of_source_records() {
    let Some((_, _guard)) = rooms() else { return };
    let stored = read(Query::new(Room).sort("name").limit(2));
    let unknown = (0..70_000).map(|_| Record::new(Room).with("id", ash::uuid::generate()));
    let sources: Vec<Record> = stored.into_iter().chain(unknown).collect();
    let loaded = ash::load(sources, ["last_messages"], ()).unwrap();
    assert_eq!(numbers(&loaded[1], "last_messages").len(), 3);
    assert_eq!(loaded[69_999].related_list("last_messages"), Vec::<Record>::new());
}

// ---------------------------------------------------------------------------------- Special cases

/// The messages with a number that is in the name of the source.
fn by_hand(sources: &[Record], context: &ManualRelationshipContext) -> Result<RelatedRecords> {
    let query = Query::new(context.query.resource).sort("number");
    let all = ash::read(query, opts! { authorize: false })?.into_records();
    let belongs = |source: &Record, record: &Record| {
        source.value("name").to_string().contains(&record.value("number").to_string())
    };
    let related = |source: &Record| -> Vec<Record> {
        all.iter().filter(|record| belongs(source, record)).cloned().collect()
    };
    Ok(sources.iter().map(related).collect::<Vec<_>>().into())
}

resource! {
    pub Crate, domain: Chat, data_layer: Postgres;
    postgres { table "lateral boxes" }
    attributes {
        attribute :shelf, :ci_string, primary_key?: true, allow_nil?: false, public?: true, source: :"the shelf"
        attribute :place, :integer, primary_key?: true, allow_nil?: false, public?: true
        attribute :name, :string, public?: true
        attribute :contents, :string, public?: true
    }
    relationships {
        has_many :things, Thing {
            public? true  source_attribute :name  destination_attribute :box  sort [number: :asc]  limit 2
        }
        has_many :starting, Thing {
            public? true  no_attributes? true  sort [number: :asc]
            filter expr(number == string_position(parent(name), "x"))
        }
        has_many :containing, Thing {
            public? true  no_attributes? true
            filter expr(string_position(box, parent(name)) == 0)
        }
        has_many :strict, Thing {
            public? true  source_attribute :name  destination_attribute :box
            sort [number: :asc]  limit 2  authorize_read_with :error
        }
        has_many :noted, Note {
            public? true  source_attribute :name  destination_attribute :box  sort [number: :asc]  limit 1
        }
        has_many :by_hand, Thing { public? true  manual by_hand }
        belongs_to :around, Crate {
            public? true  source_attribute :name  destination_attribute :contents  attribute_type :string
            define_attribute? false
        }
        has_many :by_distance, Thing {
            public? true  source_attribute :name  destination_attribute :box  limit 1
            sort [{calc(number * (parent(around.place) - 2)), :asc}]
        }
    }
    actions { defaults [:read, create: :*] }
}
resource! {
    pub Thing, domain: Chat, data_layer: Postgres, authorizers: [PolicyAuthorizer];
    postgres { table "lateral_things" }
    attributes {
        uuid_primary_key :id
        attribute :box, :string, public?: true
        attribute :number, :integer, public?: true
        attribute :secret, :boolean, public?: true, default: false
        attribute :time, :duration, public?: true
    }
    actions { defaults [:read, :destroy, create: :*] }
    policies {
        policy action_type([:create, :destroy]) { authorize_if always() }
        policy action_type(:read) { authorize_if expr(not secret or ^actor(:level) > 1) }
    }
}
resource! {
    pub Note, domain: Chat, data_layer: Ets;
    ets { private? true }
    attributes {
        uuid_primary_key :id
        attribute :box, :string, public?: true
        attribute :number, :integer, public?: true
    }
    actions { defaults [:read, create: :*] }
}
resource! {
    pub Nameless, domain: Chat, data_layer: Postgres;
    postgres { table "lateral_nameless" }
    attributes { attribute :box, :string, public?: true }
    relationships {
        has_many :things, Thing {
            public? true  source_attribute :box  destination_attribute :box  sort [number: :asc]  limit 1
        }
    }
    actions { defaults [:read, create: :*] }
}

fn boxes() -> bool {
    static STARTED: std::sync::Once = std::sync::Once::new();
    if !start() {
        return false;
    }
    STARTED.call_once(|| {
        create_table(Crate);
        create_table(Thing);
        create_table(Nameless);
        let trusted = || opts! { authorize: false };
        for (shelf, place, name, contents) in
            [("A", 1, "ax", Value::Nil), ("a", 2, "bxy", Value::Nil), ("B", 1, "none", "ax".into())]
        {
            let input = map! { shelf: shelf, place: place, name: name, contents: contents };
            ash::create_input(Crate, input, trusted()).unwrap();
        }
        ash::create_input(Nameless, map! { box: "ax" }, trusted()).unwrap();
        for (name, number, secret) in [
            ("ax", 1, true),
            ("ax", 2, false),
            ("ax", 3, false),
            ("ax", 4, false),
            ("bxy", 1, false),
        ] {
            let input = map! { box: name, number: number, secret: secret };
            ash::create_input(Thing, input, trusted()).unwrap();
        }
    });
    true
}
fn box_numbers(relationship: &str, opts: Opts) -> Result<Vec<Vec<Value>>> {
    let query = Query::new(Crate).sort(["shelf", "place"]).load(relationship);
    let records = ash::read(query, opts)?.into_records();
    Ok(records.iter().map(|record| numbers(record, relationship)).collect())
}
fn list_of<const N: usize>(lists: [&[i32]; N]) -> Vec<Vec<Value>> {
    lists.iter().map(|list| list.iter().map(|number| (*number).into()).collect()).collect()
}
fn as_level(level: i32) -> Opts {
    opts! { authorize: true, actor: map! { level: level } }
}

#[test]
fn sources_can_have_several_keys_and_limits_only_count_visible_records() {
    if !boxes() {
        return;
    }
    assert_eq!(box_numbers("things", as_level(2)).unwrap(), list_of([&[1, 2], &[1], &[]]));
    // The limit applies to what the actor may see.
    assert_eq!(box_numbers("things", as_level(1)).unwrap(), list_of([&[2, 3], &[1], &[]]));
}
#[test]
fn an_error_for_what_the_actor_may_not_see() {
    if !boxes() {
        return;
    }
    assert_eq!(box_numbers("strict", as_level(2)).unwrap(), list_of([&[1, 2], &[1], &[]]));
    let error = box_numbers("strict", as_level(1)).unwrap_err();
    assert_eq!(error.class(), ErrorClass::Forbidden, "{error}");
}
#[test]
fn values_of_the_source_are_used_where_sql_has_no_translation() {
    if !boxes() {
        return;
    }
    // The position is known before the statement runs, once for each source record.
    let opts = || opts! { authorize: false };
    let numbers = box_numbers("starting", opts()).unwrap();
    assert_eq!(numbers, list_of([&[1, 1], &[1, 1], &[]]));
    // Here, it also depends on the related record.
    assert_error(box_numbers("containing", opts()), "can not translate");
}
#[test]
fn what_can_not_be_joined_is_limited_in_memory() {
    if !boxes() {
        return;
    }
    for number in [2, 1] {
        ash::create_input(Note, map! { box: "ax", number: number }, ()).unwrap();
    }
    let opts = || opts! { authorize: false };
    assert_eq!(box_numbers("noted", opts()).unwrap(), list_of([&[1], &[], &[]]));
    // Source records that can not be told apart.
    let query = Query::new(Nameless).load("things");
    let records = ash::read(query, opts()).unwrap().into_records();
    assert_eq!(numbers(&records[0], "things"), [1.into()]);
}
/// The crate around the first one has the place 1, so that the highest number comes first there.
#[test]
fn the_order_can_depend_on_what_is_related_to_the_source() {
    if !boxes() {
        return;
    }
    let numbers = box_numbers("by_distance", as_level(1)).unwrap();
    assert_eq!(numbers, list_of([&[4], &[1], &[]]));
}
#[test]
fn locks_apply_to_the_related_records() {
    if !boxes() {
        return;
    }
    transact(Thing, || {
        let things = Query::new(Thing).filter(expr!(box == "bxy")).lock("for_update");
        let query = Query::new(Crate).load(("things", things));
        ash::read(query, opts! { authorize: false })?;
        let mut other = client();
        let mut is_free = |name: &str| {
            let query = "SELECT 1 FROM lateral_things WHERE box = $1 FOR UPDATE NOWAIT";
            other.query(query, &[&name]).is_ok()
        };
        assert!(is_free("ax") && !is_free("bxy"));
        Ok(())
    })
    .unwrap();
}

#[test]
fn what_is_not_possible_with_distinct_records() {
    if !boxes() {
        return;
    }
    let opts = || opts! { authorize: false };
    let numbers = || Query::new(Thing).sort(["number", "box"]).distinct("number");
    let found = ash::read(numbers(), opts()).unwrap().into_records();
    assert_eq!(found.len(), 4);
    assert_error(ash::read(numbers().lock("for_update"), opts()), "a lock of records");
    // It would have to lock them.
    let result = ash::bulk_destroy(numbers(), "destroy", (), opts().return_errors(true));
    let error = result.errors.unwrap_or_default().pop().expect("an error");
    assert!(error.to_string().contains("a lock of records"), "{error}");
    assert_eq!(ash::count(Thing, opts()).unwrap(), 5);
    assert_error(ash::read(Query::new(Thing).distinct("time"), opts()), "by a duration");
}
