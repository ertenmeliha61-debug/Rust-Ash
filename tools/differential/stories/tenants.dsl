# Resources with every way to belong to a tenant, related to each other.

world Tenants: Ets
world TenantsTx variant: Ets transaction_group :stories_tenants
world TenantsMnesia variant: Mnesia

# Records of this one are tenants, too
resource Org @ Ets
ex: defimpl Ash.ToTenant do
ex:   def to_tenant(org, resource), do: Q.Support.Fun.org_to_tenant(org, resource)
ex: end
attributes do
  attribute :id, :integer, primary_key?: true, allow_nil?: false, public?: true
  attribute :name, :string, public?: true
end
relationships do
  has_many :shops, Shop, public?: true
  has_many :memos, Memo, public?: true
end
aggregates do
  count :shop_count, :shops, public?: true
end
actions do
  defaults [:read, :destroy, create: :*, update: :*]
end

# By an attribute, always
resource Shop
multitenancy do
  strategy :attribute
  attribute :org_id
end
attributes do
  attribute :id, :integer, primary_key?: true, allow_nil?: false, public?: true
  attribute :name, :string, public?: true
  attribute :size, :integer, public?: true, default: 1
end
relationships do
  belongs_to :org, Org, public?: true, attribute_type: :integer
  has_many :items, Item, public?: true
  has_many :docs, Doc, public?: true
  has_many :memos, Memo, public?: true
  has_many :item_tags, Tag, public?: true, through: [:items, :tags]
  has_many :any_items, Item, public?: true, read_action: :any
  has_many :bypassed_items, Item, public?: true, read_action: :bypass_all
  has_many :same_name, Shop do
    public? true
    no_attributes? true
    filter expr(name == parent(name) and id != parent(id))
  end
  many_to_many :tags, Tag do
    public? true
    through ShopTag
    source_attribute_on_join_resource :shop_id
    destination_attribute_on_join_resource :tag_id
  end
end
identities do
  identity :name, [:name], pre_check_with: Domain
end
calculations do
  calculate :label, :string, expr(name <> "!"), public?: true
  calculate :mine, :boolean, expr(org_id == ^tenant()), public?: true
  calculate :tenant, :string, <SeenTenant>, public?: true
  calculate :free, :string, expr(name <> "?"), public?: true, multitenancy: :allow_global
  calculate :seen_free, :string, <SeenTenant>, public?: true, multitenancy: :bypass
  calculate :seen_all, :string, <SeenTenant>, public?: true, multitenancy: :bypass_all
end
aggregates do
  count :item_count, :items, public?: true
  count :any_item_count, :any_items, public?: true
  sum :item_price, :items, :price, public?: true
  list :item_names, :items, :name, public?: true, sort: [id: :asc]
  count :doc_count, :docs, public?: true
  first :doc_title, :docs, :title, public?: true, sort: [id: :asc]
  count :memo_count, :memos, public?: true
  list :tag_names, :tags, :name, public?: true, sort: [name: :asc]
  exists :has_pages, [:docs, :pages], public?: true
  count :same_name_count, :same_name, public?: true
  count :all_item_count, :items do
    public? true
    multitenancy :bypass
  end
end
actions do
  default_accept :*
  read :read do
    primary? true
    pagination keyset?: true, offset?: true, required?: false
  end
  read :any do
    multitenancy :allow_global
  end
  read :bypass do
    multitenancy :bypass
  end
  read :bypass_all do
    multitenancy :bypass_all
  end
  read :mine do
    filter expr(org_id == ^tenant())
  end
  create :create do
    primary? true
  end
  create :create_any do
    multitenancy :allow_global
  end
  create :create_bypass do
    multitenancy :bypass
  end
  create :create_bypass_all do
    multitenancy :bypass_all
  end
  create :upsert do
    upsert? true
    upsert_fields [:name, :size]
  end
  create :upsert_name do
    upsert? true
    upsert_identity :name
    upsert_fields [:size]
  end
  create :create_items do
    argument :items, {:array, :map}
    argument :docs, {:array, :map}
    argument :tags, {:array, :map}
    change manage_relationship(:items, type: :direct_control)
    change manage_relationship(:docs, type: :create)
    change manage_relationship(:tags, type: :append_and_remove, on_no_match: :create)
  end
  create :create_bypass_items do
    multitenancy :bypass
    argument :items, {:array, :map}
    change manage_relationship(:items, type: :create)
  end
  create :create_seen do
    change set_attribute(:name, tenant())
  end
  update :update do
    primary? true
  end
  update :update_any do
    multitenancy :allow_global
  end
  update :update_bypass do
    multitenancy :bypass
  end
  update :update_bypass_all do
    multitenancy :bypass_all
    change set_attribute(:size, 9)
  end
  update :update_loose do
    require_atomic? false
    atomic_upgrade? false
  end
  update :count_items do
    accept []
    change atomic_update(:size, expr(item_count + 1))
  end
  update :update_items do
    require_atomic? false
    argument :items, {:array, :map}
    argument :docs, {:array, :map}
    argument :tags, {:array, :integer}
    change manage_relationship(:items, type: :direct_control)
    change manage_relationship(:docs, type: :direct_control)
    change manage_relationship(:tags, type: :append_and_remove)
  end
  update :cascade_size do
    require_atomic? false
    accept [:size]
    argument :price, :integer
    change cascade_update(:items, copy_inputs: [:price])
  end
  destroy :destroy do
    primary? true
  end
  destroy :destroy_any do
    multitenancy :allow_global
  end
  destroy :destroy_bypass do
    multitenancy :bypass
  end
  destroy :destroy_loose do
    require_atomic? false
    atomic_upgrade? false
  end
  destroy :cascade do
    require_atomic? false
    change cascade_destroy(:items, after_action?: false)
    change cascade_destroy(:docs)
  end
  action :reveal, :term do
    run <RevealTenant>
  end
end

# By an attribute with another form, or without a tenant
resource Item
multitenancy do
  strategy :attribute
  attribute :owner
  global? true
  ex: parse_attribute {Q.Support.Fun, :parse_owner, []}
  ex: tenant_from_attribute {Q.Support.Fun, :owner_to_tenant, []}
  rs: parse_attribute parse_owner
  rs: tenant_from_attribute owner_to_tenant
end
attributes do
  attribute :id, :integer, primary_key?: true, allow_nil?: false, public?: true
  attribute :name, :string, public?: true
  attribute :price, :integer, public?: true
  attribute :owner, :string, public?: true
end
relationships do
  belongs_to :shop, Shop, public?: true, attribute_type: :integer
  many_to_many :tags, Tag do
    public? true
    through ItemTag
    source_attribute_on_join_resource :item_id
    destination_attribute_on_join_resource :tag_id
  end
end
identities do
  identity :name, [:name], pre_check_with: Domain, all_tenants?: true
end
calculations do
  calculate :shop_name, :string, expr(shop.name), public?: true
  calculate :seen_tenant, :string, expr(^tenant()), public?: true
end
aggregates do
  first :shop_label, :shop, :name, public?: true
  count :tag_count, :tags, public?: true
end
actions do
  default_accept :*
  defaults [:read, :destroy, create: :*, update: :*]
  read :any do
    multitenancy :allow_global
  end
  read :bypass do
    multitenancy :bypass
  end
  read :bypass_all do
    multitenancy :bypass_all
  end
  create :upsert do
    upsert? true
    upsert_fields [:price]
  end
  create :upsert_name do
    upsert? true
    upsert_identity :name
    upsert_fields [:price, :owner]
  end
  update :update_loose do
    require_atomic? false
  end
  update :update_bypass do
    multitenancy :bypass
  end
end

# In a place of its own for each tenant
resource Doc @ Ets
multitenancy do
  strategy :context
end
attributes do
  attribute :id, :integer, primary_key?: true, allow_nil?: false, public?: true
  attribute :title, :string, public?: true
end
relationships do
  belongs_to :shop, Shop, public?: true, attribute_type: :integer
  has_many :pages, Page, public?: true
  has_many :memos, Memo, public?: true
end
identities do
  identity :title, [:title], pre_check_with: Domain
end
calculations do
  calculate :shop_name, :string, expr(shop.name), public?: true
  calculate :tenant, :string, <SeenTenant>, public?: true
end
aggregates do
  count :page_count, :pages, public?: true
  first :shop_label, :shop, :name, public?: true
  list :memo_texts, :memos, :text, public?: true, sort: [id: :asc]
end
actions do
  default_accept :*
  defaults [:read, :destroy, create: :*, update: :*]
  read :any do
    multitenancy :allow_global
  end
  read :bypass do
    multitenancy :bypass
  end
  create :create_any do
    multitenancy :allow_global
  end
  create :upsert_title do
    upsert? true
    upsert_identity :title
    upsert_fields [:shop_id]
  end
  create :create_pages do
    argument :pages, {:array, :map}
    argument :memos, {:array, :map}
    change manage_relationship(:pages, type: :create)
    change manage_relationship(:memos, type: :create)
  end
  update :update_any do
    multitenancy :allow_global
  end
  update :update_loose do
    require_atomic? false
  end
  update :update_shop do
    require_atomic? false
    argument :shop, :map
    change manage_relationship(:shop, type: :append_and_remove, on_no_match: :create)
  end
  destroy :destroy_any do
    multitenancy :allow_global
  end
  destroy :cascade do
    require_atomic? false
    change cascade_destroy(:pages, after_action?: false)
  end
end

resource Page @ Ets
multitenancy do
  strategy :context
  global? true
end
attributes do
  attribute :id, :integer, primary_key?: true, allow_nil?: false, public?: true
  attribute :number, :integer, public?: true
end
relationships do
  belongs_to :doc, Doc, public?: true, attribute_type: :integer
  belongs_to :memo, Memo, public?: true, attribute_type: :integer
end
calculations do
  calculate :doc_title, :string, expr(doc.title), public?: true
end
actions do
  default_accept :*
  defaults [:read, :destroy, create: :*, update: :*]
end

# For everybody
resource Memo
attributes do
  attribute :id, :integer, primary_key?: true, allow_nil?: false, public?: true
  attribute :text, :string, public?: true
end
relationships do
  belongs_to :org, Org, public?: true, attribute_type: :integer
  belongs_to :shop, Shop, public?: true, attribute_type: :integer
  belongs_to :doc, Doc, public?: true, attribute_type: :integer
  has_many :pages, Page, public?: true
end
calculations do
  calculate :shop_name, :string, expr(shop.name), public?: true
end
aggregates do
  count :page_count, :pages, public?: true
  first :doc_title, :doc, :title, public?: true
end
actions do
  default_accept :*
  defaults [:read, :destroy, create: :*, update: :*]
  create :create_shop do
    argument :shop, :map
    change manage_relationship(:shop, type: :create)
  end
  read :with_shop do
    filter expr(shop.name == "A")
  end
  action :reveal, :term do
    run <RevealTenant>
  end
end

resource Tag
multitenancy do
  strategy :attribute
  attribute :org_id
end
attributes do
  attribute :id, :integer, primary_key?: true, allow_nil?: false, public?: true
  attribute :name, :string, public?: true
  attribute :org_id, :integer, public?: true
end
actions do
  default_accept :*
  defaults [:read, :destroy, create: :*, update: :*]
end

resource ShopTag
multitenancy do
  strategy :attribute
  attribute :org_id
end
attributes do
  attribute :org_id, :integer, public?: true
end
relationships do
  belongs_to :shop, Shop, primary_key?: true, allow_nil?: false, public?: true, attribute_type: :integer
  belongs_to :tag, Tag, primary_key?: true, allow_nil?: false, public?: true, attribute_type: :integer
end
actions do
  default_accept :*
  defaults [:read, :destroy, create: :*, update: :*]
end

resource ItemTag
relationships do
  belongs_to :item, Item, primary_key?: true, allow_nil?: false, public?: true, attribute_type: :integer
  belongs_to :tag, Tag, primary_key?: true, allow_nil?: false, public?: true, attribute_type: :integer
end
actions do
  default_accept :*
  defaults [:read, :destroy, create: :*, update: :*]
end
