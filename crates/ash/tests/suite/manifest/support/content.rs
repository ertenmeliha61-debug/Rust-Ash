use super::*;

new_type! {
    pub ContentItem,
    subtype_of: :union,
    constraints: [types: [article: [type: :struct, constraints: [instance_of: Article]]]]
}

resource! {
    pub Article, domain: Application, data_layer: Ets;
    ets { private? true }
    attributes {
        uuid_primary_key :id
        attribute :hero_image_url, :string, allow_nil?: false, public?: true
        attribute :hero_image_alt, :string, allow_nil?: false, public?: true
        attribute :summary, :string, allow_nil?: false, public?: true
        attribute :body, :string, allow_nil?: false, public?: true
        create_timestamp :created_at, public?: true
        update_timestamp :updated_at, public?: true
    }
    relationships {
        belongs_to :content, Content {
            allow_nil? false
            attribute_writable? true
            public? true
        }
    }
    actions {
        defaults [:read, :destroy]
        create :create {
            primary? true
            accept [:content_id, :hero_image_url, :hero_image_alt, :summary, :body]
        }
        update :update {
            primary? true
            accept [:hero_image_url, :hero_image_alt, :summary, :body]
        }
        create :create_with_optional_hero_image {
            accept [:content_id, :hero_image_url, :hero_image_alt, :summary, :body]
            allow_nil_input [:hero_image_url]
        }
        update :update_with_required_hero_image_alt {
            accept [:hero_image_url, :hero_image_alt, :summary, :body]
            require_attributes [:hero_image_alt]
        }
        action :get_important_dates, {:array, :date} { run |_input, _context| Ok(list![]) }
        action :get_publication_date, :date { run |_input, _context| Ok(Value::Nil) }
    }
}
resource! {
    pub Content, domain: Application, data_layer: Ets, primary_read_warning?: false;
    ets { private? true }
    attributes {
        uuid_primary_key :id
        attribute :type, :atom {
            constraints one_of: [:article]
            allow_nil? false
            default :article
            public? true
        }
        attribute :title, :string, allow_nil?: false, public?: true
        attribute :thumbnail_url, :string, allow_nil?: false, public?: true
        attribute :thumbnail_alt, :string, allow_nil?: false, public?: true
        attribute :published_at, :utc_datetime, public?: true
        attribute :category, :atom {
            constraints one_of: [:fitness, :nutrition, :mindset, :progress]
            allow_nil? false
            default :nutrition
            public? true
        }
        create_timestamp :created_at, public?: true
        update_timestamp :updated_at, public?: true
    }
    calculations { calculate :item, ContentItem, Nothing, public?: true }
    relationships {
        has_one :article, Article, public?: true
        belongs_to :author, User, public?: true
    }
    actions {
        defaults [:destroy]
        read :read {
            primary? true
            pagination required?: false, offset?: true, keyset?: true
            argument :include_unpublished, :boolean, default: false
        }
        read :get_by_id {
            get_by :id
            argument :include_unpublished, :boolean, default: false
        }
        create :create {
            primary? true
            accept [
                :type, :title, :thumbnail_url, :thumbnail_alt, :published_at, :category, :author_id
            ]
            argument :item, :map {
                allow_nil? false
                constraints fields: [
                    hero_image_url: [type: :string],
                    hero_image_alt: [type: :string],
                    summary: [type: :string],
                    body: [type: :string, allow_nil?: false]
                ]
            }
            argument :user_id, :uuid, allow_nil?: false
            change manage_relationship(:item, :article, type: :create)
            change manage_relationship(:user_id, :author, type: :append)
        }
        update :update {
            primary? true
            require_atomic? false
            accept [:type, :title, :thumbnail_url, :thumbnail_alt, :published_at, :category]
            argument :item, :map
            change manage_relationship(:item, :article, type: :direct_control)
        }
    }
}
