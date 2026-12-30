use super::*;
use ash::types::{StorageType, TypeResult};

typed_struct! {
    pub TaskStats {
        field :total_count, :integer, default: 0
        field :completed?, :boolean
        field :is_urgent?, :boolean, default: false
        field :average_duration, :float
    }
}

/// A type that a manifest can not know anything about.
pub struct CustomIdentifier;
impl Type for CustomIdentifier {
    fn name(&self) -> Atom {
        atom!("App.CustomIdentifier")
    }
    fn storage_type(&self, _constraints: &Keyword) -> StorageType {
        StorageType::String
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
impl ash::types::AsType for CustomIdentifier {
    fn type_ref() -> TypeRef {
        TypeRef::new(&CustomIdentifier)
    }
}

resource! {
    pub TaskMetadata, embedded: true;
    attributes {
        uuid_primary_key :id
        attribute :notes, :string, public?: true
        attribute :created_by?, :string, public?: true, allow_nil?: false
        attribute :is_public?, :boolean, public?: true, allow_nil?: false, default: false
        attribute :priority_level, :integer, public?: true, constraints: [min: 1, max: 5]
    }
}
resource! {
    pub Task, domain: Application, data_layer: Ets;
    ets { private? true }
    attributes {
        uuid_primary_key :id
        attribute :title, :string, allow_nil?: false, public?: true
        attribute :completed, :boolean, allow_nil?: false, default: false, public?: true
        attribute :archived?, :boolean, allow_nil?: false, default: false, public?: true
        attribute :metadata, TaskMetadata, public?: true
        attribute :stats, TaskStats, public?: true
        attribute :custom_id, CustomIdentifier, public?: true
        timestamps()
    }
    actions {
        defaults [:read]
        read :read_with_metadata {
            metadata :some_string, :string, allow_nil?: false, default: "default_value"
            metadata :some_number, :integer, allow_nil?: false, default: 123
            metadata :some_boolean, :boolean
        }
        read :read_with_invalid_metadata_names {
            metadata :meta_1, :string, allow_nil?: false, default: "metadata_value"
            metadata :is_valid?, :boolean, allow_nil?: false, default: true
            metadata :field_2, :integer, allow_nil?: false, default: 999
        }
        create :create {
            accept [:title]
            primary? true
            metadata :some_string, :string, allow_nil?: false
            metadata :some_number, :integer, allow_nil?: false
            metadata :some_boolean, :boolean
        }
        update :update {
            accept [:title, :archived?, :stats]
            primary? true
            require_atomic? false
            metadata :some_string, :string, allow_nil?: false
            metadata :some_number, :integer, allow_nil?: false
            metadata :some_boolean, :boolean
        }
        update :mark_completed {
            require_atomic? false
            metadata :some_string, :string, allow_nil?: false
            metadata :some_number, :integer, allow_nil?: false
            metadata :some_boolean, :boolean
            argument :is_task_completed_now?, :boolean, allow_nil?: false
        }
        destroy :destroy {
            accept [:archived?]
            primary? true
            require_atomic? false
            metadata :some_string, :string, allow_nil?: false
            metadata :some_number, :integer, allow_nil?: false
            metadata :some_boolean, :boolean
        }
        action :get_task_stats, TaskStats {
            argument :task_id, :uuid, allow_nil?: false
            run |_input, _context| Ok(Value::Nil)
        }
        action :list_task_stats, {:array, TaskStats} { run |_input, _context| Ok(list![]) }
    }
}
