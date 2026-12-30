//! The resources of `tools/differential/exprs/resources.exs`.

use ash::load::LoadStatement;
use ash::prelude::*;
use ash::resource::calculation::Calculation;
use ash::{CalculationContext, load};

enum_type! { pub Status, name: "Diff.Status" { :draft, :live, :gone } }
new_type! { pub ShortName, name: "Diff.ShortName", subtype_of: :string, constraints: [max_length: 6] }

resource! {
    pub Meta, name: "Diff.Meta", embedded: true;
    attributes {
        attribute :label, :string, public?: true
        attribute :rank, :integer, public?: true
        attribute :hidden, :string
    }
}

pub struct Double;
impl Calculation for Double {
    fn load(&self, _: &Query, _: &CalculationContext) -> LoadStatement {
        load![int]
    }
    fn calculate(&self, records: &[Record], _: &CalculationContext) -> Result<Option<Vec<Value>>> {
        let double = |record: &Record| record["int"].as_int().map(|int| int * 2).into();
        Ok(Some(records.iter().map(double).collect()))
    }
}

resource! {
    pub Thing, name: "Diff.Thing", domain: Things, data_layer: Ets;
    ets { private? true }
    attributes {
        uuid_primary_key :id
        attribute :str, :string, public?: true
        attribute :str2, :string, public?: true
        attribute :name, ShortName, public?: true
        attribute :ci, :ci_string, public?: true
        attribute :int, :integer, public?: true
        attribute :int2, :integer, public?: true
        attribute :small, :integer, public?: true, constraints: [min: 0, max: 10]
        attribute :flt, :float, public?: true
        attribute :dec, :decimal, public?: true
        attribute :bool, :boolean, public?: true
        attribute :atm, :atom, public?: true
        attribute :status, Status, public?: true
        attribute :size, :atom, public?: true, constraints: [one_of: [:big, :tiny]]
        attribute :date, :date, public?: true
        attribute :time, :time, public?: true
        attribute :dt, :utc_datetime, public?: true
        attribute :dtu, :utc_datetime_usec, public?: true
        attribute :ndt, :naive_datetime, public?: true
        attribute :dur, :duration, public?: true
        attribute :map, :map, public?: true
        attribute :fields, :map, public?: true, constraints: [fields: [a: [type: :integer], b: [type: :string]]]
        attribute :meta, Meta, public?: true
        attribute :tags, {:array, :string}, public?: true
        attribute :nums, {:array, :integer}, public?: true
        attribute :atoms, {:array, :atom}, public?: true
        attribute :uid, :uuid, public?: true
        attribute :bin, :binary, public?: true
        attribute :trm, :term, public?: true
        attribute :uni, :union, public?: true, constraints: [types: [n: [type: :integer], s: [type: :string]]]
        attribute :must, :string, public?: true, allow_nil?: false
        attribute :hidden, :string
        attribute :secret, :string, public?: true, sensitive?: true
        attribute :unfilterable, :string, public?: true, filterable?: false
        attribute :simple, :string, public?: true, filterable?: :simple_equality
        attribute :unsortable, :string, public?: true, sortable?: false
    }
    relationships {
        belongs_to :parent, Thing, public?: true
        belongs_to :owner, Owner, public?: true
        has_many :children, Thing, destination_attribute: :parent_id, public?: true
        has_one :first_child, Thing, destination_attribute: :parent_id, public?: true
        has_many :grandchildren, Thing { public? true  through [:children, :children] }
        many_to_many :friends, Owner {
            public? true
            through Friendship
            source_attribute_on_join_resource :thing_id
            destination_attribute_on_join_resource :owner_id
        }
        belongs_to :keeper, Owner
        has_many :locked, Thing, destination_attribute: :parent_id, public?: true, filterable?: false
    }
    calculations {
        calculate :shout, :string, expr(str <> "!"), public?: true
        calculate :sum, :integer, expr(int + int2), public?: true
        calculate :positive, :boolean, expr(int > 0), public?: true
        calculate :always, :boolean, expr(true), public?: true
        calculate :plus, :integer, expr(int + ^arg(:n)) {
            public? true
            argument :n, :integer, allow_nil?: false
        }
        calculate :glue, :string, expr(str <> ^arg(:by) <> str2) {
            public? true
            argument :by, :string, default: "-", constraints: [trim?: false]
        }
        calculate :nested, :string, expr(shout <> "?"), public?: true
        calculate :double, :integer, Double, public?: true
        calculate :whisper, :string, expr(string_downcase(str))
        calculate :off, :string, expr(str), public?: true, filterable?: false
    }
    aggregates {
        count :child_count, :children, public?: true
        exists :has_child, :children, public?: true
        first :child_name, :children, :str, public?: true
        sum :child_sum, :children, :int, public?: true
        list :child_names, :children, :str, public?: true
        max :child_max, :children, :int, public?: true
        count :live_children, :children { public? true  filter expr(status == :live) }
        count :quiet_count, :children
    }
    actions { default_accept :*  defaults [:read, :destroy, create: :*, update: :*] }
}

resource! {
    pub Owner, name: "Diff.Owner", domain: Things, data_layer: Ets;
    ets { private? true }
    attributes {
        uuid_primary_key :id
        attribute :name, :string, public?: true
        attribute :age, :integer, public?: true
        attribute :born, :date, public?: true
        attribute :private, :string
    }
    relationships { has_many :things, Thing, public?: true }
    calculations { calculate :greeting, :string, expr("hi " <> name), public?: true }
    aggregates { count :thing_count, :things, public?: true }
    identities { identity :by_name, [:name], pre_check_with: Things }
    actions { default_accept :*  defaults [:read, :destroy, create: :*, update: :*] }
}

resource! {
    pub Friendship, name: "Diff.Friendship", domain: Things, data_layer: Ets;
    ets { private? true }
    relationships {
        belongs_to :thing, Thing, primary_key?: true, allow_nil?: false, public?: true
        belongs_to :owner, Owner, primary_key?: true, allow_nil?: false, public?: true
    }
    actions { default_accept :*  defaults [:read, :destroy, create: :*, update: :*] }
}

resource! {
    pub Compound, name: "Diff.Compound", domain: Things, data_layer: Ets;
    ets { private? true }
    attributes {
        attribute :a, :integer, primary_key?: true, allow_nil?: false, public?: true
        attribute :b, :string, primary_key?: true, allow_nil?: false, public?: true
        attribute :c, :string, public?: true
    }
    relationships { has_many :things, Thing { public? true  no_attributes? true } }
    actions { default_accept :*  defaults [:read, :destroy, create: :*, update: :*] }
}

domain! {
    pub Things, name: "Diff.Domain";
    resources { resource Thing  resource Owner  resource Friendship  resource Compound }
}
