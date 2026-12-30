//! Calculations that load calculations of related records, which end up in the same query.

use super::Each;
use ash::CalculationContext;
use ash::prelude::*;
use ash::resource::calculation::Calculation;

domain! {
    pub MergeDomain;
    resources {
        resource MergePause
        resource MergeRule
        resource MergeToy
        resource MergeChild
        resource MergeParent
        resource MergeGrandparent
    }
}
resource! {
    pub MergePause, domain: MergeDomain, data_layer: Ets;
    ets { private? true }
    actions { defaults [:read, create: :*] }
    attributes { uuid_primary_key :id  attribute :month, :integer, public?: true }
    relationships { belongs_to :parent, MergeParent, public?: true }
}
resource! {
    pub MergeRule, domain: MergeDomain, data_layer: Ets;
    ets { private? true }
    actions { defaults [:read, create: :*] }
    attributes { uuid_primary_key :id }
    relationships { belongs_to :parent, MergeParent, public?: true }
}
resource! {
    pub MergeToy, domain: MergeDomain, data_layer: Ets;
    ets { private? true }
    actions { defaults [:read, create: :*] }
    attributes { uuid_primary_key :id }
    relationships { belongs_to :child, MergeChild, public?: true }
}
fn loads_toys(value: &'static str) -> LoadsToys {
    LoadsToys { value }
}
resource! {
    pub MergeChild, domain: MergeDomain, data_layer: Ets;
    ets { private? true }
    actions { defaults [:read, create: :*] }
    attributes { uuid_primary_key :id }
    relationships {
        belongs_to :parent, MergeParent, public?: true
        belongs_to :rule, MergeRule, public?: true
        has_many :toys, MergeToy { public? true  destination_attribute :child_id }
    }
    calculations {
        calculate :calc_foo, :string, (loads_toys("foo"))
        calculate :calc_bar, :string, (loads_toys("bar"))
        calculate :calc_baz, :string, (loads_toys("baz"))
        calculate :one, :integer, (Each { load: LoadStatement::default, run: |_, _| 1.into() })
        calculate :two, :integer, (Each { load: LoadStatement::default, run: |_, _| 2.into() })
        calculate :window, :map, Window { argument :with_pauses?, :boolean, allow_nil?: false }
        calculate :timetable, :map, (WithWindow { with_pauses: false })
        calculate :todos, :map, (WithWindow { with_pauses: true })
        calculate :forwarded_todos, :map, (Each {
            load: || "todos".into(),
            run: |child, _| child.value("todos"),
        })
        calculate :pause_ids, {:array, :uuid}, (Each {
            load: || load![rule: [parent: [pauses]]],
            run: |child, _| ids(&pauses(child)),
        })
        calculate :pause_months_since_jan, {:array, :integer}, (PauseMonthsSince { month: 1 })
        calculate :pause_months_since_jun, {:array, :integer}, (PauseMonthsSince { month: 6 })
    }
}
resource! {
    pub MergeParent, domain: MergeDomain, data_layer: Ets;
    ets { private? true }
    actions { defaults [:read, create: :*] }
    attributes { uuid_primary_key :id  attribute :timezone, :string, public?: true }
    relationships {
        has_many :children, MergeChild { public? true  destination_attribute :parent_id }
        has_many :pauses, MergePause { public? true  destination_attribute :parent_id }
        belongs_to :grandparent, MergeGrandparent, public?: true
    }
    calculations {
        calculate :one, {:array, :integer}, (OfChildren("one"))
        calculate :two, {:array, :integer}, (OfChildren("two"))
        calculate :timetable, {:array, :map}, (OfChildren("timetable"))
        calculate :todos, {:array, :map}, (OfChildren("todos"))
        calculate :children_pause_ids, {:array, {:array, :uuid}}, (OfChildren("pause_ids"))
        calculate :children_pause_months_since_jan, {:array, {:array, :integer}},
            (OfChildren("pause_months_since_jan"))
        calculate :children_pause_months_since_jun, {:array, {:array, :integer}},
            (OfChildren("pause_months_since_jun"))
    }
}
resource! {
    pub MergeGrandparent, domain: MergeDomain, data_layer: Ets;
    ets { private? true }
    actions { defaults [:read, create: :*] }
    attributes { uuid_primary_key :id }
    relationships {
        has_many :parents, MergeParent { public? true  destination_attribute :grandparent_id }
        has_many :grandchild_toys, MergeToy {
            no_attributes? true
            public? true
            filter expr(child.parent.grandparent_id == parent(id))
        }
    }
}

struct LoadsToys {
    value: &'static str,
}
impl Calculation for LoadsToys {
    fn load(&self, _: &Query, _: &CalculationContext) -> LoadStatement {
        load![parent: [grandparent: [grandchild_toys]]]
    }
    fn calculate(&self, records: &[Record], _: &CalculationContext) -> Result<Option<Vec<Value>>> {
        Ok(Some(vec![self.value.into(); records.len()]))
    }
}

/// The time zone of the parent, and its pauses if asked for.
struct Window;
impl Calculation for Window {
    fn load(&self, _: &Query, context: &CalculationContext) -> LoadStatement {
        if context.arg("with_pauses?").is_truthy() {
            load![rule: [parent: [timezone, pauses]]]
        } else {
            load![rule: [parent: [timezone]]]
        }
    }
    fn calculate(
        &self,
        children: &[Record],
        ctx: &CalculationContext,
    ) -> Result<Option<Vec<Value>>> {
        let with_pauses = ctx.arg("with_pauses?").is_truthy();
        let window = |child: &Record| {
            let timezone = child["rule"].field("parent").field("timezone");
            let pauses = with_pauses.then(|| ids(&pauses(child)));
            map! { timezone: timezone, pauses: pauses }.into()
        };
        Ok(Some(children.iter().map(window).collect()))
    }
}
struct WithWindow {
    with_pauses: bool,
}
impl Calculation for WithWindow {
    fn load(&self, _: &Query, _: &CalculationContext) -> LoadStatement {
        ("window", map! { "with_pauses?": self.with_pauses }).into()
    }
    fn calculate(&self, children: &[Record], _: &CalculationContext) -> Result<Option<Vec<Value>>> {
        Ok(Some(children.iter().map(|child| child.value("window")).collect()))
    }
}
struct PauseMonthsSince {
    month: i64,
}
impl Calculation for PauseMonthsSince {
    fn load(&self, _: &Query, _: &CalculationContext) -> LoadStatement {
        let pauses = MergePause::query().filter(expr!(month >= ^self.month)).select(&["month"]);
        load![rule: [parent: [pauses: (pauses)]]]
    }
    fn calculate(&self, children: &[Record], _: &CalculationContext) -> Result<Option<Vec<Value>>> {
        let months = |child: &Record| {
            let pauses = pauses(child);
            let mut months: Vec<Value> =
                pauses.as_list()?.iter().map(|pause| pause.field("month")).collect();
            months.sort();
            Some(months)
        };
        Ok(Some(children.iter().map(|child| months(child).into()).collect()))
    }
}
/// The values of a calculation of the children.
struct OfChildren(&'static str);
impl Calculation for OfChildren {
    fn load(&self, _: &Query, _: &CalculationContext) -> LoadStatement {
        ("children", self.0).into()
    }
    fn calculate(&self, parents: &[Record], _: &CalculationContext) -> Result<Option<Vec<Value>>> {
        let values = |parent: &Record| {
            parent.related_list("children").iter().map(|child| child.value(self.0)).collect()
        };
        Ok(Some(parents.iter().map(values).collect()))
    }
}
fn pauses(child: &Record) -> Value {
    child["rule"].field("parent").field("pauses")
}
fn ids(records: &Value) -> Value {
    records.as_list().unwrap().iter().map(|record| record.field("id")).collect()
}

fn seed(resource: Resource, fields: Map) -> Value {
    ash::seed::seed(resource, fields, ()).unwrap().value("id")
}

#[test]
fn relationships_without_attributes_are_shared() {
    let grandparent_id = seed(MergeGrandparent::resource(), map! {});
    let parent_id = seed(MergeParent::resource(), map! { grandparent_id: grandparent_id });
    let child_id = seed(MergeChild::resource(), map! { parent_id: parent_id });
    seed(MergeToy::resource(), map! { child_id: child_id.clone() });
    let child = ash::get(MergeChild::resource(), child_id, ()).unwrap();

    let together = ash::load(child.clone(), ["calc_foo", "calc_bar", "calc_baz"], ()).unwrap();
    let apart = ash::load(child, ["calc_foo", "calc_bar"], ()).unwrap();
    let apart = ash::load(apart, "calc_baz", ()).unwrap();
    for child in [together, apart] {
        assert_eq!(child["calc_foo"], "foo".into());
        assert_eq!(child["calc_bar"], "bar".into());
        assert_eq!(child["calc_baz"], "baz".into());
    }
}

/// A parent with a child and a pause.
fn setup() -> (Record, Value) {
    let parent_id = seed(MergeParent::resource(), map! { timezone: "Europe/Berlin" });
    let rule_id = seed(MergeRule::resource(), map! { parent_id: parent_id.clone() });
    seed(MergeChild::resource(), map! { parent_id: parent_id.clone(), rule_id: rule_id });
    let pause_id = seed(MergePause::resource(), map! { parent_id: parent_id.clone() });
    (ash::get(MergeParent::resource(), parent_id, ()).unwrap(), pause_id)
}
fn get(parent: &Record, load: impl Into<LoadStatement>, authorize: bool) -> Record {
    let opts = opts! { load: load.into(), authorize: authorize };
    ash::get(MergeParent::resource(), parent.value("id"), opts).unwrap()
}
fn window(pauses: Value) -> Value {
    map! { timezone: "Europe/Berlin", pauses: pauses }.into()
}

#[test]
fn calculations_of_the_same_name() {
    let (parent, _) = setup();
    for authorize in [true, false] {
        let load = ["one", "two"];
        let loaded = ash::load(parent.clone(), load, opts! { authorize: authorize }).unwrap();
        for parent in [loaded, get(&parent, load, authorize)] {
            assert_eq!(parent["one"], list![1]);
            assert_eq!(parent["two"], list![2]);
        }
    }
}

#[test]
fn nested_loads_are_merged_into_loaded_relationships() {
    let (parent, pause_id) = setup();
    let parent = get(&parent, load![children_pause_ids, children: [rule]], false);
    assert_eq!(parent["children_pause_ids"], list![list![pause_id]]);
    let children = parent.related_list("children");
    assert_eq!(children.len(), 1);
    assert!(children[0].related("rule").is_some());
}

#[test]
fn renamed_dependencies_are_not_replaced_by_themselves() {
    let (_, pause_id) = setup();
    let load = load![forwarded_todos, window: { "with_pauses?": false }];
    let child = ash::read_one(MergeChild::query().load(load), ()).unwrap().unwrap();
    assert_eq!(child["window"], window(Value::Nil));
    assert_eq!(child["forwarded_todos"], window(list![pause_id]));
}

#[test]
fn shared_calculations_with_different_arguments() {
    let (parent, pause_id) = setup();
    let parent = get(&parent, ["timetable", "todos"], false);
    assert_eq!(parent["timetable"], list![window(Value::Nil)]);
    assert_eq!(parent["todos"], list![window(list![pause_id])]);
}

#[test]
fn nested_relationships_with_different_queries() {
    let (parent, _) = setup();
    for month in [1, 6] {
        let fields = map! { parent_id: parent.value("id"), month: month };
        seed(MergePause::resource(), fields);
    }
    let months = ["children_pause_months_since_jan", "children_pause_months_since_jun"];
    let with_rule = get(&parent, load![children: [rule]], false);
    for authorize in [true, false] {
        let opts = opts! { reuse_values: true, authorize: authorize };
        let reused = ash::load(with_rule.clone(), months, opts).unwrap();
        for parent in [get(&parent, months, authorize), reused] {
            assert_eq!(parent[months[0]], list![list![1, 6]]);
            assert_eq!(parent[months[1]], list![list![6]]);
        }
    }
}
