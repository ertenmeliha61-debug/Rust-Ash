defmodule Bad.Domain do
  use Ash.Domain, validate_config_inclusion?: false

  resources do
    allow_unregistered? true
  end
end

defmodule Bad.Author do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets

  attributes do
    uuid_primary_key :id
    attribute :name, :string, public?: true
    attribute :age, :integer, public?: true
    attribute :secret, :string
    attribute :code, :ci_string, public?: true
  end

  relationships do
    has_many :posts, Bad.Post, destination_attribute: :author_id
    belongs_to :boss, Bad.Author, public?: true
  end

  calculations do
    calculate :shout, :string, expr(name <> "!"), public?: true
  end

  aggregates do
    count :post_count, :posts, public?: true
  end

  identities do
    identity :unique_name, [:name]
  end

  actions do
    defaults [:read, :destroy, create: :*, update: :*]
  end
end

defmodule Bad.Post do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets

  attributes do
    uuid_primary_key :id
    attribute :title, :string, public?: true
    attribute :score, :integer, public?: true
  end

  relationships do
    belongs_to :author, Bad.Author, public?: true
    has_many :post_tags, Bad.PostTag, destination_attribute: :post_id
  end

  actions do
    defaults [:read, :destroy, create: :*, update: :*]
  end
end

defmodule Bad.Tag do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets

  attributes do
    uuid_primary_key :id
    attribute :name, :string, public?: true
  end

  actions do
    defaults [:read, create: :*]
  end
end

defmodule Bad.PostTag do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets

  attributes do
    uuid_primary_key :id
  end

  relationships do
    belongs_to :post, Bad.Post
    belongs_to :tag, Bad.Tag
  end

  actions do
    defaults [:read, :destroy, create: :*]
  end
end

defmodule Bad.Stay do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets

  attributes do
    uuid_primary_key :id
    attribute :room, :string, public?: true
    attribute :author_id, :uuid, public?: true
  end

  temporal do
    strategy :context
    attribute :valid_at
  end

  actions do
    defaults [:read, create: [:room]]
  end
end

defmodule Bad.Embedded do
  use Ash.Resource, data_layer: :embedded

  attributes do
    attribute :street, :string, public?: true
  end
end

defmodule Bad.Signals do
  use Ash.Signals

  signals do
    signal :created do
      argument :id, :uuid, allow_nil?: false
      argument :title, :string
    end

    signal :needs_more do
      argument :id, :uuid, allow_nil?: false
      argument :reason, :string, allow_nil?: false
      argument :level, :integer, allow_nil?: false, default: 1
    end

    signal :committed do
      phase :after_transaction
      argument :id, :uuid
    end
  end
end

defmodule Bad.Unsafe do
  use Ash.Resource.Change

  def change(changeset, _, _), do: changeset
end

defmodule Bad.UnsafeValidation do
  use Ash.Resource.Validation

  def validate(_, _, _), do: :ok
end

defmodule Bad.Atomic do
  use Ash.Resource.Change

  def change(changeset, _, _), do: changeset
  def atomic(_, _, _), do: :ok
end

defmodule Bad.Prepare do
  use Ash.Resource.Preparation

  def prepare(query, _, _), do: query
end

defmodule Bad.Reader do
  use Ash.Resource.ManualRead

  def read(_, _, _, _), do: {:ok, []}
end

defmodule Bad.Updater do
  use Ash.Resource.ManualUpdate

  def update(changeset, _, _), do: {:ok, changeset.data}
end

defmodule Bad.Calc do
  use Ash.Resource.Calculation

  def calculate(records, _, _), do: records
end

defmodule Bad.Reserved0 do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets
  attributes do
      uuid_primary_key :id
    attribute :__struct__, :string
  end

  actions do
    defaults [:read]
  end
end

defmodule Bad.Reserved1 do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets
  attributes do
      uuid_primary_key :id
    attribute :__meta__, :string
  end

  actions do
    defaults [:read]
  end
end

defmodule Bad.Reserved2 do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets
  attributes do
      uuid_primary_key :id
    attribute :__metadata__, :string
  end

  actions do
    defaults [:read]
  end
end

defmodule Bad.Reserved3 do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets
  attributes do
      uuid_primary_key :id
    attribute :__order__, :string
  end

  actions do
    defaults [:read]
  end
end

defmodule Bad.Reserved4 do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets
  attributes do
      uuid_primary_key :id
    attribute :__lateral_join_source__, :string
  end

  actions do
    defaults [:read]
  end
end

defmodule Bad.Reserved5 do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets
  attributes do
      uuid_primary_key :id
    attribute :calculations, :string
  end

  actions do
    defaults [:read]
  end
end

defmodule Bad.Reserved6 do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets
  attributes do
      uuid_primary_key :id
    attribute :aggregates, :string
  end

  actions do
    defaults [:read]
  end
end

defmodule Bad.Reserved7 do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets
  attributes do
      uuid_primary_key :id
    attribute :relationships, :string
  end

  actions do
    defaults [:read]
  end
end

defmodule Bad.Reserved8 do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets
  attributes do
      uuid_primary_key :id
    attribute :as, :string
  end

  actions do
    defaults [:read]
  end
end

defmodule Bad.ReservedStar do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets
  attributes do
      uuid_primary_key :id
    attribute :*, :string
  end

  actions do
    defaults [:read]
  end
end

defmodule Bad.ReservedRelationship do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets
  attributes do
      uuid_primary_key :id
    end

  relationships do
    belongs_to :aggregates, Bad.Author
  end

  actions do
    defaults [:read]
  end
end

defmodule Bad.ReservedHasMany do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets
  attributes do
      uuid_primary_key :id
    end

  relationships do
    has_many :as, Bad.Post, destination_attribute: :author_id
  end

  actions do
    defaults [:read]
  end
end

defmodule Bad.ReservedCalculation do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets
  attributes do
      uuid_primary_key :id
    end

  calculations do
    calculate :calculations, :string, expr("a")
  end

  actions do
    defaults [:read]
  end
end

defmodule Bad.ReservedAggregate do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets
  attributes do
      uuid_primary_key :id
    end

  relationships do
    has_many :posts, Bad.Post, destination_attribute: :author_id
  end

  aggregates do
    count :relationships, :posts
  end

  actions do
    defaults [:read]
  end
end

defmodule Bad.ReservedTwo do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets
  attributes do
      uuid_primary_key :id
    attribute :as, :string
    attribute :calculations, :string
  end

  actions do
    defaults [:read]
  end
end

defmodule Bad.TwoAttributes do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets
  attributes do
      uuid_primary_key :id
    attribute :a, :string
    attribute :a, :integer
  end

  actions do
    defaults [:read]
  end
end

defmodule Bad.AttributeAndCalculation do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets
  attributes do
      uuid_primary_key :id
    attribute :a, :string
  end

  calculations do
    calculate :a, :string, expr("x")
  end

  actions do
    defaults [:read]
  end
end

defmodule Bad.AttributeAndRelationship do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets
  attributes do
      uuid_primary_key :id
    attribute :author, :string
  end

  relationships do
    belongs_to :author, Bad.Author
  end

  actions do
    defaults [:read]
  end
end

defmodule Bad.ThreeFields do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets
  attributes do
      uuid_primary_key :id
    attribute :a, :string
  end

  calculations do
    calculate :a, :string, expr("x")
  end

  relationships do
    belongs_to :a, Bad.Author
  end

  actions do
    defaults [:read]
  end
end

defmodule Bad.CalculationAndAggregate do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets
  attributes do
      uuid_primary_key :id
    end

  relationships do
    has_many :posts, Bad.Post, destination_attribute: :author_id
  end

  calculations do
    calculate :a, :string, expr("x")
  end

  aggregates do
    count :a, :posts
  end

  actions do
    defaults [:read]
  end
end

defmodule Bad.TwoTimestamps do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets
  attributes do
      uuid_primary_key :id
    timestamps()
    attribute :inserted_at, :string
  end

  actions do
    defaults [:read]
  end
end

defmodule Bad.NilPrimaryKey do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets
  attributes do
    attribute :id, :uuid, primary_key?: true
  end

  actions do
    defaults [:read]
  end
end

defmodule Bad.NilCompositeKey do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets
  attributes do
      uuid_primary_key :id
    attribute :b, :string, primary_key?: true
  end

  actions do
    defaults [:read]
  end
end

defmodule Bad.NoPrimaryKey do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets
  attributes do
    attribute :a, :string
  end

  actions do
    defaults [:read]
  end
end

defmodule Bad.NoFieldsWithRead do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets
  actions do
    defaults [:read]
  end
end

defmodule Bad.OnlyGeneric do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets
  actions do
    action :ping, :string do
      run fn _, _ -> {:ok, "pong"} end
    end
  end
end

defmodule Bad.KeyNotRequired do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets
  resource do
    require_primary_key? false
  end
  attributes do
    attribute :a, :string
  end

  actions do
    defaults [:read]
  end
end

defmodule Bad.NoKeyWithoutActions do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets
  attributes do
    attribute :a, :string
  end
end

defmodule Bad.BelongsToPrimaryKey do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets
  relationships do
    belongs_to :author, Bad.Author, primary_key?: true
  end

  actions do
    defaults [:read]
  end
end

defmodule Bad.BelongsToPrimaryKeyFine do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets
  relationships do
    belongs_to :author, Bad.Author, primary_key?: true, allow_nil?: false
  end

  actions do
    defaults [:read]
  end
end

defmodule Bad.CompositeSimple do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Simple
  attributes do
      uuid_primary_key :id
    attribute :b, :string, primary_key?: true, allow_nil?: false
  end

  actions do
    defaults [:read]
  end
end

defmodule Bad.Default0 do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets
  attributes do
      uuid_primary_key :id
    attribute :a, :integer, default: "abc"
  end

  actions do
    defaults [:read]
  end
end

defmodule Bad.Default1 do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets
  attributes do
      uuid_primary_key :id
    attribute :a, :integer, default: 1.5
  end

  actions do
    defaults [:read]
  end
end

defmodule Bad.Default2 do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets
  attributes do
      uuid_primary_key :id
    attribute :a, :boolean, default: "maybe"
  end

  actions do
    defaults [:read]
  end
end

defmodule Bad.Default3 do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets
  attributes do
      uuid_primary_key :id
    attribute :a, :uuid, default: "nope"
  end

  actions do
    defaults [:read]
  end
end

defmodule Bad.Default4 do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets
  attributes do
      uuid_primary_key :id
    attribute :a, :date, default: "2024-13-01"
  end

  actions do
    defaults [:read]
  end
end

defmodule Bad.Default5 do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets
  attributes do
      uuid_primary_key :id
    attribute :a, :atom, constraints: [one_of: [:a, :b]], default: :c
  end

  actions do
    defaults [:read]
  end
end

defmodule Bad.Default6 do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets
  attributes do
      uuid_primary_key :id
    attribute :a, :string, constraints: [max_length: 2], default: "abc"
  end

  actions do
    defaults [:read]
  end
end

defmodule Bad.Default7 do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets
  attributes do
      uuid_primary_key :id
    attribute :a, {:array, :integer}, default: [1, "x"]
  end

  actions do
    defaults [:read]
  end
end

defmodule Bad.Default8 do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets
  attributes do
      uuid_primary_key :id
    attribute :a, {:array, :integer}, default: 5
  end

  actions do
    defaults [:read]
  end
end

defmodule Bad.Default9 do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets
  attributes do
      uuid_primary_key :id
    attribute :a, :decimal, default: "x"
  end

  actions do
    defaults [:read]
  end
end

defmodule Bad.Default10 do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets
  attributes do
      uuid_primary_key :id
    attribute :a, :map, default: 5
  end

  actions do
    defaults [:read]
  end
end

defmodule Bad.Default11 do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets
  attributes do
      uuid_primary_key :id
    attribute :a, :ci_string, default: 5
  end

  actions do
    defaults [:read]
  end
end

defmodule Bad.Default12 do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets
  attributes do
      uuid_primary_key :id
    attribute :a, :utc_datetime, default: "yesterday"
  end

  actions do
    defaults [:read]
  end
end

defmodule Bad.Default13 do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets
  attributes do
      uuid_primary_key :id
    attribute :a, :float, default: "1.2.3"
  end

  actions do
    defaults [:read]
  end
end

defmodule Bad.Default14 do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets
  attributes do
      uuid_primary_key :id
    attribute :a, :url_encoded_binary, default: "$$"
  end

  actions do
    defaults [:read]
  end
end

defmodule Bad.Default15 do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets
  attributes do
      uuid_primary_key :id
    attribute :a, :duration, default: "P"
  end

  actions do
    defaults [:read]
  end
end

defmodule Bad.Default16 do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets
  attributes do
      uuid_primary_key :id
    attribute :a, :union, constraints: [types: [a: [type: :integer], b: [type: :date]]], default: "x"
  end

  actions do
    defaults [:read]
  end
end

defmodule Bad.UpdateDefault do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets
  attributes do
      uuid_primary_key :id
    attribute :a, :integer, update_default: "abc"
  end

  actions do
    defaults [:read]
  end
end

defmodule Bad.ArgumentDefault do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets
  attributes do
      uuid_primary_key :id
    end

  actions do
    read :read, primary?: true

    create :create do
      argument :a, :integer, default: "abc"
    end
  end
end

defmodule Bad.CalculationArgumentDefault do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets
  attributes do
      uuid_primary_key :id
    end

  calculations do
    calculate :c, :string, expr("a") do
      argument :a, :integer, default: "abc"
    end
  end
  actions do
    defaults [:read]
  end
end

defmodule Bad.MetadataDefault do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets
  attributes do
      uuid_primary_key :id
    end

  actions do
    read :read do
      primary? true
      metadata :a, :integer, default: "abc"
    end
  end
end

defmodule Bad.Constraint0 do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets
  attributes do
      uuid_primary_key :id
    attribute :a, :integer, constraints: [min: "a"]
  end

  actions do
    defaults [:read]
  end
end

defmodule Bad.Constraint1 do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets
  attributes do
      uuid_primary_key :id
    attribute :a, :integer, constraints: [minimum: 1]
  end

  actions do
    defaults [:read]
  end
end

defmodule Bad.Constraint2 do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets
  attributes do
      uuid_primary_key :id
    attribute :a, :string, constraints: [max_length: -1]
  end

  actions do
    defaults [:read]
  end
end

defmodule Bad.Constraint3 do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets
  attributes do
      uuid_primary_key :id
    attribute :a, :string, constraints: [max: 1, trim: true]
  end

  actions do
    defaults [:read]
  end
end

defmodule Bad.Constraint4 do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets
  attributes do
      uuid_primary_key :id
    attribute :a, :string, constraints: [trim?: 1]
  end

  actions do
    defaults [:read]
  end
end

defmodule Bad.Constraint5 do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets
  attributes do
      uuid_primary_key :id
    attribute :a, :atom, constraints: [one_of: 5]
  end

  actions do
    defaults [:read]
  end
end

defmodule Bad.Constraint6 do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets
  attributes do
      uuid_primary_key :id
    attribute :a, :decimal, constraints: [precision: 0]
  end

  actions do
    defaults [:read]
  end
end

defmodule Bad.Constraint7 do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets
  attributes do
      uuid_primary_key :id
    attribute :a, :decimal, constraints: [max: "x"]
  end

  actions do
    defaults [:read]
  end
end

defmodule Bad.Constraint8 do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets
  attributes do
      uuid_primary_key :id
    attribute :a, :float, constraints: [greater_than: "x"]
  end

  actions do
    defaults [:read]
  end
end

defmodule Bad.Constraint9 do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets
  attributes do
      uuid_primary_key :id
    attribute :a, :date, constraints: [foo: 1]
  end

  actions do
    defaults [:read]
  end
end

defmodule Bad.Constraint10 do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets
  attributes do
      uuid_primary_key :id
    attribute :a, :boolean, constraints: [one_of: [true]]
  end

  actions do
    defaults [:read]
  end
end

defmodule Bad.Constraint11 do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets
  attributes do
      uuid_primary_key :id
    attribute :a, :utc_datetime, constraints: [precision: :minute]
  end

  actions do
    defaults [:read]
  end
end

defmodule Bad.Constraint12 do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets
  attributes do
      uuid_primary_key :id
    attribute :a, :union, constraints: [types: [a: [typ: :integer]]]
  end

  actions do
    defaults [:read]
  end
end

defmodule Bad.Constraint13 do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets
  attributes do
      uuid_primary_key :id
    attribute :a, :map, constraints: [fields: [a: [type: :nope]]]
  end

  actions do
    defaults [:read]
  end
end

defmodule Bad.Constraint14 do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets
  attributes do
      uuid_primary_key :id
    attribute :a, :map, constraints: [fields: [a: [allow_nil?: true]]]
  end

  actions do
    defaults [:read]
  end
end

defmodule Bad.Constraint15 do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets
  attributes do
      uuid_primary_key :id
    attribute :a, :struct, constraints: [fields: [a: [type: :string, foo: 1]]]
  end

  actions do
    defaults [:read]
  end
end

defmodule Bad.Constraint16 do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets
  attributes do
      uuid_primary_key :id
    attribute :a, :vector, constraints: [dimensions: 0]
  end

  actions do
    defaults [:read]
  end
end

defmodule Bad.Constraint17 do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets
  attributes do
      uuid_primary_key :id
    attribute :a, :vector, constraints: [dimension: 1]
  end

  actions do
    defaults [:read]
  end
end

defmodule Bad.Constraint18 do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets
  attributes do
      uuid_primary_key :id
    attribute :a, :ci_string, constraints: [casing: :none]
  end

  actions do
    defaults [:read]
  end
end

defmodule Bad.Constraint19 do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets
  attributes do
      uuid_primary_key :id
    attribute :a, :time, constraints: [precision: 3]
  end

  actions do
    defaults [:read]
  end
end

defmodule Bad.Constraint20 do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets
  attributes do
      uuid_primary_key :id
    attribute :a, :uuid, constraints: [min: 1]
  end

  actions do
    defaults [:read]
  end
end

defmodule Bad.Constraint21 do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets
  attributes do
      uuid_primary_key :id
    attribute :a, :tuple, constraints: [fields: 5]
  end

  actions do
    defaults [:read]
  end
end

defmodule Bad.Constraint22 do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets
  attributes do
      uuid_primary_key :id
    attribute :a, :keyword, constraints: [fields: [a: [type: :string, constraints: [max: 1]]]]
  end

  actions do
    defaults [:read]
  end
end

defmodule Bad.Constraint23 do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets
  attributes do
      uuid_primary_key :id
    attribute :a, :module, constraints: [behaviour: 5]
  end

  actions do
    defaults [:read]
  end
end

defmodule Bad.Constraint24 do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets
  attributes do
      uuid_primary_key :id
    attribute :a, :term, constraints: [a: 1]
  end

  actions do
    defaults [:read]
  end
end

defmodule Bad.Constraint25 do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets
  attributes do
      uuid_primary_key :id
    attribute :a, {:array, :integer}, constraints: [items: [minimum: 1]]
  end

  actions do
    defaults [:read]
  end
end

defmodule Bad.Constraint26 do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets
  attributes do
      uuid_primary_key :id
    attribute :a, {:array, :string}, constraints: [items: [max_length: "a"]]
  end

  actions do
    defaults [:read]
  end
end

defmodule Bad.Constraint27 do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets
  attributes do
      uuid_primary_key :id
    attribute :a, :string, constraints: [default: 1]
  end

  actions do
    defaults [:read]
  end
end

defmodule Bad.Constraint28 do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets
  attributes do
      uuid_primary_key :id
    attribute :a, :integer, constraints: [source: :a]
  end

  actions do
    defaults [:read]
  end
end

defmodule Bad.Constraint29 do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets
  attributes do
      uuid_primary_key :id
    attribute :a, :string, constraints: [min_length: 1, primary_key: true]
  end

  actions do
    defaults [:read]
  end
end

defmodule Bad.Constraint30 do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets
  attributes do
      uuid_primary_key :id
    attribute :a, :range, constraints: [inner_type: :string]
  end

  actions do
    defaults [:read]
  end
end

defmodule Bad.Constraint31 do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets
  attributes do
      uuid_primary_key :id
    attribute :a, :range, constraints: [inner: :integer]
  end

  actions do
    defaults [:read]
  end
end

defmodule Bad.ArgumentConstraint do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets
  attributes do
      uuid_primary_key :id
    end

  actions do
    read :read, primary?: true

    action :a, :integer do
      argument :a, :integer, constraints: [minimum: 1]
      run fn _, _ -> {:ok, 1} end
    end
  end
end

defmodule Bad.ReturnsConstraint do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets
  attributes do
      uuid_primary_key :id
    end

  actions do
    read :read, primary?: true

    action :a, :integer do
      constraints [minimum: 1]
      run fn _, _ -> {:ok, 1} end
    end
  end
end

defmodule Bad.CalculationConstraint do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets
  attributes do
      uuid_primary_key :id
    end

  calculations do
    calculate :c, :integer, expr(1), constraints: [minimum: 1]
  end
  actions do
    defaults [:read]
  end
end

defmodule Bad.MetadataConstraint do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets
  attributes do
      uuid_primary_key :id
    end

  actions do
    read :read do
      primary? true
      metadata :a, :integer, constraints: [minimum: 1]
    end
  end
end

defmodule Bad.ReadArgumentConstraint do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets
  attributes do
      uuid_primary_key :id
    end

  actions do
    read :read, primary?: true

    read :other do
      argument :a, :integer, constraints: [min: "x"]
    end
  end
end

defmodule Bad.IdentityKey do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets
  attributes do
      uuid_primary_key :id
    end

  identities do
    identity :unique, [:nope]
  end

  actions do
    defaults [:read]
  end
end

defmodule Bad.IdentityKeys do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets
  attributes do
      uuid_primary_key :id
    end

  identities do
    identity :unique, [:id, :nope, :other]
  end

  actions do
    defaults [:read]
  end
end

defmodule Bad.IdentityOnRelationship do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets
  attributes do
      uuid_primary_key :id
    end

  relationships do
    belongs_to :author, Bad.Author
  end
  identities do
    identity :unique, [:author]
  end

  actions do
    defaults [:read]
  end
end

defmodule Bad.IdentityEager do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets
  attributes do
      uuid_primary_key :id
    attribute :a, :string
  end
  identities do
    identity :unique, [:a], eager_check?: true
  end

  actions do
    defaults [create: :*]
  end
end

defmodule Bad.IdentityPre do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets
  attributes do
      uuid_primary_key :id
    attribute :a, :string
  end
  identities do
    identity :unique, [:a], pre_check_with: Bad.Domain
    identity :other, [:id], pre_check?: true
  end

  actions do
    defaults [create: :*]
  end
end

defmodule Bad.IdentityEagerCalculation do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets
  attributes do
      uuid_primary_key :id
    end

  calculations do
    calculate :a, :string, expr("x")
  end
  identities do
    identity :unique, [:a], eager_check?: true
  end

  actions do
    defaults [:read]
  end
end

defmodule Bad.IdentityEagerCalculations do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets
  attributes do
      uuid_primary_key :id
    end

  calculations do
    calculate :a, :string, expr("x")
  end
  identities do
    identity :unique, [:a], eager_check?: true
    identity :other, [:a, :id], pre_check?: true
  end

  actions do
    defaults [:read]
  end
end

defmodule Bad.IdentityEagerNoDomain do
  use Ash.Resource, domain: nil, data_layer: Ash.DataLayer.Ets
  attributes do
      uuid_primary_key :id
    attribute :a, :string
  end
  identities do
    identity :unique, [:a], eager_check?: true
  end

  actions do
    defaults [:read]
  end
end

defmodule Bad.IdentityPreNoDomain do
  use Ash.Resource, domain: nil, data_layer: Ash.DataLayer.Ets
  attributes do
      uuid_primary_key :id
    attribute :a, :string
  end
  identities do
    identity :unique, [:a], pre_check?: true
  end

  actions do
    defaults [:read]
  end
end

defmodule Bad.TwoIdentities do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets
  attributes do
      uuid_primary_key :id
    attribute :a, :string
  end
  identities do
    identity :unique, [:a]
    identity :unique, [:id]
  end

  actions do
    defaults [:read]
  end
end

defmodule Bad.EncryptedIdentity do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets
  attributes do
      uuid_primary_key :id
    attribute :a, :encrypted, sensitive?: true, constraints: [keys: ["0123456789abcdef0123456789abcdef"]]
  end
  identities do
    identity :unique, [:a]
  end

  actions do
    defaults [:read]
  end
end

defmodule Bad.AcceptUnknown do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets
  attributes do
      uuid_primary_key :id
    end

  actions do
    defaults [:read]
    create :create, accept: [:nope, :other]
  end
end

defmodule Bad.AcceptUnknownUpdate do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets
  attributes do
      uuid_primary_key :id
    attribute :a, :string
  end
  actions do
    defaults [:read]
    update :update, accept: [:a, :nope]
  end
end

defmodule Bad.AcceptUnknownSoft do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets
  attributes do
      uuid_primary_key :id
    end

  actions do
    defaults [:read]
    destroy :destroy, accept: [:nope], soft?: true
  end
end

defmodule Bad.DefaultAcceptUnknown do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets
  attributes do
      uuid_primary_key :id
    end

  actions do
    default_accept [:nope]
    defaults [:read]
    create :create
  end
end

defmodule Bad.AcceptNotWritable do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets
  attributes do
      uuid_primary_key :id
    attribute :a, :string, writable?: false
    attribute :b, :string, writable?: false
  end
  actions do
    defaults [:read]
    create :create, accept: [:a, :b]
    update :update, accept: [:a]
  end
end

defmodule Bad.AcceptId do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets
  attributes do
      uuid_primary_key :id
    end

  actions do
    defaults [:read, create: [:id]]
  end
end

defmodule Bad.RequireNotAccepted do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets
  attributes do
      uuid_primary_key :id
    attribute :a, :string
    attribute :b, :string
  end
  actions do
    defaults [:read]
    create :create, accept: [:a], require_attributes: [:b]
  end
end

defmodule Bad.AllowNilNotAccepted do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets
  attributes do
      uuid_primary_key :id
    attribute :a, :string
    attribute :b, :string, allow_nil?: false
  end
  actions do
    defaults [:read]
    create :create, accept: [:a], allow_nil_input: [:b]
  end
end

defmodule Bad.DefaultsDestroyAccept do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets
  attributes do
      uuid_primary_key :id
    end

  actions do
    defaults [:read, destroy: [:id]]
  end
end

defmodule Bad.TwoPrimaryReads do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets
  attributes do
      uuid_primary_key :id
    end

  actions do
    read :a, primary?: true
    read :b, primary?: true
  end
end

defmodule Bad.TwoPrimaryCreate do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets
  attributes do
      uuid_primary_key :id
    end

  actions do
    defaults [:read]
    create :a, primary?: true
    create :b, primary?: true
  end
end

defmodule Bad.TwoPrimaryUpdate do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets
  attributes do
      uuid_primary_key :id
    end

  actions do
    defaults [:read]
    update :a, primary?: true
    update :b, primary?: true
  end
end

defmodule Bad.TwoPrimaryDestroy do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets
  attributes do
      uuid_primary_key :id
    end

  actions do
    defaults [:read]
    destroy :a, primary?: true
    destroy :b, primary?: true
  end
end

defmodule Bad.TwoPrimaryGeneric do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets
  attributes do
      uuid_primary_key :id
    end

  actions do
    defaults [:read]

    action :a, :string do
      primary? true
      run fn _, _ -> {:ok, 1} end
    end

    action :b, :string do
      primary? true
      run fn _, _ -> {:ok, 1} end
    end
  end
end

defmodule Bad.SameActionName do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets
  attributes do
      uuid_primary_key :id
    end

  actions do
    defaults [:read]
    create :a
    update :a
  end
end

defmodule Bad.SameActionNameDefault do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets
  attributes do
      uuid_primary_key :id
    end

  actions do
    defaults [:read, :destroy]
    read :read
  end
end

defmodule Bad.ThreeActions do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets
  attributes do
      uuid_primary_key :id
    end

  actions do
    defaults [:read]
    create :a
    update :a
    destroy :a
  end
end

defmodule Bad.SamePrimaryName do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets
  attributes do
      uuid_primary_key :id
    end

  actions do
    create :a
    create :a
  end
end

defmodule Bad.SameArgument do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets
  attributes do
      uuid_primary_key :id
    end

  actions do
    defaults [:read]

    create :a do
      argument :x, :string
      argument :x, :integer
    end
  end
end

defmodule Bad.GetByUnknown do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets
  attributes do
      uuid_primary_key :id
    end

  actions do
    defaults [:read]
    read :a, get_by: [:nope]
  end
end

defmodule Bad.GetByNotFilterable do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets
  attributes do
      uuid_primary_key :id
    attribute :a, :string, filterable?: false
  end
  actions do
    defaults [:read]
    read :a, get_by: :a
  end
end

defmodule Bad.GetByCalculationNotFilterable do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets
  attributes do
      uuid_primary_key :id
    end

  calculations do
    calculate :c, :string, expr("x"), filterable?: false
  end
  actions do
    defaults [:read]
    read :a, get_by: [:c]
  end
end

defmodule Bad.GetByAggregateNotFilterable do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets
  attributes do
      uuid_primary_key :id
    end

  relationships do
    has_many :posts, Bad.Post, destination_attribute: :author_id
  end
  aggregates do
    count :c, :posts, filterable?: false
  end
  actions do
    defaults [:read]
    read :a, get_by: [:c]
  end
end

defmodule Bad.PaginationWithoutKind do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets
  attributes do
      uuid_primary_key :id
    end

  actions do
    read :read do
      primary? true
      pagination default_limit: 10
    end
  end
end

defmodule Bad.PaginationNeither do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets
  attributes do
      uuid_primary_key :id
    end

  actions do
    read :read do
      primary? true
      pagination offset?: false, keyset?: false
    end
  end
end

defmodule Bad.FilterArgument do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets
  attributes do
      uuid_primary_key :id
    end

  actions do
    defaults [:read]

    read :a do
      argument :x, :string
      argument :y, :string
      filter expr(id == ^arg(:nope))
    end
  end
end

defmodule Bad.FilterArguments do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets
  attributes do
      uuid_primary_key :id
    end

  actions do
    defaults [:read]

    read :a do
      filter expr(id == ^arg(:nope) or id == ^arg(:other))
    end
  end
end

defmodule Bad.PrimaryReadArguments do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets
  attributes do
      uuid_primary_key :id
    end

  actions do
    read :read do
      primary? true
      argument :a, :string
    end
  end
end

defmodule Bad.PrimaryReadFilter do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets
  attributes do
      uuid_primary_key :id
    end

  actions do
    read :read do
      primary? true
      filter expr(is_nil(id))
    end
  end
end

defmodule Bad.PrimaryReadPrepare do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets
  attributes do
      uuid_primary_key :id
    end

  actions do
    read :read do
      primary? true
      prepare Bad.Prepare
    end
  end
end

defmodule Bad.PrimaryReadAll do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets
  attributes do
      uuid_primary_key :id
    end

  actions do
    read :read do
      primary? true
      argument :a, :string
      filter expr(id == ^arg(:a))
      prepare Bad.Prepare
    end
  end
end

defmodule Bad.PrimaryReadSilent do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets, primary_read_warning?: false
  attributes do
      uuid_primary_key :id
    end

  actions do
    read :read do
      primary? true
      argument :a, :string
      filter expr(id == ^arg(:a))
      prepare Bad.Prepare
    end
  end
end

defmodule Bad.NotAtomicChange do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets
  attributes do
      uuid_primary_key :id
    end

  actions do
    defaults [:read]

    update :a do
      change Bad.Unsafe
    end
  end
end

defmodule Bad.NotAtomicChanges do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets
  attributes do
      uuid_primary_key :id
    end

  actions do
    defaults [:read]

    update :a do
      change Bad.Unsafe
      change Bad.Atomic
      change fn changeset, _ -> changeset end
      change Bad.Unsafe
      validate Bad.UnsafeValidation
    end
  end
end

defmodule Bad.NotAtomicWhere do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets
  attributes do
      uuid_primary_key :id
    end

  actions do
    defaults [:read]

    update :a do
      change Bad.Atomic, where: [Bad.UnsafeValidation]
    end
  end
end

defmodule Bad.NotAtomicDestroy do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets
  attributes do
      uuid_primary_key :id
    end

  actions do
    defaults [:read]

    destroy :a do
      change Bad.Unsafe
    end
  end
end

defmodule Bad.NotAtomicManual do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets
  attributes do
      uuid_primary_key :id
    end

  actions do
    defaults [:read]

    update :a do
      manual Bad.Updater
    end
  end
end

defmodule Bad.NotAtomicGlobal do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets
  attributes do
      uuid_primary_key :id
    end

  changes do
    change Bad.Unsafe
  end

  validations do
    validate Bad.UnsafeValidation
  end

  actions do
    defaults [:read, :destroy, create: [], update: []]
    update :a
  end
end

defmodule Bad.NotAtomicAttribute do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets
  attributes do
      uuid_primary_key :id
    attribute :a, Bad.Embedded, public?: true
    attribute :b, {:array, :string}, public?: true
    attribute :c, {:array, {:array, :string}}, public?: true
    attribute :d, {:array, Bad.Embedded}, public?: true
  end
  actions do
    defaults [:read]
    update :a, accept: :*
  end
end

defmodule Bad.NotAtomicAllowed do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets
  attributes do
      uuid_primary_key :id
    end

  actions do
    defaults [:read]

    update :a do
      require_atomic? false
      change Bad.Unsafe
    end
  end
end

defmodule Bad.NotAtomicManage do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets
  attributes do
      uuid_primary_key :id
    end

  relationships do
    belongs_to :author, Bad.Author
  end
  actions do
    defaults [:read]

    update :a do
      argument :author, :map
      change manage_relationship(:author, type: :append)
    end
  end
end

defmodule Bad.BelongsToDestination do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets
  attributes do
      uuid_primary_key :id
    end

  relationships do
    belongs_to :author, Bad.Author, destination_attribute: :nope
  end

  actions do
    defaults [:read]
  end
end

defmodule Bad.BelongsToSource do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets
  attributes do
      uuid_primary_key :id
    end

  relationships do
    belongs_to :author, Bad.Author, define_attribute?: false
  end

  actions do
    defaults [:read]
  end
end

defmodule Bad.HasManyDestination do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets
  attributes do
      uuid_primary_key :id
    end

  relationships do
    has_many :posts, Bad.Post
  end

  actions do
    defaults [:read]
  end
end

defmodule Bad.HasManySource do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets
  attributes do
      uuid_primary_key :id
    end

  relationships do
    has_many :posts, Bad.Post, destination_attribute: :author_id, source_attribute: :nope
  end

  actions do
    defaults [:read]
  end
end

defmodule Bad.HasOneDestination do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets
  attributes do
      uuid_primary_key :id
    end

  relationships do
    has_one :post, Bad.Post, destination_attribute: :nope
  end

  actions do
    defaults [:read]
  end
end

defmodule Bad.HasManyUnchecked do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets
  attributes do
      uuid_primary_key :id
    end

  relationships do
    has_many :posts, Bad.Post, destination_attribute: :nope, validate_destination_attribute?: false
  end

  actions do
    defaults [:read]
  end
end

defmodule Bad.ManyToManyNoThrough do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets
  attributes do
      uuid_primary_key :id
    end

  relationships do
    many_to_many :tags, Bad.Tag
  end

  actions do
    defaults [:read]
  end
end

defmodule Bad.ManyToManyWrongJoin do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets
  attributes do
      uuid_primary_key :id
    end

  relationships do
    many_to_many :tags, Bad.Tag, join_relationship: :nope
  end

  actions do
    defaults [:read]
  end
end

defmodule Bad.ManyToManySourceOnJoin do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets
  attributes do
      uuid_primary_key :id
    end

  relationships do
    many_to_many :tags, Bad.Tag, through: Bad.PostTag, destination_attribute_on_join_resource: :tag_id
  end

  actions do
    defaults [:read]
  end
end

defmodule Bad.ManyToManyDestinationOnJoin do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets
  attributes do
      uuid_primary_key :id
    end

  relationships do
    many_to_many :tags, Bad.Tag, through: Bad.PostTag, source_attribute_on_join_resource: :post_id, destination_attribute_on_join_resource: :nope
  end

  actions do
    defaults [:read]
  end
end

defmodule Bad.ManyToManySource do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets
  attributes do
      uuid_primary_key :id
    end

  relationships do
    many_to_many :tags, Bad.Tag, through: Bad.PostTag, source_attribute: :nope, source_attribute_on_join_resource: :post_id, destination_attribute_on_join_resource: :tag_id
  end

  actions do
    defaults [:read]
  end
end

defmodule Bad.ManyToManyDestination do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets
  attributes do
      uuid_primary_key :id
    end

  relationships do
    many_to_many :tags, Bad.Tag, through: Bad.PostTag, destination_attribute: :nope, source_attribute_on_join_resource: :post_id, destination_attribute_on_join_resource: :tag_id
  end

  actions do
    defaults [:read]
  end
end

defmodule Bad.IncompatibleTypes do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets
  attributes do
      uuid_primary_key :id
    attribute :author_id, :integer
  end
  relationships do
    belongs_to :author, Bad.Author
  end

  actions do
    defaults [:read]
  end
end

defmodule Bad.IncompatibleTypes2 do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets
  attributes do
      uuid_primary_key :id
    end

  relationships do
    has_many :posts, Bad.Post, destination_attribute: :title
  end

  actions do
    defaults [:read]
  end
end

defmodule Bad.CompatibleTypes do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets
  attributes do
      uuid_primary_key :id
    attribute :author_id, :string
  end
  relationships do
    belongs_to :author, Bad.Author, destination_attribute: :code
  end

  actions do
    defaults [:read]
  end
end

defmodule Bad.ThroughUnknown do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets
  attributes do
      uuid_primary_key :id
    end

  relationships do
    has_many :posts, Bad.Post, destination_attribute: :author_id
    has_many :tags, Bad.Tag, through: [:posts, :nope]
  end

  actions do
    defaults [:read]
  end
end

defmodule Bad.ThroughUnknownFirst do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets
  attributes do
      uuid_primary_key :id
    end

  relationships do
    has_many :tags, Bad.Tag, through: [:nope]
  end

  actions do
    defaults [:read]
  end
end

defmodule Bad.ThroughDestination do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets
  attributes do
      uuid_primary_key :id
    end

  relationships do
    has_many :posts, Bad.Post, destination_attribute: :author_id
    has_many :tags, Bad.Tag, through: [:posts, :author]
  end

  actions do
    defaults [:read]
  end
end

defmodule Bad.ThroughSimple do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Simple
  attributes do
      uuid_primary_key :id
    end

  relationships do
    has_many :posts, Bad.Post, destination_attribute: :author_id
    has_one :boss, Bad.Author, through: [:posts, :author]
  end

  actions do
    defaults [:read]
  end
end

defmodule Bad.EncryptedKey do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets
  attributes do
      uuid_primary_key :id
    attribute :author_id, :encrypted, sensitive?: true, constraints: [keys: ["0123456789abcdef0123456789abcdef"]]
  end
  relationships do
    belongs_to :author, Bad.Author, define_attribute?: false
  end

  actions do
    defaults [:read]
  end
end

defmodule Bad.AggregateField do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets
  attributes do
      uuid_primary_key :id
    end

  relationships do
    has_many :posts, Bad.Post, destination_attribute: :author_id
  end
  aggregates do
    sum :a, :posts, :nope
    first :b, :posts, :author
  end

  actions do
    defaults [:read]
  end
end

defmodule Bad.AggregatePath do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets
  attributes do
      uuid_primary_key :id
    end

  aggregates do
    count :a, :nope
  end

  actions do
    defaults [:read]
  end
end

defmodule Bad.AggregateDeepPath do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets
  attributes do
      uuid_primary_key :id
    end

  relationships do
    has_many :posts, Bad.Post, destination_attribute: :author_id
  end
  aggregates do
    count :a, [:posts, :nope]
  end

  actions do
    defaults [:read]
  end
end

defmodule Bad.AggregateUnrelatedField do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets
  attributes do
      uuid_primary_key :id
    end

  aggregates do
    sum :a, Bad.Post, :nope
  end

  actions do
    defaults [:read]
  end
end

defmodule Bad.AggregateSimple do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Simple
  attributes do
      uuid_primary_key :id
    end

  relationships do
    has_many :posts, Bad.Post, destination_attribute: :author_id
  end
  aggregates do
    count :a, :posts
  end

  actions do
    defaults [:read]
  end
end

defmodule Bad.AggregateUnrelatedSimple do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Simple
  attributes do
      uuid_primary_key :id
    end

  aggregates do
    count :a, Bad.Post
  end

  actions do
    defaults [:read]
  end
end

defmodule Bad.CalculationArgumentAs do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets
  attributes do
      uuid_primary_key :id
    end

  calculations do
    calculate :c, :string, expr("a") do
      argument :as, :integer
    end
  end
  actions do
    defaults [:read]
  end
end

defmodule Bad.CalculationLoad do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets
  attributes do
      uuid_primary_key :id
    end

  calculations do
    calculate :c, :string, expr(id), load: [:id]
  end
  actions do
    defaults [:read]
  end
end

defmodule Bad.CalculationLoadModule do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets
  attributes do
      uuid_primary_key :id
    end

  calculations do
    calculate :c, :string, Bad.Calc, load: [:id]
  end
  actions do
    defaults [:read]
  end
end

defmodule Bad.CalculationAuto do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets
  attributes do
      uuid_primary_key :id
    end

  calculations do
    calculate :c, :auto, Bad.Calc
  end
  actions do
    defaults [:read]
  end
end

defmodule Bad.CalculationAutoCycle do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets
  attributes do
      uuid_primary_key :id
    end

  calculations do
    calculate :c, :auto, expr(d)
    calculate :d, :auto, expr(c)
  end
  actions do
    defaults [:read]
  end
end

defmodule Bad.CalculationAutoSelf do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets
  attributes do
      uuid_primary_key :id
    end

  calculations do
    calculate :c, :auto, expr(c)
  end
  actions do
    defaults [:read]
  end
end

defmodule Bad.CalculationAutoUnknown do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets
  attributes do
      uuid_primary_key :id
    end

  calculations do
    calculate :c, :auto, expr(nope)
  end
  actions do
    defaults [:read]
  end
end

defmodule Bad.TenantNoAttribute do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets
  attributes do
      uuid_primary_key :id
    end

  multitenancy do
    strategy :attribute
  end

  actions do
    defaults [:read]
  end
end

defmodule Bad.TenantUnknown do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets
  attributes do
      uuid_primary_key :id
    end

  multitenancy do
    strategy :attribute
    attribute :org
  end

  actions do
    defaults [:read]
  end
end

defmodule Bad.TenantContextSimple do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Simple
  attributes do
      uuid_primary_key :id
    end

  multitenancy do
    strategy :context
  end

  actions do
    defaults [:read]
  end
end

defmodule Bad.TenantContext do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets
  attributes do
      uuid_primary_key :id
    end

  multitenancy do
    strategy :context
  end

  actions do
    defaults [:read]
  end
end

defmodule Bad.TemporalSimple do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Simple
  attributes do
      uuid_primary_key :id
    end

  temporal do
    strategy :context
    attribute :valid_at
  end

  actions do
    defaults [:read]
  end
end

defmodule Bad.TemporalType do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets
  attributes do
      uuid_primary_key :id
    attribute :valid_at, :string
  end
  temporal do
    strategy :context
    attribute :valid_at
  end

  actions do
    defaults [:read]
  end
end

defmodule Bad.TemporalInner do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets
  attributes do
      uuid_primary_key :id
    attribute :valid_at, :range, constraints: [inner_type: :integer]
  end
  temporal do
    strategy :context
    attribute :valid_at
  end

  actions do
    defaults [:read]
  end
end

defmodule Bad.TemporalBounds do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets
  attributes do
      uuid_primary_key :id
    attribute :valid_at, :range, constraints: [inner_type: :utc_datetime_usec]
  end
  temporal do
    strategy :context
    attribute :valid_at
  end

  actions do
    defaults [:read]
  end
end

defmodule Bad.TemporalBounds2 do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets
  attributes do
      uuid_primary_key :id
    attribute :valid_at, :range, constraints: [inner_type: :utc_datetime_usec, lower: [inclusive?: false], upper: [inclusive?: false]]
  end
  temporal do
    strategy :context
    attribute :valid_at
  end

  actions do
    defaults [:read]
  end
end

defmodule Bad.TemporalBounds3 do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets
  attributes do
      uuid_primary_key :id
    attribute :valid_at, :range, constraints: [inner_type: :utc_datetime_usec, lower: [inclusive?: true]]
  end
  temporal do
    strategy :context
    attribute :valid_at
  end

  actions do
    defaults [:read]
  end
end

defmodule Bad.TemporalNil do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets
  attributes do
      uuid_primary_key :id
    attribute :valid_at, :range, constraints: [inner_type: :utc_datetime_usec, lower: [inclusive?: true], upper: [inclusive?: false]]
  end
  temporal do
    strategy :context
    attribute :valid_at
  end

  actions do
    defaults [:read]
  end
end

defmodule Bad.TemporalLimit do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets
  attributes do
      uuid_primary_key :id
    attribute :valid_at, :range, constraints: [inner_type: :utc_datetime_usec, lower: [inclusive?: true, limit: 5], upper: [inclusive?: false]], allow_nil?: false
  end
  temporal do
    strategy :context
    attribute :valid_at
  end

  actions do
    defaults [:read]
  end
end

defmodule Bad.TemporalResolution do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets
  attributes do
      uuid_primary_key :id
    attribute :valid_at, :range, constraints: [inner_type: :utc_datetime_usec, lower: [inclusive?: true], upper: [inclusive?: false], resolution: :second], allow_nil?: false
  end
  temporal do
    strategy :context
    attribute :valid_at
  end

  actions do
    defaults [:read]
  end
end

defmodule Bad.TemporalFine do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets
  attributes do
      uuid_primary_key :id
    attribute :valid_at, :range, constraints: [inner_type: :utc_datetime_usec, lower: [inclusive?: true], upper: [inclusive?: false]], allow_nil?: false
  end
  temporal do
    strategy :context
    attribute :valid_at
  end

  actions do
    defaults [:read]
  end
end

defmodule Bad.TemporalAccepted do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets
  attributes do
      uuid_primary_key :id
    attribute :valid_at, :range, constraints: [inner_type: :utc_datetime_usec, lower: [inclusive?: true], upper: [inclusive?: false]], allow_nil?: false, public?: true
  end
  temporal do
    strategy :context
    attribute :valid_at
  end
  actions do
    defaults [:read, create: :*]
    update :update, accept: [:valid_at]
  end
end

defmodule Bad.TemporalKeysMissing do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets
  attributes do
      uuid_primary_key :id
    end

  relationships do
    has_many :stays, Bad.Stay, destination_attribute: :author_id
  end

  actions do
    defaults [:read]
  end
end

defmodule Bad.TemporalKeysWrong do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets
  attributes do
      uuid_primary_key :id
    end

  relationships do
    has_many :stays, Bad.Stay, destination_attribute: :author_id, temporal_keys: {:valid_at, :valid_at}
  end

  actions do
    defaults [:read]
  end
end

defmodule Bad.TemporalKeysFine do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets
  attributes do
      uuid_primary_key :id
    end

  relationships do
    has_many :stays, Bad.Stay, destination_attribute: :author_id, temporal_keys: {nil, :valid_at}
  end

  actions do
    defaults [:read]
  end
end

defmodule Bad.TemporalKeysSource do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets
  attributes do
      uuid_primary_key :id
    end

  temporal do
    strategy :context
    attribute :during
  end
  relationships do
    belongs_to :author, Bad.Author
  end

  actions do
    defaults [:read]
  end
end

defmodule Bad.TemporalKeysNeedless do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets
  attributes do
      uuid_primary_key :id
    end

  relationships do
    belongs_to :author, Bad.Author, temporal_keys: {:a, :b}
  end

  actions do
    defaults [:read]
  end
end

defmodule Bad.TargetAttribute do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets
  attributes do
      uuid_primary_key :id
    end

  resource do
    atomic_validation_default_target_attribute :nope
  end

  actions do
    defaults [:read]
  end
end

defmodule Bad.ManageNoArgument do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets
  attributes do
      uuid_primary_key :id
    end

  relationships do
    belongs_to :author, Bad.Author
    has_many :posts, Bad.Post, destination_attribute: :author_id
    has_many :through_authors, Bad.Author, through: [:posts, :author]
    many_to_many :tags, Bad.Tag, through: Bad.PostTag, source_attribute_on_join_resource: :post_id, destination_attribute_on_join_resource: :tag_id
  end
  actions do
    defaults [:read]

    create :a do
      argument :author, :map
      argument :posts, {:array, :map}

      change manage_relationship(:nope, :author, type: :append)
    end
  end
end

defmodule Bad.ManageNoArgument2 do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets
  attributes do
      uuid_primary_key :id
    end

  relationships do
    belongs_to :author, Bad.Author
    has_many :posts, Bad.Post, destination_attribute: :author_id
    has_many :through_authors, Bad.Author, through: [:posts, :author]
    many_to_many :tags, Bad.Tag, through: Bad.PostTag, source_attribute_on_join_resource: :post_id, destination_attribute_on_join_resource: :tag_id
  end
  actions do
    defaults [:read]

    create :a do
      argument :author, :map
      argument :posts, {:array, :map}

      change manage_relationship(:tags, type: :append)
    end
  end
end

defmodule Bad.ManageNoRelationship do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets
  attributes do
      uuid_primary_key :id
    end

  relationships do
    belongs_to :author, Bad.Author
    has_many :posts, Bad.Post, destination_attribute: :author_id
    has_many :through_authors, Bad.Author, through: [:posts, :author]
    many_to_many :tags, Bad.Tag, through: Bad.PostTag, source_attribute_on_join_resource: :post_id, destination_attribute_on_join_resource: :tag_id
  end
  actions do
    defaults [:read]

    create :a do
      argument :author, :map
      argument :posts, {:array, :map}

      change manage_relationship(:author, :nope, type: :append)
    end
  end
end

defmodule Bad.ManageThrough do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets
  attributes do
      uuid_primary_key :id
    end

  relationships do
    belongs_to :author, Bad.Author
    has_many :posts, Bad.Post, destination_attribute: :author_id
    has_many :through_authors, Bad.Author, through: [:posts, :author]
    many_to_many :tags, Bad.Tag, through: Bad.PostTag, source_attribute_on_join_resource: :post_id, destination_attribute_on_join_resource: :tag_id
  end
  actions do
    defaults [:read]

    create :a do
      argument :author, :map
      argument :posts, {:array, :map}

      change manage_relationship(:posts, :through_authors, type: :append)
    end
  end
end

defmodule Bad.ManageAction do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets
  attributes do
      uuid_primary_key :id
    end

  relationships do
    belongs_to :author, Bad.Author
    has_many :posts, Bad.Post, destination_attribute: :author_id
    has_many :through_authors, Bad.Author, through: [:posts, :author]
    many_to_many :tags, Bad.Tag, through: Bad.PostTag, source_attribute_on_join_resource: :post_id, destination_attribute_on_join_resource: :tag_id
  end
  actions do
    defaults [:read]

    create :a do
      argument :author, :map
      argument :posts, {:array, :map}

      change manage_relationship(:posts, on_match: {:update, :nope})
    end
  end
end

defmodule Bad.ManageAction2 do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets
  attributes do
      uuid_primary_key :id
    end

  relationships do
    belongs_to :author, Bad.Author
    has_many :posts, Bad.Post, destination_attribute: :author_id
    has_many :through_authors, Bad.Author, through: [:posts, :author]
    many_to_many :tags, Bad.Tag, through: Bad.PostTag, source_attribute_on_join_resource: :post_id, destination_attribute_on_join_resource: :tag_id
  end
  actions do
    defaults [:read]

    create :a do
      argument :author, :map
      argument :posts, {:array, :map}

      change manage_relationship(:posts, on_no_match: {:create, :nope})
    end
  end
end

defmodule Bad.ManageAction3 do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets
  attributes do
      uuid_primary_key :id
    end

  relationships do
    belongs_to :author, Bad.Author
    has_many :posts, Bad.Post, destination_attribute: :author_id
    has_many :through_authors, Bad.Author, through: [:posts, :author]
    many_to_many :tags, Bad.Tag, through: Bad.PostTag, source_attribute_on_join_resource: :post_id, destination_attribute_on_join_resource: :tag_id
  end
  actions do
    defaults [:read]

    create :a do
      argument :author, :map
      argument :posts, {:array, :map}

      change manage_relationship(:posts, on_missing: {:destroy, :nope})
    end
  end
end

defmodule Bad.ManageAction4 do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets
  attributes do
      uuid_primary_key :id
    end

  relationships do
    belongs_to :author, Bad.Author
    has_many :posts, Bad.Post, destination_attribute: :author_id
    has_many :through_authors, Bad.Author, through: [:posts, :author]
    many_to_many :tags, Bad.Tag, through: Bad.PostTag, source_attribute_on_join_resource: :post_id, destination_attribute_on_join_resource: :tag_id
  end
  actions do
    defaults [:read]

    create :a do
      argument :author, :map
      argument :posts, {:array, :map}

      change manage_relationship(:posts, :tags, on_lookup: {:relate, :nope})
    end
  end
end

defmodule Bad.ManageIdentity do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets
  attributes do
      uuid_primary_key :id
    end

  relationships do
    belongs_to :author, Bad.Author
    has_many :posts, Bad.Post, destination_attribute: :author_id
    has_many :through_authors, Bad.Author, through: [:posts, :author]
    many_to_many :tags, Bad.Tag, through: Bad.PostTag, source_attribute_on_join_resource: :post_id, destination_attribute_on_join_resource: :tag_id
  end
  actions do
    defaults [:read]

    create :a do
      argument :author, :map
      argument :posts, {:array, :map}

      change manage_relationship(:author, use_identities: [:nope], type: :append)
    end
  end
end

defmodule Bad.InterfaceNoAction do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets
  attributes do
      uuid_primary_key :id
    attribute :title, :string, public?: true, allow_nil?: false
    attribute :hidden, :string
  end
  calculations do
    calculate :c, :string, expr("x") do
      argument :arg, :string
    end
  end

  actions do
    defaults [:read, create: [:title]]

    read :search do
      argument :text, :string, allow_nil?: false
    end

    update :rename do
      accept [:title]
      argument :reason, :string
    end

    action :ping, :string do
      argument :name, :string
      run fn _, _ -> {:ok, ""} end
    end
  end

  code_interface do
    define :nope
  end
end

defmodule Bad.InterfaceNoAction2 do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets
  attributes do
      uuid_primary_key :id
    attribute :title, :string, public?: true, allow_nil?: false
    attribute :hidden, :string
  end
  calculations do
    calculate :c, :string, expr("x") do
      argument :arg, :string
    end
  end

  actions do
    defaults [:read, create: [:title]]

    read :search do
      argument :text, :string, allow_nil?: false
    end

    update :rename do
      accept [:title]
      argument :reason, :string
    end

    action :ping, :string do
      argument :name, :string
      run fn _, _ -> {:ok, ""} end
    end
  end

  code_interface do
    define :find, action: :nope, args: [:a]
  end
end

defmodule Bad.InterfaceNotAccepted do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets
  attributes do
      uuid_primary_key :id
    attribute :title, :string, public?: true, allow_nil?: false
    attribute :hidden, :string
  end
  calculations do
    calculate :c, :string, expr("x") do
      argument :arg, :string
    end
  end

  actions do
    defaults [:read, create: [:title]]

    read :search do
      argument :text, :string, allow_nil?: false
    end

    update :rename do
      accept [:title]
      argument :reason, :string
    end

    action :ping, :string do
      argument :name, :string
      run fn _, _ -> {:ok, ""} end
    end
  end

  code_interface do
    define :create, args: [:hidden]
  end
end

defmodule Bad.InterfaceNotInput do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets
  attributes do
      uuid_primary_key :id
    attribute :title, :string, public?: true, allow_nil?: false
    attribute :hidden, :string
  end
  calculations do
    calculate :c, :string, expr("x") do
      argument :arg, :string
    end
  end

  actions do
    defaults [:read, create: [:title]]

    read :search do
      argument :text, :string, allow_nil?: false
    end

    update :rename do
      accept [:title]
      argument :reason, :string
    end

    action :ping, :string do
      argument :name, :string
      run fn _, _ -> {:ok, ""} end
    end
  end

  code_interface do
    define :create, args: [:nope, :other]
  end
end

defmodule Bad.InterfaceBoth do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets
  attributes do
      uuid_primary_key :id
    attribute :title, :string, public?: true, allow_nil?: false
    attribute :hidden, :string
  end
  calculations do
    calculate :c, :string, expr("x") do
      argument :arg, :string
    end
  end

  actions do
    defaults [:read, create: [:title]]

    read :search do
      argument :text, :string, allow_nil?: false
    end

    update :rename do
      accept [:title]
      argument :reason, :string
    end

    action :ping, :string do
      argument :name, :string
      run fn _, _ -> {:ok, ""} end
    end
  end

  code_interface do
    define :make, action: :create, args: [:title, :hidden, :nope]
  end
end

defmodule Bad.InterfaceReadArgs do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets
  attributes do
      uuid_primary_key :id
    attribute :title, :string, public?: true, allow_nil?: false
    attribute :hidden, :string
  end
  calculations do
    calculate :c, :string, expr("x") do
      argument :arg, :string
    end
  end

  actions do
    defaults [:read, create: [:title]]

    read :search do
      argument :text, :string, allow_nil?: false
    end

    update :rename do
      accept [:title]
      argument :reason, :string
    end

    action :ping, :string do
      argument :name, :string
      run fn _, _ -> {:ok, ""} end
    end
  end

  code_interface do
    define :search, args: [:text, :nope]
  end
end

defmodule Bad.InterfaceReadAttribute do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets
  attributes do
      uuid_primary_key :id
    attribute :title, :string, public?: true, allow_nil?: false
    attribute :hidden, :string
  end
  calculations do
    calculate :c, :string, expr("x") do
      argument :arg, :string
    end
  end

  actions do
    defaults [:read, create: [:title]]

    read :search do
      argument :text, :string, allow_nil?: false
    end

    update :rename do
      accept [:title]
      argument :reason, :string
    end

    action :ping, :string do
      argument :name, :string
      run fn _, _ -> {:ok, ""} end
    end
  end

  code_interface do
    define :search, args: [:title]
  end
end

defmodule Bad.InterfaceGeneric do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets
  attributes do
      uuid_primary_key :id
    attribute :title, :string, public?: true, allow_nil?: false
    attribute :hidden, :string
  end
  calculations do
    calculate :c, :string, expr("x") do
      argument :arg, :string
    end
  end

  actions do
    defaults [:read, create: [:title]]

    read :search do
      argument :text, :string, allow_nil?: false
    end

    update :rename do
      accept [:title]
      argument :reason, :string
    end

    action :ping, :string do
      argument :name, :string
      run fn _, _ -> {:ok, ""} end
    end
  end

  code_interface do
    define :ping, args: [:title]
  end
end

defmodule Bad.InterfaceGenericNope do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets
  attributes do
      uuid_primary_key :id
    attribute :title, :string, public?: true, allow_nil?: false
    attribute :hidden, :string
  end
  calculations do
    calculate :c, :string, expr("x") do
      argument :arg, :string
    end
  end

  actions do
    defaults [:read, create: [:title]]

    read :search do
      argument :text, :string, allow_nil?: false
    end

    update :rename do
      accept [:title]
      argument :reason, :string
    end

    action :ping, :string do
      argument :name, :string
      run fn _, _ -> {:ok, ""} end
    end
  end

  code_interface do
    define :ping, args: [:nope]
  end
end

defmodule Bad.InterfaceOptionalRequired do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets
  attributes do
      uuid_primary_key :id
    attribute :title, :string, public?: true, allow_nil?: false
    attribute :hidden, :string
  end
  calculations do
    calculate :c, :string, expr("x") do
      argument :arg, :string
    end
  end

  actions do
    defaults [:read, create: [:title]]

    read :search do
      argument :text, :string, allow_nil?: false
    end

    update :rename do
      accept [:title]
      argument :reason, :string
    end

    action :ping, :string do
      argument :name, :string
      run fn _, _ -> {:ok, ""} end
    end
  end

  code_interface do
    define :create, args: [{:optional, :title}]
  end
end

defmodule Bad.InterfaceOptionalNope do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets
  attributes do
      uuid_primary_key :id
    attribute :title, :string, public?: true, allow_nil?: false
    attribute :hidden, :string
  end
  calculations do
    calculate :c, :string, expr("x") do
      argument :arg, :string
    end
  end

  actions do
    defaults [:read, create: [:title]]

    read :search do
      argument :text, :string, allow_nil?: false
    end

    update :rename do
      accept [:title]
      argument :reason, :string
    end

    action :ping, :string do
      argument :name, :string
      run fn _, _ -> {:ok, ""} end
    end
  end

  code_interface do
    define :rename, args: [{:optional, :nope}]
  end
end

defmodule Bad.InterfaceCustomInput do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets
  attributes do
      uuid_primary_key :id
    attribute :title, :string, public?: true, allow_nil?: false
    attribute :hidden, :string
  end
  calculations do
    calculate :c, :string, expr("x") do
      argument :arg, :string
    end
  end

  actions do
    defaults [:read, create: [:title]]

    read :search do
      argument :text, :string, allow_nil?: false
    end

    update :rename do
      accept [:title]
      argument :reason, :string
    end

    action :ping, :string do
      argument :name, :string
      run fn _, _ -> {:ok, ""} end
    end
  end

  code_interface do
    define :rename do
      args [:who]
      custom_input :who, :string
    end
  end
end

defmodule Bad.InterfaceTwo do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets
  attributes do
      uuid_primary_key :id
    attribute :title, :string, public?: true, allow_nil?: false
    attribute :hidden, :string
  end
  calculations do
    calculate :c, :string, expr("x") do
      argument :arg, :string
    end
  end

  actions do
    defaults [:read, create: [:title]]

    read :search do
      argument :text, :string, allow_nil?: false
    end

    update :rename do
      accept [:title]
      argument :reason, :string
    end

    action :ping, :string do
      argument :name, :string
      run fn _, _ -> {:ok, ""} end
    end
  end

  code_interface do
    define :rename, args: [:nope]
    define :create, args: [:nope]
  end
end

defmodule Bad.InterfaceCalculation do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets
  attributes do
      uuid_primary_key :id
    attribute :title, :string, public?: true, allow_nil?: false
    attribute :hidden, :string
  end
  calculations do
    calculate :c, :string, expr("x") do
      argument :arg, :string
    end
  end

  actions do
    defaults [:read, create: [:title]]

    read :search do
      argument :text, :string, allow_nil?: false
    end

    update :rename do
      accept [:title]
      argument :reason, :string
    end

    action :ping, :string do
      argument :name, :string
      run fn _, _ -> {:ok, ""} end
    end
  end

  code_interface do
    define_calculation :c, args: [:nope]
  end
end

defmodule Bad.InterfaceCalculation2 do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets
  attributes do
      uuid_primary_key :id
    attribute :title, :string, public?: true, allow_nil?: false
    attribute :hidden, :string
  end
  calculations do
    calculate :c, :string, expr("x") do
      argument :arg, :string
    end
  end

  actions do
    defaults [:read, create: [:title]]

    read :search do
      argument :text, :string, allow_nil?: false
    end

    update :rename do
      accept [:title]
      argument :reason, :string
    end

    action :ping, :string do
      argument :name, :string
      run fn _, _ -> {:ok, ""} end
    end
  end

  code_interface do
    define_calculation :c, args: [{:arg, :title}, {:ref, :arg}, {:optional, :nope}, {:optional, {:arg, :nope}, 5}, :arg, :title, :_record]
  end
end

defmodule Bad.InterfaceCalculationNope do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets
  attributes do
      uuid_primary_key :id
    attribute :title, :string, public?: true, allow_nil?: false
    attribute :hidden, :string
  end
  calculations do
    calculate :c, :string, expr("x") do
      argument :arg, :string
    end
  end

  actions do
    defaults [:read, create: [:title]]

    read :search do
      argument :text, :string, allow_nil?: false
    end

    update :rename do
      accept [:title]
      argument :reason, :string
    end

    action :ping, :string do
      argument :name, :string
      run fn _, _ -> {:ok, ""} end
    end
  end

  code_interface do
    define_calculation :nope
  end
end

defmodule Bad.Validation0 do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets
  attributes do
      uuid_primary_key :id
    attribute :status, :atom, public?: true
  end
  actions do
    defaults [:read]

    create :create do
      accept [:status]
      argument :reason, :string
      validate attribute_equals(:nope, 1)
    end

    create :other do
      argument :extra, :string
      argument :shared, :string
    end

    create :third do
      argument :shared, :string
    end
  end
end

defmodule Bad.GlobalValidation0 do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets
  attributes do
      uuid_primary_key :id
    attribute :status, :atom, public?: true
  end
  validations do
    validate attribute_equals(:nope, 1)
  end
  actions do
    defaults [:read]

    create :create do
      accept [:status]
      argument :reason, :string

    end

    create :other do
      argument :extra, :string
      argument :shared, :string
    end

    create :third do
      argument :shared, :string
    end
  end
end

defmodule Bad.Validation1 do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets
  attributes do
      uuid_primary_key :id
    attribute :status, :atom, public?: true
  end
  actions do
    defaults [:read]

    create :create do
      accept [:status]
      argument :reason, :string
      validate attribute_equals(:reason, 1)
    end

    create :other do
      argument :extra, :string
      argument :shared, :string
    end

    create :third do
      argument :shared, :string
    end
  end
end

defmodule Bad.GlobalValidation1 do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets
  attributes do
      uuid_primary_key :id
    attribute :status, :atom, public?: true
  end
  validations do
    validate attribute_equals(:reason, 1)
  end
  actions do
    defaults [:read]

    create :create do
      accept [:status]
      argument :reason, :string

    end

    create :other do
      argument :extra, :string
      argument :shared, :string
    end

    create :third do
      argument :shared, :string
    end
  end
end

defmodule Bad.Where1 do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets
  attributes do
      uuid_primary_key :id
    attribute :status, :atom, public?: true
  end
  actions do
    defaults [:read]

    create :create do
      accept [:status]
      argument :reason, :string
      change set_attribute(:status, :a), where: [attribute_equals(:reason, 1)]
    end

    create :other do
      argument :extra, :string
      argument :shared, :string
    end

    create :third do
      argument :shared, :string
    end
  end
end

defmodule Bad.Validation2 do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets
  attributes do
      uuid_primary_key :id
    attribute :status, :atom, public?: true
  end
  actions do
    defaults [:read]

    create :create do
      accept [:status]
      argument :reason, :string
      validate attribute_equals(:extra, 1)
    end

    create :other do
      argument :extra, :string
      argument :shared, :string
    end

    create :third do
      argument :shared, :string
    end
  end
end

defmodule Bad.Validation3 do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets
  attributes do
      uuid_primary_key :id
    attribute :status, :atom, public?: true
  end
  actions do
    defaults [:read]

    create :create do
      accept [:status]
      argument :reason, :string
      validate attribute_equals(:shared, 1)
    end

    create :other do
      argument :extra, :string
      argument :shared, :string
    end

    create :third do
      argument :shared, :string
    end
  end
end

defmodule Bad.GlobalValidation3 do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets
  attributes do
      uuid_primary_key :id
    attribute :status, :atom, public?: true
  end
  validations do
    validate attribute_equals(:shared, 1)
  end
  actions do
    defaults [:read]

    create :create do
      accept [:status]
      argument :reason, :string

    end

    create :other do
      argument :extra, :string
      argument :shared, :string
    end

    create :third do
      argument :shared, :string
    end
  end
end

defmodule Bad.Validation4 do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets
  attributes do
      uuid_primary_key :id
    attribute :status, :atom, public?: true
  end
  actions do
    defaults [:read]

    create :create do
      accept [:status]
      argument :reason, :string
      validate attribute_does_not_equal(:reason, 1)
    end

    create :other do
      argument :extra, :string
      argument :shared, :string
    end

    create :third do
      argument :shared, :string
    end
  end
end

defmodule Bad.Validation5 do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets
  attributes do
      uuid_primary_key :id
    attribute :status, :atom, public?: true
  end
  actions do
    defaults [:read]

    create :create do
      accept [:status]
      argument :reason, :string
      validate attribute_in(:reason, [1])
    end

    create :other do
      argument :extra, :string
      argument :shared, :string
    end

    create :third do
      argument :shared, :string
    end
  end
end

defmodule Bad.Validation6 do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets
  attributes do
      uuid_primary_key :id
    attribute :status, :atom, public?: true
  end
  actions do
    defaults [:read]

    create :create do
      accept [:status]
      argument :reason, :string
      validate data_one_of(:reason, [1])
    end

    create :other do
      argument :extra, :string
      argument :shared, :string
    end

    create :third do
      argument :shared, :string
    end
  end
end

defmodule Bad.GlobalValidation6 do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets
  attributes do
      uuid_primary_key :id
    attribute :status, :atom, public?: true
  end
  validations do
    validate data_one_of(:reason, [1])
  end
  actions do
    defaults [:read]

    create :create do
      accept [:status]
      argument :reason, :string

    end

    create :other do
      argument :extra, :string
      argument :shared, :string
    end

    create :third do
      argument :shared, :string
    end
  end
end

defmodule Bad.Validation7 do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets
  attributes do
      uuid_primary_key :id
    attribute :status, :atom, public?: true
  end
  actions do
    defaults [:read]

    create :create do
      accept [:status]
      argument :reason, :string
      validate data_one_of(:extra, [1])
    end

    create :other do
      argument :extra, :string
      argument :shared, :string
    end

    create :third do
      argument :shared, :string
    end
  end
end

defmodule Bad.Validation8 do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets
  attributes do
      uuid_primary_key :id
    attribute :status, :atom, public?: true
  end
  actions do
    defaults [:read]

    create :create do
      accept [:status]
      argument :reason, :string
      validate data_one_of(:nope, [1])
    end

    create :other do
      argument :extra, :string
      argument :shared, :string
    end

    create :third do
      argument :shared, :string
    end
  end
end

defmodule Bad.Validation9 do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets
  attributes do
      uuid_primary_key :id
    attribute :status, :atom, public?: true
  end
  actions do
    defaults [:read]

    create :create do
      accept [:status]
      argument :reason, :string
      validate argument_equals(:nope, 1)
    end

    create :other do
      argument :extra, :string
      argument :shared, :string
    end

    create :third do
      argument :shared, :string
    end
  end
end

defmodule Bad.GlobalValidation9 do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets
  attributes do
      uuid_primary_key :id
    attribute :status, :atom, public?: true
  end
  validations do
    validate argument_equals(:nope, 1)
  end
  actions do
    defaults [:read]

    create :create do
      accept [:status]
      argument :reason, :string

    end

    create :other do
      argument :extra, :string
      argument :shared, :string
    end

    create :third do
      argument :shared, :string
    end
  end
end

defmodule Bad.Validation10 do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets
  attributes do
      uuid_primary_key :id
    attribute :status, :atom, public?: true
  end
  actions do
    defaults [:read]

    create :create do
      accept [:status]
      argument :reason, :string
      validate argument_equals(:status, 1)
    end

    create :other do
      argument :extra, :string
      argument :shared, :string
    end

    create :third do
      argument :shared, :string
    end
  end
end

defmodule Bad.GlobalValidation10 do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets
  attributes do
      uuid_primary_key :id
    attribute :status, :atom, public?: true
  end
  validations do
    validate argument_equals(:status, 1)
  end
  actions do
    defaults [:read]

    create :create do
      accept [:status]
      argument :reason, :string

    end

    create :other do
      argument :extra, :string
      argument :shared, :string
    end

    create :third do
      argument :shared, :string
    end
  end
end

defmodule Bad.Where10 do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets
  attributes do
      uuid_primary_key :id
    attribute :status, :atom, public?: true
  end
  actions do
    defaults [:read]

    create :create do
      accept [:status]
      argument :reason, :string
      change set_attribute(:status, :a), where: [argument_equals(:status, 1)]
    end

    create :other do
      argument :extra, :string
      argument :shared, :string
    end

    create :third do
      argument :shared, :string
    end
  end
end

defmodule Bad.Validation11 do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets
  attributes do
      uuid_primary_key :id
    attribute :status, :atom, public?: true
  end
  actions do
    defaults [:read]

    create :create do
      accept [:status]
      argument :reason, :string
      validate argument_equals(:extra, 1)
    end

    create :other do
      argument :extra, :string
      argument :shared, :string
    end

    create :third do
      argument :shared, :string
    end
  end
end

defmodule Bad.GlobalValidation11 do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets
  attributes do
      uuid_primary_key :id
    attribute :status, :atom, public?: true
  end
  validations do
    validate argument_equals(:extra, 1)
  end
  actions do
    defaults [:read]

    create :create do
      accept [:status]
      argument :reason, :string

    end

    create :other do
      argument :extra, :string
      argument :shared, :string
    end

    create :third do
      argument :shared, :string
    end
  end
end

defmodule Bad.Validation12 do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets
  attributes do
      uuid_primary_key :id
    attribute :status, :atom, public?: true
  end
  actions do
    defaults [:read]

    create :create do
      accept [:status]
      argument :reason, :string
      validate argument_does_not_equal(:status, 1)
    end

    create :other do
      argument :extra, :string
      argument :shared, :string
    end

    create :third do
      argument :shared, :string
    end
  end
end

defmodule Bad.Validation13 do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets
  attributes do
      uuid_primary_key :id
    attribute :status, :atom, public?: true
  end
  actions do
    defaults [:read]

    create :create do
      accept [:status]
      argument :reason, :string
      validate argument_in(:status, [1])
    end

    create :other do
      argument :extra, :string
      argument :shared, :string
    end

    create :third do
      argument :shared, :string
    end
  end
end

defmodule Bad.Validation14 do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets
  attributes do
      uuid_primary_key :id
    attribute :status, :atom, public?: true
  end
  actions do
    defaults [:read]

    create :create do
      accept [:status]
      argument :reason, :string
      validate argument_in(:shared, [1])
    end

    create :other do
      argument :extra, :string
      argument :shared, :string
    end

    create :third do
      argument :shared, :string
    end
  end
end

defmodule Bad.Validation15 do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets
  attributes do
      uuid_primary_key :id
    attribute :status, :atom, public?: true
  end
  actions do
    defaults [:read]

    create :create do
      accept [:status]
      argument :reason, :string
      validate any([attribute_equals(:nope, 1), argument_equals(:nope, 1)])
    end

    create :other do
      argument :extra, :string
      argument :shared, :string
    end

    create :third do
      argument :shared, :string
    end
  end
end

defmodule Bad.GlobalValidation15 do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets
  attributes do
      uuid_primary_key :id
    attribute :status, :atom, public?: true
  end
  validations do
    validate any([attribute_equals(:nope, 1), argument_equals(:nope, 1)])
  end
  actions do
    defaults [:read]

    create :create do
      accept [:status]
      argument :reason, :string

    end

    create :other do
      argument :extra, :string
      argument :shared, :string
    end

    create :third do
      argument :shared, :string
    end
  end
end

defmodule Bad.Validation16 do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets
  attributes do
      uuid_primary_key :id
    attribute :status, :atom, public?: true
  end
  actions do
    defaults [:read]

    create :create do
      accept [:status]
      argument :reason, :string
      validate all([attribute_equals(:status, 1), argument_equals(:status, 1)])
    end

    create :other do
      argument :extra, :string
      argument :shared, :string
    end

    create :third do
      argument :shared, :string
    end
  end
end

defmodule Bad.Validation17 do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets
  attributes do
      uuid_primary_key :id
    attribute :status, :atom, public?: true
  end
  actions do
    defaults [:read]

    create :create do
      accept [:status]
      argument :reason, :string
      validate negate(attribute_equals(:reason, 1))
    end

    create :other do
      argument :extra, :string
      argument :shared, :string
    end

    create :third do
      argument :shared, :string
    end
  end
end

defmodule Bad.Where17 do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets
  attributes do
      uuid_primary_key :id
    attribute :status, :atom, public?: true
  end
  actions do
    defaults [:read]

    create :create do
      accept [:status]
      argument :reason, :string
      change set_attribute(:status, :a), where: [negate(attribute_equals(:reason, 1))]
    end

    create :other do
      argument :extra, :string
      argument :shared, :string
    end

    create :third do
      argument :shared, :string
    end
  end
end

defmodule Bad.GlobalValidationOn do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets
  attributes do
      uuid_primary_key :id
    attribute :status, :atom, public?: true
  end
  validations do
    validate argument_equals(:reason, 1), on: [:destroy]
  end
  actions do
    defaults [:read]

    create :create do
      accept [:status]
      argument :reason, :string

    end

    create :other do
      argument :extra, :string
      argument :shared, :string
    end

    create :third do
      argument :shared, :string
    end
  end
end

defmodule Bad.GlobalValidationTwo do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets
  attributes do
      uuid_primary_key :id
    attribute :status, :atom, public?: true
  end
  validations do
    validate argument_equals(:nope, 1)
    validate attribute_in(:other, [1])
  end
  actions do
    defaults [:read]

    create :create do
      accept [:status]
      argument :reason, :string
      validate attribute_equals(:nope, 1)
    end

    create :other do
      argument :extra, :string
      argument :shared, :string
    end

    create :third do
      argument :shared, :string
    end
  end
end

defmodule Bad.PipelineUnknown do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets
  attributes do
      uuid_primary_key :id
    end

  actions do
    defaults [:read]

    create :a do
      pipe_through [:nope]
    end
  end
end

defmodule Bad.PipelineUnknownRead do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets
  attributes do
      uuid_primary_key :id
    end

  pipelines do
    pipeline :audit do
      change Bad.Unsafe
    end
  end

  actions do
    defaults [:read]

    read :a do
      pipe_through [:audit, :nope]
    end
  end
end

defmodule Bad.PipelineValidation do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets
  attributes do
      uuid_primary_key :id
    attribute :status, :atom
  end
  pipelines do
    pipeline :audit do
      validate attribute_equals(:nope, 1)
    end
  end

  actions do
    defaults [:read]

    create :a do
      pipe_through [:audit]
    end
  end
end

defmodule Bad.PipelineSupports do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets
  attributes do
      uuid_primary_key :id
    attribute :status, :atom
  end
  pipelines do
    pipeline :audit do
      validate Bad.UnsafeValidation
      prepare Bad.Prepare
    end
  end

  actions do
    defaults [:read]

    read :a do
      pipe_through [:audit]
    end
  end
end

defmodule Bad.PipelineSupports2 do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets
  attributes do
      uuid_primary_key :id
    end

  pipelines do
    pipeline :audit do
      prepare Bad.Prepare
    end
  end

  actions do
    defaults [:read]

    action :a, :string do
      pipe_through [:audit]
      run fn _, _ -> {:ok, 1} end
    end
  end
end

defmodule Bad.TwoPipelines do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets
  attributes do
      uuid_primary_key :id
    end

  pipelines do
    pipeline :audit do
      change Bad.Unsafe
    end

    pipeline :audit do
      change Bad.Atomic
    end
  end
  actions do
    defaults [:read]
  end
end

defmodule Bad.Change0 do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets
  attributes do
      uuid_primary_key :id
    end

  relationships do
    belongs_to :author, Bad.Author
  end
  actions do
    defaults [:read]

    update :a do
      require_atomic? false
      argument :author, :map
      change set_attribute(:nope, 1)
    end
  end
end

defmodule Bad.Change1 do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets
  attributes do
      uuid_primary_key :id
    end

  relationships do
    belongs_to :author, Bad.Author
  end
  actions do
    defaults [:read]

    update :a do
      require_atomic? false
      argument :author, :map
      change increment(:id, amount: "a")
    end
  end
end

defmodule Bad.Change2 do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets
  attributes do
      uuid_primary_key :id
    end

  relationships do
    belongs_to :author, Bad.Author
  end
  actions do
    defaults [:read]

    update :a do
      require_atomic? false
      argument :author, :map
      change increment(:id, foo: 1)
    end
  end
end

defmodule Bad.Change3 do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets
  attributes do
      uuid_primary_key :id
    end

  relationships do
    belongs_to :author, Bad.Author
  end
  actions do
    defaults [:read]

    update :a do
      require_atomic? false
      argument :author, :map
      change set_attribute(:id, 1, foo: 2)
    end
  end
end

defmodule Bad.Change4 do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets
  attributes do
      uuid_primary_key :id
    end

  relationships do
    belongs_to :author, Bad.Author
  end
  actions do
    defaults [:read]

    update :a do
      require_atomic? false
      argument :author, :map
      change atomic_update(:id, 1, foo: 2)
    end
  end
end

defmodule Bad.Change5 do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets
  attributes do
      uuid_primary_key :id
    end

  relationships do
    belongs_to :author, Bad.Author
  end
  actions do
    defaults [:read]

    update :a do
      require_atomic? false
      argument :author, :map
      change cascade_destroy(:nope)
    end
  end
end

defmodule Bad.Change6 do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets
  attributes do
      uuid_primary_key :id
    end

  relationships do
    belongs_to :author, Bad.Author
  end
  actions do
    defaults [:read]

    update :a do
      require_atomic? false
      argument :author, :map
      change cascade_update(:nope)
    end
  end
end

defmodule Bad.Change7 do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets
  attributes do
      uuid_primary_key :id
    end

  relationships do
    belongs_to :author, Bad.Author
  end
  actions do
    defaults [:read]

    update :a do
      require_atomic? false
      argument :author, :map
      change cascade_destroy(:author, foo: 1)
    end
  end
end

defmodule Bad.Change8 do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets
  attributes do
      uuid_primary_key :id
    end

  relationships do
    belongs_to :author, Bad.Author
  end
  actions do
    defaults [:read]

    update :a do
      require_atomic? false
      argument :author, :map
      change relate_actor(:nope)
    end
  end
end

defmodule Bad.Change9 do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets
  attributes do
      uuid_primary_key :id
    end

  relationships do
    belongs_to :author, Bad.Author
  end
  actions do
    defaults [:read]

    update :a do
      require_atomic? false
      argument :author, :map
      change relate_actor(:author, foo: 1)
    end
  end
end

defmodule Bad.Change10 do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets
  attributes do
      uuid_primary_key :id
    end

  relationships do
    belongs_to :author, Bad.Author
  end
  actions do
    defaults [:read]

    update :a do
      require_atomic? false
      argument :author, :map
      change get_and_lock(:for_update, foo: 1)
    end
  end
end

defmodule Bad.Change11 do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets
  attributes do
      uuid_primary_key :id
    end

  relationships do
    belongs_to :author, Bad.Author
  end
  actions do
    defaults [:read]

    update :a do
      require_atomic? false
      argument :author, :map
      change prevent_change(:nope)
    end
  end
end

defmodule Bad.Change12 do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets
  attributes do
      uuid_primary_key :id
    end

  relationships do
    belongs_to :author, Bad.Author
  end
  actions do
    defaults [:read]

    update :a do
      require_atomic? false
      argument :author, :map
      change optimistic_lock(:nope)
    end
  end
end

defmodule Bad.Change13 do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets
  attributes do
      uuid_primary_key :id
    end

  relationships do
    belongs_to :author, Bad.Author
  end
  actions do
    defaults [:read]

    update :a do
      require_atomic? false
      argument :author, :map
      change select([:nope])
    end
  end
end

defmodule Bad.Change14 do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets
  attributes do
      uuid_primary_key :id
    end

  relationships do
    belongs_to :author, Bad.Author
  end
  actions do
    defaults [:read]

    update :a do
      require_atomic? false
      argument :author, :map
      change ensure_selected([:nope])
    end
  end
end

defmodule Bad.Change15 do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets
  attributes do
      uuid_primary_key :id
    end

  relationships do
    belongs_to :author, Bad.Author
  end
  actions do
    defaults [:read]

    update :a do
      require_atomic? false
      argument :author, :map
      change load([:nope])
    end
  end
end

defmodule Bad.Change16 do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets
  attributes do
      uuid_primary_key :id
    end

  relationships do
    belongs_to :author, Bad.Author
  end
  actions do
    defaults [:read]

    update :a do
      require_atomic? false
      argument :author, :map
      change manage_relationship(:author, type: :nope)
    end
  end
end

defmodule Bad.Change17 do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets
  attributes do
      uuid_primary_key :id
    end

  relationships do
    belongs_to :author, Bad.Author
  end
  actions do
    defaults [:read]

    update :a do
      require_atomic? false
      argument :author, :map
      change manage_relationship(:author, foo: 1)
    end
  end
end

defmodule Bad.Change18 do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets
  attributes do
      uuid_primary_key :id
    end

  relationships do
    belongs_to :author, Bad.Author
  end
  actions do
    defaults [:read]

    update :a do
      require_atomic? false
      argument :author, :map
      change cascade_destroy(:author, action: 5)
    end
  end
end

defmodule Bad.Change19 do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets
  attributes do
      uuid_primary_key :id
    end

  relationships do
    belongs_to :author, Bad.Author
  end
  actions do
    defaults [:read]

    update :a do
      require_atomic? false
      argument :author, :map
      change relate_actor(:author, allow_nil?: 1)
    end
  end
end

defmodule Bad.Change20 do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets
  attributes do
      uuid_primary_key :id
    end

  relationships do
    belongs_to :author, Bad.Author
  end
  actions do
    defaults [:read]

    update :a do
      require_atomic? false
      argument :author, :map
      change set_new_attribute(:nope, 1)
    end
  end
end

defmodule Bad.Change21 do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets
  attributes do
      uuid_primary_key :id
    end

  relationships do
    belongs_to :author, Bad.Author
  end
  actions do
    defaults [:read]

    update :a do
      require_atomic? false
      argument :author, :map
      change update_change(:nope, fn x -> x end)
    end
  end
end

defmodule Bad.ValidationOption0 do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets
  attributes do
      uuid_primary_key :id
    attribute :a, :string
  end
  actions do
    defaults [:read]

    create :a do
      validate string_length(:a)
    end
  end
end

defmodule Bad.ValidationOption1 do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets
  attributes do
      uuid_primary_key :id
    attribute :a, :string
  end
  actions do
    defaults [:read]

    create :a do
      validate string_length(:a, foo: 1)
    end
  end
end

defmodule Bad.ValidationOption2 do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets
  attributes do
      uuid_primary_key :id
    attribute :a, :string
  end
  actions do
    defaults [:read]

    create :a do
      validate string_length(:a, min: "x")
    end
  end
end

defmodule Bad.ValidationOption3 do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets
  attributes do
      uuid_primary_key :id
    attribute :a, :string
  end
  actions do
    defaults [:read]

    create :a do
      validate numericality(:a)
    end
  end
end

defmodule Bad.ValidationOption4 do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets
  attributes do
      uuid_primary_key :id
    attribute :a, :string
  end
  actions do
    defaults [:read]

    create :a do
      validate numericality(:a, foo: 1)
    end
  end
end

defmodule Bad.ValidationOption5 do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets
  attributes do
      uuid_primary_key :id
    attribute :a, :string
  end
  actions do
    defaults [:read]

    create :a do
      validate compare(:a)
    end
  end
end

defmodule Bad.ValidationOption6 do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets
  attributes do
      uuid_primary_key :id
    attribute :a, :string
  end
  actions do
    defaults [:read]

    create :a do
      validate compare(:a, foo: 1)
    end
  end
end

defmodule Bad.ValidationOption7 do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets
  attributes do
      uuid_primary_key :id
    attribute :a, :string
  end
  actions do
    defaults [:read]

    create :a do
      validate compare(:nope, greater_than: 1)
    end
  end
end

defmodule Bad.ValidationOption8 do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets
  attributes do
      uuid_primary_key :id
    attribute :a, :string
  end
  actions do
    defaults [:read]

    create :a do
      validate present(:nope)
    end
  end
end

defmodule Bad.ValidationOption9 do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets
  attributes do
      uuid_primary_key :id
    attribute :a, :string
  end
  actions do
    defaults [:read]

    create :a do
      validate present([:a], at_least: "x")
    end
  end
end

defmodule Bad.ValidationOption10 do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets
  attributes do
      uuid_primary_key :id
    attribute :a, :string
  end
  actions do
    defaults [:read]

    create :a do
      validate present([:a], foo: 1)
    end
  end
end

defmodule Bad.ValidationOption11 do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets
  attributes do
      uuid_primary_key :id
    attribute :a, :string
  end
  actions do
    defaults [:read]

    create :a do
      validate absent([:a], exactly: -1)
    end
  end
end

defmodule Bad.ValidationOption12 do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets
  attributes do
      uuid_primary_key :id
    attribute :a, :string
  end
  actions do
    defaults [:read]

    create :a do
      validate changing(:nope)
    end
  end
end

defmodule Bad.ValidationOption13 do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets
  attributes do
      uuid_primary_key :id
    attribute :a, :string
  end
  actions do
    defaults [:read]

    create :a do
      validate changing(:a, foo: 1)
    end
  end
end

defmodule Bad.ValidationOption14 do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets
  attributes do
      uuid_primary_key :id
    attribute :a, :string
  end
  actions do
    defaults [:read]

    create :a do
      validate confirm(:a, :nope)
    end
  end
end

defmodule Bad.ValidationOption15 do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets
  attributes do
      uuid_primary_key :id
    attribute :a, :string
  end
  actions do
    defaults [:read]

    create :a do
      validate confirm(:nope, :a)
    end
  end
end

defmodule Bad.ValidationOption16 do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets
  attributes do
      uuid_primary_key :id
    attribute :a, :string
  end
  actions do
    defaults [:read]

    create :a do
      validate match(:a, "a(")
    end
  end
end

defmodule Bad.ValidationOption17 do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets
  attributes do
      uuid_primary_key :id
    attribute :a, :string
  end
  actions do
    defaults [:read]

    create :a do
      validate one_of(:a, 5)
    end
  end
end

defmodule Bad.ValidationOption18 do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets
  attributes do
      uuid_primary_key :id
    attribute :a, :string
  end
  actions do
    defaults [:read]

    create :a do
      validate one_of(:nope, [1])
    end
  end
end

defmodule Bad.ValidationOption19 do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets
  attributes do
      uuid_primary_key :id
    attribute :a, :string
  end
  actions do
    defaults [:read]

    create :a do
      validate byte_size(:a, min: -1)
    end
  end
end

defmodule Bad.ValidationOption20 do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets
  attributes do
      uuid_primary_key :id
    attribute :a, :string
  end
  actions do
    defaults [:read]

    create :a do
      validate action_is(:nope)
    end
  end
end

defmodule Bad.ValidationOption21 do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets
  attributes do
      uuid_primary_key :id
    attribute :a, :string
  end
  actions do
    defaults [:read]

    create :a do
      validate required([:nope])
    end
  end
end

defmodule Bad.ValidationOption22 do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets
  attributes do
      uuid_primary_key :id
    attribute :a, :string
  end
  actions do
    defaults [:read]

    create :a do
      validate string_length(:a, min: 5, max: 1)
    end
  end
end

defmodule Bad.PoliciesOnlyExtension do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets, extensions: [Ash.Policy.Authorizer]
  attributes do
      uuid_primary_key :id
    end

  policies do
    policy always() do
      authorize_if always()
    end
  end
  actions do
    defaults [:read]
  end
end

defmodule Bad.PolicyEmpty do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets, authorizers: [Ash.Policy.Authorizer]
  attributes do
      uuid_primary_key :id
    attribute :a, :string, public?: true
    attribute :b, :string, public?: true
    attribute :hidden, :string
  end
  relationships do
    belongs_to :author, Bad.Author
  end
  policies do
    policy always() do
    end
  end
  actions do
    defaults [:read]
  end
end

defmodule Bad.PolicyGroupEmpty do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets, authorizers: [Ash.Policy.Authorizer]
  attributes do
      uuid_primary_key :id
    attribute :a, :string, public?: true
    attribute :b, :string, public?: true
    attribute :hidden, :string
  end
  relationships do
    belongs_to :author, Bad.Author
  end
  policies do
    policy_group always() do
    end
  end
  actions do
    defaults [:read]
  end
end

defmodule Bad.PolicyGroupBypass do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets, authorizers: [Ash.Policy.Authorizer]
  attributes do
      uuid_primary_key :id
    attribute :a, :string, public?: true
    attribute :b, :string, public?: true
    attribute :hidden, :string
  end
  relationships do
    belongs_to :author, Bad.Author
  end
  policies do
    policy_group always() do
      bypass always() do
        authorize_if always()
      end
    end
  end
  actions do
    defaults [:read]
  end
end

defmodule Bad.BypassForbids do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets, authorizers: [Ash.Policy.Authorizer]
  attributes do
      uuid_primary_key :id
    attribute :a, :string, public?: true
    attribute :b, :string, public?: true
    attribute :hidden, :string
  end
  relationships do
    belongs_to :author, Bad.Author
  end
  policies do
    bypass always() do
      forbid_if always()
    end
  end
  actions do
    defaults [:read]
  end
end

defmodule Bad.BypassForbidsUnless do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets, authorizers: [Ash.Policy.Authorizer]
  attributes do
      uuid_primary_key :id
    attribute :a, :string, public?: true
    attribute :b, :string, public?: true
    attribute :hidden, :string
  end
  relationships do
    belongs_to :author, Bad.Author
  end
  policies do
    bypass always() do
      forbid_unless always()
      forbid_if never()
    end
  end
  actions do
    defaults [:read]
  end
end

defmodule Bad.FieldPolicyMissing do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets, authorizers: [Ash.Policy.Authorizer]
  attributes do
      uuid_primary_key :id
    attribute :a, :string, public?: true
    attribute :b, :string, public?: true
    attribute :hidden, :string
  end
  relationships do
    belongs_to :author, Bad.Author
  end
  field_policies do
    field_policy :a do
      authorize_if always()
    end
  end
  actions do
    defaults [:read]
  end
end

defmodule Bad.FieldPolicyUnknown do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets, authorizers: [Ash.Policy.Authorizer]
  attributes do
      uuid_primary_key :id
    attribute :a, :string, public?: true
    attribute :b, :string, public?: true
    attribute :hidden, :string
  end
  relationships do
    belongs_to :author, Bad.Author
  end
  field_policies do
    field_policy [:a, :nope] do
      authorize_if always()
    end

    field_policy :* do
      authorize_if always()
    end
  end
  actions do
    defaults [:read]
  end
end

defmodule Bad.FieldPolicyKey do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets, authorizers: [Ash.Policy.Authorizer]
  attributes do
      uuid_primary_key :id
    attribute :a, :string, public?: true
    attribute :b, :string, public?: true
    attribute :hidden, :string
  end
  relationships do
    belongs_to :author, Bad.Author
  end
  field_policies do
    field_policy :id do
      authorize_if always()
    end
  end
  actions do
    defaults [:read]
  end
end

defmodule Bad.FieldPolicyPrivate do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets, authorizers: [Ash.Policy.Authorizer]
  attributes do
      uuid_primary_key :id
    attribute :a, :string, public?: true
    attribute :b, :string, public?: true
    attribute :hidden, :string
  end
  relationships do
    belongs_to :author, Bad.Author
  end
  field_policies do
    field_policy [:a, :b, :hidden] do
      authorize_if always()
    end
  end
  actions do
    defaults [:read]
  end
end

defmodule Bad.FieldPolicyInclude do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets, authorizers: [Ash.Policy.Authorizer]
  attributes do
      uuid_primary_key :id
    attribute :a, :string, public?: true
    attribute :b, :string, public?: true
    attribute :hidden, :string
  end
  relationships do
    belongs_to :author, Bad.Author
  end
  field_policies do
    private_fields :include

    field_policy [:a, :b] do
      authorize_if always()
    end
  end
  actions do
    defaults [:read]
  end
end

defmodule Bad.FieldPolicyEmpty do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets, authorizers: [Ash.Policy.Authorizer]
  attributes do
      uuid_primary_key :id
    attribute :a, :string, public?: true
    attribute :b, :string, public?: true
    attribute :hidden, :string
  end
  relationships do
    belongs_to :author, Bad.Author
  end
  field_policies do
    field_policy :* do
    end
  end
  actions do
    defaults [:read]
  end
end

defmodule Bad.FieldPolicyNoRead do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets, authorizers: [Ash.Policy.Authorizer]
  attributes do
      uuid_primary_key :id
    attribute :a, :string, public?: true
    attribute :b, :string, public?: true
    attribute :hidden, :string
  end
  relationships do
    belongs_to :author, Bad.Author
  end
  field_policies do
    field_policy :* do
      authorize_if always()
    end
  end

  actions do
    defaults [create: :*]
  end
end

defmodule Bad.Check0 do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets, authorizers: [Ash.Policy.Authorizer]
  attributes do
      uuid_primary_key :id
    attribute :a, :string, public?: true
    attribute :b, :string, public?: true
    attribute :hidden, :string
  end
  relationships do
    belongs_to :author, Bad.Author
  end
  policies do
    policy always() do
      authorize_if relates_to_actor_via(:nope)
    end
  end
  actions do
    defaults [:read]
  end
end

defmodule Bad.Check1 do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets, authorizers: [Ash.Policy.Authorizer]
  attributes do
      uuid_primary_key :id
    attribute :a, :string, public?: true
    attribute :b, :string, public?: true
    attribute :hidden, :string
  end
  relationships do
    belongs_to :author, Bad.Author
  end
  policies do
    policy always() do
      authorize_if relating_to_actor(:nope)
    end
  end
  actions do
    defaults [:read]
  end
end

defmodule Bad.Check2 do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets, authorizers: [Ash.Policy.Authorizer]
  attributes do
      uuid_primary_key :id
    attribute :a, :string, public?: true
    attribute :b, :string, public?: true
    attribute :hidden, :string
  end
  relationships do
    belongs_to :author, Bad.Author
  end
  policies do
    policy always() do
      authorize_if changing_attributes(:nope)
    end
  end
  actions do
    defaults [:read]
  end
end

defmodule Bad.Check3 do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets, authorizers: [Ash.Policy.Authorizer]
  attributes do
      uuid_primary_key :id
    attribute :a, :string, public?: true
    attribute :b, :string, public?: true
    attribute :hidden, :string
  end
  relationships do
    belongs_to :author, Bad.Author
  end
  policies do
    policy always() do
      authorize_if changing_attributes([nope: [to: 1]])
    end
  end
  actions do
    defaults [:read]
  end
end

defmodule Bad.Check4 do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets, authorizers: [Ash.Policy.Authorizer]
  attributes do
      uuid_primary_key :id
    attribute :a, :string, public?: true
    attribute :b, :string, public?: true
    attribute :hidden, :string
  end
  relationships do
    belongs_to :author, Bad.Author
  end
  policies do
    policy always() do
      authorize_if action(:nope)
    end
  end
  actions do
    defaults [:read]
  end
end

defmodule Bad.Check5 do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets, authorizers: [Ash.Policy.Authorizer]
  attributes do
      uuid_primary_key :id
    attribute :a, :string, public?: true
    attribute :b, :string, public?: true
    attribute :hidden, :string
  end
  relationships do
    belongs_to :author, Bad.Author
  end
  policies do
    policy always() do
      authorize_if action_type(:nope)
    end
  end
  actions do
    defaults [:read]
  end
end

defmodule Bad.Check6 do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets, authorizers: [Ash.Policy.Authorizer]
  attributes do
      uuid_primary_key :id
    attribute :a, :string, public?: true
    attribute :b, :string, public?: true
    attribute :hidden, :string
  end
  relationships do
    belongs_to :author, Bad.Author
  end
  policies do
    policy always() do
      authorize_if can_read(:nope)
    end
  end
  actions do
    defaults [:read]
  end
end

defmodule Bad.Check7 do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets, authorizers: [Ash.Policy.Authorizer]
  attributes do
      uuid_primary_key :id
    attribute :a, :string, public?: true
    attribute :b, :string, public?: true
    attribute :hidden, :string
  end
  relationships do
    belongs_to :author, Bad.Author
  end
  policies do
    policy always() do
      authorize_if selecting(:nope)
    end
  end
  actions do
    defaults [:read]
  end
end

defmodule Bad.Check8 do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets, authorizers: [Ash.Policy.Authorizer]
  attributes do
      uuid_primary_key :id
    attribute :a, :string, public?: true
    attribute :b, :string, public?: true
    attribute :hidden, :string
  end
  relationships do
    belongs_to :author, Bad.Author
  end
  policies do
    policy always() do
      authorize_if loading(:nope)
    end
  end
  actions do
    defaults [:read]
  end
end

defmodule Bad.Check9 do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets, authorizers: [Ash.Policy.Authorizer]
  attributes do
      uuid_primary_key :id
    attribute :a, :string, public?: true
    attribute :b, :string, public?: true
    attribute :hidden, :string
  end
  relationships do
    belongs_to :author, Bad.Author
  end
  policies do
    policy always() do
      authorize_if filtering_on(:nope)
    end
  end
  actions do
    defaults [:read]
  end
end

defmodule Bad.Check10 do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets, authorizers: [Ash.Policy.Authorizer]
  attributes do
      uuid_primary_key :id
    attribute :a, :string, public?: true
    attribute :b, :string, public?: true
    attribute :hidden, :string
  end
  relationships do
    belongs_to :author, Bad.Author
  end
  policies do
    policy always() do
      authorize_if changing_relationship(:nope)
    end
  end
  actions do
    defaults [:read]
  end
end

defmodule Bad.Check11 do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets, authorizers: [Ash.Policy.Authorizer]
  attributes do
      uuid_primary_key :id
    attribute :a, :string, public?: true
    attribute :b, :string, public?: true
    attribute :hidden, :string
  end
  relationships do
    belongs_to :author, Bad.Author
  end
  policies do
    policy always() do
      authorize_if accessing_from(Bad.Post, :nope)
    end
  end
  actions do
    defaults [:read]
  end
end

defmodule Bad.Check12 do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets, authorizers: [Ash.Policy.Authorizer]
  attributes do
      uuid_primary_key :id
    attribute :a, :string, public?: true
    attribute :b, :string, public?: true
    attribute :hidden, :string
  end
  relationships do
    belongs_to :author, Bad.Author
  end
  policies do
    policy always() do
      authorize_if relates_to_actor_via(:author, foo: 1)
    end
  end
  actions do
    defaults [:read]
  end
end

defmodule Bad.Check13 do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets, authorizers: [Ash.Policy.Authorizer]
  attributes do
      uuid_primary_key :id
    attribute :a, :string, public?: true
    attribute :b, :string, public?: true
    attribute :hidden, :string
  end
  relationships do
    belongs_to :author, Bad.Author
  end
  policies do
    policy always() do
      authorize_if actor_attribute_equals(:a, 1)
    end
  end
  actions do
    defaults [:read]
  end
end

defmodule Bad.Endpoint do
  def broadcast(_, _, _), do: :ok
end

defmodule Bad.PubSubNoAction do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets, notifiers: [Ash.Notifier.PubSub]
  attributes do
      uuid_primary_key :id
    attribute :a, :string
  end
  actions do
    defaults [:read, create: []]

    action :ping, :string do
      run fn _, _ -> {:ok, 1} end
    end
  end

  pub_sub do
    module Bad.Endpoint
    prefix "post"
    publish :nope, ["a"]
  end
end

defmodule Bad.PubSubGeneric do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets, notifiers: [Ash.Notifier.PubSub]
  attributes do
      uuid_primary_key :id
    attribute :a, :string
  end
  actions do
    defaults [:read, create: []]

    action :ping, :string do
      run fn _, _ -> {:ok, 1} end
    end
  end

  pub_sub do
    module Bad.Endpoint
    prefix "post"
    publish :ping, ["a"]
  end
end

defmodule Bad.PubSubRead do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets, notifiers: [Ash.Notifier.PubSub]
  attributes do
      uuid_primary_key :id
    attribute :a, :string
  end
  actions do
    defaults [:read, create: []]

    action :ping, :string do
      run fn _, _ -> {:ok, 1} end
    end
  end

  pub_sub do
    module Bad.Endpoint
    prefix "post"
    publish :read, ["a"]
  end
end

defmodule Bad.PubSubTransform do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets, notifiers: [Ash.Notifier.PubSub]
  attributes do
      uuid_primary_key :id
    attribute :a, :string
  end
  actions do
    defaults [:read, create: []]

    action :ping, :string do
      run fn _, _ -> {:ok, 1} end
    end
  end

  pub_sub do
    module Bad.Endpoint
    prefix "post"
    publish :create, ["a"], transform: :nope
  end
end

defmodule Bad.PubSubTransformAll do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets, notifiers: [Ash.Notifier.PubSub]
  attributes do
      uuid_primary_key :id
    attribute :a, :string
  end
  actions do
    defaults [:read, create: []]

    action :ping, :string do
      run fn _, _ -> {:ok, 1} end
    end
  end

  pub_sub do
    module Bad.Endpoint
    prefix "post"
    publish_all :update, ["a"], transform: :nope
  end
end

defmodule Bad.PubSubOnlyExtension do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets, extensions: [Ash.Notifier.PubSub]
  attributes do
      uuid_primary_key :id
    attribute :a, :string
  end
  actions do
    defaults [:read, create: []]

    action :ping, :string do
      run fn _, _ -> {:ok, 1} end
    end
  end

  pub_sub do
    module Bad.Endpoint
    prefix "post"
    publish :create, ["a"]
  end
end

defmodule Bad.PubSubTopicField do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets, notifiers: [Ash.Notifier.PubSub]
  attributes do
      uuid_primary_key :id
    attribute :a, :string
  end
  actions do
    defaults [:read, create: []]

    action :ping, :string do
      run fn _, _ -> {:ok, 1} end
    end
  end

  pub_sub do
    module Bad.Endpoint
    prefix "post"
    publish :create, ["a", :nope]
  end
end

defmodule Bad.EmitUnknown do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets
  attributes do
      uuid_primary_key :id
    attribute :title, :string, public?: true
  end
  actions do
    defaults [:read]

    create :a do
      emit Bad.Signals, :nope
    end
  end
end

defmodule Bad.EmitPhase do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets
  attributes do
      uuid_primary_key :id
    attribute :title, :string, public?: true
  end
  actions do
    defaults [:read]

    create :a do
      emit Bad.Signals, :committed
    end
  end
end

defmodule Bad.EmitDynamic do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets
  attributes do
      uuid_primary_key :id
    attribute :title, :string, public?: true
  end
  actions do
    defaults [:read]

    create :a do
      emit Bad.Signals, :created, dynamic?: true, fields: [title: :title]
    end
  end
end

defmodule Bad.EmitDynamicValues do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets
  attributes do
      uuid_primary_key :id
    attribute :title, :string, public?: true
  end
  actions do
    defaults [:read]

    create :a do
      emit Bad.Signals, :created, dynamic?: true, values: [title: 1]
    end
  end
end

defmodule Bad.EmitDynamicWhere do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets
  attributes do
      uuid_primary_key :id
    attribute :title, :string, public?: true
  end
  actions do
    defaults [:read]

    create :a do
      emit Bad.Signals, :created, dynamic?: true, where: [present(:title)]
    end
  end
end

defmodule Bad.EmitField do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets
  attributes do
      uuid_primary_key :id
    attribute :title, :string, public?: true
  end
  actions do
    defaults [:read]

    create :a do
      emit Bad.Signals, :created, fields: [nope: :title]
    end
  end
end

defmodule Bad.EmitValue do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets
  attributes do
      uuid_primary_key :id
    attribute :title, :string, public?: true
  end
  actions do
    defaults [:read]

    create :a do
      emit Bad.Signals, :created, values: [nope: 1]
    end
  end
end

defmodule Bad.EmitAttribute do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets
  attributes do
      uuid_primary_key :id
    attribute :title, :string, public?: true
  end
  actions do
    defaults [:read]

    create :a do
      emit Bad.Signals, :created, fields: [title: :nope]
    end
  end
end

defmodule Bad.EmitRequired do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets
  attributes do
      uuid_primary_key :id
    attribute :title, :string, public?: true
  end
  actions do
    defaults [:read]

    create :a do
      emit Bad.Signals, :needs_more
    end
  end
end

defmodule Bad.EmitRequiredGeneric do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets
  attributes do
      uuid_primary_key :id
    attribute :title, :string, public?: true
  end
  actions do
    defaults [:read]

    create :a do
      emit Bad.Signals, :needs_more, values: [id: 1]
    end
  end
end

defmodule Bad.EmitFine do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets
  attributes do
      uuid_primary_key :id
    attribute :title, :string, public?: true
  end
  actions do
    defaults [:read]

    create :a do
      emit Bad.Signals, :needs_more, values: [reason: "x"]
    end
  end
end

defmodule Bad.Listener0 do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets
  attributes do
      uuid_primary_key :id
    attribute :title, :string, public?: true
  end
  actions do
    defaults [:read, create: [:title], update: [:title]]

    read :search do
      argument :text, :string
    end

    action :handle, :string do
      argument :signal, :struct
      run fn _, _ -> {:ok, 1} end
    end

    action :other, :string do
      run fn _, _ -> {:ok, 1} end
    end
  end

  signals_in do
    from Bad.Signals do
      on :nope, :handle
    end
  end
end

defmodule Bad.Listener1 do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets
  attributes do
      uuid_primary_key :id
    attribute :title, :string, public?: true
  end
  actions do
    defaults [:read, create: [:title], update: [:title]]

    read :search do
      argument :text, :string
    end

    action :handle, :string do
      argument :signal, :struct
      run fn _, _ -> {:ok, 1} end
    end

    action :other, :string do
      run fn _, _ -> {:ok, 1} end
    end
  end

  signals_in do
    from Bad.Signals do
      on :created, :nope
    end
  end
end

defmodule Bad.Listener2 do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets
  attributes do
      uuid_primary_key :id
    attribute :title, :string, public?: true
  end
  actions do
    defaults [:read, create: [:title], update: [:title]]

    read :search do
      argument :text, :string
    end

    action :handle, :string do
      argument :signal, :struct
      run fn _, _ -> {:ok, 1} end
    end

    action :other, :string do
      run fn _, _ -> {:ok, 1} end
    end
  end

  signals_in do
    from Bad.Signals do
      on :created, :x, action: :nope
    end
  end
end

defmodule Bad.Listener3 do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets
  attributes do
      uuid_primary_key :id
    attribute :title, :string, public?: true
  end
  actions do
    defaults [:read, create: [:title], update: [:title]]

    read :search do
      argument :text, :string
    end

    action :handle, :string do
      argument :signal, :struct
      run fn _, _ -> {:ok, 1} end
    end

    action :other, :string do
      run fn _, _ -> {:ok, 1} end
    end
  end

  signals_in do
    from Bad.Signals do
      on :created, :read
    end
  end
end

defmodule Bad.Listener4 do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets
  attributes do
      uuid_primary_key :id
    attribute :title, :string, public?: true
  end
  actions do
    defaults [:read, create: [:title], update: [:title]]

    read :search do
      argument :text, :string
    end

    action :handle, :string do
      argument :signal, :struct
      run fn _, _ -> {:ok, 1} end
    end

    action :other, :string do
      run fn _, _ -> {:ok, 1} end
    end
  end

  signals_in do
    from Bad.Signals do
      on :created, :other
    end
  end
end

defmodule Bad.Listener5 do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets
  attributes do
      uuid_primary_key :id
    attribute :title, :string, public?: true
  end
  actions do
    defaults [:read, create: [:title], update: [:title]]

    read :search do
      argument :text, :string
    end

    action :handle, :string do
      argument :signal, :struct
      run fn _, _ -> {:ok, 1} end
    end

    action :other, :string do
      run fn _, _ -> {:ok, 1} end
    end
  end

  signals_in do
    from Bad.Signals do
      on :created, :handle, inputs: [a: :b]
    end
  end
end

defmodule Bad.Listener6 do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets
  attributes do
      uuid_primary_key :id
    attribute :title, :string, public?: true
  end
  actions do
    defaults [:read, create: [:title], update: [:title]]

    read :search do
      argument :text, :string
    end

    action :handle, :string do
      argument :signal, :struct
      run fn _, _ -> {:ok, 1} end
    end

    action :other, :string do
      run fn _, _ -> {:ok, 1} end
    end
  end

  signals_in do
    from Bad.Signals do
      on :created, :handle, args: [a: :b]
    end
  end
end

defmodule Bad.Listener7 do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets
  attributes do
      uuid_primary_key :id
    attribute :title, :string, public?: true
  end
  actions do
    defaults [:read, create: [:title], update: [:title]]

    read :search do
      argument :text, :string
    end

    action :handle, :string do
      argument :signal, :struct
      run fn _, _ -> {:ok, 1} end
    end

    action :other, :string do
      run fn _, _ -> {:ok, 1} end
    end
  end

  signals_in do
    from Bad.Signals do
      on :created, :handle, get_by: [a: :b]
    end
  end
end

defmodule Bad.Listener8 do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets
  attributes do
      uuid_primary_key :id
    attribute :title, :string, public?: true
  end
  actions do
    defaults [:read, create: [:title], update: [:title]]

    read :search do
      argument :text, :string
    end

    action :handle, :string do
      argument :signal, :struct
      run fn _, _ -> {:ok, 1} end
    end

    action :other, :string do
      run fn _, _ -> {:ok, 1} end
    end
  end

  signals_in do
    from Bad.Signals do
      on :created, :handle, read_action: :read
    end
  end
end

defmodule Bad.Listener9 do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets
  attributes do
      uuid_primary_key :id
    attribute :title, :string, public?: true
  end
  actions do
    defaults [:read, create: [:title], update: [:title]]

    read :search do
      argument :text, :string
    end

    action :handle, :string do
      argument :signal, :struct
      run fn _, _ -> {:ok, 1} end
    end

    action :other, :string do
      run fn _, _ -> {:ok, 1} end
    end
  end

  signals_in do
    from Bad.Signals do
      on :created, :handle, batch?: true
    end
  end
end

defmodule Bad.Listener10 do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets
  attributes do
      uuid_primary_key :id
    attribute :title, :string, public?: true
  end
  actions do
    defaults [:read, create: [:title], update: [:title]]

    read :search do
      argument :text, :string
    end

    action :handle, :string do
      argument :signal, :struct
      run fn _, _ -> {:ok, 1} end
    end

    action :other, :string do
      run fn _, _ -> {:ok, 1} end
    end
  end

  signals_in do
    from Bad.Signals do
      on :created, :create, batch?: true
    end
  end
end

defmodule Bad.Listener11 do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets
  attributes do
      uuid_primary_key :id
    attribute :title, :string, public?: true
  end
  actions do
    defaults [:read, create: [:title], update: [:title]]

    read :search do
      argument :text, :string
    end

    action :handle, :string do
      argument :signal, :struct
      run fn _, _ -> {:ok, 1} end
    end

    action :other, :string do
      run fn _, _ -> {:ok, 1} end
    end
  end

  signals_in do
    from Bad.Signals do
      on :created, :create, argument: :a
    end
  end
end

defmodule Bad.Listener12 do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets
  attributes do
      uuid_primary_key :id
    attribute :title, :string, public?: true
  end
  actions do
    defaults [:read, create: [:title], update: [:title]]

    read :search do
      argument :text, :string
    end

    action :handle, :string do
      argument :signal, :struct
      run fn _, _ -> {:ok, 1} end
    end

    action :other, :string do
      run fn _, _ -> {:ok, 1} end
    end
  end

  signals_in do
    from Bad.Signals do
      on :created, :create, inputs: [nope: :title]
    end
  end
end

defmodule Bad.Listener13 do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets
  attributes do
      uuid_primary_key :id
    attribute :title, :string, public?: true
  end
  actions do
    defaults [:read, create: [:title], update: [:title]]

    read :search do
      argument :text, :string
    end

    action :handle, :string do
      argument :signal, :struct
      run fn _, _ -> {:ok, 1} end
    end

    action :other, :string do
      run fn _, _ -> {:ok, 1} end
    end
  end

  signals_in do
    from Bad.Signals do
      on :created, :create, inputs: [title: :nope]
    end
  end
end

defmodule Bad.Listener14 do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets
  attributes do
      uuid_primary_key :id
    attribute :title, :string, public?: true
  end
  actions do
    defaults [:read, create: [:title], update: [:title]]

    read :search do
      argument :text, :string
    end

    action :handle, :string do
      argument :signal, :struct
      run fn _, _ -> {:ok, 1} end
    end

    action :other, :string do
      run fn _, _ -> {:ok, 1} end
    end
  end

  signals_in do
    from Bad.Signals do
      on :created, :create, read_action: :read
    end
  end
end

defmodule Bad.Listener15 do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets
  attributes do
      uuid_primary_key :id
    attribute :title, :string, public?: true
  end
  actions do
    defaults [:read, create: [:title], update: [:title]]

    read :search do
      argument :text, :string
    end

    action :handle, :string do
      argument :signal, :struct
      run fn _, _ -> {:ok, 1} end
    end

    action :other, :string do
      run fn _, _ -> {:ok, 1} end
    end
  end

  signals_in do
    from Bad.Signals do
      on :created, :create, get_by: [id: :id]
    end
  end
end

defmodule Bad.Listener16 do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets
  attributes do
      uuid_primary_key :id
    attribute :title, :string, public?: true
  end
  actions do
    defaults [:read, create: [:title], update: [:title]]

    read :search do
      argument :text, :string
    end

    action :handle, :string do
      argument :signal, :struct
      run fn _, _ -> {:ok, 1} end
    end

    action :other, :string do
      run fn _, _ -> {:ok, 1} end
    end
  end

  signals_in do
    from Bad.Signals do
      on :created, :update, read_action: :nope
    end
  end
end

defmodule Bad.Listener17 do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets
  attributes do
      uuid_primary_key :id
    attribute :title, :string, public?: true
  end
  actions do
    defaults [:read, create: [:title], update: [:title]]

    read :search do
      argument :text, :string
    end

    action :handle, :string do
      argument :signal, :struct
      run fn _, _ -> {:ok, 1} end
    end

    action :other, :string do
      run fn _, _ -> {:ok, 1} end
    end
  end

  signals_in do
    from Bad.Signals do
      on :created, :update, read_action: :create
    end
  end
end

defmodule Bad.Listener18 do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets
  attributes do
      uuid_primary_key :id
    attribute :title, :string, public?: true
  end
  actions do
    defaults [:read, create: [:title], update: [:title]]

    read :search do
      argument :text, :string
    end

    action :handle, :string do
      argument :signal, :struct
      run fn _, _ -> {:ok, 1} end
    end

    action :other, :string do
      run fn _, _ -> {:ok, 1} end
    end
  end

  signals_in do
    from Bad.Signals do
      on :created, :update, args: [nope: :id]
    end
  end
end

defmodule Bad.Listener19 do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets
  attributes do
      uuid_primary_key :id
    attribute :title, :string, public?: true
  end
  actions do
    defaults [:read, create: [:title], update: [:title]]

    read :search do
      argument :text, :string
    end

    action :handle, :string do
      argument :signal, :struct
      run fn _, _ -> {:ok, 1} end
    end

    action :other, :string do
      run fn _, _ -> {:ok, 1} end
    end
  end

  signals_in do
    from Bad.Signals do
      on :created, :update, get_by: [nope: :id]
    end
  end
end

defmodule Bad.Listener20 do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets
  attributes do
      uuid_primary_key :id
    attribute :title, :string, public?: true
  end
  actions do
    defaults [:read, create: [:title], update: [:title]]

    read :search do
      argument :text, :string
    end

    action :handle, :string do
      argument :signal, :struct
      run fn _, _ -> {:ok, 1} end
    end

    action :other, :string do
      run fn _, _ -> {:ok, 1} end
    end
  end

  signals_in do
    from Bad.Signals do
      on :created, :update, get_by: [id: :nope]
    end
  end
end

defmodule Bad.Listener21 do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets
  attributes do
      uuid_primary_key :id
    attribute :title, :string, public?: true
  end
  actions do
    defaults [:read, create: [:title], update: [:title]]

    read :search do
      argument :text, :string
    end

    action :handle, :string do
      argument :signal, :struct
      run fn _, _ -> {:ok, 1} end
    end

    action :other, :string do
      run fn _, _ -> {:ok, 1} end
    end
  end

  signals_in do
    from Bad.Signals do
      on :created, :update, read_action: :search, args: [text: :nope]
    end
  end
end

defmodule Bad.Listener22 do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets
  attributes do
      uuid_primary_key :id
    attribute :title, :string, public?: true
  end
  actions do
    defaults [:read, create: [:title], update: [:title]]

    read :search do
      argument :text, :string
    end

    action :handle, :string do
      argument :signal, :struct
      run fn _, _ -> {:ok, 1} end
    end

    action :other, :string do
      run fn _, _ -> {:ok, 1} end
    end
  end

  signals_in do
    from Bad.Signals do
      on :created, :handle
      on :committed, :handle
    end
  end
end

defmodule Bad.Listener23 do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets
  attributes do
      uuid_primary_key :id
    attribute :title, :string, public?: true
  end
  actions do
    defaults [:read, create: [:title], update: [:title]]

    read :search do
      argument :text, :string
    end

    action :handle, :string do
      argument :signal, :struct
      run fn _, _ -> {:ok, 1} end
    end

    action :other, :string do
      run fn _, _ -> {:ok, 1} end
    end
  end

  signals_in do
    from Bad.Signals do
      on :created, :update, get_by: [id: :id], inputs: [title: :title]
    end
  end
end

defmodule Bad.ListenerNoRead do
  use Ash.Resource, domain: Bad.Domain, data_layer: Ash.DataLayer.Ets
  attributes do
      uuid_primary_key :id
    attribute :title, :string, public?: true
  end
  actions do
    update :update, accept: [:title]
  end

  signals_in do
    from Bad.Signals do
      on :created, :update
    end
  end
end

defmodule Bad.Lonely do
  use Ash.Resource, domain: Bad.OtherDomain, data_layer: Ash.DataLayer.Ets

  attributes do
    uuid_primary_key :id
  end
end

defmodule Bad.OtherDomain do
  use Ash.Domain, validate_config_inclusion?: false

  resources do
  end
end

defmodule Bad.EmbedDomain do
  use Ash.Domain, validate_config_inclusion?: false

  resources do
    resource Bad.Embedded
  end
end

defmodule Bad.InDomain do
  use Ash.Resource, domain: nil, data_layer: Ash.DataLayer.Ets

  attributes do
    uuid_primary_key :id
    attribute :title, :string, public?: true
  end

  relationships do
    belongs_to :other, Bad.NotInDomain
    many_to_many :tags, Bad.NotInDomain, through: Bad.JoinNotInDomain, source_attribute_on_join_resource: :a_id, destination_attribute_on_join_resource: :b_id
  end

  actions do
    defaults [:read, create: :*]
  end
end

defmodule Bad.NotInDomain do
  use Ash.Resource, domain: nil, data_layer: Ash.DataLayer.Ets

  attributes do
    uuid_primary_key :id
  end
end

defmodule Bad.JoinNotInDomain do
  use Ash.Resource, domain: nil, data_layer: Ash.DataLayer.Ets

  attributes do
    uuid_primary_key :id
    attribute :a_id, :uuid
    attribute :b_id, :uuid
  end
end

defmodule Bad.RelatedDomain do
  use Ash.Domain, validate_config_inclusion?: false

  resources do
    resource Bad.InDomain
  end
end

defmodule Bad.InterfaceDomain do
  use Ash.Domain, validate_config_inclusion?: false

  resources do
    resource Bad.Tag do
      define :create_tag, action: :create, args: [:nope]
      define :read_tags, action: :read
    end
  end
end

defmodule Bad.InterfaceDomainAction do
  use Ash.Domain, validate_config_inclusion?: false

  resources do
    resource Bad.Tag do
      define :nope
    end
  end
end

defmodule Bad.InterfaceDomainCalculation do
  use Ash.Domain, validate_config_inclusion?: false

  resources do
    allow_unregistered? true

    resource Bad.Author do
      define_calculation :shout, args: [:nope]
    end
  end
end

defmodule Bad.PolicyDomain do
  use Ash.Domain, validate_config_inclusion?: false, extensions: [Ash.Policy.Authorizer]

  policies do
    policy always() do
      authorize_if always()
    end
  end

  resources do
    allow_unregistered? true
    resource Bad.Tag
    resource Bad.Post
  end
end

