use super::*;

resource! {
    pub User, domain: Application, data_layer: Ets, primary_read_warning?: false;
    ets { private? true }
    identities { identity :unique_email, [:email], pre_check_with: Application }
    attributes {
        uuid_primary_key :id
        attribute :name, :string, allow_nil?: false, public?: true
        attribute :email, :string, allow_nil?: false, public?: true
        attribute :active, :boolean, default: true, public?: true
        attribute :is_super_admin, :boolean, default: false, public?: true
        attribute :address_line_1, :string, allow_nil?: true, public?: true
    }
    relationships {
        has_many :comments, TodoComment, public?: true
        has_many :todos, Todo, public?: true
        has_many :posts, Post, destination_attribute: :author_id, public?: true
    }
    actions {
        defaults [:read]
        read :read_with_invalid_arg { argument :is_active?, :boolean }
        read :get_by_id { get_by :id }
        create :create { accept [:email, :name, :is_super_admin, :address_line_1] }
        update :update { accept [:name, :is_super_admin, :address_line_1] }
        update :update_me {
            description "Update the authenticated user's own information. Actor-scoped action."
            accept [:name, :address_line_1]
            require_atomic? false
            change filter(expr(id == ^actor(:id)))
        }
        destroy :destroy { accept [] }
        destroy :destroy_me {
            description "Delete the authenticated user's own account. Actor-scoped action."
            require_atomic? false
            change filter(expr(id == ^actor(:id)))
        }
    }
    calculations {
        calculate :self, :struct, Nothing {
            constraints instance_of: User
            public? true
            argument :prefix, :string, default: nil
        }
        calculate :is_active?, :boolean, expr(true), public?: true
    }
}
resource! {
    pub UserSettings, domain: Application, data_layer: Ets, primary_read_warning?: false;
    ets { private? true }
    multitenancy {
        strategy :attribute
        attribute :user_id
    }
    attributes {
        uuid_primary_key :id
        attribute :user_id, :uuid, allow_nil?: false, public?: true
        attribute :theme, :atom {
            constraints one_of: [:light, :dark, :auto]
            default :light
            public? true
        }
        attribute :language, :string {
            constraints max_length: 10
            default "en"
            public? true
        }
        attribute :notifications_enabled, :boolean, default: true, public?: true
        attribute :email_notifications, :boolean, default: true, public?: true
        attribute :timezone, :string {
            constraints max_length: 50
            default "UTC"
            public? true
        }
        attribute :date_format, :string {
            constraints max_length: 20
            default "YYYY-MM-DD"
            public? true
        }
        attribute :preferences, :map, default: %{}, public?: true
        create_timestamp :created_at, public?: true
        update_timestamp :updated_at, public?: true
    }
    relationships {
        belongs_to :user, User {
            allow_nil? false
            public? true
            attribute_writable? true
        }
    }
    actions {
        defaults [:read, :destroy]
        create :create {
            primary? true
            accept [
                :theme, :language, :notifications_enabled, :email_notifications, :timezone,
                :date_format, :preferences
            ]
            argument :user_id, :uuid, allow_nil?: false
            change manage_relationship(:user_id, :user, type: :append)
        }
        update :update {
            primary? true
            accept [
                :theme, :language, :notifications_enabled, :email_notifications, :timezone,
                :date_format, :preferences
            ]
        }
        read :get_by_user { get_by [:user_id] }
    }
}
