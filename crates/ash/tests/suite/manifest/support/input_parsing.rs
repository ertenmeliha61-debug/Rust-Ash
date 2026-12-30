//! Names that end with `?` and `_1`, and types that are nested in each other.

use super::*;

macro_rules! map_type {
    ($name:ident, $subtype:tt, $fields:tt) => {
        new_type! { pub $name, subtype_of: : $subtype, constraints: [fields: $fields] }
    };
}
map_type!(DataContentMap, map, [
    item_count: [type: :integer, allow_nil?: false],
    is_cached?: [type: :boolean, allow_nil?: true]
]);
map_type!(DeepNestedSettings, map, [
    display_name: [type: :string, allow_nil?: false],
    is_enabled_1?: [type: :boolean, allow_nil?: true],
    inner_config: [type: InnerConfig, allow_nil?: true]
]);
map_type!(InnerConfig, map, [
    max_retries_1: [type: :integer, allow_nil?: false],
    is_cached?: [type: :boolean, allow_nil?: true],
    timeout_ms: [type: :integer, allow_nil?: true]
]);
map_type!(InputDataMap, map, [
    item_name: [type: :string, allow_nil?: false],
    is_valid?: [type: :boolean, allow_nil?: true]
]);
map_type!(LocationTuple, tuple, [
    lat_1: [type: :float, allow_nil?: false],
    lng_1: [type: :float, allow_nil?: false],
    is_verified?: [type: :boolean, allow_nil?: true]
]);
map_type!(Options, map, [
    cache_enabled_1?: [type: :boolean, allow_nil?: true],
    retry_limit: [type: :integer, allow_nil?: true]
]);
map_type!(PreferencesKeyword, keyword, [
    theme_1: [type: :string, allow_nil?: false],
    font_size: [type: :integer, allow_nil?: true],
    is_dark_mode?: [type: :boolean, allow_nil?: true]
]);
map_type!(ProcessProfileResult, map, [
    profile_name: [type: :string, allow_nil?: false],
    is_processed?: [type: :boolean, allow_nil?: false]
]);
map_type!(Stats, map, [
    total_count_1: [type: :integer, allow_nil?: false],
    is_complete?: [type: :boolean, allow_nil?: true],
    last_updated_at: [type: :utc_datetime, allow_nil?: true]
]);

resource! {
    pub AttachmentFile, embedded: true;
    attributes {
        attribute :attachment_type, :string, allow_nil?: false, default: "file", public?: true
        attribute :filename, :string, allow_nil?: false, public?: true
        attribute :mime_type, :string, public?: true
        attribute :is_public_1?, :boolean, default: true, public?: true
        attribute :size_bytes_1, :integer, public?: true
    }
    actions { defaults [:read, :destroy, create: :*, update: :*] }
}
resource! {
    pub AttachmentLink, embedded: true;
    attributes {
        attribute :attachment_type, :string, allow_nil?: false, default: "link", public?: true
        attribute :url, :string, allow_nil?: false, public?: true
        attribute :title, :string, public?: true
        attribute :is_external_1?, :boolean, default: true, public?: true
        attribute :click_count_1, :integer, default: 0, public?: true
    }
    actions { defaults [:read, :destroy, create: :*, update: :*] }
}
resource! {
    pub HistoryEntry, embedded: true;
    attributes {
        attribute :action_name, :string, allow_nil?: false, public?: true
        attribute :timestamp, :utc_datetime, allow_nil?: false, public?: true
        attribute :change_count_1, :integer, default: 1, public?: true
        attribute :was_reverted?, :boolean, default: false, public?: true
        attribute :details, :map, public?: true
    }
    actions { defaults [:read, :destroy, create: :*, update: :*] }
}
resource! {
    pub NestedProfile, embedded: true;
    attributes {
        attribute :section_name, :string, allow_nil?: false, public?: true
        attribute :level_1?, :boolean, default: false, public?: true
        attribute :has_details?, :boolean, default: true, public?: true
        attribute :detail_profile, Profile, public?: true
        attribute :detail_stats, Stats, public?: true
    }
    actions { defaults [:read, :destroy, create: :*, update: :*] }
}
resource! {
    pub Profile, embedded: true;
    attributes {
        attribute :display_name, :string, allow_nil?: false, public?: true
        attribute :bio_text_1, :string, public?: true
        attribute :is_public?, :boolean, default: true, public?: true
        attribute :follower_count, :integer, default: 0, public?: true
    }
    actions { defaults [:read, :destroy, create: :*, update: :*] }
}
resource! {
    pub TaggedStatus, embedded: true;
    attributes {
        attribute :status_type, :string, allow_nil?: false, public?: true
        attribute :message, :string, public?: true
        attribute :is_final?, :boolean, default: false, public?: true
        attribute :priority_1, :integer, default: 0, public?: true
    }
    actions { defaults [:read, :destroy, create: :*, update: :*] }
}
resource! {
    pub TextContent, embedded: true;
    attributes {
        attribute :content_type, :string, allow_nil?: false, public?: true
        attribute :body, :string, allow_nil?: false, public?: true
        attribute :word_count_1, :integer, default: 0, public?: true
        attribute :is_formatted?, :boolean, default: false, public?: true
    }
    actions { defaults [:read, :destroy, create: :*, update: :*] }
}

resource! {
    pub Resource, domain: Application, data_layer: Ets, primary_read_warning?: false;
    ets { private? true }
    attributes {
        uuid_primary_key :id
        attribute :user_name, :string, allow_nil?: false, public?: true
        attribute :email_address, :string, allow_nil?: false, public?: true
        attribute :display_name, :string, public?: true
        attribute :is_active?, :boolean, default: true, public?: true
        attribute :has_data?, :boolean, default: false, public?: true
        attribute :version_1, :integer, default: 1, public?: true
        attribute :settings, :map {
            public? true
            constraints fields: [
                notification_enabled: [type: :boolean, allow_nil?: false],
                theme_name: [type: :string, allow_nil?: true],
                retry_count: [type: :integer, allow_nil?: true]
            ]
        }
        attribute :stats, Stats, public?: true
        attribute :profile_data, Profile, public?: true
        attribute :history, {:array, HistoryEntry}, default: [], public?: true
        attribute :content, :union {
            public? true
            constraints types: [
                text: [type: TextContent, tag: :content_type, tag_value: "text"],
                data: [type: DataContentMap, tag: :content_type, tag_value: "data"],
                simple_value: [type: :string]
            ], storage: :type_and_value
        }
        attribute :location, LocationTuple, public?: true
        attribute :preferences, PreferencesKeyword, public?: true
        attribute :deep_settings, DeepNestedSettings, public?: true
        attribute :nested_profile, NestedProfile, public?: true
        attribute :tagged_status, :union {
            public? true
            constraints types: [
                active: [type: TaggedStatus, tag: :status_type, tag_value: "active"],
                inactive: [type: TaggedStatus, tag: :status_type, tag_value: "inactive"]
            ], storage: :map_with_tag
        }
        attribute :attachments, {:array, :union} {
            public? true
            default []
            constraints items: [
                types: [
                    file: [type: AttachmentFile, tag: :attachment_type, tag_value: "file"],
                    link: [type: AttachmentLink, tag: :attachment_type, tag_value: "link"],
                    note: [type: :string]
                ]
            ]
        }
        create_timestamp :created_at, public?: true
        update_timestamp :updated_at
    }
    actions {
        defaults [:destroy]
        read :read { primary? true }
        read :get_by_id { get_by :id }
        read :search {
            argument :query, :string, allow_nil?: false
            argument :include_deleted?, :boolean, default: false
            argument :filter_by_1?, :boolean, default: false
            filter expr(contains(user_name, ^arg(:query)) or contains(email_address, ^arg(:query)))
        }
        create :create {
            primary? true
            accept [
                :user_name, :email_address, :display_name, :is_active?, :has_data?, :version_1,
                :settings, :stats, :profile_data, :history, :content, :location, :preferences,
                :deep_settings, :nested_profile, :tagged_status, :attachments
            ]
        }
        create :create_with_args {
            accept [:user_name, :email_address, :is_active?, :has_data?, :settings]
            argument :is_urgent?, :boolean, default: false
            argument :priority_1, :integer, default: 1
            argument :extra_data, :map
        }
        update :update {
            primary? true
            require_atomic? false
            accept [
                :user_name, :email_address, :display_name, :is_active?, :has_data?, :version_1,
                :settings, :stats, :profile_data, :history, :content, :location, :preferences,
                :deep_settings, :nested_profile, :tagged_status, :attachments
            ]
        }
        action :process_data, :map {
            constraints fields: [
                processed: [type: :boolean, allow_nil?: false],
                result_count: [type: :integer, allow_nil?: false]
            ]
            argument :input_data, InputDataMap, allow_nil?: false
            argument :options, Options
            run |_input, _context| Ok(map! { processed: true, result_count: 1 })
        }
        action :process_profile, ProcessProfileResult {
            argument :profile, Profile, allow_nil?: false
            argument :nested, NestedProfile
            run |_input, _context| Ok(Value::Nil)
        }
    }
}
