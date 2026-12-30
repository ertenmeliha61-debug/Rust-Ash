# Resources that are filled with seeds and generators.
defmodule Seeded.Domain do
  use Ash.Domain, validate_config_inclusion?: false

  resources do
    allow_unregistered? true
  end
end

defmodule Seeded.Color do
  use Ash.Type.Enum, values: [:red, :green]
end

defmodule Seeded.Author do
  use Ash.Resource, domain: Seeded.Domain, data_layer: Ash.DataLayer.Ets

  attributes do
    uuid_primary_key :id, writable?: true
    attribute :name, :string, public?: true, allow_nil?: false
    attribute :email, :ci_string, public?: true
    attribute :age, :integer, public?: true, default: 18, constraints: [min: 0, max: 150]
    attribute :color, Seeded.Color, public?: true
    attribute :tags, {:array, :string}, public?: true, default: []
    attribute :state, :atom, constraints: [one_of: [:new, :old]], default: :new, update_default: :old
    attribute :score, :decimal, public?: true, allow_nil?: false, default: Decimal.new("1.5")
  end

  relationships do
    has_many :posts, Seeded.Post, public?: true
    has_one :profile, Seeded.Profile, public?: true
    many_to_many :groups, Seeded.Group do
      through Seeded.Membership
      source_attribute_on_join_resource :author_id
      destination_attribute_on_join_resource :group_id
      public? true
    end
  end

  identities do
    identity :unique_email, [:email], pre_check_with: Seeded.Domain
  end

  actions do
    defaults [:read, :destroy, create: :*, update: :*]

    create :register do
      accept [:name, :email, :age, :color]
      allow_nil_input [:name]
      require_attributes [:color]
      argument :code, :integer, allow_nil?: false, constraints: [min: 1, max: 3]
      argument :note, :string
      argument :secret, :string, public?: false
      argument :posts, {:array, :map}
      change manage_relationship(:posts, type: :create)
    end

    update :rename do
      accept [:name]
      argument :why, :string, allow_nil?: false, default: "so"
    end

    read :named do
      argument :name, :string, allow_nil?: false
      argument :age, :integer
      filter expr(name == ^arg(:name))
    end
  end
end

defmodule Seeded.Post do
  use Ash.Resource, domain: Seeded.Domain, data_layer: Ash.DataLayer.Ets

  attributes do
    uuid_primary_key :id, writable?: true
    attribute :title, :string, public?: true, allow_nil?: false
    attribute :likes, :integer, public?: true, default: 0
    attribute :hidden, :boolean, writable?: false, default: false
  end

  relationships do
    belongs_to :author, Seeded.Author, public?: true, attribute_writable?: true
  end

  actions do
    defaults [:read, :destroy, create: :*, update: :*]
  end
end

defmodule Seeded.Profile do
  use Ash.Resource, domain: Seeded.Domain, data_layer: Ash.DataLayer.Ets

  attributes do
    uuid_primary_key :id, writable?: true
    attribute :bio, :string, public?: true
  end

  relationships do
    belongs_to :author, Seeded.Author, public?: true, attribute_writable?: true, allow_nil?: false
  end

  actions do
    defaults [:read, :destroy, create: :*, update: :*]
  end
end

defmodule Seeded.Group do
  use Ash.Resource, domain: Seeded.Domain, data_layer: Ash.DataLayer.Ets

  multitenancy do
    strategy :attribute
    attribute :org
    global? true
  end

  attributes do
    uuid_primary_key :id, writable?: true
    attribute :name, :string, public?: true
    attribute :org, :string, public?: true
  end

  actions do
    defaults [:read, :destroy, create: :*, update: :*]
  end
end

defmodule Seeded.Membership do
  use Ash.Resource, domain: Seeded.Domain, data_layer: Ash.DataLayer.Ets

  relationships do
    belongs_to :author, Seeded.Author, primary_key?: true, allow_nil?: false
    belongs_to :group, Seeded.Group, primary_key?: true, allow_nil?: false
  end

  actions do
    defaults [:read, :destroy, create: :*, update: :*]
  end
end
