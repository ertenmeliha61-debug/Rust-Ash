//! `documentation/topics/resources/preparations.md`

use super::*;
use ash::resource::preparation::Preparation;
use ash::sort::SortOrder;
use std::cell::Cell;

/// The five records with the highest value.
pub struct Top5 {
    attribute: Atom,
}
impl Preparation for Top5 {
    fn init(&self) -> Result<()> {
        if self.attribute.as_str().is_empty() {
            return Err("attribute must have a name!".into());
        }
        Ok(())
    }
    fn prepare(&self, query: Query, _: &Context) -> Query {
        query.sort((self.attribute, SortOrder::Desc)).limit(5)
    }
}
thread_local! {
    static CALLS: Cell<usize> = const { Cell::new(0) };
}
struct Expensive;
impl Preparation for Expensive {
    fn prepare(&self, query: Query, _: &Context) -> Query {
        CALLS.set(CALLS.get() + 1);
        query
    }
}
fn expensive_preparation() -> Expensive {
    Expensive
}

resource! {
    pub Player, domain: Guides, data_layer: Ets;
    ets { private? true }
    attributes {
        uuid_primary_key :id
        attribute :name, :string
        attribute :total_points, :integer
        attribute :active, :boolean, default: true
        attribute :archived, :boolean, default: false
        attribute :inserted_at, :integer
        attribute :updated_at, :integer
    }
    actions {
        defaults [:read]
        read :newest { prepare build(sort: [inserted_at: :desc]) }
        read :best { prepare build(sort: [total_points: :desc], limit: 5) }
        read :top5 { prepare {Top5, attribute: :total_points} }
        read :active {
            argument :include_inactive, :boolean, default: false
            prepare build(filter: [active: true]) {
                where argument_equals(:include_inactive, false)
            }
        }
        read :inline {
            prepare |query, _context| {
                query.filter(expr!(total_points > 6))
            }
        }
        read :search {
            argument :include_archived, :boolean, default: false
            argument :sort_by, :string, default: "name"

            // Only apply archived filter if not including archived items
            prepare build(filter: [archived: false]) {
                where argument_equals(:include_archived, false)
            }
            // Conditional sorting
            prepare build(sort: [updated_at: :desc]) {
                where argument_equals(:sort_by, "updated_at")
            }
        }
        read :complex_search {
            argument :required_field, :string
            // This validation must pass first
            validate present(:required_field)
            // This expensive preparation only runs if query is valid
            prepare expensive_preparation() {
                only_when_valid? true
            }
        }
        action :shout, :string {
            argument :text, :string
            prepare |input, _context| {
                let text = input.get_argument("text").to_string();
                input.set_argument("text", text.to_uppercase())
            }
            run |input, _context| Ok(input.get_argument("text"))
        }
    }
}
resource! {
    pub Ranking, domain: Guides, data_layer: Ets;
    ets { private? true }
    attributes { uuid_primary_key :id  attribute :name, :integer }
    actions {
        defaults [:read]
        read :low { filter expr(name < 5) }
    }
    // For all read actions
    preparations {
        prepare {Top5, attribute: :name}
    }
}

fn run(action: &str, input: Map) -> Vec<Value> {
    read(Query::new(Player).for_read(action, input, ()), "total_points")
}
fn numbers<const N: usize>(numbers: [i64; N]) -> Vec<Value> {
    numbers.map(Value::from).to_vec()
}
fn seed() {
    for points in [3, 1, 4, 2, 7, 5, 6] {
        let input = map! {
            total_points: points, inserted_at: -points, updated_at: points % 4,
            active: points % 2 == 0, archived: points > 3,
        };
        create(Player, input);
    }
}

#[test]
fn builtin_preparations() {
    seed();
    assert_eq!(run("newest", map! {}), numbers([1, 2, 3, 4, 5, 6, 7]));
    assert_eq!(run("best", map! {}), numbers([7, 6, 5, 4, 3]));
    assert_eq!(run("active", map! {}).len(), 3);
    assert_eq!(run("active", map! { include_inactive: true }).len(), 7);
}

#[test]
fn custom_preparations() {
    seed();
    assert_eq!(run("top5", map! {}), numbers([7, 6, 5, 4, 3]));
    assert_eq!(run("inline", map! {}), numbers([7]));
    let input = ActionInput::for_action(Player, "shout", map! { text: "hey" }, ());
    assert_eq!(ash::run_action(input, ()).unwrap(), "HEY".into());
}

#[test]
fn global_preparations() {
    for number in 1..=7 {
        create(Ranking, map! { name: number });
    }
    assert_eq!(read(Ranking, "name"), numbers([7, 6, 5, 4, 3]));
    let query = Query::new(Ranking).for_read("low", (), ());
    assert_eq!(read(query, "name"), numbers([4, 3, 2, 1]));
}

#[test]
fn conditions() {
    seed();
    let mut points = run("search", map! {});
    points.sort();
    assert_eq!(points, numbers([1, 2, 3]));
    assert_eq!(run("search", map! { sort_by: "updated_at" }), numbers([3, 2, 1]));
    assert_eq!(run("search", map! { include_archived: true }).len(), 7);
}

#[test]
fn only_when_valid() {
    let search = |input: Map| {
        CALLS.set(0);
        let query = Query::new(Player).for_read("complex_search", input, ());
        (query.valid, CALLS.get())
    };
    assert_eq!(search(map! {}), (false, 0));
    assert_eq!(search(map! { required_field: "a" }), (true, 1));
}
