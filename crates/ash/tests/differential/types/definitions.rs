//! The types that both sides define, see `support.exs`.

use ash::prelude::*;
use ash::types::typed_struct::define_struct;
use ash::types::{AsType, registry};
use ash::value::StructValue;
use ash::{Keyword, Record, TypeRef, Value};
use std::sync::Once;

enum_type! {
    pub Color, name: "Color" {
        :red,
        green: "Like grass",
        dark_blue: [label: "Navy", description: "Almost black"],
        :other,
    }
}
enum_type! { pub Size, name: "Size" { "Small", "LARGE", "x-large" } }
new_type! {
    pub Email, name: "Email", subtype_of: :string, constraints: [match: r"@", max_length: 12]
}
new_type! { pub WorkEmail, name: "WorkEmail", subtype_of: Email, constraints: [min_length: 5] }
new_type! {
    pub Percent, name: "Percent", subtype_of: :integer, constraints: [min: 0, max: 100]
}
new_type! {
    pub Point, name: "Point", subtype_of: :map, constraints: [
        fields: [x: [type: :float, allow_nil?: false], y: [type: :float, constraints: [min: 0]]]
    ]
}
new_type! {
    pub Shape, name: "Shape", subtype_of: :union,
    constraints: [types: [point: [type: Point], radius: [type: :integer]]]
}
new_type! {
    pub Pair, name: "Pair", subtype_of: :tuple,
    constraints: [fields: [left: [type: :integer, allow_nil?: false], right: [type: :string]]]
}
new_type! {
    pub Settings, name: "Settings", subtype_of: :keyword, constraints: [
        fields: [
            level: [type: :integer, constraints: [max: 5]],
            name: [type: :string, allow_nil?: false]
        ]
    ]
}
typed_struct! {
    pub Money, name: "Money" {
        field :amount, :decimal, allow_nil?: false
        field :currency, :string, default: "EUR", constraints: [max_length: 3]
        field :day, :date
    }
}
typed_struct! {
    pub Invoice, name: "Invoice" {
        field :total, Money, allow_nil?: false
        field :items, {:array, Money}
        field :color, Color
        field :paid?, :boolean, default: false
    }
}
resource! {
    pub Address, name: "Address", data_layer: :embedded;

    attributes {
        attribute :street, :string, allow_nil?: false, public?: true
        attribute :zip, :string, public?: true, constraints: [match: r"^[0-9]+$"]
        attribute :color, Color, public?: true
        attribute :kind, :atom, public?: true, constraints: [one_of: [:address, :other]]
    }
}
resource! {
    pub Person, name: "Person", data_layer: :embedded;

    attributes {
        attribute :name, :string, allow_nil?: false, public?: true
        attribute :born, :date, public?: true
        attribute :home, Address, public?: true
        attribute :others, {:array, Address}, public?: true, default: []
        attribute :kind, :atom, public?: true, default: :person
    }
}

/// Makes the types known by name.
pub fn define() {
    static ONCE: Once = Once::new();
    ONCE.call_once(|| {
        // Like in the configuration of Ash's own tests.
        ash::config::update(|config| config.match_v4_uuids_in_uuid_v7 = true);
        for type_ in [
            Color::type_ref(),
            Size::type_ref(),
            Email::type_ref(),
            WorkEmail::type_ref(),
            Percent::type_ref(),
            Point::type_ref(),
            Shape::type_ref(),
            Pair::type_ref(),
            Settings::type_ref(),
            Money::type_ref(),
            Invoice::type_ref(),
            Address::type_ref(),
            Person::type_ref(),
        ] {
            registry::register(type_);
        }
        let fields = [("a", Value::Nil), ("b", Value::Nil), ("c", 1.into())];
        define_struct("Plain", fields.into_iter().map(|(k, v)| (Atom::new(k), v)).collect());
    });
}
pub fn type_named(name: &str) -> Option<TypeRef> {
    define();
    registry::get_type(name)
}
/// An instance of a struct, with the given fields and the defaults of the others.
pub fn instance(name: &str, fields: Keyword) -> Value {
    if let Some(resource) = type_named(name).and_then(|t| t.module()?.embedded_resource()) {
        let mut record = Record::new(resource);
        for (name, value) in fields {
            record.fields.insert(name, value);
        }
        return record.into();
    }
    let mut value = StructValue::new(name);
    let defaults: &[(&str, Value)] = match name {
        "Plain" => &[("a", Value::Nil), ("b", Value::Nil), ("c", 1.into())],
        "Money" => &[("amount", Value::Nil), ("currency", Value::from("EUR")), ("day", Value::Nil)],
        "Invoice" => &[
            ("total", Value::Nil),
            ("items", Value::Nil),
            ("color", Value::Nil),
            ("paid?", Value::Bool(false)),
        ],
        name => panic!("no struct {name}"),
    };
    for (name, default) in defaults {
        value.fields.insert(Atom::new(name), default.clone());
    }
    for (name, field) in fields {
        value.fields.insert(name, field);
    }
    value.into()
}
