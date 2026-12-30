// Generated from the definitions in Elixir by tools/differential/definitions.
use ash::prelude::*;
use super::support::{self, Definition};

pub fn definitions() -> Vec<Definition> {
    vec![
        Definition::Domain("Seeded.Domain", SeededDomain::try_domain),
        Definition::Resource("Seeded.Author", SeededAuthor::try_resource),
        Definition::Resource("Seeded.Post", SeededPost::try_resource),
        Definition::Resource("Seeded.Profile", SeededProfile::try_resource),
        Definition::Resource("Seeded.Group", SeededGroup::try_resource),
        Definition::Resource("Seeded.Membership", SeededMembership::try_resource),
    ]
}

domain! {
    pub SeededDomain, name: "Seeded.Domain", validate_config_inclusion?: false;
    resources {
        allow_unregistered? true
    }
}

enum_type! {
    pub SeededColor, name: "Seeded.Color" { :red, :green }
}

resource! {
    pub SeededAuthor, name: "Seeded.Author", domain: SeededDomain, data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        uuid_primary_key :id, writable?: true
        attribute :name, :string, public?: true, allow_nil?: false
        attribute :email, :ci_string, public?: true
        attribute :age, :integer, public?: true, default: 18, constraints: [min: 0, max: 150]
        attribute :color, SeededColor, public?: true
        attribute :tags, {:array, :string}, public?: true, default: []
        attribute :state, :atom, constraints: [one_of: [:new, :old]], default: :new, update_default: :old
        attribute :score, :decimal, public?: true, allow_nil?: false, default: (support::decimal("1.5"))
    }
    relationships {
        has_many :posts, SeededPost, public?: true
        has_one :profile, SeededProfile, public?: true
        many_to_many :groups, SeededGroup {
            through SeededMembership
            source_attribute_on_join_resource :author_id
            destination_attribute_on_join_resource :group_id
            public? true
        }
    }
    identities {
        identity :unique_email, [:email], pre_check_with: SeededDomain
    }
    actions {
        defaults [:read, :destroy, create: :*, update: :*]
        create :register {
            accept [:name, :email, :age, :color]
            allow_nil_input [:name]
            require_attributes [:color]
            argument :code, :integer, allow_nil?: false, constraints: [min: 1, max: 3]
            argument :note, :string
            argument :secret, :string, public?: false
            argument :posts, {:array, :map}
            change manage_relationship(:posts, type: :create)
        }
        update :rename {
            accept [:name]
            argument :why, :string, allow_nil?: false, default: "so"
        }
        read :named {
            argument :name, :string, allow_nil?: false
            argument :age, :integer
            filter expr((name == ^arg(:name)))
        }
    }
}

resource! {
    pub SeededPost, name: "Seeded.Post", domain: SeededDomain, data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        uuid_primary_key :id, writable?: true
        attribute :title, :string, public?: true, allow_nil?: false
        attribute :likes, :integer, public?: true, default: 0
        attribute :hidden, :boolean, writable?: false, default: false
    }
    relationships {
        belongs_to :author, SeededAuthor, public?: true, attribute_writable?: true
    }
    actions {
        defaults [:read, :destroy, create: :*, update: :*]
    }
}

resource! {
    pub SeededProfile, name: "Seeded.Profile", domain: SeededDomain, data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        uuid_primary_key :id, writable?: true
        attribute :bio, :string, public?: true
    }
    relationships {
        belongs_to :author, SeededAuthor, public?: true, attribute_writable?: true, allow_nil?: false
    }
    actions {
        defaults [:read, :destroy, create: :*, update: :*]
    }
}

resource! {
    pub SeededGroup, name: "Seeded.Group", domain: SeededDomain, data_layer: ::ash::data_layer::ets::Ets;
    multitenancy {
        strategy :attribute
        attribute :org
        global? true
    }
    attributes {
        uuid_primary_key :id, writable?: true
        attribute :name, :string, public?: true
        attribute :org, :string, public?: true
    }
    actions {
        defaults [:read, :destroy, create: :*, update: :*]
    }
}

resource! {
    pub SeededMembership, name: "Seeded.Membership", domain: SeededDomain, data_layer: ::ash::data_layer::ets::Ets;
    relationships {
        belongs_to :author, SeededAuthor, primary_key?: true, allow_nil?: false
        belongs_to :group, SeededGroup, primary_key?: true, allow_nil?: false
    }
    actions {
        defaults [:read, :destroy, create: :*, update: :*]
    }
}

