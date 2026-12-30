# Temporal resources, together with others.

world Temporal: Ets
world TemporalTx variant: Ets transaction_group :stories_temporal

# To the microsecond, with everything that Ash can add
resource Plan
temporal do
  attribute :valid_at
  recorded_at :written_at
end
attributes do
  attribute :id, :integer, primary_key?: true, allow_nil?: false, public?: true
  attribute :name, :string, public?: true
  attribute :price, :integer, public?: true, default: 0, constraints: [max: 1000]
  attribute :grace, :integer, public?: true
  attribute :launched_at, :utc_datetime, public?: true
  attribute :day, :date, public?: true
  create_timestamp :inserted_at
  update_timestamp :updated_at
end
relationships do
  has_many :subs, Sub, public?: true, temporal_keys: {:valid_at, :period}
  has_many :notes, Note, public?: true, temporal_keys: {:valid_at, nil}
  has_many :recent_notes, Note do
    public? true
    temporal_keys {:valid_at, nil}
    filter expr(at >= ago(40, :day))
    sort [id: :desc]
  end
  has_many :owners, Owner do
    public? true
    temporal_keys {:valid_at, nil}
    through [:subs, :owner]
  end
  has_one :top_sub, Sub do
    public? true
    temporal_keys {:valid_at, :period}
    sort [seats: :desc, id: :asc]
    from_many? true
  end
end
calculations do
  calculate :now, :utc_datetime_usec, expr(now()), public?: true
  calculate :today, :date, expr(today()), public?: true
  calculate :launched, :boolean, expr(launched_at <= now()), public?: true
  calculate :is_new, :boolean, expr(launched_at > ago(45, :day)), public?: true
  calculate :grace_start, :utc_datetime_usec, expr(ago(grace, :day)), public?: true
  calculate :soon, :utc_datetime_usec, expr(from_now(2, :week)), public?: true
  calculate :days_left, :boolean, expr(from_now(grace, :day) > launched_at), public?: true
  calculate :label, :string, expr(name <> "!"), public?: true
  calculate :seen_as_of, :utc_datetime_usec, <SeenAsOf>, public?: true
  calculate :in_days, :utc_datetime_usec, expr(from_now(^arg(:days), :day)) do
    public? true
    argument :days, :integer, allow_nil?: false
  end
  calculate :seat_price, :integer, expr(price * total_seats), public?: true
end
aggregates do
  count :sub_count, :subs, public?: true
  sum :total_seats, :subs, :seats, public?: true
  list :sub_codes, :subs, :code, public?: true, sort: [id: :asc]
  first :first_owner, [:subs, :owner], :name, public?: true, sort: [id: :asc]
  count :note_count, :notes, public?: true
  count :old_note_count, :notes do
    public? true
    filter expr(at < ago(1, :month))
  end
  exists :has_subs, :subs, public?: true
  max :last_note_at, :notes, :at, public?: true
end
actions do
  read :read do
    primary? true
    pagination keyset?: true, offset?: true, required?: false
  end
  read :launched do
    filter expr(launched_at <= now())
  end
  read :since do
    argument :days, :integer, allow_nil?: false
    filter expr(launched_at >= ago(^arg(:days), :day))
    prepare build(sort: [name: :asc])
  end
  read :seen do
    prepare <Seen, safe: true>
  end
  read :unsafe_prepare do
    prepare <Seen, safe: false>
  end
  create :create do
    primary? true
    accept [:id, :name, :price, :grace, :launched_at, :day]
  end
  create :create_stamped do
    accept [:id, :name]
    change set_attribute(:launched_at, <now>)
  end
  create :create_now do
    accept [:id, :name]
    change set_attribute(:launched_at, expr(now()))
  end
  create :create_subs do
    accept [:id, :name]
    argument :subs, {:array, :map}
    change manage_relationship(:subs, type: :create)
  end
  create :create_past do
    accept [:id, :name, :launched_at]
    validate compare(:launched_at, less_than_or_equal_to: <now>)
  end
  create :create_unsafe do
    accept [:id, :name]
    change <Touch, safe: false>
  end
  create :create_safe do
    accept [:id, :name]
    change <Touch, safe: true>
  end
  create :create_unsafe_validation do
    accept [:id, :name]
    validate <Check, safe: false>
  end
  create :create_safe_validation do
    accept [:id, :name]
    validate <Check, safe: true>
  end
  create :create_unsafe_hook do
    accept [:id, :name]
    change after_action(<after_hook/3>)
  end
  create :upsert do
    accept [:id, :name, :price]
    upsert? true
    upsert_fields [:name, :price]
  end
  create :upsert_all do
    accept [:id, :name, :price]
    upsert? true
  end
  update :update do
    primary? true
    accept [:name, :price, :grace, :launched_at, :day]
  end
  update :update_loose do
    accept [:name, :price]
    require_atomic? false
    atomic_upgrade? false
    change <Touch, safe: true>
  end
  update :raise_price do
    accept []
    argument :by, :integer, default: 1
    change atomic_update(:price, expr(price + ^arg(:by)))
  end
  update :launch do
    accept []
    change set_attribute(:launched_at, <now>)
  end
  update :launch_now do
    accept []
    change atomic_update(:launched_at, expr(now()))
  end
  update :update_new do
    accept [:name]
    change filter(expr(launched_at > ago(45, :day)))
  end
  update :update_launched do
    accept [:name]
    validate compare(:launched_at, less_than: <now>)
  end
  update :manage_subs do
    accept [:name]
    require_atomic? false
    argument :subs, {:array, :map}
    change manage_relationship(:subs, type: :direct_control)
  end
  update :update_and_load do
    accept [:name]
    change load([:label, :sub_count, :now])
  end
  update :update_unsafe do
    accept [:name]
    change <Touch, safe: false>
  end
  update :update_unsafe_loose do
    accept [:name]
    require_atomic? false
    change <Touch, safe: false>
  end
  update :cascade_seats do
    accept [:name]
    argument :seats, :integer
    require_atomic? false
    change cascade_update(:subs, copy_inputs: [:seats])
  end
  destroy :destroy do
    primary? true
  end
  destroy :destroy_loose do
    require_atomic? false
    atomic_upgrade? false
    change <Touch, safe: true>
  end
  destroy :destroy_new do
    change filter(expr(launched_at > ago(45, :day)))
  end
  destroy :cancel do
    soft? true
    change set_attribute(:name, "cancelled")
  end
  destroy :cascade do
    require_atomic? false
    change cascade_destroy(:subs)
  end
  destroy :cascade_first do
    require_atomic? false
    change cascade_destroy(:subs, after_action?: false)
  end
  action :reveal, :term do
    run <Reveal>
  end
  action :reveal_unsafe, :term do
    prepare <Seen, safe: false>
    run <Reveal>
  end
end

# To the second, declared by hand
resource Sub
temporal do
  attribute :period
end
attributes do
  attribute :id, :integer, primary_key?: true, allow_nil?: false, public?: true
  attribute :seats, :integer, public?: true, allow_nil?: false, default: 1, constraints: [min: 0]
  attribute :code, :string, public?: true
  attribute :period, :range do
    allow_nil? false
    constraints [inner_type: :datetime, inner_constraints: [precision: :second], lower: [inclusive?: true], upper: [inclusive?: false]]
  end
end
relationships do
  belongs_to :plan, Plan, public?: true, attribute_type: :integer, temporal_keys: {:period, :valid_at}
  belongs_to :owner, Owner, public?: true, attribute_type: :integer, temporal_keys: {:period, nil}
  has_many :sub_labels, SubLabel, public?: true, temporal_keys: {:period, :valid_at}
  many_to_many :labels, Label do
    public? true
    through SubLabel
    join_relationship :sub_labels
    source_attribute_on_join_resource :sub_id
    destination_attribute_on_join_resource :label_id
  end
end
calculations do
  calculate :plan_name, :string, expr(plan.name), public?: true
  calculate :cost, :integer, expr(plan.price * seats), public?: true
end
aggregates do
  count :label_count, :labels, public?: true
  list :label_names, :labels, :name, public?: true, sort: [name: :asc]
  first :plan_label, :plan, :name, public?: true
end
identities do
  identity :code, [:code], pre_check_with: Domain
end
actions do
  read :read do
    primary? true
    pagination keyset?: true, required?: false
  end
  create :create do
    primary? true
    accept [:id, :seats, :code, :plan_id, :owner_id]
  end
  create :upsert_code do
    accept [:id, :seats, :code, :plan_id]
    upsert? true
    upsert_identity :code
    upsert_fields [:seats]
  end
  update :update do
    primary? true
    accept [:seats, :code, :plan_id, :owner_id]
    require_atomic? false
  end
  update :add_seats do
    accept []
    change increment(:seats, amount: 2)
  end
  update :label do
    accept []
    require_atomic? false
    argument :labels, {:array, :integer}
    change manage_relationship(:labels, type: :append_and_remove)
  end
  destroy :destroy do
    primary? true
  end
end

resource Label
temporal do
  strategy :context
  attribute :valid_at
end
attributes do
  attribute :id, :integer, primary_key?: true, allow_nil?: false, public?: true
  attribute :name, :string, public?: true
end
actions do
  defaults [:read, :destroy, create: [:id, :name], update: [:name]]
end

resource SubLabel
temporal do
  strategy :context
  attribute :valid_at
end
relationships do
  belongs_to :sub, Sub, primary_key?: true, allow_nil?: false, public?: true, attribute_type: :integer, temporal_keys: {:valid_at, :period}
  belongs_to :label, Label, primary_key?: true, allow_nil?: false, public?: true, attribute_type: :integer, temporal_keys: {:valid_at, :valid_at}
end
actions do
  defaults [:read, :destroy, create: :*, update: []]
end

# Not temporal
resource Owner
attributes do
  attribute :id, :integer, primary_key?: true, allow_nil?: false, public?: true
  attribute :name, :string, public?: true
  attribute :joined_at, :utc_datetime, public?: true
  create_timestamp :inserted_at
end
relationships do
  has_many :subs, Sub, public?: true, temporal_keys: {nil, :period}
end
calculations do
  calculate :is_member, :boolean, expr(joined_at <= now()), public?: true
  calculate :seen_as_of, :utc_datetime_usec, <SeenAsOf>, public?: true
end
aggregates do
  count :sub_count, :subs, public?: true
  sum :seats, :subs, :seats, public?: true
end
actions do
  defaults [:read, :destroy, create: [:id, :name, :joined_at], update: [:name, :joined_at]]
  read :members do
    filter expr(joined_at <= now())
  end
  read :unsafe_prepare do
    prepare <Seen, safe: false>
  end
  create :create_stamped do
    accept [:id, :name]
    change set_attribute(:joined_at, <now>)
  end
  update :stamp do
    accept []
    change set_attribute(:joined_at, <now>)
  end
  action :reveal, :term do
    run <Reveal>
  end
end

resource Note
attributes do
  attribute :id, :integer, primary_key?: true, allow_nil?: false, public?: true
  attribute :body, :string, public?: true
  attribute :at, :utc_datetime, public?: true
end
relationships do
  belongs_to :plan, Plan, public?: true, attribute_type: :integer, temporal_keys: {nil, :valid_at}
end
aggregates do
  first :plan_name, :plan, :name, public?: true
end
actions do
  defaults [:read, :destroy, create: :*, update: :*]
end

# With policies that depend on the time
resource Gated with authorizers: [Ash.Policy.Authorizer]
temporal do
  attribute :valid_at
end
attributes do
  attribute :id, :integer, primary_key?: true, allow_nil?: false, public?: true
  attribute :name, :string, public?: true
  attribute :opens_at, :utc_datetime, public?: true
  attribute :owner_id, :integer, public?: true
end
actions do
  defaults [:read, :destroy, create: :*, update: [:name]]
  update :late do
    accept [:name]
  end
  action :ping, :term do
    run <Reveal>
  end
end
policies do
  policy action_type(:read) do
    authorize_if expr(opens_at <= now())
    authorize_if expr(owner_id == ^actor(:id))
  end
  policy action_type(:create) do
    authorize_if expr(now() < ~U[2022-01-01 00:00:00Z])
  end
  policy [action_type(:update), action(:update)] do
    authorize_if expr(opens_at <= now())
  end
  policy action(:late) do
    authorize_if expr(now() >= ~U[2021-06-01 00:00:00Z])
  end
  policy action_type(:destroy) do
    authorize_if expr(name != "keep")
  end
  policy action_type(:action) do
    authorize_if expr(today() < ~D[2021-06-01])
  end
end
