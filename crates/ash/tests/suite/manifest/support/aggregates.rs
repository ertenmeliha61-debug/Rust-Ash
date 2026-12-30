use super::*;

macro_rules! embedded {
    ($($(#[$doc:meta])* $name:ident),* $(,)?) => {$(
        resource! {
            $(#[$doc])*
            pub $name, embedded: true;
            attributes { attribute :score, :integer, public?: true }
        }
    )*};
}
embedded!(
    AggregateFirstMeta,
    AggregateListMeta,
    AggregateNestedFirstMeta,
    AggregateNestedListMeta,
    AggregateShadowedMeta,
    AggregateUnrelatedFirstMeta,
    AggregateUnrelatedListMeta,
);

resource! {
    pub AggregateChild, domain: Application, data_layer: Ets;
    ets { private? true }
    attributes {
        uuid_primary_key :id
        attribute :nested_first_meta, AggregateNestedFirstMeta
        attribute :nested_list_meta, AggregateNestedListMeta
    }
    relationships { belongs_to :source, AggregateSource }
    actions { defaults [:read] }
}
resource! {
    pub AggregateSource, domain: Application, data_layer: Ets;
    ets { private? true }
    attributes {
        uuid_primary_key :id
        attribute :first_meta, AggregateFirstMeta
        attribute :list_meta, AggregateListMeta
        attribute :unrelated_first_meta, AggregateUnrelatedFirstMeta
        attribute :unrelated_list_meta, AggregateUnrelatedListMeta
        attribute :shadowed_meta, AggregateShadowedMeta
    }
    relationships {
        belongs_to :holder, AggregateHolder
        has_many :children, AggregateChild, destination_attribute: :source_id
    }
    aggregates {
        first :child_first_meta, :children, :nested_first_meta
        first :first_child_nested_list_meta, :children, :nested_list_meta
    }
    actions { defaults [:read] }
}
resource! {
    /// Its embedded types can only be reached through aggregates, because `sources` is private. Each
    /// public aggregate is the only way to one of them.
    pub AggregateHolder, domain: Application, data_layer: Ets;
    ets { private? true }
    attributes {
        uuid_primary_key :id
        attribute :shadowed_meta, :string
    }
    relationships { has_many :sources, AggregateSource, destination_attribute: :holder_id }
    aggregates {
        first :first_meta, :sources, :first_meta, public?: true
        list :list_metas, :sources, :list_meta, public?: true
        first :unrelated_first_meta, AggregateSource, :unrelated_first_meta, public?: true
        list :unrelated_list_metas, AggregateSource, :unrelated_list_meta, public?: true
        first :nested_first_meta, :sources, :child_first_meta, public?: true
        list :nested_list_metas, :sources, :first_child_nested_list_meta, public?: true
        first :unrelated_shadowed_meta, AggregateSource, :shadowed_meta, public?: true
    }
    actions { defaults [:read] }
}
