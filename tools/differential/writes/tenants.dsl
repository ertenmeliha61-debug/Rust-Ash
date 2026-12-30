# Resources whose records belong to tenants.

resource Doc @ Ets Tx
multitenancy do
  strategy :attribute
  attribute :org
end
attributes do
  attribute :id, :integer, primary_key?: true, allow_nil?: false, public?: true, writable?: true, default: <next_id>
  attribute :org, :integer, public?: true
  attribute :title, :string, public?: true, allow_nil?: false, constraints: [min_length: 2]
  attribute :code, :string, public?: true
  attribute :size, :integer, public?: true, default: 0, constraints: [max: 100]
  attribute :archived, :boolean, allow_nil?: false, default: false
end
relationships do
  has_many :pages, Page, public?: true
  belongs_to :owner, Group, public?: true, attribute_type: :integer
end
identities do
  identity :title, [:title]<check>
  identity :code, [:code]<check>
end
actions do
  read :read do
    primary? true
    pagination keyset?: true, required?: false
  end
  read :all do
    multitenancy :bypass_all
  end
  create :create do
    primary? true
    accept :*
  end
  create :create_hooks do
    accept :*
    change <Hooks "one">
  end
  create :upsert_title do
    accept :*
    upsert? true
    upsert_identity :title
    upsert_fields [:size]
  end
  create :upsert_code do
    accept :*
    upsert? true
    upsert_identity :code
    upsert_fields [:size, :title]
  end
  create :create_pages do
    accept [:id, :title]
    argument :pages, {:array, :map}
    change manage_relationship(:pages, type: :create)
  end
  create :create_owned do
    accept [:id, :title]
    change relate_actor(:owner)
    change set_attribute(:size, actor(:size))
  end
  create :create_owned_or_not do
    accept [:id, :title]
    change relate_actor(:owner, allow_nil?: true)
  end
  create :create_any do
    accept :*
    multitenancy :allow_global
  end
  update :update do
    primary? true
    accept [:title, :code, :size]
  end
  update :update_any do
    accept [:title, :size]
    multitenancy :allow_global
  end
  update :update_bypass do
    accept [:title, :size]
    multitenancy :bypass
  end
  update :update_org do
    accept [:org, :title]
  end
  update :update_loose do
    accept [:title, :size]
    require_atomic? false
    change <Hooks "one">
  end
  update :update_batch do
    accept [:title, :size]
    require_atomic? false
    change <Batch "two">
  end
  update :update_pages do
    accept [:title]
    require_atomic? false
    argument :pages, {:array, :map}
    change manage_relationship(:pages, type: :direct_control)
  end
  update :own do
    accept []
    require_atomic? false
    change relate_actor(:owner)
  end
  destroy :destroy do
    primary? true
  end
  destroy :destroy_loose do
    require_atomic? false
    change <Hooks "one">
  end
  destroy :destroy_pages do
    change cascade_destroy(:pages, after_action?: false)
  end
  destroy :soft do
    soft? true
    change set_attribute(:archived, true)
  end
end

resource Page @ Ets Tx
multitenancy do
  strategy :attribute
  attribute :org
  global? true
end
attributes do
  attribute :id, :integer, primary_key?: true, allow_nil?: false, public?: true, writable?: true, default: <next_id>
  attribute :org, :integer, public?: true
  attribute :body, :string, public?: true, constraints: [max_length: 5]
end
relationships do
  belongs_to :doc, Doc, public?: true, attribute_type: :integer
end
identities do
  identity :body, [:body], all_tenants?: true<check>
end
actions do
  read :read do
    primary? true
    pagination keyset?: true, required?: false
  end
  read :all do
    multitenancy :bypass_all
  end
  create :create do
    primary? true
    accept :*
  end
  create :upsert_body do
    accept :*
    upsert? true
    upsert_identity :body
    upsert_fields [:org]
  end
  update :update do
    primary? true
    accept [:body]
    require_atomic? false
  end
  update :update_atomic do
    accept [:body]
  end
  destroy :destroy do
    primary? true
  end
end

resource Memo @ Ets Tx
multitenancy do
  strategy :context
end
attributes do
  attribute :id, :integer, primary_key?: true, allow_nil?: false, public?: true, writable?: true, default: <next_id>
  attribute :text, :string, public?: true, allow_nil?: false
  attribute :size, :integer, public?: true, default: 0
end
identities do
  identity :text, [:text]<check>
end
actions do
  read :read do
    primary? true
    pagination keyset?: true, required?: false
  end
  create :create do
    primary? true
    accept :*
  end
  create :upsert_text do
    accept :*
    upsert? true
    upsert_identity :text
    upsert_fields [:size]
  end
  update :update do
    primary? true
    accept [:text, :size]
  end
  update :update_loose do
    accept [:text, :size]
    require_atomic? false
    change <Hooks "one">
  end
  destroy :destroy do
    primary? true
  end
  destroy :destroy_loose do
    require_atomic? false
    change <Hooks "one">
  end
end
