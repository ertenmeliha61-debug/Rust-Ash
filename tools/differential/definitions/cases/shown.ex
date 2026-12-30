# Resources whose records, queries, changesets and inputs are shown.
defmodule Shown.Domain do
  use Ash.Domain, validate_config_inclusion?: false

  resources do
    allow_unregistered? true
  end
end

defmodule Shown.Address do
  use Ash.Resource, data_layer: :embedded

  attributes do
    attribute :street, :string, public?: true
    attribute :door_code, :string, sensitive?: true
  end
end

defmodule Shown.Author do
  use Ash.Resource, domain: Shown.Domain, data_layer: Ash.DataLayer.Ets

  attributes do
    uuid_primary_key :id
    attribute :name, :string, public?: true, allow_nil?: false
    attribute :age, :integer, public?: true
    attribute :admin?, :boolean, public?: true, default: false
    attribute :password, :string, sensitive?: true
    attribute :address, Shown.Address, public?: true
    attribute :tags, {:array, :string}, public?: true
    attribute :data, :map
  end

  relationships do
    has_many :posts, Shown.Post, public?: true
    has_one :best_post, Shown.Post, sort: [score: :desc]
  end

  calculations do
    calculate :shout, :string, expr(name <> "!"), public?: true
    calculate :greeting, :string, expr(^arg(:salute) <> name) do
      public? true
      argument :salute, :string, default: "Hello "
    end
    calculate :hidden, :string, expr(password), sensitive?: true
  end

  aggregates do
    count :post_count, :posts, public?: true
    first :first_title, :posts, :title, public?: true
  end

  actions do
    defaults [:read, :destroy, create: :*, update: :*]

    read :search do
      argument :min, :integer
      argument :secret, :string, sensitive?: true
      argument :limit, :integer, default: 5
      pagination offset?: true, keyset?: true, required?: false
      filter expr(age > ^arg(:min))
    end

    create :register do
      accept [:name, :password]
      argument :code, :string, sensitive?: true
      argument :posts, {:array, :map}
      change manage_relationship(:posts, type: :create)
    end

    update :rename do
      require_atomic? false
      accept [:name]
      argument :why, :string, allow_nil?: false
    end
  end
end

defmodule Shown.Post do
  use Ash.Resource, domain: Shown.Domain, data_layer: Ash.DataLayer.Ets

  resource do
    hide_inspect_fields [:body]
  end

  multitenancy do
    strategy :attribute
    attribute :org
    global? true
  end

  attributes do
    integer_primary_key :id
    attribute :title, :string, public?: true
    attribute :body, :string, public?: true
    attribute :score, :decimal, public?: true
    attribute :org, :string, public?: true
    timestamps public?: true
  end

  relationships do
    belongs_to :author, Shown.Author, public?: true, attribute_writable?: true
  end

  actions do
    defaults [:read, :destroy, create: :*, update: :*]

    action :count_words, :integer do
      argument :text, :string, allow_nil?: false
      argument :secret, :string, sensitive?: true
      run fn _, _ -> {:ok, 1} end
    end
  end
end

defmodule Shown.Few do
  use Ash.Resource, domain: Shown.Domain, data_layer: Ash.DataLayer.Ets

  resource do
    show_inspect_fields [:name, :secret, :b]
  end

  attributes do
    uuid_primary_key :id
    attribute :name, :string, public?: true
    attribute :a, :string, public?: true
    attribute :b, :atom, constraints: [one_of: [:x, :y]]
    attribute :secret, :string, sensitive?: true
  end

  actions do
    defaults [:read, :destroy, create: :*, update: :*]
  end
end
