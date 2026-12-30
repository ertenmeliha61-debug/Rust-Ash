use super::*;
use ash::types::{AsType, StorageType, TypeResult};

enum_type! { pub TodoStatus { :pending :ongoing :finished :cancelled } }
enum_type! {
    /// Only used for an argument of a calculation.
    pub DateGrouping { :day :week :month }
}
new_type! { pub Percentage, subtype_of: :float }

macro_rules! custom_type {
    ($name:ident, $storage:ident) => {
        pub struct $name;
        impl Type for $name {
            fn name(&self) -> Atom {
                Atom::new(concat!("App.", stringify!($name)))
            }
            fn storage_type(&self, _constraints: &Keyword) -> StorageType {
                StorageType::$storage
            }
            fn cast_input(&self, value: Value, _constraints: &Keyword) -> TypeResult {
                Ok(value)
            }
            fn cast_stored(&self, value: Value, _constraints: &Keyword) -> TypeResult {
                Ok(value)
            }
            fn dump_to_native(&self, value: Value, _constraints: &Keyword) -> TypeResult {
                Ok(value)
            }
        }
        impl AsType for $name {
            fn type_ref() -> TypeRef {
                TypeRef::new(&$name)
            }
        }
    };
}
custom_type!(PriorityScore, Integer);
custom_type!(ColorPalette, Map);

typed_struct! {
    pub TodoStatistics {
        field :view_count, :integer, default: 0
        field :edit_count, :integer, default: 0
        field :completion_time_seconds, :integer
        field :difficulty_rating, :float
        field :all_completed?, :boolean
        field :performance_metrics, :map, constraints: [
            fields: [
                focus_time_seconds: [type: :integer, allow_nil?: false],
                interruption_count: [type: :integer, allow_nil?: false],
                efficiency_score: [type: :float, allow_nil?: false],
                task_complexity: [type: :string, allow_nil?: true]
            ]
        ]
    }
}
typed_struct! {
    pub TodoTimestamp {
        field :created_by, :string, allow_nil?: false, description: "Test"
        field :created_at, :utc_datetime, allow_nil?: false, description: "Test"
        field :updated_by, :string, description: "Test"
        field :updated_at, :utc_datetime, description: "Test"
    }
}

resource! {
    pub TodoMetadata, embedded: true;
    attributes {
        uuid_primary_key :id
        attribute :category, :string, public?: true, allow_nil?: false
        attribute :subcategory, :string, public?: true
        attribute :external_reference, :string,
            public?: true, constraints: [match: r"^[A-Z]{2}-\d{4}$"]
        attribute :priority_score, :integer,
            public?: true, default: 0, constraints: [min: 0, max: 100]
        attribute :estimated_hours, :float, public?: true
        attribute :budget, :decimal, public?: true
        attribute :is_urgent, :boolean, public?: true, default: false
        attribute :status, :atom,
            public?: true, constraints: [one_of: [:draft, :active, :archived]], default: :draft
        attribute :deadline, :date, public?: true
        attribute :created_at, :utc_datetime, public?: true, default: Value::now
        attribute :reminder_time, :naive_datetime, public?: true
        attribute :estimated_duration, :duration, public?: true
        attribute :tags, {:array, :string}, public?: true, default: []
        attribute :labels, {:array, :atom}, public?: true, default: []
        attribute :custom_fields, :map, public?: true, default: %{}
        attribute :settings, :map, public?: true, constraints: [
            fields: [
                notifications: [type: :boolean],
                auto_archive: [type: :boolean],
                reminder_frequency: [type: :integer]
            ]
        ]
        attribute :advanced_settings, :map, public?: true, constraints: [
            fields: [
                theme: [type: :string, allow_nil?: false],
                display: [
                    type: :map,
                    constraints: [
                        fields: [
                            font_size: [type: :integer],
                            color_scheme: [type: :string],
                            compact_mode: [type: :boolean]
                        ]
                    ]
                ],
                sync: [
                    type: :map,
                    constraints: [
                        fields: [
                            enabled: [type: :boolean],
                            interval_minutes: [type: :integer],
                            last_sync: [type: :utc_datetime]
                        ]
                    ]
                ]
            ]
        ]
        attribute :priority_info, :union, public?: true, constraints: [
            types: [
                simple: [type: :string],
                detailed: [
                    type: :map,
                    constraints: [
                        fields: [
                            level: [type: :integer, allow_nil?: false],
                            reason: [type: :string],
                            assigned_by: [type: :string]
                        ]
                    ]
                ]
            ]
        ]
        attribute :creator_id, :uuid, public?: true
        attribute :project_id, :uuid, public?: true
        attribute :internal_notes, :string, public?: false
    }
    calculations {
        calculate :display_category, :string, expr(category || "Uncategorized"), public?: true
        calculate :adjusted_priority, :integer, Nothing {
            public? true
            argument :urgency_multiplier, :float, default: 1.0, allow_nil?: false
            argument :deadline_factor, :boolean, default: true
            argument :user_bias, :integer, default: 0, constraints: [min: -10, max: 10]
        }
        calculate :is_overdue, :boolean,
            expr(if(is_nil(deadline), false, deadline < today())), public?: true
        calculate :formatted_summary, :string, Nothing {
            public? true
            argument :format, :atom,
                constraints: [one_of: [:short, :detailed, :json]], default: :short
            argument :include_metadata, :boolean, default: false
        }
        calculate :internal_score, :integer, expr(priority_score * 2), public?: false
    }
    validations {
        validate present(:category), message: "Category is required"
        validate compare(:priority_score, greater_than_or_equal_to: 0)
    }
    identities { identity :unique_external_reference, [:external_reference] }
    actions {
        defaults [:read, :update, :destroy]
        create :create {
            primary? true
            accept [
                :category, :subcategory, :external_reference, :priority_score, :estimated_hours,
                :budget, :is_urgent, :status, :deadline, :created_at, :reminder_time, :tags,
                :labels, :custom_fields, :settings, :creator_id, :project_id
            ]
        }
        create :create_with_defaults { accept [:category, :priority_score] }
        update :archive {
            accept []
            change set_attribute(:status, :archived)
        }
    }
}

resource! {
    pub ChecklistContent, embedded: true;
    attributes {
        uuid_primary_key :id
        attribute :title, :string, public?: true, allow_nil?: false
        attribute :items, {:array, :map}, public?: true, default: [], constraints: [
            items: [
                fields: [
                    text: [type: :string, allow_nil?: false],
                    completed: [type: :boolean],
                    created_at: [type: :utc_datetime]
                ]
            ]
        ]
        attribute :is_active?, :boolean, public?: true, default: true
        attribute :allow_reordering, :boolean, public?: true, default: true
        attribute :content_type, :string, public?: true, default: "checklist"
    }
    calculations {
        calculate :total_items, :integer, expr(length(items)), public?: true
        calculate :completed_count, :integer, expr(0), public?: true
        calculate :progress_percentage, :float, expr(0.0), public?: true
    }
    actions {
        defaults [:read, :update, :destroy]
        read :read_with_arg { argument :is_active?, :boolean }
        create :create {
            primary? true
            accept [:title, :items, :allow_reordering]
        }
    }
}
resource! {
    pub LinkContent, embedded: true;
    attributes {
        uuid_primary_key :id
        attribute :url, :string,
            public?: true, allow_nil?: false, constraints: [match: r"^https?://"]
        attribute :title, :string, public?: true
        attribute :description, :string, public?: true
        attribute :preview_image_url, :string, public?: true
        attribute :is_external, :boolean, public?: true, default: true
        attribute :last_checked_at, :utc_datetime, public?: true
        attribute :content_type, :string, public?: true, default: "link"
    }
    calculations {
        calculate :display_title, :string, expr(if(is_nil(title), url, title)), public?: true
        calculate :domain, :string, expr("example.com"), public?: true
        calculate :is_accessible, :boolean, expr(true), public?: true
    }
    validations {
        validate present(:url), message: "URL is required"
        validate match(:url, r"^https?://") { message "URL must start with http or https" }
    }
    actions {
        defaults [:read, :update, :destroy]
        create :create {
            primary? true
            accept [
                :url, :title, :description, :preview_image_url, :is_external, :last_checked_at,
                :content_type
            ]
        }
    }
}
resource! {
    pub TextContent, embedded: true;
    attributes {
        uuid_primary_key :id
        attribute :text, :string, public?: true, allow_nil?: false
        attribute :formatting, :atom,
            public?: true, constraints: [one_of: [:plain, :markdown, :html]], default: :plain
        attribute :word_count, :integer, public?: true, default: 0
        attribute :content_type, :string, public?: true, default: "text"
    }
    calculations {
        calculate :display_text, :string, expr(text), public?: true
        calculate :is_formatted, :boolean, expr(formatting != :plain), public?: true
    }
    actions {
        defaults [:read, :update, :destroy]
        create :create {
            primary? true
            accept [:text, :formatting, :word_count]
        }
    }
}
