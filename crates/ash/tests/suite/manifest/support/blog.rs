use super::*;

new_type! { pub EmailString, subtype_of: :string }
new_type! {
    pub CustomMetadata,
    subtype_of: :map,
    constraints: [
        fields: [
            field_1: [type: :string, allow_nil?: false],
            is_active?: [type: :boolean, allow_nil?: false],
            line_2: [type: :string, allow_nil?: true]
        ]
    ]
}

resource! {
    pub Post, domain: Application, data_layer: Ets;
    ets { private? true }
    attributes {
        uuid_primary_key :id
        attribute :title, :string, allow_nil?: false, public?: true
        attribute :content, :string, public?: true
        attribute :published, :boolean, default: false, public?: true
        attribute :view_count, :integer, default: 0, public?: true
        attribute :rating, :decimal, public?: true
        attribute :published_at, :utc_datetime, public?: true
        attribute :tags, {:array, :string}, public?: true
        attribute :status, :atom {
            constraints one_of: [:draft, :published, :archived]
            public? true
        }
        attribute :metadata, :map, public?: true
        attribute :internal_code, EmailString, public?: false
    }
    relationships {
        belongs_to :author, User, public?: true
        has_many :comments, PostComment, destination_attribute: :post_id, public?: true
    }
    actions {
        defaults [:create, :read, :update, :destroy]
        update :update_internal_code {
            accept [:internal_code]
            metadata :preferences, parsing::PreferencesKeyword, allow_nil?: false
        }
        action :get_custom_metadata, parsing::Options {
            argument :metadata, CustomMetadata, allow_nil?: false
            run |_input, _context| Ok(map! { "cache_enabled_1?": true, retry_limit: 3 })
        }
    }
}
resource! {
    pub PostComment, domain: Application, data_layer: Ets;
    ets { private? true }
    attributes {
        uuid_primary_key :id
        attribute :content, :string, allow_nil?: false, public?: true
        attribute :approved, :boolean, default: false, public?: true
    }
    relationships {
        belongs_to :post, Post, public?: true
        belongs_to :author, User, public?: true
    }
    actions { defaults [:create, :read, :update, :destroy] }
}
