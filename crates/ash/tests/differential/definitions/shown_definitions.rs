// Generated from the definitions in Elixir by tools/differential/definitions.
use ash::prelude::*;
use super::support::{self, Definition};

pub fn definitions() -> Vec<Definition> {
    vec![
        Definition::Domain("Shown.Domain", ShownDomain::try_domain),
        Definition::Resource("Shown.Address", ShownAddress::try_resource),
        Definition::Resource("Shown.Author", ShownAuthor::try_resource),
        Definition::Resource("Shown.Post", ShownPost::try_resource),
        Definition::Resource("Shown.Few", ShownFew::try_resource),
    ]
}

domain! {
    pub ShownDomain, name: "Shown.Domain", validate_config_inclusion?: false;
    resources {
        allow_unregistered? true
    }
}

resource! {
    pub ShownAddress, name: "Shown.Address", data_layer: :embedded;
    attributes {
        attribute :street, :string, public?: true
        attribute :door_code, :string, sensitive?: true
    }
}

resource! {
    pub ShownAuthor, name: "Shown.Author", domain: ShownDomain, data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        uuid_primary_key :id
        attribute :name, :string, public?: true, allow_nil?: false
        attribute :age, :integer, public?: true
        attribute :admin?, :boolean, public?: true, default: false
        attribute :password, :string, sensitive?: true
        attribute :address, ShownAddress, public?: true
        attribute :tags, {:array, :string}, public?: true
        attribute :data, :map
    }
    relationships {
        has_many :posts, ShownPost, public?: true
        has_one :best_post, ShownPost, sort: [score: :desc]
    }
    calculations {
        calculate :shout, :string, expr((name <> "!")), public?: true
        calculate :greeting, :string, expr((^arg(:salute) <> name)) {
            public? true
            argument :salute, :string, default: "Hello "
        }
        calculate :hidden, :string, expr(password), sensitive?: true
    }
    aggregates {
        count :post_count, :posts, public?: true
        first :first_title, :posts, :title, public?: true
    }
    actions {
        defaults [:read, :destroy, create: :*, update: :*]
        read :search {
            argument :min, :integer
            argument :secret, :string, sensitive?: true
            argument :limit, :integer, default: 5
            pagination offset?: true, keyset?: true, required?: false
            filter expr((age > ^arg(:min)))
        }
        create :register {
            accept [:name, :password]
            argument :code, :string, sensitive?: true
            argument :posts, {:array, :map}
            change manage_relationship(:posts, type: :create)
        }
        update :rename {
            require_atomic? false
            accept [:name]
            argument :why, :string, allow_nil?: false
        }
    }
}

resource! {
    pub ShownPost, name: "Shown.Post", domain: ShownDomain, data_layer: ::ash::data_layer::ets::Ets;
    resource {
        hide_inspect_fields [:body]
    }
    multitenancy {
        strategy :attribute
        attribute :org
        global? true
    }
    attributes {
        integer_primary_key :id
        attribute :title, :string, public?: true
        attribute :body, :string, public?: true
        attribute :score, :decimal, public?: true
        attribute :org, :string, public?: true
        timestamps public?: true
    }
    relationships {
        belongs_to :author, ShownAuthor, public?: true, attribute_writable?: true
    }
    actions {
        defaults [:read, :destroy, create: :*, update: :*]
        action :count_words, :integer {
            argument :text, :string, allow_nil?: false
            argument :secret, :string, sensitive?: true
            run |_, _| Ok(::ash::Value::Nil)
        }
    }
}

resource! {
    pub ShownFew, name: "Shown.Few", domain: ShownDomain, data_layer: ::ash::data_layer::ets::Ets;
    resource {
        show_inspect_fields [:name, :secret, :b]
    }
    attributes {
        uuid_primary_key :id
        attribute :name, :string, public?: true
        attribute :a, :string, public?: true
        attribute :b, :atom, constraints: [one_of: [:x, :y]]
        attribute :secret, :string, sensitive?: true
    }
    actions {
        defaults [:read, :destroy, create: :*, update: :*]
    }
}

