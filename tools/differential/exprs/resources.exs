# The resources that expressions are about. The same ones are defined in
# crates/ash/tests/differential/exprs/resources.rs.

defmodule Diff.Status do
  use Ash.Type.Enum, values: [:draft, :live, :gone]
end

defmodule Diff.ShortName do
  use Ash.Type.NewType, subtype_of: :string, constraints: [max_length: 6]
end

defmodule Diff.Meta do
  use Ash.Resource, domain: nil, data_layer: :embedded

  attributes do
    attribute :label, :string, public?: true
    attribute :rank, :integer, public?: true
    attribute :hidden, :string
  end
end

defmodule Diff.Double do
  use Ash.Resource.Calculation

  @impl true
  def load(_, _, _), do: [:int]

  @impl true
  def calculate(records, _, _), do: Enum.map(records, &(&1.int && &1.int * 2))
end

defmodule Diff.Thing do
  use Ash.Resource, domain: Diff.Domain, data_layer: Ash.DataLayer.Ets

  ets do
    private? true
  end

  attributes do
    uuid_primary_key :id
    attribute :str, :string, public?: true
    attribute :str2, :string, public?: true
    attribute :name, Diff.ShortName, public?: true
    attribute :ci, :ci_string, public?: true
    attribute :int, :integer, public?: true
    attribute :int2, :integer, public?: true
    attribute :small, :integer, public?: true, constraints: [min: 0, max: 10]
    attribute :flt, :float, public?: true
    attribute :dec, :decimal, public?: true
    attribute :bool, :boolean, public?: true
    attribute :atm, :atom, public?: true
    attribute :status, Diff.Status, public?: true
    attribute :size, :atom, public?: true, constraints: [one_of: [:big, :tiny]]
    attribute :date, :date, public?: true
    attribute :time, :time, public?: true
    attribute :dt, :utc_datetime, public?: true
    attribute :dtu, :utc_datetime_usec, public?: true
    attribute :ndt, :naive_datetime, public?: true
    attribute :dur, :duration, public?: true
    attribute :map, :map, public?: true
    attribute :fields, :map,
      public?: true,
      constraints: [fields: [a: [type: :integer], b: [type: :string]]]
    attribute :meta, Diff.Meta, public?: true
    attribute :tags, {:array, :string}, public?: true
    attribute :nums, {:array, :integer}, public?: true
    attribute :atoms, {:array, :atom}, public?: true
    attribute :uid, :uuid, public?: true
    attribute :bin, :binary, public?: true
    attribute :trm, :term, public?: true
    attribute :uni, :union,
      public?: true,
      constraints: [types: [n: [type: :integer], s: [type: :string]]]
    attribute :must, :string, public?: true, allow_nil?: false
    attribute :hidden, :string
    attribute :secret, :string, public?: true, sensitive?: true
    attribute :unfilterable, :string, public?: true, filterable?: false
    attribute :simple, :string, public?: true, filterable?: :simple_equality
    attribute :unsortable, :string, public?: true, sortable?: false
  end

  relationships do
    belongs_to :parent, Diff.Thing, public?: true
    belongs_to :owner, Diff.Owner, public?: true
    has_many :children, Diff.Thing, destination_attribute: :parent_id, public?: true
    has_one :first_child, Diff.Thing, destination_attribute: :parent_id, public?: true

    has_many :grandchildren, Diff.Thing do
      public? true
      through [:children, :children]
    end

    many_to_many :friends, Diff.Owner do
      public? true
      through Diff.Friendship
      source_attribute_on_join_resource :thing_id
      destination_attribute_on_join_resource :owner_id
    end

    belongs_to :keeper, Diff.Owner
    has_many :locked, Diff.Thing, destination_attribute: :parent_id, public?: true, filterable?: false
  end

  calculations do
    calculate :shout, :string, expr(str <> "!"), public?: true
    calculate :sum, :integer, expr(int + int2), public?: true
    calculate :positive, :boolean, expr(int > 0), public?: true
    calculate :always, :boolean, expr(true), public?: true

    calculate :plus, :integer, expr(int + ^arg(:n)) do
      public? true
      argument :n, :integer, allow_nil?: false
    end

    calculate :glue, :string, expr(str <> ^arg(:by) <> str2) do
      public? true
      argument :by, :string, default: "-", constraints: [trim?: false]
    end

    calculate :nested, :string, expr(shout <> "?"), public?: true
    calculate :double, :integer, Diff.Double, public?: true
    calculate :whisper, :string, expr(string_downcase(str))
    calculate :off, :string, expr(str), public?: true, filterable?: false
  end

  aggregates do
    count :child_count, :children, public?: true
    exists :has_child, :children, public?: true
    first :child_name, :children, :str, public?: true
    sum :child_sum, :children, :int, public?: true
    list :child_names, :children, :str, public?: true
    max :child_max, :children, :int, public?: true

    count :live_children, :children do
      public? true
      filter expr(status == :live)
    end

    count :quiet_count, :children
  end

  actions do
    default_accept :*
    defaults [:read, :destroy, create: :*, update: :*]
  end
end

defmodule Diff.Owner do
  use Ash.Resource, domain: Diff.Domain, data_layer: Ash.DataLayer.Ets

  ets do
    private? true
  end

  attributes do
    uuid_primary_key :id
    attribute :name, :string, public?: true
    attribute :age, :integer, public?: true
    attribute :born, :date, public?: true
    attribute :private, :string
  end

  relationships do
    has_many :things, Diff.Thing, public?: true
  end

  calculations do
    calculate :greeting, :string, expr("hi " <> name), public?: true
  end

  aggregates do
    count :thing_count, :things, public?: true
  end

  identities do
    identity :by_name, [:name], pre_check_with: Diff.Domain
  end

  actions do
    default_accept :*
    defaults [:read, :destroy, create: :*, update: :*]
  end
end

defmodule Diff.Friendship do
  use Ash.Resource, domain: Diff.Domain, data_layer: Ash.DataLayer.Ets

  ets do
    private? true
  end

  relationships do
    belongs_to :thing, Diff.Thing, primary_key?: true, allow_nil?: false, public?: true
    belongs_to :owner, Diff.Owner, primary_key?: true, allow_nil?: false, public?: true
  end

  actions do
    default_accept :*
    defaults [:read, :destroy, create: :*, update: :*]
  end
end

defmodule Diff.Compound do
  use Ash.Resource, domain: Diff.Domain, data_layer: Ash.DataLayer.Ets

  ets do
    private? true
  end

  attributes do
    attribute :a, :integer, primary_key?: true, allow_nil?: false, public?: true
    attribute :b, :string, primary_key?: true, allow_nil?: false, public?: true
    attribute :c, :string, public?: true
  end

  relationships do
    has_many :things, Diff.Thing do
      public? true
      no_attributes? true
    end
  end

  actions do
    default_accept :*
    defaults [:read, :destroy, create: :*, update: :*]
  end
end

defmodule Diff.Domain do
  use Ash.Domain

  resources do
    resource Diff.Thing
    resource Diff.Owner
    resource Diff.Friendship
    resource Diff.Compound
  end
end
