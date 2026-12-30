use super::*;

resource! {
    pub TodoComment, domain: Application, data_layer: Ets, primary_read_warning?: false;
    ets { private? true }
    attributes {
        uuid_primary_key :id
        attribute :content, :string, allow_nil?: false, public?: true
        attribute :author_name, :string, allow_nil?: false, public?: true
        attribute :rating, :integer, constraints: [min: 1, max: 5], public?: true
        attribute :is_helpful, :boolean, default: false, public?: true
        attribute :comment_metadata, TodoMetadata, public?: true
        attribute :author_info, :union {
            public? true
            constraints types: [
                metadata: [type: TodoMetadata, tag: :info_type, tag_value: "metadata"],
                anonymous: [type: :string]
            ]
        }
        create_timestamp :created_at
        update_timestamp :updated_at
    }
    calculations {
        calculate :weighted_score, :integer, expr(rating * if(is_helpful, 2, 1)), public?: true
    }
    relationships {
        belongs_to :todo, Todo, allow_nil?: false, public?: true
        belongs_to :user, User, allow_nil?: false, public?: true
    }
    actions {
        defaults [:read, :destroy]
        create :create {
            accept [
                :content, :author_name, :rating, :is_helpful, :comment_metadata, :author_info
            ]
            argument :user_id, :uuid, allow_nil?: false, public?: true
            argument :todo_id, :uuid, allow_nil?: false, public?: true
            change manage_relationship(:user_id, :user, type: :append)
            change manage_relationship(:todo_id, :todo, type: :append)
        }
        update :update {
            require_atomic? false
            accept [
                :content, :author_name, :rating, :is_helpful, :comment_metadata, :author_info
            ]
        }
    }
}

resource! {
    pub Todo, domain: Application, data_layer: Ets, primary_read_warning?: false;
    ets { private? true }
    attributes {
        uuid_primary_key :id
        attribute :title, :string, allow_nil?: false, public?: true
        attribute :description, :string, public?: true
        attribute :completed, :boolean, default: false, public?: true
        attribute :status, TodoStatus, default: :pending, public?: true
        attribute :priority, :atom {
            constraints one_of: [:low, :medium, :high, :urgent]
            default :medium
            public? true
        }
        attribute :due_date, :date, public?: true
        attribute :priority_score, PriorityScore, public?: true
        attribute :color_palette, ColorPalette, public?: true
        attribute :percentage, Percentage, public?: true
        attribute :tags, {:array, :string}, default: [], public?: true
        attribute :metadata, TodoMetadata, public?: true
        attribute :metadata_history, {:array, TodoMetadata}, default: [], public?: true
        attribute :content, :union {
            public? true
            constraints types: [
                text: [type: TextContent, tag: :content_type, tag_value: "text"],
                checklist: [type: ChecklistContent, tag: :content_type, tag_value: "checklist"],
                link: [type: LinkContent, tag: :content_type, tag_value: "link"],
                note: [type: :string],
                priority_value: [type: :integer, constraints: [min: 1, max: 10]]
            ], storage: :type_and_value
        }
        attribute :attachments, {:array, :union} {
            public? true
            default []
            constraints items: [
                types: [
                    file: [
                        type: :map,
                        tag: :attachment_type,
                        tag_value: "file",
                        constraints: [
                            fields: [
                                filename: [type: :string, allow_nil?: false],
                                size: [type: :integer],
                                mime_type: [type: :string]
                            ]
                        ]
                    ],
                    image: [
                        type: :map,
                        tag: :attachment_type,
                        tag_value: "image",
                        constraints: [
                            fields: [
                                filename: [type: :string, allow_nil?: false],
                                width: [type: :integer],
                                height: [type: :integer],
                                alt_text: [type: :string]
                            ]
                        ]
                    ],
                    url: [type: :string, constraints: [match: r"^https?://"]]
                ]
            ]
        }
        attribute :status_info, :union {
            public? true
            constraints types: [
                simple: [type: :map, tag: :status_type, tag_value: "simple"],
                detailed: [type: :map, tag: :status_type, tag_value: "detailed"],
                automated: [type: :map, tag: :status_type, tag_value: "automated"]
            ], storage: :map_with_tag
        }
        attribute :timestamp_info, TodoTimestamp, public?: true
        attribute :statistics, TodoStatistics, public?: true
        attribute :options, :keyword {
            public? true
            allow_nil? true
            constraints fields: [
                priority: [
                    type: :integer,
                    allow_nil?: false,
                    description: "Priority level (1-10)",
                    constraints: [min: 1, max: 10]
                ],
                category: [
                    type: :string,
                    allow_nil?: true,
                    description: "Todo category",
                    constraints: [max_length: 50]
                ],
                notify: [
                    type: :boolean,
                    allow_nil?: true,
                    description: "Whether to send notifications"
                ]
            ]
        }
        attribute :coordinates, :tuple {
            public? true
            constraints fields: [
                latitude: [
                    type: :float,
                    allow_nil?: false,
                    description: "Latitude coordinate",
                    constraints: [min: -90.0, max: 90.0]
                ],
                longitude: [
                    type: :float,
                    allow_nil?: false,
                    description: "Longitude coordinate",
                    constraints: [min: -180.0, max: 180.0]
                ]
            ]
        }
        attribute :custom_data, :map, public?: true
        create_timestamp :created_at, public?: true
        update_timestamp :updated_at
    }
    relationships {
        belongs_to :user, User, allow_nil?: false, public?: true
        has_many :comments, TodoComment, public?: true
        has_many :not_exposed_items, NotExposed, public?: true
    }
    aggregates {
        count :comment_count, :comments, public?: true
        count :helpful_comment_count, :comments {
            public? true
            filter expr(is_helpful == true)
        }
        exists :has_comments, :comments, public?: true
        avg :average_rating, :comments, :rating, public?: true
        max :highest_rating, :comments, :rating, public?: true
        first :latest_comment_content, :comments, :content {
            public? true
            sort created_at: :desc
        }
        list :comment_authors, :comments, :author_name, public?: true
        first :latest_comment_id, :comments, :id {
            public? true
            sort created_at: :desc
        }
        list :recent_comment_ids, :comments, :id {
            public? true
            sort created_at: :desc
        }
        sum :total_weighted_score, :comments, :weighted_score, public?: true
        list :weighted_scores, :comments, :weighted_score, public?: true
        first :first_weighted_score, :comments, :weighted_score, public?: true
        max :max_weighted_score, :comments, :weighted_score, public?: true
        first :first_comment_metadata, :comments, :comment_metadata {
            public? true
            sort created_at: :desc
        }
        first :first_comment_author_info, :comments, :author_info {
            public? true
            sort created_at: :desc
        }
    }
    calculations {
        calculate :is_overdue, :boolean, Nothing, public?: true
        calculate :days_until_due, :integer, Nothing, public?: true
        calculate :self, :struct, Nothing {
            constraints instance_of: Todo
            public? true
            argument :prefix, :string, default: nil
            argument :count, :integer, default: nil
            argument :enabled, :boolean, default: nil
            argument :data, :map, default: nil
        }
        calculate :summary, TodoStatistics, Nothing, public?: true
        calculate :filtered_data, :string, expr("filtered") {
            public? true
            argument :after_date, :date, default: nil
            argument :user_id, :uuid, default: nil
            argument :grouping, DateGrouping, default: nil
        }
    }
    actions {
        defaults [:destroy]
        read :read {
            primary? true
            argument :filter_completed, :boolean
            argument :priority_filter, :atom, constraints: [one_of: [:low, :medium, :high, :urgent]]
            pagination offset?: true, keyset?: true, countable: true, required?: false,
                default_limit: 20, max_page_size: 100
        }
        read :get_by_id { get_by :id }
        create :create {
            primary? true
            accept [
                :title, :description, :status, :priority, :due_date, :tags, :metadata,
                :metadata_history, :content, :attachments, :status_info, :priority_score,
                :color_palette, :timestamp_info, :statistics, :options, :coordinates, :custom_data
            ]
            argument :auto_complete, :boolean, default: false
            argument :user_id, :uuid, allow_nil?: false
            change set_attribute(:completed, arg(:auto_complete))
            change manage_relationship(:user_id, :user, type: :append)
        }
        update :update {
            primary? true
            require_atomic? false
            accept [
                :title, :description, :completed, :status, :priority, :due_date, :tags, :metadata,
                :content, :attachments, :status_info, :priority_score, :color_palette,
                :timestamp_info, :statistics, :options, :coordinates, :custom_data
            ]
        }
        update :complete {
            accept []
            change set_attribute(:completed, true)
        }
        update :set_priority {
            argument :priority, :atom {
                allow_nil? false
                constraints one_of: [:low, :medium, :high, :urgent]
            }
            change set_attribute(:priority, arg(:priority))
        }
        update :update_with_untyped_data {
            require_atomic? false
            accept [:custom_data]
            argument :additional_data, :map, allow_nil?: false
            argument :metadata_update, :map
        }
        action :bulk_complete, {:array, :uuid} {
            argument :todo_ids, {:array, :uuid}, allow_nil?: false
            run |input, _context| Ok(input.get_argument("todo_ids"))
        }
        action :get_statistics, :map {
            constraints fields: [
                total: [type: :integer, allow_nil?: false],
                completed: [type: :integer, allow_nil?: false],
                pending: [type: :integer, allow_nil?: false],
                overdue: [type: :integer, allow_nil?: false]
            ]
            run |_input, _context| Ok(map! { total: 10, completed: 6, pending: 4, overdue: 2 })
        }
        action :search, {:array, :struct} {
            constraints items: [instance_of: Todo]
            argument :query, :string, allow_nil?: false
            argument :include_completed, :boolean, default: true
            run |_input, _context| Ok(list![])
        }
        action :get_keyword_options, :keyword {
            constraints fields: [
                priority: [
                    type: :integer,
                    allow_nil?: false,
                    description: "Priority level (1-10)",
                    constraints: [min: 1, max: 10]
                ],
                category: [
                    type: :string,
                    allow_nil?: false,
                    description: "Todo category",
                    constraints: [max_length: 50]
                ],
                notify: [
                    type: :boolean,
                    allow_nil?: false,
                    description: "Whether to send notifications"
                ],
                theme: [
                    type: :atom,
                    allow_nil?: false,
                    description: "UI theme preference",
                    constraints: [one_of: [:light, :dark, :auto]]
                ]
            ]
            run |_input, _context| Ok(Value::Nil)
        }
        action :get_coordinates_info, :tuple {
            constraints fields: [
                latitude: [
                    type: :float,
                    allow_nil?: false,
                    description: "Latitude coordinate",
                    constraints: [min: -90.0, max: 90.0]
                ],
                longitude: [
                    type: :float,
                    allow_nil?: false,
                    description: "Longitude coordinate",
                    constraints: [min: -180.0, max: 180.0]
                ],
                altitude: [
                    type: :integer,
                    allow_nil?: true,
                    description: "Altitude in meters"
                ]
            ]
            run |_input, _context| Ok(Value::Nil)
        }
        action :get_custom_data, :map { run |_input, _context| Ok(map! {}) }
        action :get_custom_data_list, {:array, :map} { run |_input, _context| Ok(list![]) }
        read :search_paginated {
            argument :query, :string, allow_nil?: false
            argument :include_completed, :boolean, default: true
            pagination offset?: true, keyset?: false, countable: true, required?: true,
                default_limit: 10, max_page_size: 50
        }
        read :list_recent {
            filter expr(created_at >= ago(7, :day))
            pagination required?: false, offset?: false, keyset?: true, countable: false,
                default_limit: 25, max_page_size: 100
        }
        read :list_high_priority { filter expr(priority in [:high, :urgent]) }
        action :assign_to_user, :map {
            constraints fields: [
                assignee_id: [type: :uuid, allow_nil?: false],
                assignee_name: [type: :string, allow_nil?: false],
                reason: [type: :string, allow_nil?: true]
            ]
            argument :assignee, :struct {
                constraints instance_of: User
                allow_nil? false
            }
            argument :reason, :string
            run |_input, _context| Ok(Value::Nil)
        }
        action :assign_to_users, {:array, :map} {
            constraints items: [
                fields: [
                    assignee_id: [type: :uuid, allow_nil?: false],
                    assignee_name: [type: :string, allow_nil?: false]
                ]
            ]
            argument :assignees, {:array, :struct} {
                constraints items: [instance_of: User]
                allow_nil? false
            }
            run |_input, _context| Ok(list![])
        }
        action :process_metadata, :map {
            constraints fields: [
                processed: [type: :boolean, allow_nil?: false],
                priority: [type: :integer, allow_nil?: true],
                source: [type: :string, allow_nil?: false]
            ]
            argument :metadata, TodoMetadata, allow_nil?: false
            argument :options, :map
            run |_input, _context| Ok(Value::Nil)
        }
        action :process_metadata_batch, {:array, :map} {
            constraints items: [
                fields: [
                    processed: [type: :boolean, allow_nil?: false],
                    priority: [type: :integer, allow_nil?: true]
                ]
            ]
            argument :metadata_items, {:array, TodoMetadata}, allow_nil?: false
            run |_input, _context| Ok(list![])
        }
        read :internal_reconcile { public? false }
    }
}

resource! {
    pub OrgTodo, domain: Application, data_layer: Ets, primary_read_warning?: false;
    ets { private? true }
    multitenancy { strategy :context }
    attributes {
        uuid_primary_key :id
        attribute :title, :string, allow_nil?: false, public?: true
        attribute :description, :string, public?: true
        attribute :completed, :boolean, default: false, public?: true
        attribute :status, TodoStatus, default: :pending, public?: true
        attribute :priority, :atom {
            constraints one_of: [:low, :medium, :high, :urgent]
            default :medium
            public? true
        }
        attribute :due_date, :date, public?: true
        attribute :tags, {:array, :string}, default: [], public?: true
        attribute :metadata, :map, public?: true
        create_timestamp :created_at, public?: true
        update_timestamp :updated_at
    }
    relationships { belongs_to :user, User, allow_nil?: false, public?: true }
    calculations {
        calculate :is_overdue, :boolean, Nothing, public?: true
        calculate :days_until_due, :integer, Nothing, public?: true
        calculate :self, :struct, Nothing {
            constraints instance_of: OrgTodo
            public? true
            argument :prefix, :string, default: nil
        }
    }
    actions {
        defaults [:destroy]
        read :read {
            primary? true
            argument :filter_completed, :boolean
            argument :priority_filter, :atom, constraints: [one_of: [:low, :medium, :high, :urgent]]
            argument :internal_audit_mode, :boolean, public?: false, default: false
        }
        read :get_by_id { get_by [:id] }
        create :create {
            primary? true
            accept [:title, :description, :status, :priority, :due_date, :tags, :metadata]
            argument :auto_complete, :boolean, default: false
            argument :user_id, :uuid, allow_nil?: false
            argument :internal_tracking_id, :string, public?: false, default: nil
            argument :number_of_employees, :integer {
                allow_nil? false
                constraints min: 1, max: 1000
            }
            argument :some_string, :string {
                allow_nil? false
                constraints min_length: 1, max_length: 100
            }
            argument :email, :string {
                allow_nil? false
                constraints match: r"^[a-zA-Z0-9._%+-]+@[a-zA-Z0-9.-]+\.[a-zA-Z]{2,}$"
            }
            argument :price, :float {
                allow_nil? false
                constraints min: 0.0, max: 999999.99
            }
            argument :temperature, :float {
                allow_nil? false
                constraints greater_than: -273.15, less_than: 1000000.0
            }
            argument :username, :ci_string {
                allow_nil? false
                constraints min_length: 3, max_length: 20
            }
            argument :optional_nickname, :ci_string, constraints: [min_length: 2, max_length: 15]
            argument :address, :map {
                constraints fields: [
                    street_address: [
                        type: :string,
                        allow_nil?: false,
                        description: "Street Address is required",
                        constraints: [min_length: 5]
                    ],
                    location_id: [
                        type: :string,
                        allow_nil?: false,
                        description: "Postal code is required",
                        constraints: [min_length: 5]
                    ],
                    details: [type: :string, allow_nil?: true]
                ]
                allow_nil? false
            }
            change set_attribute(:completed, arg(:auto_complete))
            change manage_relationship(:user_id, :user, type: :append)
        }
        update :update {
            primary? true
            accept [
                :title, :description, :completed, :status, :priority, :due_date, :tags, :metadata
            ]
        }
        update :complete {
            accept []
            change set_attribute(:completed, true)
        }
        update :set_priority {
            argument :priority, :atom {
                allow_nil? false
                constraints one_of: [:low, :medium, :high, :urgent]
            }
            argument :bypass_validation, :boolean, public?: false, default: false
            change set_attribute(:priority, arg(:priority))
        }
        action :bulk_complete, {:array, :uuid} {
            argument :todo_ids, {:array, :uuid}, allow_nil?: false
            run |input, _context| Ok(input.get_argument("todo_ids"))
        }
        action :search, {:array, :struct} {
            constraints items: [instance_of: OrgTodo]
            argument :query, :string, allow_nil?: false
            argument :include_completed, :boolean, default: true
            argument :debug_mode, :boolean, public?: false, default: false
            run |_input, _context| Ok(list![])
        }
    }
}
