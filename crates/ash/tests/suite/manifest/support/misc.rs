use super::*;

resource! {
    pub EmptyResource, domain: Application, data_layer: Ets;
    ets { private? true }
    attributes { uuid_primary_key :id, public?: false }
    actions { defaults [:read] }
}
resource! {
    pub NoRelationshipsResource, domain: Application, data_layer: Ets;
    ets { private? true }
    attributes {
        uuid_primary_key :id
        attribute :name, :string, public?: true
    }
    actions { defaults [:read] }
}
resource! {
    pub MapFieldResource, domain: Application, data_layer: Ets;
    ets { private? true }
    attributes {
        uuid_primary_key :id
        attribute :metadata, CustomMetadata, public?: true
    }
    actions {
        default_accept :*
        defaults [:read, :destroy, create: :*, update: :*]
    }
}
resource! {
    pub NotExposed, domain: Application, data_layer: Ets, primary_read_warning?: false;
    ets { private? true }
    attributes {
        uuid_primary_key :id
        attribute :name, :string, allow_nil?: false, public?: true
        attribute :email, :string, allow_nil?: false, public?: true
    }
    relationships { belongs_to :todo, Todo, public?: true }
    actions {
        defaults [:read]
        create :create { accept [:email, :name] }
        update :update { accept [:name] }
        destroy :destroy { accept [] }
    }
}
resource! {
    /// The fields of its actions are nested in maps and arrays.
    pub NestedMapResource, domain: Application, data_layer: Ets;
    ets { private? true }
    attributes { uuid_primary_key :id }
    actions {
        defaults [:read, :destroy]
        action :list_users_map, :map {
            constraints fields: [
                results: [
                    type: {:array, :map},
                    constraints: [
                        items: [
                            fields: [
                                id: [type: :string],
                                email: [type: :string],
                                first_name: [type: :string, allow_nil?: true],
                                last_name: [type: :string, allow_nil?: true],
                                phone: [type: :string, allow_nil?: true],
                                is_admin: [type: :boolean, allow_nil?: true],
                                confirmed_at: [type: :utc_datetime_usec, allow_nil?: true],
                                inserted_at: [type: :utc_datetime_usec]
                            ]
                        ]
                    ]
                ],
                total_count: [type: :integer]
            ]
            run |_input, _context| Ok(map! {})
        }
        action :get_metrics, :map {
            constraints fields: [
                total: [type: :integer],
                last_week: [type: :integer],
                last_month: [type: :integer],
                last_year: [type: :integer]
            ]
            run |_input, _context| Ok(map! {})
        }
        action :get_nested_stats, :map {
            constraints fields: [
                user_stats: [
                    type: :map,
                    constraints: [
                        fields: [
                            active_users: [type: :integer],
                            new_signups: [type: :integer],
                            churn_rate: [type: :float]
                        ]
                    ]
                ],
                content_stats: [
                    type: :map,
                    constraints: [
                        fields: [
                            total_posts: [type: :integer],
                            posts_this_week: [type: :integer],
                            avg_engagement_rate: [type: :float]
                        ]
                    ]
                ]
            ]
            run |_input, _context| Ok(map! {})
        }
    }
}
resource! {
    pub Subscription, domain: Application, data_layer: Ets;
    ets { private? true }
    identities {
        identity :by_user_and_status, [:user_id, :is_active?], pre_check_with: Application
    }
    attributes {
        integer_primary_key :id
        attribute :user_id, :uuid, allow_nil?: false, public?: true
        attribute :plan, :string, allow_nil?: false, public?: true
        attribute :is_active?, :boolean, default: true, public?: true
        attribute :is_trial?, :boolean, default: false, public?: true
    }
    actions {
        defaults [:read, :destroy]
        read :get_by_id { get_by :id }
        create :create { accept [:user_id, :plan, :is_active?, :is_trial?] }
        update :update { accept [:plan, :is_active?, :is_trial?] }
    }
}
resource! {
    pub TenantSetting, domain: Application, data_layer: Ets;
    ets { private? true }
    attributes {
        attribute :tenant_id, :uuid, allow_nil?: false, public?: true, primary_key?: true
        attribute :setting_key, :string, allow_nil?: false, public?: true, primary_key?: true
        attribute :value, :string, allow_nil?: false, public?: true
        attribute :description, :string, public?: true
    }
    actions {
        defaults [:read, :destroy]
        create :create { accept [:tenant_id, :setting_key, :value, :description] }
        update :update { accept [:value, :description] }
    }
}
