//! What `docs/data.md` promises about switches.

use ash::describe::FeatureKind;
use ash::prelude::*;
use ash_data::switch::{self, Rule, switch_on};

resource! {
    pub Basket, domain: Shop, data_layer: Ets;
    attributes { uuid_primary_key :id  attribute :gift, :boolean, public?: true }
    actions {
        create :wrap { primary? true  accept [:gift]  validate switch_on(:gifts) }
    }
}
domain! { pub Shop; resources { resource Basket } }

fn actor(id: usize) -> Value {
    map! { id: id }.into()
}

#[test]
fn a_switch_is_on_for_some() {
    switch::keep_in_memory();
    let count =
        |name: &str| (0..500).filter(|id| switch::is_on(name, &actor(*id)).unwrap()).count();
    let wrap =
        |id: usize| ash::create_input(Basket, map! { gift: true }, opts! { actor: actor(id) });
    assert_eq!(count("gifts"), 0);
    let error = wrap(7).unwrap_err();
    assert!(error.to_string().contains("not available yet"), "{error}");

    switch::set("gifts", Rule::percent(20).and_for(["7"])).unwrap();
    let on: Vec<usize> =
        (0..500).filter(|id| switch::is_on("gifts", &actor(*id)).unwrap()).collect();
    assert!((70..130).contains(&on.len()), "{}", on.len());
    assert!(wrap(7).is_ok());
    assert!(!switch::is_on("gifts", &Value::Nil).unwrap());
    // Who has it keeps it.
    switch::set("gifts", Rule::percent(50)).unwrap();
    assert!(
        on.iter().filter(|id| **id != 7).all(|id| switch::is_on("gifts", &actor(*id)).unwrap())
    );
    assert_eq!(switch::get("gifts").unwrap(), Some(Rule::percent(50)));
    switch::set("gifts", Rule::everybody()).unwrap();
    assert!(switch::is_on("gifts", &Value::Nil).unwrap());
    switch::remove("gifts").unwrap();
    assert_eq!(count("gifts"), 0);

    let basket = Basket::resource();
    let wrap = basket.action("wrap").unwrap();
    let validation = wrap.validations().next().unwrap().validation.clone();
    assert_eq!(validation.features(basket, wrap)[0].kind, FeatureKind::Switch);
}

#[cfg(feature = "postgres")]
#[test]
fn the_table_is_the_one_of_the_resource() {
    let statements = ash_postgres::CreateTable::new(switch::Switch).statements().unwrap().join(";");
    let normal =
        |sql: &str| sql.replace([';', '\n'], " ").split_whitespace().collect::<Vec<_>>().join(" ");
    assert_eq!(normal(&statements), normal(switch::TABLE));
}
