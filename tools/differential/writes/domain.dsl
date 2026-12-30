# The resources of the comparison. `build.py` translates this to Elixir and to Rust.
#
# What differs between the languages or data layers is written as <name>.

embedded Detail
attributes do
  attribute :key, :integer, primary_key?: true, allow_nil?: false, public?: true, default: <next_id>
  attribute :label, :string, public?: true, allow_nil?: false, constraints: [max_length: 5]
  attribute :size, :integer, public?: true, default: 1, constraints: [min: 0]
  attribute :note, :string, public?: true, update_default: <touched>
end
actions do
  create :create do
    primary? true
    accept [:key, :label, :size, :note]
  end
  update :update do
    primary? true
    accept [:label, :size, :note]
  end
  destroy :destroy do
    primary? true
    validate attribute_does_not_equal(:label, "keep"), message: "can not be removed"
  end
end
validations do
  validate compare(:size, less_than: 50), message: "too big"
end

resource Group
attributes do
  attribute :id, :integer, primary_key?: true, allow_nil?: false, public?: true, writable?: true, default: <next_id>
  attribute :title, :string, public?: true, allow_nil?: false, constraints: [min_length: 2]
  attribute :size, :integer, public?: true, default: 0
end
relationships do
  has_many :items, Item, public?: true
end
identities do
  identity :title, [:title]<check>
end
actions do
  read :read do
    primary? true
  end
  create :create do
    primary? true
    accept :*
  end
  update :update do
    primary? true
    accept [:title, :size]
    require_atomic? false
  end
  update :update_alt do
    accept [:size]
    change increment(:size, amount: 10)
    require_atomic? false
  end
  destroy :destroy do
    primary? true
  end
  destroy :cascade do
    change cascade_destroy(:items, return_notifications?: true)
  end
  destroy :cascade_before do
    change cascade_destroy(:items, after_action?: false, action: :soft)
  end
  destroy :cascade_quiet do
    require_atomic? false
    change cascade_destroy(:items)
  end
  update :cascade_update do
    accept [:size]
    argument :qty, :integer
    change cascade_update(:items, copy_inputs: [:qty], return_notifications?: true, action: :update_loose)
  end
  update :manage do
    accept [:title, :size]
    require_atomic? false
    change <Manage>
  end
  create :create_manage do
    accept [:id, :title, :size]
    change <Manage>
  end
end

resource Profile
attributes do
  attribute :id, :integer, primary_key?: true, allow_nil?: false, public?: true, writable?: true, default: <next_id>
  attribute :bio, :string, public?: true, constraints: [max_length: 8]
end
relationships do
  belongs_to :item, Item, public?: true, attribute_type: :integer
end
actions do
  read :read do
    primary? true
  end
  create :create do
    primary? true
    accept :*
  end
  update :update do
    primary? true
    accept [:bio, :item_id]
    require_atomic? false
  end
  destroy :destroy do
    primary? true
  end
end

resource Note
attributes do
  attribute :id, :integer, primary_key?: true, allow_nil?: false, public?: true, writable?: true, default: <next_id>
  attribute :body, :string, public?: true, allow_nil?: false, constraints: [min_length: 2, max_length: 8]
  attribute :pos, :integer, public?: true
  attribute :state, :atom, public?: true, default: :open, constraints: [one_of: [:open, :done, :gone]]
end
relationships do
  belongs_to :item, Item, public?: true, attribute_type: :integer
end
identities do
  identity :body, [:body]<check>
end
validations do
  validate attribute_does_not_equal(:body, "bad"), message: "is bad"
end
actions do
  read :read do
    primary? true
  end
  read :open do
    filter expr(state == :open)
  end
  create :create do
    primary? true
    accept :*
  end
  create :create_alt do
    accept [:id, :body, :pos]
    change set_attribute(:state, :done)
  end
  update :update do
    primary? true
    accept [:body, :pos, :state, :item_id]
    require_atomic? false
  end
  update :update_alt do
    accept [:pos, :item_id]
    change set_attribute(:state, :done)
    require_atomic? false
  end
  update :update_strict do
    accept [:pos]
    require_atomic? false
    validate present(:pos)
  end
  destroy :destroy do
    primary? true
  end
  destroy :soft do
    soft? true
    change set_attribute(:state, :gone)
  end
end

resource Label
attributes do
  attribute :id, :integer, primary_key?: true, allow_nil?: false, public?: true, writable?: true, default: <next_id>
  attribute :name, :string, public?: true, allow_nil?: false, constraints: [min_length: 2]
  attribute :hidden, :boolean, public?: true, default: false
end
identities do
  identity :name, [:name]<check>
end
relationships do
  many_to_many :items, Item do
    public? true
    through ItemLabel
    source_attribute_on_join_resource :label_id
    destination_attribute_on_join_resource :item_id
  end
end
actions do
  read :read do
    primary? true
  end
  read :visible do
    filter expr(hidden == false)
  end
  create :create do
    primary? true
    accept :*
  end
  create :create_hidden do
    accept [:id, :name]
    change set_attribute(:hidden, true)
  end
  update :update do
    primary? true
    accept [:name, :hidden]
    require_atomic? false
  end
  update :hide do
    accept []
    change set_attribute(:hidden, true)
    require_atomic? false
  end
  destroy :destroy do
    primary? true
  end
end

resource ItemLabel
attributes do
  attribute :weight, :integer, public?: true, default: 1, constraints: [max: 50]
end
relationships do
  belongs_to :item, Item, primary_key?: true, allow_nil?: false, public?: true, attribute_type: :integer
  belongs_to :label, Label, primary_key?: true, allow_nil?: false, public?: true, attribute_type: :integer
end
actions do
  read :read do
    primary? true
  end
  create :create do
    primary? true
    accept :*
  end
  create :create_heavy do
    accept [:item_id, :label_id]
    change set_attribute(:weight, 40)
  end
  update :update do
    primary? true
    accept [:weight]
    require_atomic? false
  end
  update :update_heavy do
    accept []
    change set_attribute(:weight, 45)
  end
  destroy :destroy do
    primary? true
  end
  destroy :destroy_alt do
    change <Single "destroy_alt">
    require_atomic? false
  end
end

resource Item
attributes do
  attribute :id, :integer, primary_key?: true, allow_nil?: false, public?: true, writable?: true, default: <next_id>
  attribute :name, :string, public?: true, allow_nil?: false, constraints: [min_length: 2, max_length: 12]
  attribute :code, :ci_string, public?: true
  attribute :kind, :atom, public?: true, default: :a, constraints: [one_of: [:a, :b, :c]]
  attribute :qty, :integer, public?: true, default: 0, constraints: [min: 0, max: 100]
  attribute :price, :decimal, public?: true, constraints: [min: 0]
  attribute :ratio, :float, public?: true, constraints: [max: 10.5]
  attribute :active, :boolean, public?: true, allow_nil?: false, default: true
  attribute :day, :date, public?: true
  attribute :at, :utc_datetime, public?: true
  attribute :tags, {:array, :string}, public?: true, default: [], constraints: [max_length: 3, items: [max_length: 5]]
  attribute :meta, :map, public?: true
  attribute :detail, Detail, public?: true
  attribute :details, {:array, Detail}, public?: true
  attribute :choice, :union, public?: true, constraints: [types: [text: [type: :string, constraints: [max_length: 4]], number: [type: :integer, constraints: [min: 5]], detail: [type: Detail, tag: :kind, tag_value: :detail, cast_tag?: false]]]
  attribute :secret, :string, public?: true, sensitive?: true, constraints: [min_length: 3]
  attribute :version, :integer, allow_nil?: false, default: 1
  attribute :touched, :integer, default: 0, update_default: <seven>, match_other_defaults?: true
  attribute :internal, :string
  attribute :archived, :boolean, allow_nil?: false, default: false
  update_timestamp :updated_at
end
relationships do
  belongs_to :group, Group, public?: true, attribute_type: :integer
  has_many :notes, Note, public?: true
  has_one :profile, Profile, public?: true
  many_to_many :labels, Label do
    public? true
    through ItemLabel
    source_attribute_on_join_resource :item_id
    destination_attribute_on_join_resource :label_id
  end
end
calculations do
  calculate :shout, :string, expr(name <> "!"), public?: true
end
aggregates do
  count :note_count, :notes, public?: true
end
identities do
  identity :code, [:code]<check>
  identity :name_in_group, [:name, :group_id], eager_check_with: <Domain>, message: "taken in this group"<and_check>
  identity :active_day, [:day], where: expr(active), field_names: [:day, :active]<check>
end
actions do
  read :read do
    primary? true
    pagination keyset?: true, required?: false
  end
  read :active do
    filter expr(active == true)
    pagination keyset?: true, required?: false
  end
  read :paged do
    pagination offset?: true, required?: false
  end

  create :create do
    primary? true
    accept :*
  end
  create :create_limited do
    accept [:id, :name, :qty, :price]
    require_attributes [:price]
    allow_nil_input [:name]
    skip_unknown_inputs [:junk, "junk"]
    change set_new_attribute(:name, "unnamed")
    change set_attribute(:internal, <fixed_name>)
  end
  create :create_args do
    accept [:id, :name]
    argument :amount, :integer, allow_nil?: false, constraints: [min: 1]
    argument :label, :string, default: "dflt"
    argument :flag, :boolean, public?: false
    argument :list, {:array, :integer}, constraints: [min_length: 1]
    change set_attribute(:qty, arg(:amount))
    change set_attribute(:internal, arg(:label), set_when_nil?: false)
    change set_attribute(:active, arg(:flag), set_when_nil?: false)
    validate argument_does_not_equal(:amount, 13)
    validate argument_does_not_equal(:label, "x"), where: [argument_in(:label, ["x", "z"])]
  end
  create :upsert_code do
    accept :*
    upsert? true
    upsert_identity :code
    upsert_fields [:qty, :kind]
  end
  create :upsert_condition do
    accept :*
    upsert? true
    upsert_identity :code
    upsert_fields [:qty, :name]
    upsert_condition expr(active)
  end
  create :upsert_skipped do
    accept :*
    upsert? true
    upsert_identity :code
    upsert_fields {:replace_all_except, [:id, :version]}
    upsert_condition expr(qty < 50)
    return_skipped_upsert? true
  end
  create :upsert_atomic do
    accept :*
    upsert? true
    upsert_identity :code
    upsert_fields [:qty]
    change atomic_set(:internal, expr("a" <> "b"))
    change atomic_update(:qty, expr(qty + 5))
  end
  create :create_hooks do
    accept :*
    change <Hooks "one">
    change <Batch "two">
    change <Hooks "three">
  end
  create :create_traced do
    accept :*
    change <All "all">
    change <Single "single">
    change <Batch "batch">
    change <AfterBatch "afterbatch">
    validate <Check "check">
    validate <CheckBatch "checkbatch">
    validate <Check "before">, before_action?: true
    validate <Check "valid">, only_when_valid?: true
  end
  create :create_no_transaction do
    accept :*
    transaction? false
    change <Hooks "one">
  end
  create :create_manual do
    accept :*
    manual <ManualCreate "m">
    change <Hooks "one">
  end
  create :create_manual_bulk do
    accept :*
    manual <ManualBulkCreate "m">
    change <Batch "two">
  end
  create :create_select do
    accept :*
    action_select [:name, :qty]
    change <LateHooks "late">
  end
  create :create_handled do
    accept :*
    error_handler <handle_error>
    change <Hooks "one">
  end
  create :create_manage do
    accept :*
    change <Manage>
  end
  create :create_related do
    accept :*
    argument :notes, {:array, :map}
    argument :labels, {:array, :map}
    argument :profile, :map
    argument :group, :map
    change manage_relationship(:notes, type: :direct_control)
    change manage_relationship(:labels, type: :append_and_remove, use_identities: [:name], on_no_match: :create)
    change manage_relationship(:profile, type: :create)
    change manage_relationship(:group, type: :append)
  end
  create :create_builtin_hooks do
    accept :*
    change before_action(<on_before_action>)
    change after_action(<on_after_action>)
    change before_transaction(<on_before_transaction>)
    change after_transaction(<on_after_transaction>)
    change load([:note_count])
  end

  update :update do
    primary? true
    accept [:name, :code, :kind, :qty, :price, :ratio, :active, :day, :at, :tags, :meta, :choice, :secret, :group_id]
  end
  update :update_deep do
    accept [:detail, :details, :name]
  end
  update :update_loose do
    accept :*
    require_atomic? false
  end
  update :update_upgrade do
    accept :*
    require_atomic? false
    atomic_upgrade? true
    atomic_upgrade_with :active
  end
  update :bump do
    accept []
    argument :by, :integer, default: 1
    change atomic_update(:qty, expr(qty + ^arg(:by)))
  end
  update :increment do
    accept [:name]
    change increment(:qty, amount: 30, overflow_limit: 60)
  end
  update :lock do
    accept [:name, :qty]
    change optimistic_lock(:version)
  end
  update :lock_loose do
    accept [:name, :qty]
    require_atomic? false
    change optimistic_lock(:version)
  end
  update :only_active do
    accept [:name, :qty]
    change filter(expr(active == true))
  end
  update :update_args do
    accept [:name]
    argument :amount, :integer, allow_nil?: false, constraints: [min: 1]
    argument :label, :string
    change set_attribute(:qty, arg(:amount))
    change set_attribute(:internal, arg(:label), set_when_nil?: false)
    validate argument_does_not_equal(:amount, 13)
    validate argument_does_not_equal(:label, "x"), where: [argument_in(:label, ["x", "z"])]
  end
  update :update_hooks do
    accept :*
    require_atomic? false
    change <Hooks "one">
    change <Batch "two">
    change <Hooks "three">
  end
  update :update_late do
    accept [:name, :code, :kind, :qty, :price, :ratio, :active, :day, :at, :tags, :meta, :choice, :secret, :group_id]
    change <LateHooks "late">
    change <AfterBatch "afterbatch">
  end
  update :update_checked do
    accept [:qty]
    change <All "all">
    validate <CheckAtomic "atomic">
  end
  update :update_early do
    accept :*
    require_atomic? false
    change <EarlyHooks "early">
    change <LateHooks "late">
  end
  update :update_traced do
    accept :*
    require_atomic? false
    change <All "all">
    change <Single "single">
    change <NoBatch "nobatch">
    change <Batch "batch">
    change <AfterBatch "afterbatch">
    validate <Check "check">
    validate <CheckBatch "checkbatch">
    validate <Check "before">, before_action?: true
    validate <Check "valid">, only_when_valid?: true
  end
  update :update_not_atomic do
    accept :*
    require_atomic? false
    change <NotAtomic "not">
    change <Atomic "set">
  end
  update :update_no_transaction do
    accept :*
    require_atomic? false
    transaction? false
    change <Hooks "one">
  end
  update :update_manual do
    accept :*
    manual <ManualUpdate "m">
    change <Hooks "one">
  end
  update :update_manual_bulk do
    accept :*
    manual <ManualBulkUpdate "m">
    change <Batch "two">
  end
  update :update_handled do
    accept :*
    require_atomic? false
    error_handler <handle_error>
    change <Hooks "one">
  end
  update :update_min_atomic do
    accept [:name, :code, :kind, :qty, :active]
    minimum_bulk_strategy :atomic
    change <LateHooks "late">
  end
  update :update_min_stream do
    accept [:name, :code, :kind, :qty, :active]
    minimum_bulk_strategy :stream
    require_atomic? false
    change <Batch "min">
  end
  update :update_batches do
    accept [:name, :code, :kind, :qty, :price, :ratio, :active, :day, :at, :tags, :meta, :choice, :secret, :group_id]
    minimum_bulk_strategy :atomic_batches
    change <LateHooks "late">
  end
  update :update_select do
    accept [:name, :code, :kind, :qty, :price, :ratio, :active, :day, :at, :tags, :meta, :choice, :secret, :group_id]
    action_select [:name, :qty]
    change <LateHooks "late">
  end
  update :manage do
    accept :*
    require_atomic? false
    change <Manage>
  end
  update :relate do
    accept :*
    require_atomic? false
    argument :notes, {:array, :map}
    argument :labels, {:array, :map}
    argument :profile, :map
    argument :group, :map
    change manage_relationship(:notes, type: :direct_control)
    change manage_relationship(:labels, type: :append_and_remove, use_identities: [:name], on_no_match: :create)
    change manage_relationship(:profile, type: :direct_control)
    change manage_relationship(:group, type: :append_and_remove)
  end
  update :update_builtin_hooks_loose do
    accept :*
    require_atomic? false
    change after_action(<on_after_action>)
    change after_transaction(<on_after_transaction>)
  end

  destroy :destroy do
    primary? true
  end
  destroy :destroy_loose do
    require_atomic? false
  end
  destroy :destroy_guarded do
    accept [:internal]
    argument :reason, :string, allow_nil?: false
    validate argument_does_not_equal(:reason, "no")
    validate attribute_equals(:active, true)
  end
  destroy :destroy_hooks do
    require_atomic? false
    change <Hooks "one">
    change <Batch "two">
  end
  destroy :destroy_late do
    change <LateHooks "late">
    change <All "all">
    validate <CheckAtomic "atomic">
  end
  destroy :destroy_lock do
    require_atomic? false
    change optimistic_lock(:version)
  end
  destroy :destroy_only_active do
    change filter(expr(active == true))
  end
  destroy :soft do
    soft? true
    accept [:qty]
    change set_attribute(:archived, true)
  end
  destroy :soft_loose do
    soft? true
    require_atomic? false
    accept [:qty]
    change set_attribute(:archived, true)
    change <Hooks "one">
  end
  destroy :destroy_manual do
    manual <ManualDestroy "m">
    change <Hooks "one">
  end
  destroy :destroy_manual_bulk do
    manual <ManualBulkDestroy "m">
    change <Batch "two">
  end
  destroy :destroy_cascading do
    change cascade_destroy(:notes, action: :destroy)
  end
  destroy :destroy_handled do
    require_atomic? false
    error_handler <handle_error>
    change <Hooks "one">
  end

  action :echo, :term do
    argument :value, :term
    argument :mode, :atom
    run <Echo "echo">
  end
  action :typed, :integer do
    constraints max: 100
    argument :value, :integer, allow_nil?: false, constraints: [min: 2]
    argument :mode, :atom, constraints: [one_of: [:error, :text_error, :notify, :nothing]]
    argument :detail, Detail
    validate argument_does_not_equal(:value, 13)
    run <Echo "typed">
  end
  action :struct, :struct do
    constraints instance_of: Detail
    allow_nil? true
    argument :value, Detail
    argument :mode, :atom
    run <Echo "struct">
  end
  action :hooked, :string do
    argument :value, :string
    argument :mode, :atom
    allow_nil? true
    prepare <InputHooks "one">
    prepare <InputHooks "two">
    run <Echo "hooked">
  end
  action :hooked_transaction, :string do
    transaction? true
    allow_nil? true
    argument :value, :string
    argument :mode, :atom
    prepare <InputHooks "one">
    prepare <InputHooks "two">
    run <Echo "writes">
  end
  action :effect do
    argument :value, :string, default: "x"
    argument :mode, :atom
    run <Echo "effect">
  end
end
