# Loading through values: embedded resources, records, unions, maps and tuples of them. The original can not read
# records with a keyword list that has something to load.

world Loads: Ets

resource Owner
attributes do
  attribute :id, :integer, primary_key?: true, allow_nil?: false, public?: true
  attribute :name, :string, public?: true
  attribute :boss_id, :integer, public?: true
end
relationships do
  has_many :things, Thing, public?: true
end
calculations do
  calculate :label, :string, expr(name <> "!"), public?: true
  calculate :greeting, :string, expr(^arg(:salute) <> " " <> name) do
    public? true
    argument :salute, :string, default: "Hi"
  end
  calculate :upper, :string, <Upper, field: :name>, public?: true
  calculate :boss, :struct, <Find, kind: :boss>, public?: true, constraints: [instance_of: Owner]
end
aggregates do
  count :thing_count, :things, public?: true
end
actions do
  defaults [:read, create: :*]
end

resource Screw @ embedded
attributes do
  attribute :key, :integer, primary_key?: true, allow_nil?: false, public?: true
  attribute :size, :integer, public?: true
end
calculations do
  calculate :double, :integer, expr(size * 2), public?: true
  calculate :times, :integer, expr(size * ^arg(:by)) do
    public? true
    argument :by, :integer, allow_nil?: false
  end
end

resource Part @ embedded
attributes do
  attribute :key, :integer, primary_key?: true, allow_nil?: false, public?: true
  attribute :name, :string, public?: true
  attribute :count, :integer, public?: true
  attribute :owner_id, :integer, public?: true
  attribute :screw, Screw, public?: true
  attribute :kind, :atom, public?: true
end
relationships do
  belongs_to :owner, Owner, public?: true, attribute_type: :integer, define_attribute?: false, domain: Domain
end
calculations do
  calculate :label, :string, expr(name <> "!"), public?: true
  calculate :more, :integer, expr(count + ^arg(:by)) do
    public? true
    argument :by, :integer, default: 1
  end
  calculate :upper, :string, <Upper, field: :name>, public?: true
  calculate :screw_size, :integer, expr(screw[:size]), public?: true
  calculate :loud, :string, <Upper, field: :label>, public?: true
end

resource Thing
attributes do
  attribute :id, :integer, primary_key?: true, allow_nil?: false, public?: true
  attribute :name, :string, public?: true
  attribute :part, Part, public?: true
  attribute :parts, {:array, Part}, public?: true
  attribute :info, :map, public?: true, constraints: [fields: [part: [type: Part], number: [type: :integer], screws: [type: {:array, Screw}]]]
  attribute :pair, :tuple, public?: true, constraints: [fields: [left: [type: Part], right: [type: Screw]]]
  attribute :choice, :union, public?: true, constraints: [types: [part: [type: Part, tag: :kind, tag_value: :part], screw: [type: Screw], number: [type: :integer], text: [type: :string]]]
  attribute :choices, {:array, :union}, public?: true, constraints: [items: [types: [part: [type: Part, tag: :kind, tag_value: :part], number: [type: :integer], many: [type: {:array, Screw}]]]]
  attribute :wrap, <Wrap>, public?: true
  attribute :wraps, {:array, <Wrap>}, public?: true
  attribute :labelled, Part, public?: true, constraints: [load: [:label]]
end
relationships do
  belongs_to :owner, Owner, public?: true, attribute_type: :integer
end
calculations do
  calculate :part_label, :string, <Path, path: [:part, :label]>, public?: true
  calculate :parts_upper, {:array, :string}, <Path, path: [:parts, :upper]>, public?: true
  calculate :choice_label, :string, <Path, path: [:choice, :part, :label]>, public?: true
  calculate :part_owner, :string, <Path, path: [:part, :owner, :label]>, public?: true
  calculate :wrapped, :string, <Path, path: [:wrap, :size]>, public?: true
  calculate :part_name, :string, expr(part[:name]), public?: true
  calculate :found, :struct, <Find, kind: :one>, public?: true, constraints: [instance_of: Owner]
  calculate :founds, {:array, :struct}, <Find, kind: :many>, public?: true, constraints: [items: [instance_of: Owner]]
  calculate :found_union, :union, <Find, kind: :union>, public?: true, constraints: [types: [owner: [type: :struct, constraints: [instance_of: Owner]], part: [type: Part], number: [type: :integer]]]
  calculate :found_map, :map, <Find, kind: :map>, public?: true, constraints: [fields: [owner: [type: :struct, constraints: [instance_of: Owner]], part: [type: Part]]]
end
actions do
  defaults [:read, create: :*, update: :*]
  read :loaded do
    prepare build(load: [part: [:label], found: {%{}, [:upper]}])
  end
  action :find, :struct do
    constraints [instance_of: Owner]
    argument :id, :integer
    run <FindOne>
  end
end
