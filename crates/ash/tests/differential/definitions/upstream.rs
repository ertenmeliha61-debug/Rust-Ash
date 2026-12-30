// Generated from the tests of the original by tools/differential/definitions/upstream.exs.
use super::support;
pub mod support_definitions {
// Generated from the definitions in Elixir by tools/differential/definitions.
use ash::prelude::*;
use super::support::{self, Definition};

pub fn definitions() -> Vec<Definition> {
    vec![
        Definition::Domain("Ash.Test.Domain", AshTestDomain::try_domain),
        Definition::Domain("Ash.Test.Flow.Domain", AshTestFlowDomain::try_domain),
        Definition::Resource("Ash.Test.Flow.Org", AshTestFlowOrg::try_resource),
        Definition::Resource("Ash.Test.Flow.User", AshTestFlowUser::try_resource),
        Definition::Resource("Ash.Test.Support.LazyAggregateTarget", AshTestSupportLazyAggregateTarget::try_resource),
        Definition::Domain("Ash.Test.Manifest.Domain", AshTestManifestDomain::try_domain),
        Definition::Resource("Ash.Test.Manifest.AggregateChild", AshTestManifestAggregateChild::try_resource),
        Definition::Resource("Ash.Test.Manifest.AggregateHolder", AshTestManifestAggregateHolder::try_resource),
        Definition::Resource("Ash.Test.Manifest.AggregateSource", AshTestManifestAggregateSource::try_resource),
        Definition::Resource("Ash.Test.Manifest.Article", AshTestManifestArticle::try_resource),
        Definition::Resource("Ash.Test.Manifest.Content", AshTestManifestContent::try_resource),
        Definition::Resource("Ash.Test.Manifest.AggregateFirstMeta", AshTestManifestAggregateFirstMeta::try_resource),
        Definition::Resource("Ash.Test.Manifest.AggregateListMeta", AshTestManifestAggregateListMeta::try_resource),
        Definition::Resource("Ash.Test.Manifest.AggregateNestedFirstMeta", AshTestManifestAggregateNestedFirstMeta::try_resource),
        Definition::Resource("Ash.Test.Manifest.AggregateNestedListMeta", AshTestManifestAggregateNestedListMeta::try_resource),
        Definition::Resource("Ash.Test.Manifest.AggregateShadowedMeta", AshTestManifestAggregateShadowedMeta::try_resource),
        Definition::Resource("Ash.Test.Manifest.AggregateUnrelatedFirstMeta", AshTestManifestAggregateUnrelatedFirstMeta::try_resource),
        Definition::Resource("Ash.Test.Manifest.AggregateUnrelatedListMeta", AshTestManifestAggregateUnrelatedListMeta::try_resource),
        Definition::Resource("Ash.Test.Manifest.TaskMetadata", AshTestManifestTaskMetadata::try_resource),
        Definition::Resource("Ash.Test.Manifest.TodoContent.ChecklistContent", AshTestManifestTodoContentChecklistContent::try_resource),
        Definition::Resource("Ash.Test.Manifest.TodoContent.LinkContent", AshTestManifestTodoContentLinkContent::try_resource),
        Definition::Resource("Ash.Test.Manifest.TodoContent.TextContent", AshTestManifestTodoContentTextContent::try_resource),
        Definition::Resource("Ash.Test.Manifest.TodoMetadata", AshTestManifestTodoMetadata::try_resource),
        Definition::Resource("Ash.Test.Manifest.EmptyResource", AshTestManifestEmptyResource::try_resource),
        Definition::Resource("Ash.Test.Manifest.InputParsing.AttachmentFile", AshTestManifestInputParsingAttachmentFile::try_resource),
        Definition::Resource("Ash.Test.Manifest.InputParsing.AttachmentLink", AshTestManifestInputParsingAttachmentLink::try_resource),
        Definition::Resource("Ash.Test.Manifest.InputParsing.HistoryEntry", AshTestManifestInputParsingHistoryEntry::try_resource),
        Definition::Resource("Ash.Test.Manifest.InputParsing.NestedProfile", AshTestManifestInputParsingNestedProfile::try_resource),
        Definition::Resource("Ash.Test.Manifest.InputParsing.Profile", AshTestManifestInputParsingProfile::try_resource),
        Definition::Resource("Ash.Test.Manifest.InputParsing.Resource", AshTestManifestInputParsingResource::try_resource),
        Definition::Resource("Ash.Test.Manifest.InputParsing.TaggedStatus", AshTestManifestInputParsingTaggedStatus::try_resource),
        Definition::Resource("Ash.Test.Manifest.InputParsing.TextContent", AshTestManifestInputParsingTextContent::try_resource),
        Definition::Resource("Ash.Test.Manifest.MapFieldResource", AshTestManifestMapFieldResource::try_resource),
        Definition::Resource("Ash.Test.Manifest.NestedMapResource", AshTestManifestNestedMapResource::try_resource),
        Definition::Resource("Ash.Test.Manifest.NoRelationshipsResource", AshTestManifestNoRelationshipsResource::try_resource),
        Definition::Resource("Ash.Test.Manifest.NotExposed", AshTestManifestNotExposed::try_resource),
        Definition::Resource("Ash.Test.Manifest.OrgTodo", AshTestManifestOrgTodo::try_resource),
        Definition::Resource("Ash.Test.Manifest.Post", AshTestManifestPost::try_resource),
        Definition::Resource("Ash.Test.Manifest.PostComment", AshTestManifestPostComment::try_resource),
        Definition::Resource("Ash.Test.Manifest.Subscription", AshTestManifestSubscription::try_resource),
        Definition::Resource("Ash.Test.Manifest.Task", AshTestManifestTask::try_resource),
        Definition::Resource("Ash.Test.Manifest.TenantSetting", AshTestManifestTenantSetting::try_resource),
        Definition::Resource("Ash.Test.Manifest.Todo", AshTestManifestTodo::try_resource),
        Definition::Resource("Ash.Test.Manifest.TodoComment", AshTestManifestTodoComment::try_resource),
        Definition::Resource("Ash.Test.Manifest.User", AshTestManifestUser::try_resource),
        Definition::Resource("Ash.Test.Manifest.UserSettings", AshTestManifestUserSettings::try_resource),
        Definition::Domain("Ash.Test.Support.PolicyComplex.Domain", AshTestSupportPolicyComplexDomain::try_domain),
        Definition::Resource("Ash.Test.Support.PolicyComplex.Bio", AshTestSupportPolicyComplexBio::try_resource),
        Definition::Resource("Ash.Test.Support.PolicyComplex.Comment", AshTestSupportPolicyComplexComment::try_resource),
        Definition::Resource("Ash.Test.Support.PolicyComplex.FriendLink", AshTestSupportPolicyComplexFriendLink::try_resource),
        Definition::Resource("Ash.Test.Support.PolicyComplex.Post", AshTestSupportPolicyComplexPost::try_resource),
        Definition::Resource("Ash.Test.Support.PolicyComplex.User", AshTestSupportPolicyComplexUser::try_resource),
        Definition::Domain("Ash.Test.Support.PolicyField.Domain", AshTestSupportPolicyFieldDomain::try_domain),
        Definition::Resource("Ash.Test.Support.PolicyField.AdminNote", AshTestSupportPolicyFieldAdminNote::try_resource),
        Definition::Resource("Ash.Test.Support.PolicyField.HoursBenchmark", AshTestSupportPolicyFieldHoursBenchmark::try_resource),
        Definition::Resource("Ash.Test.Support.PolicyField.Post", AshTestSupportPolicyFieldPost::try_resource),
        Definition::Resource("Ash.Test.Support.PolicyField.Project", AshTestSupportPolicyFieldProject::try_resource),
        Definition::Resource("Ash.Test.Support.PolicyField.ProjectTicket", AshTestSupportPolicyFieldProjectTicket::try_resource),
        Definition::Resource("Ash.Test.Support.PolicyField.RestrictedNote", AshTestSupportPolicyFieldRestrictedNote::try_resource),
        Definition::Resource("Ash.Test.Support.PolicyField.Ticket", AshTestSupportPolicyFieldTicket::try_resource),
        Definition::Resource("Ash.Test.Support.PolicyField.User", AshTestSupportPolicyFieldUser::try_resource),
        Definition::Domain("Ash.Test.Support.PolicyRbac.Domain", AshTestSupportPolicyRbacDomain::try_domain),
        Definition::Resource("Ash.Test.Support.PolicyRbac.File", AshTestSupportPolicyRbacFile::try_resource),
        Definition::Resource("Ash.Test.Support.PolicyRbac.Membership", AshTestSupportPolicyRbacMembership::try_resource),
        Definition::Resource("Ash.Test.Support.PolicyRbac.Organization", AshTestSupportPolicyRbacOrganization::try_resource),
        Definition::Resource("Ash.Test.Support.PolicyRbac.User", AshTestSupportPolicyRbacUser::try_resource),
        Definition::Domain("Ash.Test.Support.PolicySimple.Domain", AshTestSupportPolicySimpleDomain::try_domain),
        Definition::Resource("Ash.Test.Support.PolicySimple.Always", AshTestSupportPolicySimpleAlways::try_resource),
        Definition::Resource("Ash.Test.Support.PolicySimple.Car", AshTestSupportPolicySimpleCar::try_resource),
        Definition::Resource("Ash.Test.Support.PolicySimple.CarUser", AshTestSupportPolicySimpleCarUser::try_resource),
        Definition::Resource("Ash.Test.Support.PolicySimple.Context", AshTestSupportPolicySimpleContext::try_resource),
        Definition::Resource("Ash.Test.Support.PolicySimple.Foo", AshTestSupportPolicySimpleFoo::try_resource),
        Definition::Resource("Ash.Test.Support.PolicySimple.Organization", AshTestSupportPolicySimpleOrganization::try_resource),
        Definition::Resource("Ash.Test.Support.PolicySimple.Post", AshTestSupportPolicySimplePost::try_resource),
        Definition::Resource("Ash.Test.Support.PolicySimple.Trip", AshTestSupportPolicySimpleTrip::try_resource),
        Definition::Resource("Ash.Test.Support.PolicySimple.Tweet", AshTestSupportPolicySimpleTweet::try_resource),
        Definition::Resource("Ash.Test.Support.PolicySimple.TwoFilters", AshTestSupportPolicySimpleTwoFilters::try_resource),
        Definition::Resource("Ash.Test.Support.PolicySimple.User", AshTestSupportPolicySimpleUser::try_resource),
        Definition::Resource("Ash.Test.Temporal.EtsVersioned", AshTestTemporalEtsVersioned::try_resource),
        Definition::Resource("Ash.Test.Temporal.Gated", AshTestTemporalGated::try_resource),
        Definition::Resource("Ash.Test.Temporal.Precise", AshTestTemporalPrecise::try_resource),
        Definition::Resource("Ash.Test.Temporal.Thing", AshTestTemporalThing::try_resource),
        Definition::Resource("Ash.Test.Temporal.Versioned", AshTestTemporalVersioned::try_resource),
        Definition::Resource("Ash.Test.Temporal.VersionedNote", AshTestTemporalVersionedNote::try_resource),
    ]
}

support::authorizer!(AshTestAuthorizer, "Ash.Test.Authorizer");

domain! {
    pub AshTestDomain, name: "Ash.Test.Domain";
    resources {
        allow_unregistered? true
    }
}

support::custom_type!(AshTestDumpTestType, "Ash.Test.DumpTestType", String);

enum_type! {
    pub Status, name: "Status" { :open, :"Closed", :"NeverHappened", :"Always_Was" }
}

enum_type! {
    pub DescriptiveEnum, name: "DescriptiveEnum" { foo: "Clearly a foo", bar: "Obviously a bar", baz: "Undoubtedly a baz", :a_thing_with_no_description, another_thing_with_no_description: nil, with_details: [description: "Look I have a description", label: "I have a label"] }
}

enum_type! {
    pub OverriddenEnum, name: "OverriddenEnum" { :active, :inactive, :archived }
}

enum_type! {
    pub StringEnum, name: "StringEnum" { "foo", "bar", "baz" }
}

enum_type! {
    pub MixedEnum, name: "MixedEnum" { :foo, "bar", "baz", "Foo": "Awesome Description", "StringWithDetails": [description: "Look I have a description", label: "Awesome Label"], another_one: "Another Awesome Description", with_details: [description: "Look I have a description", label: "I have a label"] }
}

domain! {
    pub AshTestFlowDomain, name: "Ash.Test.Flow.Domain";
    resources {
        resource AshTestFlowUser
        resource AshTestFlowOrg
        allow_unregistered? true
    }
}

resource! {
    pub AshTestFlowOrg, name: "Ash.Test.Flow.Org", domain: AshTestFlowDomain, data_layer: ::ash::data_layer::mnesia::Mnesia;
    resource {
        description "Org model"
    }
    identities {
        identity :unique_name, [:name], pre_check_with: AshTestFlowDomain
    }
    actions {
        default_accept :*
        defaults [:read, :destroy, create: :*, update: :*]
        read :by_name {
            argument :name, :string, allow_nil?: false
            get? true
            filter expr((name == ^arg(:name)))
        }
    }
    attributes {
        uuid_primary_key :id
        attribute :name, :string {
            public? true
        }
    }
    relationships {
        has_many :users, AshTestFlowUser {
            public? true
        }
    }
}

resource! {
    pub AshTestFlowUser, name: "Ash.Test.Flow.User", domain: AshTestFlowDomain, data_layer: ::ash::data_layer::mnesia::Mnesia;
    resource {
        description "User model"
    }
    actions {
        default_accept [:first_name, :last_name, :email]
        defaults [:read, :destroy]
        read :for_org {
            argument :org, :uuid, allow_nil?: false
            filter expr((org_id == ^arg(:org)))
        }
        read :by_name {
            argument :name, :string, allow_nil?: false
            filter expr((first_name == ^arg(:name)))
        }
        create :create {
            description "Creating is serious business.\nFor serious people.\n"
            argument :org, :uuid, allow_nil?: false
            change manage_relationship(:org, type: :append_and_remove)
        }
        update :update {
            primary? true
        }
        update :approve {
            accept []
            change set_attribute(:approved, true)
        }
        update :unapprove {
            accept []
            change set_attribute(:approved, false)
        }
    }
    code_interface {
        define :to_approved, action: :approve
    }
    attributes {
        uuid_primary_key :id, description: "PK"
        attribute :first_name, :string, description: "User's first name", public?: true
        attribute :last_name, :string, description: "User's last name", public?: true
        attribute :email, :string, description: "User's email address.\nThis doesn't have any validation on it.\n", public?: true
        attribute :approved, :boolean {
            description "Is the user approved?"
        }
    }
    relationships {
        belongs_to :org, AshTestFlowOrg {
            public? true
            attribute_public? false
        }
    }
}

resource! {
    pub AshTestSupportLazyAggregateTarget, name: "Ash.Test.Support.LazyAggregateTarget", domain: AshTestDomain, data_layer: ::ash::data_layer::ets::Ets;
    ets {
        private? true
    }
    attributes {
        uuid_primary_key :id
        attribute :name, :string, public?: true
    }
    actions {
        defaults [:read, create: :*]
    }
}

new_type! {
    pub TypeLazyInitTestExample, name: "Type.LazyInitTest.Example", subtype_of: :map, constraints: [fields: [condition: [type: :string], field: [type: :string], operator: [type: :string], value: [type: :string], predicates: [type: {:array, TypeLazyInitTestExampleNested}]]]
}

new_type! {
    pub TypeLazyInitTestExampleNested, name: "Type.LazyInitTest.ExampleNested", subtype_of: TypeLazyInitTestExample, lazy_init?: true
}

domain! {
    pub AshTestManifestDomain, name: "Ash.Test.Manifest.Domain";
    resources {
        resource AshTestManifestTodo
        resource AshTestManifestTodoComment
        resource AshTestManifestUser
        resource AshTestManifestUserSettings
        resource AshTestManifestOrgTodo
        resource AshTestManifestTask
        resource AshTestManifestNotExposed
        resource AshTestManifestPost
        resource AshTestManifestPostComment
        resource AshTestManifestNoRelationshipsResource
        resource AshTestManifestEmptyResource
        resource AshTestManifestMapFieldResource
        resource AshTestManifestContent
        resource AshTestManifestArticle
        resource AshTestManifestSubscription
        resource AshTestManifestTenantSetting
        resource AshTestManifestInputParsingResource
        resource AshTestManifestNestedMapResource
        resource AshTestManifestAggregateHolder
        resource AshTestManifestAggregateSource
        resource AshTestManifestAggregateChild
    }
}

resource! {
    pub AshTestManifestAggregateChild, name: "Ash.Test.Manifest.AggregateChild", domain: AshTestManifestDomain, data_layer: ::ash::data_layer::ets::Ets;
    ets {
        private? true
    }
    attributes {
        uuid_primary_key :id
        attribute :nested_first_meta, AshTestManifestAggregateNestedFirstMeta
        attribute :nested_list_meta, AshTestManifestAggregateNestedListMeta
    }
    relationships {
        belongs_to :source, AshTestManifestAggregateSource
    }
    actions {
        defaults [:read]
    }
}

resource! {
    pub AshTestManifestAggregateHolder, name: "Ash.Test.Manifest.AggregateHolder", domain: AshTestManifestDomain, data_layer: ::ash::data_layer::ets::Ets;
    ets {
        private? true
    }
    attributes {
        uuid_primary_key :id
        attribute :shadowed_meta, :string
    }
    relationships {
        has_many :sources, AshTestManifestAggregateSource, destination_attribute: :holder_id
    }
    aggregates {
        first :first_meta, :sources, :first_meta, public?: true
        list :list_metas, :sources, :list_meta, public?: true
        first :unrelated_first_meta, AshTestManifestAggregateSource, :unrelated_first_meta, public?: true
        list :unrelated_list_metas, AshTestManifestAggregateSource, :unrelated_list_meta, public?: true
        first :nested_first_meta, :sources, :child_first_meta, public?: true
        list :nested_list_metas, :sources, :first_child_nested_list_meta, public?: true
        first :unrelated_shadowed_meta, AshTestManifestAggregateSource, :shadowed_meta, public?: true
    }
    actions {
        defaults [:read]
    }
}

resource! {
    pub AshTestManifestAggregateSource, name: "Ash.Test.Manifest.AggregateSource", domain: AshTestManifestDomain, data_layer: ::ash::data_layer::ets::Ets;
    ets {
        private? true
    }
    attributes {
        uuid_primary_key :id
        attribute :first_meta, AshTestManifestAggregateFirstMeta
        attribute :list_meta, AshTestManifestAggregateListMeta
        attribute :unrelated_first_meta, AshTestManifestAggregateUnrelatedFirstMeta
        attribute :unrelated_list_meta, AshTestManifestAggregateUnrelatedListMeta
        attribute :shadowed_meta, AshTestManifestAggregateShadowedMeta
    }
    relationships {
        belongs_to :holder, AshTestManifestAggregateHolder
        has_many :children, AshTestManifestAggregateChild, destination_attribute: :source_id
    }
    aggregates {
        first :child_first_meta, :children, :nested_first_meta
        first :first_child_nested_list_meta, :children, :nested_list_meta
    }
    actions {
        defaults [:read]
    }
}

resource! {
    pub AshTestManifestArticle, name: "Ash.Test.Manifest.Article", domain: AshTestManifestDomain, data_layer: ::ash::data_layer::ets::Ets;
    ets {
        private? true
    }
    attributes {
        uuid_primary_key :id
        attribute :hero_image_url, :string {
            allow_nil? false
            public? true
        }
        attribute :hero_image_alt, :string {
            allow_nil? false
            public? true
        }
        attribute :summary, :string {
            allow_nil? false
            public? true
        }
        attribute :body, :string {
            allow_nil? false
            public? true
        }
        create_timestamp :created_at {
            public? true
        }
        update_timestamp :updated_at {
            public? true
        }
    }
    relationships {
        belongs_to :content, AshTestManifestContent {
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
        action :get_important_dates, {:array, :date} {
            run |_, _| Ok(::ash::Value::Nil)
        }
        action :get_publication_date, :date {
            run |_, _| Ok(::ash::Value::Nil)
        }
    }
}

resource! {
    pub AshTestManifestContent, name: "Ash.Test.Manifest.Content", domain: AshTestManifestDomain, data_layer: ::ash::data_layer::ets::Ets, primary_read_warning?: false;
    ets {
        private? true
    }
    attributes {
        uuid_primary_key :id
        attribute :type, :atom {
            constraints [one_of: [:article]]
            allow_nil? false
            default :article
            public? true
        }
        attribute :title, :string {
            allow_nil? false
            public? true
        }
        attribute :thumbnail_url, :string {
            allow_nil? false
            public? true
        }
        attribute :thumbnail_alt, :string {
            allow_nil? false
            public? true
        }
        attribute :published_at, :utc_datetime {
            allow_nil? true
            public? true
        }
        attribute :category, :atom {
            constraints [one_of: [:fitness, :nutrition, :mindset, :progress]]
            allow_nil? false
            default :nutrition
            public? true
        }
        create_timestamp :created_at {
            public? true
        }
        update_timestamp :updated_at {
            public? true
        }
    }
    calculations {
        calculate :item, AshTestManifestContentItem, (support::stub("calculate", "Ash.Test.Manifest.ItemCalculation", support::keyword(Value::list([] as [Value; 0])), &["calculate"])) {
            public? true
        }
    }
    relationships {
        has_one :article, AshTestManifestArticle {
            public? true
        }
        belongs_to :author, AshTestManifestUser {
            public? true
        }
    }
    actions {
        defaults [:destroy]
        read :read {
            primary? true
            pagination required?: false, offset?: true, keyset?: true
            argument :include_unpublished, :boolean {
                allow_nil? true
                default false
            }
        }
        read :get_by_id {
            get_by :id
            argument :include_unpublished, :boolean {
                allow_nil? true
                default false
            }
        }
        create :create {
            primary? true
            accept [:type, :title, :thumbnail_url, :thumbnail_alt, :published_at, :category, :author_id]
            argument :item, :map {
                allow_nil? false
                constraints [fields: [hero_image_url: [type: :string], hero_image_alt: [type: :string], summary: [type: :string], body: [type: :string, allow_nil?: false]]]
            }
            argument :user_id, :uuid {
                allow_nil? false
            }
            change manage_relationship(:item, :article, type: :create)
            change manage_relationship(:user_id, :author, type: :append)
        }
        update :update {
            primary? true
            require_atomic? false
            accept [:type, :title, :thumbnail_url, :thumbnail_alt, :published_at, :category]
            argument :item, :map {
                allow_nil? true
            }
            change manage_relationship(:item, :article, type: :direct_control)
        }
    }
}

resource! {
    pub AshTestManifestAggregateFirstMeta, name: "Ash.Test.Manifest.AggregateFirstMeta", data_layer: :embedded;
    attributes {
        attribute :score, :integer, public?: true
    }
}

resource! {
    pub AshTestManifestAggregateListMeta, name: "Ash.Test.Manifest.AggregateListMeta", data_layer: :embedded;
    attributes {
        attribute :score, :integer, public?: true
    }
}

resource! {
    pub AshTestManifestAggregateNestedFirstMeta, name: "Ash.Test.Manifest.AggregateNestedFirstMeta", data_layer: :embedded;
    attributes {
        attribute :score, :integer, public?: true
    }
}

resource! {
    pub AshTestManifestAggregateNestedListMeta, name: "Ash.Test.Manifest.AggregateNestedListMeta", data_layer: :embedded;
    attributes {
        attribute :score, :integer, public?: true
    }
}

resource! {
    pub AshTestManifestAggregateShadowedMeta, name: "Ash.Test.Manifest.AggregateShadowedMeta", data_layer: :embedded;
    attributes {
        attribute :score, :integer, public?: true
    }
}

resource! {
    pub AshTestManifestAggregateUnrelatedFirstMeta, name: "Ash.Test.Manifest.AggregateUnrelatedFirstMeta", data_layer: :embedded;
    attributes {
        attribute :score, :integer, public?: true
    }
}

resource! {
    pub AshTestManifestAggregateUnrelatedListMeta, name: "Ash.Test.Manifest.AggregateUnrelatedListMeta", data_layer: :embedded;
    attributes {
        attribute :score, :integer, public?: true
    }
}

resource! {
    pub AshTestManifestTaskMetadata, name: "Ash.Test.Manifest.TaskMetadata", data_layer: :embedded;
    attributes {
        uuid_primary_key :id
        attribute :notes, :string {
            public? true
            allow_nil? true
        }
        attribute :created_by?, :string {
            public? true
            allow_nil? false
        }
        attribute :is_public?, :boolean {
            public? true
            allow_nil? false
            default false
        }
        attribute :priority_level, :integer {
            public? true
            allow_nil? true
            constraints [min: 1, max: 5]
        }
    }
}

resource! {
    pub AshTestManifestTodoContentChecklistContent, name: "Ash.Test.Manifest.TodoContent.ChecklistContent", data_layer: :embedded;
    attributes {
        uuid_primary_key :id
        attribute :title, :string, public?: true, allow_nil?: false
        attribute :items, {:array, :map}, public?: true, default: [], constraints: [items: [fields: [text: [type: :string, allow_nil?: false], completed: [type: :boolean], created_at: [type: :utc_datetime]]]]
        attribute :is_active?, :boolean, public?: true, default: true
        attribute :allow_reordering, :boolean, public?: true, default: true
        attribute :content_type, :string, public?: true, default: "checklist"
    }
    calculations {
        calculate :total_items, :integer, expr(length(items)) {
            public? true
        }
        calculate :completed_count, :integer, expr(0) {
            public? true
        }
        calculate :progress_percentage, :float, expr(0.0) {
            public? true
        }
    }
    actions {
        defaults [:read, :update, :destroy]
        read :read_with_arg {
            argument :is_active?, :boolean
        }
        create :create {
            primary? true
            accept [:title, :items, :allow_reordering]
        }
    }
}

resource! {
    pub AshTestManifestTodoContentLinkContent, name: "Ash.Test.Manifest.TodoContent.LinkContent", data_layer: :embedded;
    attributes {
        uuid_primary_key :id
        attribute :url, :string, public?: true, allow_nil?: false, constraints: [match: r"^https?://"]
        attribute :title, :string, public?: true
        attribute :description, :string, public?: true
        attribute :preview_image_url, :string, public?: true
        attribute :is_external, :boolean, public?: true, default: true
        attribute :last_checked_at, :utc_datetime, public?: true
        attribute :content_type, :string, public?: true, default: "link"
    }
    calculations {
        calculate :display_title, :string, expr(if(is_nil(title), url, title)) {
            public? true
        }
        calculate :domain, :string, expr("example.com") {
            public? true
        }
        calculate :is_accessible, :boolean, expr(true) {
            public? true
        }
    }
    validations {
        validate present(:url), message: "URL is required"
        validate match(:url, r"^https?://") {
            message "URL must start with http or https"
        }
    }
    actions {
        defaults [:read, :update, :destroy]
        create :create {
            primary? true
            accept [:url, :title, :description, :preview_image_url, :is_external, :last_checked_at, :content_type]
        }
    }
}

resource! {
    pub AshTestManifestTodoContentTextContent, name: "Ash.Test.Manifest.TodoContent.TextContent", data_layer: :embedded;
    attributes {
        uuid_primary_key :id
        attribute :text, :string, public?: true, allow_nil?: false
        attribute :formatting, :atom, public?: true, constraints: [one_of: [:plain, :markdown, :html]], default: :plain
        attribute :word_count, :integer, public?: true, default: 0
        attribute :content_type, :string, public?: true, default: "text"
    }
    calculations {
        calculate :display_text, :string, expr(text) {
            public? true
        }
        calculate :is_formatted, :boolean, expr((formatting != :plain)) {
            public? true
        }
    }
    actions {
        defaults [:read, :update, :destroy]
        create :create {
            primary? true
            accept [:text, :formatting, :word_count]
        }
    }
}

resource! {
    pub AshTestManifestTodoMetadata, name: "Ash.Test.Manifest.TodoMetadata", data_layer: :embedded;
    attributes {
        uuid_primary_key :id
        attribute :category, :string, public?: true, allow_nil?: false
        attribute :subcategory, :string, public?: true
        attribute :external_reference, :string, public?: true, constraints: [match: r"^[A-Z]{2}-\d{4}$"]
        attribute :priority_score, :integer, public?: true, default: 0, constraints: [min: 0, max: 100]
        attribute :estimated_hours, :float, public?: true
        attribute :budget, :decimal, public?: true
        attribute :is_urgent, :boolean, public?: true, default: false
        attribute :status, :atom, public?: true, constraints: [one_of: [:draft, :active, :archived]], default: :draft
        attribute :deadline, :date, public?: true
        attribute :created_at, :utc_datetime, public?: true, default: ::ash::Value::now
        attribute :reminder_time, :naive_datetime, public?: true
        attribute :estimated_duration, :duration, public?: true
        attribute :tags, {:array, :string}, public?: true, default: []
        attribute :labels, {:array, :atom}, public?: true, default: []
        attribute :custom_fields, :map, public?: true, default: %{}
        attribute :settings, :map, public?: true, constraints: [fields: [notifications: [type: :boolean], auto_archive: [type: :boolean], reminder_frequency: [type: :integer]]]
        attribute :advanced_settings, :map, public?: true, constraints: [fields: [theme: [type: :string, allow_nil?: false], display: [type: :map, constraints: [fields: [font_size: [type: :integer], color_scheme: [type: :string], compact_mode: [type: :boolean]]]], sync: [type: :map, constraints: [fields: [enabled: [type: :boolean], interval_minutes: [type: :integer], last_sync: [type: :utc_datetime]]]]]]
        attribute :priority_info, :union, public?: true, constraints: [types: [simple: [type: :string], detailed: [type: :map, constraints: [fields: [level: [type: :integer, allow_nil?: false], reason: [type: :string], assigned_by: [type: :string]]]]]]
        attribute :creator_id, :uuid, public?: true
        attribute :project_id, :uuid, public?: true
        attribute :internal_notes, :string, public?: false
    }
    calculations {
        calculate :display_category, :string, expr((category || "Uncategorized")) {
            public? true
        }
        calculate :adjusted_priority, :integer, (support::stub("calculate", "Ash.Test.Manifest.TodoMetadata.AdjustedPriorityCalculation", support::keyword(Value::list([] as [Value; 0])), &["calculate"])) {
            public? true
            argument :urgency_multiplier, :float, default: 1.0, allow_nil?: false
            argument :deadline_factor, :boolean, default: true
            argument :user_bias, :integer, default: 0, constraints: [min: -10, max: 10]
        }
        calculate :is_overdue, :boolean, expr(if(is_nil(deadline), false, (deadline < ^(support::today())))) {
            public? true
        }
        calculate :formatted_summary, :string, (support::stub("calculate", "Ash.Test.Manifest.TodoMetadata.FormattedSummaryCalculation", support::keyword(Value::list([] as [Value; 0])), &["calculate"])) {
            public? true
            argument :format, :atom, constraints: [one_of: [:short, :detailed, :json]], default: :short
            argument :include_metadata, :boolean, default: false
        }
        calculate :internal_score, :integer, expr((priority_score * 2)) {
            public? false
        }
    }
    validations {
        validate present(:category), message: "Category is required"
        validate compare(:priority_score, greater_than_or_equal_to: 0)
    }
    identities {
        identity :unique_external_reference, [:external_reference]
    }
    actions {
        defaults [:read, :update, :destroy]
        create :create {
            primary? true
            accept [:category, :subcategory, :external_reference, :priority_score, :estimated_hours, :budget, :is_urgent, :status, :deadline, :created_at, :reminder_time, :tags, :labels, :custom_fields, :settings, :creator_id, :project_id]
        }
        create :create_with_defaults {
            accept [:category, :priority_score]
        }
        update :archive {
            accept []
            change set_attribute(:status, :archived)
        }
    }
}

resource! {
    pub AshTestManifestEmptyResource, name: "Ash.Test.Manifest.EmptyResource", domain: AshTestManifestDomain, data_layer: ::ash::data_layer::ets::Ets;
    ets {
        private? true
    }
    attributes {
        uuid_primary_key :id, public?: false
    }
    actions {
        defaults [:read]
    }
}

resource! {
    pub AshTestManifestInputParsingAttachmentFile, name: "Ash.Test.Manifest.InputParsing.AttachmentFile", data_layer: :embedded;
    attributes {
        attribute :attachment_type, :string {
            allow_nil? false
            default "file"
            public? true
        }
        attribute :filename, :string {
            allow_nil? false
            public? true
        }
        attribute :mime_type, :string {
            allow_nil? true
            public? true
        }
        attribute :is_public_1?, :boolean {
            default true
            public? true
        }
        attribute :size_bytes_1, :integer {
            allow_nil? true
            public? true
        }
    }
    actions {
        defaults [:read, :destroy, create: :*, update: :*]
    }
}

resource! {
    pub AshTestManifestInputParsingAttachmentLink, name: "Ash.Test.Manifest.InputParsing.AttachmentLink", data_layer: :embedded;
    attributes {
        attribute :attachment_type, :string {
            allow_nil? false
            default "link"
            public? true
        }
        attribute :url, :string {
            allow_nil? false
            public? true
        }
        attribute :title, :string {
            allow_nil? true
            public? true
        }
        attribute :is_external_1?, :boolean {
            default true
            public? true
        }
        attribute :click_count_1, :integer {
            default 0
            public? true
        }
    }
    actions {
        defaults [:read, :destroy, create: :*, update: :*]
    }
}

new_type! {
    pub AshTestManifestInputParsingDataContentMap, name: "Ash.Test.Manifest.InputParsing.DataContentMap", subtype_of: :map, constraints: [fields: [item_count: [type: :integer, allow_nil?: false], is_cached?: [type: :boolean, allow_nil?: true]]]
}

new_type! {
    pub AshTestManifestInputParsingDeepNestedSettings, name: "Ash.Test.Manifest.InputParsing.DeepNestedSettings", subtype_of: :map, constraints: [fields: [display_name: [type: :string, allow_nil?: false], is_enabled_1?: [type: :boolean, allow_nil?: true], inner_config: [type: AshTestManifestInputParsingInnerConfig, allow_nil?: true]]]
}

resource! {
    pub AshTestManifestInputParsingHistoryEntry, name: "Ash.Test.Manifest.InputParsing.HistoryEntry", data_layer: :embedded;
    attributes {
        attribute :action_name, :string {
            allow_nil? false
            public? true
        }
        attribute :timestamp, :utc_datetime {
            allow_nil? false
            public? true
        }
        attribute :change_count_1, :integer {
            default 1
            public? true
        }
        attribute :was_reverted?, :boolean {
            default false
            public? true
        }
        attribute :details, :map {
            allow_nil? true
            public? true
        }
    }
    actions {
        defaults [:read, :destroy, create: :*, update: :*]
    }
}

new_type! {
    pub AshTestManifestInputParsingInnerConfig, name: "Ash.Test.Manifest.InputParsing.InnerConfig", subtype_of: :map, constraints: [fields: [max_retries_1: [type: :integer, allow_nil?: false], is_cached?: [type: :boolean, allow_nil?: true], timeout_ms: [type: :integer, allow_nil?: true]]]
}

new_type! {
    pub AshTestManifestInputParsingInputDataMap, name: "Ash.Test.Manifest.InputParsing.InputDataMap", subtype_of: :map, constraints: [fields: [item_name: [type: :string, allow_nil?: false], is_valid?: [type: :boolean, allow_nil?: true]]]
}

new_type! {
    pub AshTestManifestInputParsingLocationTuple, name: "Ash.Test.Manifest.InputParsing.LocationTuple", subtype_of: :tuple, constraints: [fields: [lat_1: [type: :float, allow_nil?: false], lng_1: [type: :float, allow_nil?: false], is_verified?: [type: :boolean, allow_nil?: true]]]
}

resource! {
    pub AshTestManifestInputParsingNestedProfile, name: "Ash.Test.Manifest.InputParsing.NestedProfile", data_layer: :embedded;
    attributes {
        attribute :section_name, :string {
            allow_nil? false
            public? true
        }
        attribute :level_1?, :boolean {
            default false
            public? true
        }
        attribute :has_details?, :boolean {
            default true
            public? true
        }
        attribute :detail_profile, AshTestManifestInputParsingProfile {
            allow_nil? true
            public? true
        }
        attribute :detail_stats, AshTestManifestInputParsingStats {
            allow_nil? true
            public? true
        }
    }
    actions {
        defaults [:read, :destroy, create: :*, update: :*]
    }
}

new_type! {
    pub AshTestManifestInputParsingNestedSettings, name: "Ash.Test.Manifest.InputParsing.NestedSettings", subtype_of: :map, constraints: [fields: [display_name: [type: :string, allow_nil?: false], is_enabled_1?: [type: :boolean, allow_nil?: true], inner_config: [type: :map, allow_nil?: true, constraints: [fields: [max_retries_1: [type: :integer, allow_nil?: false], is_cached?: [type: :boolean, allow_nil?: true], timeout_ms: [type: :integer, allow_nil?: true]]]]]]
}

new_type! {
    pub AshTestManifestInputParsingOptions, name: "Ash.Test.Manifest.InputParsing.Options", subtype_of: :map, constraints: [fields: [cache_enabled_1?: [type: :boolean, allow_nil?: true], retry_limit: [type: :integer, allow_nil?: true]]]
}

new_type! {
    pub AshTestManifestInputParsingPreferencesKeyword, name: "Ash.Test.Manifest.InputParsing.PreferencesKeyword", subtype_of: :keyword, constraints: [fields: [theme_1: [type: :string, allow_nil?: false], font_size: [type: :integer, allow_nil?: true], is_dark_mode?: [type: :boolean, allow_nil?: true]]]
}

new_type! {
    pub AshTestManifestInputParsingProcessProfileResult, name: "Ash.Test.Manifest.InputParsing.ProcessProfileResult", subtype_of: :map, constraints: [fields: [profile_name: [type: :string, allow_nil?: false], is_processed?: [type: :boolean, allow_nil?: false]]]
}

resource! {
    pub AshTestManifestInputParsingProfile, name: "Ash.Test.Manifest.InputParsing.Profile", data_layer: :embedded;
    attributes {
        attribute :display_name, :string {
            allow_nil? false
            public? true
        }
        attribute :bio_text_1, :string {
            allow_nil? true
            public? true
        }
        attribute :is_public?, :boolean {
            default true
            public? true
        }
        attribute :follower_count, :integer {
            default 0
            public? true
        }
    }
    actions {
        defaults [:read, :destroy, create: :*, update: :*]
    }
}

resource! {
    pub AshTestManifestInputParsingResource, name: "Ash.Test.Manifest.InputParsing.Resource", domain: AshTestManifestDomain, data_layer: ::ash::data_layer::ets::Ets, primary_read_warning?: false;
    ets {
        private? true
    }
    attributes {
        uuid_primary_key :id
        attribute :user_name, :string {
            allow_nil? false
            public? true
        }
        attribute :email_address, :string {
            allow_nil? false
            public? true
        }
        attribute :display_name, :string {
            allow_nil? true
            public? true
        }
        attribute :is_active?, :boolean {
            default true
            public? true
        }
        attribute :has_data?, :boolean {
            default false
            public? true
        }
        attribute :version_1, :integer {
            default 1
            public? true
        }
        attribute :settings, :map {
            public? true
            constraints [fields: [notification_enabled: [type: :boolean, allow_nil?: false], theme_name: [type: :string, allow_nil?: true], retry_count: [type: :integer, allow_nil?: true]]]
        }
        attribute :stats, AshTestManifestInputParsingStats {
            public? true
        }
        attribute :profile_data, AshTestManifestInputParsingProfile {
            public? true
        }
        attribute :history, {:array, AshTestManifestInputParsingHistoryEntry} {
            default []
            public? true
        }
        attribute :content, :union {
            public? true
            constraints [types: [text: [type: AshTestManifestInputParsingTextContent, tag: :content_type, tag_value: "text"], data: [type: AshTestManifestInputParsingDataContentMap, tag: :content_type, tag_value: "data"], simple_value: [type: :string]], storage: :type_and_value]
        }
        attribute :location, AshTestManifestInputParsingLocationTuple {
            public? true
        }
        attribute :preferences, AshTestManifestInputParsingPreferencesKeyword {
            public? true
        }
        attribute :deep_settings, AshTestManifestInputParsingDeepNestedSettings {
            public? true
        }
        attribute :nested_profile, AshTestManifestInputParsingNestedProfile {
            public? true
        }
        attribute :tagged_status, :union {
            public? true
            constraints [types: [active: [type: AshTestManifestInputParsingTaggedStatus, tag: :status_type, tag_value: "active"], inactive: [type: AshTestManifestInputParsingTaggedStatus, tag: :status_type, tag_value: "inactive"]], storage: :map_with_tag]
        }
        attribute :attachments, {:array, :union} {
            public? true
            default []
            constraints [items: [types: [file: [type: AshTestManifestInputParsingAttachmentFile, tag: :attachment_type, tag_value: "file"], link: [type: AshTestManifestInputParsingAttachmentLink, tag: :attachment_type, tag_value: "link"], note: [type: :string]]]]
        }
        create_timestamp :created_at {
            public? true
        }
        update_timestamp :updated_at
    }
    actions {
        defaults [:destroy]
        read :read {
            primary? true
        }
        read :get_by_id {
            get_by :id
        }
        read :search {
            argument :query, :string, allow_nil?: false
            argument :include_deleted?, :boolean {
                default false
            }
            argument :filter_by_1?, :boolean {
                default false
            }
            filter expr((contains(user_name, ^arg(:query)) or contains(email_address, ^arg(:query))))
        }
        create :create {
            primary? true
            accept [:user_name, :email_address, :display_name, :is_active?, :has_data?, :version_1, :settings, :stats, :profile_data, :history, :content, :location, :preferences, :deep_settings, :nested_profile, :tagged_status, :attachments]
        }
        create :create_with_args {
            accept [:user_name, :email_address, :is_active?, :has_data?, :settings]
            argument :is_urgent?, :boolean {
                default false
            }
            argument :priority_1, :integer {
                default 1
            }
            argument :extra_data, :map {
                allow_nil? true
            }
        }
        update :update {
            primary? true
            require_atomic? false
            accept [:user_name, :email_address, :display_name, :is_active?, :has_data?, :version_1, :settings, :stats, :profile_data, :history, :content, :location, :preferences, :deep_settings, :nested_profile, :tagged_status, :attachments]
        }
        action :process_data, :map {
            constraints [fields: [processed: [type: :boolean, allow_nil?: false], result_count: [type: :integer, allow_nil?: false]]]
            argument :input_data, AshTestManifestInputParsingInputDataMap {
                allow_nil? false
            }
            argument :options, AshTestManifestInputParsingOptions {
                allow_nil? true
            }
            run |_, _| Ok(::ash::Value::Nil)
        }
        action :process_profile, AshTestManifestInputParsingProcessProfileResult {
            argument :profile, AshTestManifestInputParsingProfile {
                allow_nil? false
            }
            argument :nested, AshTestManifestInputParsingNestedProfile {
                allow_nil? true
            }
            run |_, _| Ok(::ash::Value::Nil)
        }
    }
}

new_type! {
    pub AshTestManifestInputParsingStats, name: "Ash.Test.Manifest.InputParsing.Stats", subtype_of: :map, constraints: [fields: [total_count_1: [type: :integer, allow_nil?: false], is_complete?: [type: :boolean, allow_nil?: true], last_updated_at: [type: :utc_datetime, allow_nil?: true]]]
}

resource! {
    pub AshTestManifestInputParsingTaggedStatus, name: "Ash.Test.Manifest.InputParsing.TaggedStatus", data_layer: :embedded;
    attributes {
        attribute :status_type, :string {
            allow_nil? false
            public? true
        }
        attribute :message, :string {
            allow_nil? true
            public? true
        }
        attribute :is_final?, :boolean {
            default false
            public? true
        }
        attribute :priority_1, :integer {
            default 0
            public? true
        }
    }
    actions {
        defaults [:read, :destroy, create: :*, update: :*]
    }
}

resource! {
    pub AshTestManifestInputParsingTextContent, name: "Ash.Test.Manifest.InputParsing.TextContent", data_layer: :embedded;
    attributes {
        attribute :content_type, :string {
            allow_nil? false
            public? true
        }
        attribute :body, :string {
            allow_nil? false
            public? true
        }
        attribute :word_count_1, :integer {
            default 0
            public? true
        }
        attribute :is_formatted?, :boolean {
            default false
            public? true
        }
    }
    actions {
        defaults [:read, :destroy, create: :*, update: :*]
    }
}

resource! {
    pub AshTestManifestMapFieldResource, name: "Ash.Test.Manifest.MapFieldResource", domain: AshTestManifestDomain, data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        uuid_primary_key :id
        attribute :metadata, AshTestManifestCustomMetadata {
            public? true
        }
    }
    actions {
        default_accept :*
        defaults [:read, :destroy, create: :*, update: :*]
    }
}

resource! {
    pub AshTestManifestNestedMapResource, name: "Ash.Test.Manifest.NestedMapResource", domain: AshTestManifestDomain, data_layer: ::ash::data_layer::ets::Ets;
    ets {
        private? true
    }
    attributes {
        uuid_primary_key :id
    }
    actions {
        defaults [:read, :destroy]
        action :list_users_map, :map {
            constraints [fields: [results: [type: {:array, :map}, constraints: [items: [fields: [id: [type: :string], email: [type: :string], first_name: [type: :string, allow_nil?: true], last_name: [type: :string, allow_nil?: true], phone: [type: :string, allow_nil?: true], is_admin: [type: :boolean, allow_nil?: true], confirmed_at: [type: :utc_datetime_usec, allow_nil?: true], inserted_at: [type: :utc_datetime_usec]]]]], total_count: [type: :integer]]]
            run |_, _| Ok(::ash::Value::Nil)
        }
        action :get_metrics, :map {
            constraints [fields: [total: [type: :integer], last_week: [type: :integer], last_month: [type: :integer], last_year: [type: :integer]]]
            run |_, _| Ok(::ash::Value::Nil)
        }
        action :get_nested_stats, :map {
            constraints [fields: [user_stats: [type: :map, constraints: [fields: [active_users: [type: :integer], new_signups: [type: :integer], churn_rate: [type: :float]]]], content_stats: [type: :map, constraints: [fields: [total_posts: [type: :integer], posts_this_week: [type: :integer], avg_engagement_rate: [type: :float]]]]]]
            run |_, _| Ok(::ash::Value::Nil)
        }
    }
}

resource! {
    pub AshTestManifestNoRelationshipsResource, name: "Ash.Test.Manifest.NoRelationshipsResource", domain: AshTestManifestDomain, data_layer: ::ash::data_layer::ets::Ets;
    ets {
        private? true
    }
    attributes {
        uuid_primary_key :id
        attribute :name, :string, public?: true
    }
    actions {
        defaults [:read]
    }
}

resource! {
    pub AshTestManifestNotExposed, name: "Ash.Test.Manifest.NotExposed", domain: AshTestManifestDomain, data_layer: ::ash::data_layer::ets::Ets, primary_read_warning?: false;
    ets {
        private? true
    }
    attributes {
        uuid_primary_key :id
        attribute :name, :string {
            allow_nil? false
            public? true
        }
        attribute :email, :string {
            allow_nil? false
            public? true
        }
    }
    relationships {
        belongs_to :todo, AshTestManifestTodo {
            public? true
        }
    }
    actions {
        defaults [:read]
        create :create {
            accept [:email, :name]
        }
        update :update {
            accept [:name]
        }
        destroy :destroy {
            accept []
        }
    }
}

resource! {
    pub AshTestManifestOrgTodo, name: "Ash.Test.Manifest.OrgTodo", domain: AshTestManifestDomain, data_layer: ::ash::data_layer::ets::Ets, primary_read_warning?: false;
    ets {
        private? true
    }
    multitenancy {
        strategy :context
    }
    attributes {
        uuid_primary_key :id
        attribute :title, :string {
            allow_nil? false
            public? true
        }
        attribute :description, :string {
            public? true
        }
        attribute :completed, :boolean {
            default false
            public? true
        }
        attribute :status, AshTestManifestTodoStatus {
            default :pending
            public? true
        }
        attribute :priority, :atom {
            constraints [one_of: [:low, :medium, :high, :urgent]]
            default :medium
            public? true
        }
        attribute :due_date, :date {
            public? true
        }
        attribute :tags, {:array, :string} {
            default []
            public? true
        }
        attribute :metadata, :map {
            public? true
        }
        create_timestamp :created_at {
            public? true
        }
        update_timestamp :updated_at
    }
    relationships {
        belongs_to :user, AshTestManifestUser {
            allow_nil? false
            public? true
        }
    }
    aggregates {
    }
    calculations {
        calculate :is_overdue, :boolean, (support::stub("calculate", "Ash.Test.Manifest.IsOverdueCalculation", support::keyword(Value::list([] as [Value; 0])), &["calculate"])) {
            public? true
        }
        calculate :days_until_due, :integer, (support::stub("calculate", "Ash.Test.Manifest.Todo.SimpleDateCalculation", support::keyword(Value::list([] as [Value; 0])), &["calculate"])) {
            public? true
        }
        calculate :self, :struct, (support::stub("calculate", "Ash.Test.Manifest.SelfCalculation", support::keyword(Value::list([] as [Value; 0])), &["calculate"])) {
            constraints [instance_of: AshTestManifestOrgTodo]
            public? true
            argument :prefix, :string {
                allow_nil? true
                default nil
            }
        }
    }
    actions {
        defaults [:destroy]
        read :read {
            primary? true
            argument :filter_completed, :boolean
            argument :priority_filter, :atom {
                constraints [one_of: [:low, :medium, :high, :urgent]]
            }
            argument :internal_audit_mode, :boolean {
                public? false
                default false
            }
            filter expr((if(is_nil(^arg(:filter_completed)), do: true, else: (completed == ^arg(:filter_completed))) and if(is_nil(^arg(:priority_filter)), do: true, else: (priority == ^arg(:priority_filter)))))
        }
        read :get_by_id {
            get_by [:id]
        }
        create :create {
            primary? true
            accept [:title, :description, :status, :priority, :due_date, :tags, :metadata]
            argument :auto_complete, :boolean {
                default false
            }
            argument :user_id, :uuid {
                allow_nil? false
            }
            argument :internal_tracking_id, :string {
                public? false
                default nil
            }
            argument :number_of_employees, :integer {
                allow_nil? false
                constraints [min: 1, max: 1000]
            }
            argument :some_string, :string {
                allow_nil? false
                constraints [min_length: 1, max_length: 100]
            }
            argument :email, :string {
                allow_nil? false
                constraints [match: r"^[a-zA-Z0-9._%+-]+@[a-zA-Z0-9.-]+\.[a-zA-Z]{2,}$"]
            }
            argument :phone_number, :string {
                allow_nil? false
                constraints [match: r"^\+?[1-9]\d{1,14}$"]
            }
            argument :hex_color, :string {
                allow_nil? false
                constraints [match: r"^#[0-9A-Fa-f]{6}$"]
            }
            argument :slug, :string {
                allow_nil? false
                constraints [match: r"^[a-z0-9]+(?:-[a-z0-9]+)*$"]
            }
            argument :version, :string {
                allow_nil? false
                constraints [match: r"^\d+\.\d+\.\d+$"]
            }
            argument :case_insensitive_code, :string {
                allow_nil? false
                constraints [match: r"^[A-Z]{3}-\d{4}$"]
            }
            argument :optional_url, :string {
                allow_nil? true
                constraints [match: r"^https?://.+"]
            }
            argument :price, :float {
                allow_nil? false
                constraints [min: 0.0, max: 999999.99]
            }
            argument :temperature, :float {
                allow_nil? false
                constraints [greater_than: -273.15, less_than: 1.0e6]
            }
            argument :percentage, :float {
                allow_nil? false
                constraints [min: 0.0, max: 100.0]
            }
            argument :optional_rating, :float {
                allow_nil? true
                constraints [min: 0.0, max: 5.0]
            }
            argument :username, :ci_string {
                allow_nil? false
                constraints [min_length: 3, max_length: 20]
            }
            argument :company_name, :ci_string {
                allow_nil? false
                constraints [min_length: 2, max_length: 100, match: r"^[a-zA-Z0-9\s]+$"]
            }
            argument :country_code, :ci_string {
                allow_nil? false
                constraints [match: r"^[A-Z]{2}$"]
            }
            argument :optional_nickname, :ci_string {
                allow_nil? true
                constraints [min_length: 2, max_length: 15]
            }
            argument :address, :map {
                constraints [fields: [street_address: [type: :string, allow_nil?: false, description: "Street Address is required", constraints: [min_length: 5]], location_id: [type: :string, allow_nil?: false, description: "Postal code is required", constraints: [min_length: 5]], details: [type: :string, allow_nil?: true]]]
                allow_nil? false
            }
            change set_attribute(:completed, arg(:auto_complete))
            change manage_relationship(:user_id, :user, type: :append)
        }
        update :update {
            primary? true
            accept [:title, :description, :completed, :status, :priority, :due_date, :tags, :metadata]
        }
        update :complete {
            accept []
            change set_attribute(:completed, true)
        }
        update :set_priority {
            argument :priority, :atom {
                allow_nil? false
                constraints [one_of: [:low, :medium, :high, :urgent]]
            }
            argument :bypass_validation, :boolean {
                public? false
                default false
            }
            change set_attribute(:priority, arg(:priority))
        }
        action :bulk_complete, {:array, :uuid} {
            argument :todo_ids, {:array, :uuid}, allow_nil?: false
            run |_, _| Ok(::ash::Value::Nil)
        }
        action :get_statistics, :map {
            constraints [fields: [total: [type: :integer, allow_nil?: false], completed: [type: :integer, allow_nil?: false], pending: [type: :integer, allow_nil?: false], overdue: [type: :integer, allow_nil?: false]]]
            run |_, _| Ok(::ash::Value::Nil)
        }
        action :search, {:array, :struct} {
            constraints [items: [instance_of: AshTestManifestOrgTodo]]
            argument :query, :string, allow_nil?: false
            argument :include_completed, :boolean, default: true
            argument :debug_mode, :boolean {
                public? false
                default false
            }
            run |_, _| Ok(::ash::Value::Nil)
        }
    }
}

resource! {
    pub AshTestManifestPost, name: "Ash.Test.Manifest.Post", domain: AshTestManifestDomain, data_layer: ::ash::data_layer::ets::Ets;
    ets {
        private? true
    }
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
            constraints [one_of: [:draft, :published, :archived]]
            public? true
        }
        attribute :metadata, :map, public?: true
        attribute :internal_code, AshTestManifestTypesEmailString {
            public? false
        }
    }
    relationships {
        belongs_to :author, AshTestManifestUser, public?: true
        has_many :comments, AshTestManifestPostComment, destination_attribute: :post_id, public?: true
    }
    actions {
        defaults [:create, :read, :update, :destroy]
        update :update_internal_code {
            accept [:internal_code]
            metadata :preferences, AshTestManifestInputParsingPreferencesKeyword {
                allow_nil? false
            }
        }
        action :get_custom_metadata, AshTestManifestInputParsingOptions {
            argument :metadata, AshTestManifestCustomMetadata, allow_nil?: false
            run |_, _| Ok(::ash::Value::Nil)
        }
    }
}

resource! {
    pub AshTestManifestPostComment, name: "Ash.Test.Manifest.PostComment", domain: AshTestManifestDomain, data_layer: ::ash::data_layer::ets::Ets;
    ets {
        private? true
    }
    attributes {
        uuid_primary_key :id
        attribute :content, :string, allow_nil?: false, public?: true
        attribute :approved, :boolean, default: false, public?: true
    }
    relationships {
        belongs_to :post, AshTestManifestPost, public?: true
        belongs_to :author, AshTestManifestUser, public?: true
    }
    actions {
        defaults [:create, :read, :update, :destroy]
    }
}

resource! {
    pub AshTestManifestSubscription, name: "Ash.Test.Manifest.Subscription", domain: AshTestManifestDomain, data_layer: ::ash::data_layer::ets::Ets;
    ets {
        private? true
    }
    identities {
        identity :by_user_and_status, [:user_id, :is_active?], pre_check_with: AshTestManifestDomain
    }
    attributes {
        integer_primary_key :id
        attribute :user_id, :uuid {
            allow_nil? false
            public? true
        }
        attribute :plan, :string {
            allow_nil? false
            public? true
        }
        attribute :is_active?, :boolean {
            default true
            public? true
        }
        attribute :is_trial?, :boolean {
            default false
            public? true
        }
    }
    actions {
        defaults [:read, :destroy]
        read :get_by_id {
            get_by :id
        }
        create :create {
            accept [:user_id, :plan, :is_active?, :is_trial?]
            change |changeset, _| changeset
        }
        update :update {
            accept [:plan, :is_active?, :is_trial?]
        }
    }
}

resource! {
    pub AshTestManifestTask, name: "Ash.Test.Manifest.Task", domain: AshTestManifestDomain, data_layer: ::ash::data_layer::ets::Ets;
    ets {
        private? true
    }
    attributes {
        uuid_primary_key :id
        attribute :title, :string {
            allow_nil? false
            public? true
        }
        attribute :completed, :boolean {
            allow_nil? false
            default false
            public? true
        }
        attribute :archived?, :boolean {
            allow_nil? false
            default false
            public? true
        }
        attribute :metadata, AshTestManifestTaskMetadata {
            allow_nil? true
            public? true
        }
        attribute :stats, AshTestManifestTaskStats {
            allow_nil? true
            public? true
        }
        attribute :custom_id, AshTestManifestCustomIdentifier {
            allow_nil? true
            public? true
        }
        timestamps()
    }
    actions {
        defaults [:read]
        read :read_with_metadata {
            metadata :some_string, :string, allow_nil?: false, default: "default_value"
            metadata :some_number, :integer, allow_nil?: false, default: 123
            metadata :some_boolean, :boolean
            prepare |query, _| query
        }
        read :read_with_invalid_metadata_names {
            metadata :meta_1, :string, allow_nil?: false, default: "metadata_value"
            metadata :is_valid?, :boolean, allow_nil?: false, default: true
            metadata :field_2, :integer, allow_nil?: false, default: 999
            prepare |query, _| query
        }
        create :create {
            accept [:title]
            primary? true
            metadata :some_string, :string, allow_nil?: false
            metadata :some_number, :integer, allow_nil?: false
            metadata :some_boolean, :boolean
            change |changeset, _| changeset
        }
        update :update {
            accept [:title, :archived?, :stats]
            primary? true
            require_atomic? false
            metadata :some_string, :string, allow_nil?: false
            metadata :some_number, :integer, allow_nil?: false
            metadata :some_boolean, :boolean
            change |changeset, _| changeset
        }
        update :mark_completed {
            require_atomic? false
            metadata :some_string, :string, allow_nil?: false
            metadata :some_number, :integer, allow_nil?: false
            metadata :some_boolean, :boolean
            argument :is_task_completed_now?, :boolean {
                allow_nil? false
            }
            change |changeset, _| changeset
        }
        destroy :destroy {
            accept [:archived?]
            primary? true
            require_atomic? false
            metadata :some_string, :string, allow_nil?: false
            metadata :some_number, :integer, allow_nil?: false
            metadata :some_boolean, :boolean
            manual |changeset, _| Ok(::ash::Record::new(changeset.resource))
        }
        action :get_task_stats, AshTestManifestTaskStats {
            argument :task_id, :uuid, allow_nil?: false
            run |_, _| Ok(::ash::Value::Nil)
        }
        action :list_task_stats, {:array, AshTestManifestTaskStats} {
            run |_, _| Ok(::ash::Value::Nil)
        }
    }
}

resource! {
    pub AshTestManifestTenantSetting, name: "Ash.Test.Manifest.TenantSetting", domain: AshTestManifestDomain, data_layer: ::ash::data_layer::ets::Ets;
    ets {
        private? true
    }
    attributes {
        attribute :tenant_id, :uuid {
            allow_nil? false
            public? true
            primary_key? true
        }
        attribute :setting_key, :string {
            allow_nil? false
            public? true
            primary_key? true
        }
        attribute :value, :string {
            allow_nil? false
            public? true
        }
        attribute :description, :string {
            public? true
        }
    }
    actions {
        defaults [:read, :destroy]
        create :create {
            accept [:tenant_id, :setting_key, :value, :description]
        }
        update :update {
            accept [:value, :description]
        }
    }
}

resource! {
    pub AshTestManifestTodo, name: "Ash.Test.Manifest.Todo", domain: AshTestManifestDomain, data_layer: ::ash::data_layer::ets::Ets, primary_read_warning?: false;
    ets {
        private? true
    }
    attributes {
        uuid_primary_key :id
        attribute :title, :string {
            allow_nil? false
            public? true
        }
        attribute :description, :string {
            public? true
        }
        attribute :completed, :boolean {
            default false
            public? true
        }
        attribute :status, AshTestManifestTodoStatus {
            default :pending
            public? true
        }
        attribute :priority, :atom {
            constraints [one_of: [:low, :medium, :high, :urgent]]
            default :medium
            public? true
        }
        attribute :due_date, :date {
            public? true
        }
        attribute :priority_score, AshTestManifestTodoPriorityScore {
            public? true
        }
        attribute :color_palette, AshTestManifestTodoColorPalette {
            public? true
        }
        attribute :percentage, AshTestManifestTodoPercentage {
            public? true
        }
        attribute :tags, {:array, :string} {
            default []
            public? true
        }
        attribute :metadata, AshTestManifestTodoMetadata {
            public? true
        }
        attribute :metadata_history, {:array, AshTestManifestTodoMetadata} {
            default []
            public? true
        }
        attribute :content, :union {
            public? true
            constraints [types: [text: [type: AshTestManifestTodoContentTextContent, tag: :content_type, tag_value: "text"], checklist: [type: AshTestManifestTodoContentChecklistContent, tag: :content_type, tag_value: "checklist"], link: [type: AshTestManifestTodoContentLinkContent, tag: :content_type, tag_value: "link"], note: [type: :string], priority_value: [type: :integer, constraints: [min: 1, max: 10]]], storage: :type_and_value]
        }
        attribute :attachments, {:array, :union} {
            public? true
            default []
            constraints [items: [types: [file: [type: :map, tag: :attachment_type, tag_value: "file", constraints: [fields: [filename: [type: :string, allow_nil?: false], size: [type: :integer], mime_type: [type: :string]]]], image: [type: :map, tag: :attachment_type, tag_value: "image", constraints: [fields: [filename: [type: :string, allow_nil?: false], width: [type: :integer], height: [type: :integer], alt_text: [type: :string]]]], url: [type: :string, constraints: [match: r"^https?://"]]]]]
        }
        attribute :status_info, :union {
            public? true
            constraints [types: [simple: [type: :map, tag: :status_type, tag_value: "simple"], detailed: [type: :map, tag: :status_type, tag_value: "detailed"], automated: [type: :map, tag: :status_type, tag_value: "automated"]], storage: :map_with_tag]
        }
        attribute :timestamp_info, AshTestManifestTodoTimestamp {
            public? true
        }
        attribute :statistics, AshTestManifestTodoStatistics {
            public? true
        }
        attribute :options, :keyword {
            public? true
            allow_nil? true
            constraints [fields: [priority: [type: :integer, allow_nil?: false, description: "Priority level (1-10)", constraints: [min: 1, max: 10]], category: [type: :string, allow_nil?: true, description: "Todo category", constraints: [max_length: 50]], notify: [type: :boolean, allow_nil?: true, description: "Whether to send notifications"]]]
        }
        attribute :coordinates, :tuple {
            public? true
            constraints [fields: [latitude: [type: :float, allow_nil?: false, description: "Latitude coordinate", constraints: [min: -90.0, max: 90.0]], longitude: [type: :float, allow_nil?: false, description: "Longitude coordinate", constraints: [min: -180.0, max: 180.0]]]]
        }
        attribute :custom_data, :map {
            public? true
        }
        create_timestamp :created_at {
            public? true
        }
        update_timestamp :updated_at
    }
    relationships {
        belongs_to :user, AshTestManifestUser {
            allow_nil? false
            public? true
        }
        has_many :comments, AshTestManifestTodoComment {
            public? true
        }
        has_many :not_exposed_items, AshTestManifestNotExposed {
            public? true
        }
    }
    aggregates {
        count :comment_count, :comments {
            public? true
        }
        count :helpful_comment_count, :comments {
            public? true
            filter expr((is_helpful == true))
        }
        exists :has_comments, :comments {
            public? true
        }
        avg :average_rating, :comments, :rating {
            public? true
        }
        max :highest_rating, :comments, :rating {
            public? true
        }
        first :latest_comment_content, :comments, :content {
            public? true
            sort [created_at: :desc]
        }
        list :comment_authors, :comments, :author_name {
            public? true
        }
        first :latest_comment_id, :comments, :id {
            public? true
            sort [created_at: :desc]
        }
        list :recent_comment_ids, :comments, :id {
            public? true
            sort [created_at: :desc]
        }
        sum :total_weighted_score, :comments, :weighted_score {
            public? true
        }
        list :weighted_scores, :comments, :weighted_score {
            public? true
        }
        first :first_weighted_score, :comments, :weighted_score {
            public? true
        }
        max :max_weighted_score, :comments, :weighted_score {
            public? true
        }
        first :first_comment_metadata, :comments, :comment_metadata {
            public? true
            sort [created_at: :desc]
        }
        first :first_comment_author_info, :comments, :author_info {
            public? true
            sort [created_at: :desc]
        }
    }
    calculations {
        calculate :is_overdue, :boolean, (support::stub("calculate", "Ash.Test.Manifest.IsOverdueCalculation", support::keyword(Value::list([] as [Value; 0])), &["calculate"])) {
            public? true
        }
        calculate :days_until_due, :integer, (support::stub("calculate", "Ash.Test.Manifest.Todo.SimpleDateCalculation", support::keyword(Value::list([] as [Value; 0])), &["calculate"])) {
            public? true
        }
        calculate :self, :struct, (support::stub("calculate", "Ash.Test.Manifest.SelfCalculation", support::keyword(Value::list([] as [Value; 0])), &["calculate"])) {
            constraints [instance_of: AshTestManifestTodo]
            public? true
            argument :prefix, :string {
                allow_nil? true
                default nil
            }
            argument :count, :integer {
                allow_nil? true
                default nil
            }
            argument :enabled, :boolean {
                allow_nil? true
                default nil
            }
            argument :data, :map {
                allow_nil? true
                default nil
            }
        }
        calculate :summary, AshTestManifestTodoStatistics, (support::stub("calculate", "Ash.Test.Manifest.SummaryCalculation", support::keyword(Value::list([] as [Value; 0])), &["calculate"])) {
            public? true
        }
        calculate :filtered_data, :string, expr("filtered") {
            public? true
            argument :after_date, :date {
                allow_nil? true
                default nil
            }
            argument :user_id, :uuid {
                allow_nil? true
                default nil
            }
            argument :grouping, AshTestManifestTodoDateGrouping {
                allow_nil? true
                default nil
            }
        }
    }
    actions {
        defaults [:destroy]
        read :read {
            primary? true
            argument :filter_completed, :boolean
            argument :priority_filter, :atom {
                constraints [one_of: [:low, :medium, :high, :urgent]]
            }
            filter expr((if(is_nil(^arg(:filter_completed)), do: true, else: (completed == ^arg(:filter_completed))) and if(is_nil(^arg(:priority_filter)), do: true, else: (priority == ^arg(:priority_filter)))))
            pagination offset?: true, keyset?: true, countable: true, required?: false, default_limit: 20, max_page_size: 100
        }
        read :get_by_id {
            get_by :id
        }
        create :create {
            primary? true
            accept [:title, :description, :status, :priority, :due_date, :tags, :metadata, :metadata_history, :content, :attachments, :status_info, :priority_score, :color_palette, :timestamp_info, :statistics, :options, :coordinates, :custom_data]
            argument :auto_complete, :boolean {
                default false
            }
            argument :user_id, :uuid {
                allow_nil? false
            }
            change set_attribute(:completed, arg(:auto_complete))
            change manage_relationship(:user_id, :user, type: :append)
        }
        update :update {
            primary? true
            require_atomic? false
            accept [:title, :description, :completed, :status, :priority, :due_date, :tags, :metadata, :content, :attachments, :status_info, :priority_score, :color_palette, :timestamp_info, :statistics, :options, :coordinates, :custom_data]
        }
        update :complete {
            accept []
            change set_attribute(:completed, true)
        }
        update :set_priority {
            argument :priority, :atom {
                allow_nil? false
                constraints [one_of: [:low, :medium, :high, :urgent]]
            }
            change set_attribute(:priority, arg(:priority))
        }
        update :update_with_untyped_data {
            require_atomic? false
            accept [:custom_data]
            argument :additional_data, :map {
                allow_nil? false
            }
            argument :metadata_update, :map {
                allow_nil? true
            }
            change |changeset, _| changeset
        }
        action :bulk_complete, {:array, :uuid} {
            argument :todo_ids, {:array, :uuid}, allow_nil?: false
            run |_, _| Ok(::ash::Value::Nil)
        }
        action :get_statistics, :map {
            constraints [fields: [total: [type: :integer, allow_nil?: false], completed: [type: :integer, allow_nil?: false], pending: [type: :integer, allow_nil?: false], overdue: [type: :integer, allow_nil?: false]]]
            run |_, _| Ok(::ash::Value::Nil)
        }
        action :search, {:array, :struct} {
            constraints [items: [instance_of: AshTestManifestTodo]]
            argument :query, :string, allow_nil?: false
            argument :include_completed, :boolean, default: true
            run |_, _| Ok(::ash::Value::Nil)
        }
        action :get_keyword_options, :keyword {
            constraints [fields: [priority: [type: :integer, allow_nil?: false, description: "Priority level (1-10)", constraints: [min: 1, max: 10]], category: [type: :string, allow_nil?: false, description: "Todo category", constraints: [max_length: 50]], notify: [type: :boolean, allow_nil?: false, description: "Whether to send notifications"], theme: [type: :atom, allow_nil?: false, description: "UI theme preference", constraints: [one_of: [:light, :dark, :auto]]]]]
            run |_, _| Ok(::ash::Value::Nil)
        }
        action :get_coordinates_info, :tuple {
            constraints [fields: [latitude: [type: :float, allow_nil?: false, description: "Latitude coordinate", constraints: [min: -90.0, max: 90.0]], longitude: [type: :float, allow_nil?: false, description: "Longitude coordinate", constraints: [min: -180.0, max: 180.0]], altitude: [type: :integer, allow_nil?: true, description: "Altitude in meters"]]]
            run |_, _| Ok(::ash::Value::Nil)
        }
        action :get_custom_data, :map {
            run |_, _| Ok(::ash::Value::Nil)
        }
        action :get_custom_data_list, {:array, :map} {
            run |_, _| Ok(::ash::Value::Nil)
        }
        read :search_paginated {
            argument :query, :string, allow_nil?: false
            argument :include_completed, :boolean, default: true
            filter expr((if(is_nil(^arg(:query)), do: true, else: (contains(title, ^arg(:query)) or contains(description, ^arg(:query)))) and if(^arg(:include_completed), do: true, else: (completed != true))))
            pagination offset?: true, keyset?: false, countable: true, required?: true, default_limit: 10, max_page_size: 50
        }
        read :list_recent {
            filter expr((created_at >= ago(7, :day)))
            pagination required?: false, offset?: false, keyset?: true, countable: false, default_limit: 25, max_page_size: 100
        }
        read :list_high_priority {
            filter expr((priority in [:high, :urgent]))
        }
        action :assign_to_user, :map {
            constraints [fields: [assignee_id: [type: :uuid, allow_nil?: false], assignee_name: [type: :string, allow_nil?: false], reason: [type: :string, allow_nil?: true]]]
            argument :assignee, :struct {
                constraints [instance_of: AshTestManifestUser]
                allow_nil? false
            }
            argument :reason, :string {
                allow_nil? true
            }
            run |_, _| Ok(::ash::Value::Nil)
        }
        action :assign_to_users, {:array, :map} {
            constraints [items: [fields: [assignee_id: [type: :uuid, allow_nil?: false], assignee_name: [type: :string, allow_nil?: false]]]]
            argument :assignees, {:array, :struct} {
                constraints [items: [instance_of: AshTestManifestUser]]
                allow_nil? false
            }
            run |_, _| Ok(::ash::Value::Nil)
        }
        action :process_metadata, :map {
            constraints [fields: [processed: [type: :boolean, allow_nil?: false], priority: [type: :integer, allow_nil?: true], source: [type: :string, allow_nil?: false]]]
            argument :metadata, AshTestManifestTodoMetadata, allow_nil?: false
            argument :options, :map {
                allow_nil? true
            }
            run |_, _| Ok(::ash::Value::Nil)
        }
        action :process_metadata_batch, {:array, :map} {
            constraints [items: [fields: [processed: [type: :boolean, allow_nil?: false], priority: [type: :integer, allow_nil?: true]]]]
            argument :metadata_items, {:array, AshTestManifestTodoMetadata}, allow_nil?: false
            run |_, _| Ok(::ash::Value::Nil)
        }
        read :internal_reconcile {
            public? false
        }
    }
}

support::custom_type!(AshTestManifestTodoColorPalette, "Ash.Test.Manifest.Todo.ColorPalette", Map);

enum_type! {
    pub AshTestManifestTodoDateGrouping, name: "Ash.Test.Manifest.Todo.DateGrouping" { :day, :week, :month }
}

new_type! {
    pub AshTestManifestTodoPercentage, name: "Ash.Test.Manifest.Todo.Percentage", subtype_of: :float
}

support::custom_type!(AshTestManifestTodoPriorityScore, "Ash.Test.Manifest.Todo.PriorityScore", Integer);

enum_type! {
    pub AshTestManifestTodoStatus, name: "Ash.Test.Manifest.Todo.Status" { :pending, :ongoing, :finished, :cancelled }
}

resource! {
    pub AshTestManifestTodoComment, name: "Ash.Test.Manifest.TodoComment", domain: AshTestManifestDomain, data_layer: ::ash::data_layer::ets::Ets, primary_read_warning?: false;
    ets {
        private? true
    }
    attributes {
        uuid_primary_key :id
        attribute :content, :string {
            allow_nil? false
            public? true
        }
        attribute :author_name, :string {
            allow_nil? false
            public? true
        }
        attribute :rating, :integer {
            constraints [min: 1, max: 5]
            public? true
        }
        attribute :is_helpful, :boolean {
            default false
            public? true
        }
        attribute :comment_metadata, AshTestManifestTodoMetadata {
            public? true
        }
        attribute :author_info, :union {
            public? true
            constraints [types: [metadata: [type: AshTestManifestTodoMetadata, tag: :info_type, tag_value: "metadata"], anonymous: [type: :string]]]
        }
        create_timestamp :created_at
        update_timestamp :updated_at
    }
    calculations {
        calculate :weighted_score, :integer, expr((rating * if(is_helpful, 2, 1))) {
            public? true
        }
    }
    relationships {
        belongs_to :todo, AshTestManifestTodo {
            allow_nil? false
            public? true
        }
        belongs_to :user, AshTestManifestUser {
            allow_nil? false
            public? true
        }
    }
    actions {
        defaults [:read, :destroy]
        create :create {
            accept [:content, :author_name, :rating, :is_helpful, :comment_metadata, :author_info]
            argument :user_id, :uuid {
                allow_nil? false
                public? true
            }
            argument :todo_id, :uuid {
                allow_nil? false
                public? true
            }
            change manage_relationship(:user_id, :user, type: :append)
            change manage_relationship(:todo_id, :todo, type: :append)
        }
        update :update {
            require_atomic? false
            accept [:content, :author_name, :rating, :is_helpful, :comment_metadata, :author_info]
        }
    }
}

typed_struct! {
    pub AshTestManifestTaskStats, name: "Ash.Test.Manifest.TaskStats" {
        field :total_count, :integer, default: 0
        field :completed?, :boolean
        field :is_urgent?, :boolean, default: false
        field :average_duration, :float
    }
}

typed_struct! {
    pub AshTestManifestTodoStatistics, name: "Ash.Test.Manifest.TodoStatistics" {
        field :view_count, :integer, default: 0
        field :edit_count, :integer, default: 0
        field :completion_time_seconds, :integer
        field :difficulty_rating, :float
        field :all_completed?, :boolean
        field :performance_metrics, :map, constraints: [fields: [focus_time_seconds: [type: :integer, allow_nil?: false], interruption_count: [type: :integer, allow_nil?: false], efficiency_score: [type: :float, allow_nil?: false], task_complexity: [type: :string, allow_nil?: true]]]
    }
}

typed_struct! {
    pub AshTestManifestTodoTimestamp, name: "Ash.Test.Manifest.TodoTimestamp" {
        field :created_by, :string, allow_nil?: false, description: "Test"
        field :created_at, :utc_datetime, allow_nil?: false, description: "Test"
        field :updated_by, :string, description: "Test"
        field :updated_at, :utc_datetime, description: "Test"
    }
}

resource! {
    pub AshTestManifestUser, name: "Ash.Test.Manifest.User", domain: AshTestManifestDomain, data_layer: ::ash::data_layer::ets::Ets, primary_read_warning?: false;
    ets {
        private? true
    }
    identities {
        identity :unique_email, [:email], pre_check_with: AshTestManifestDomain
    }
    attributes {
        uuid_primary_key :id
        attribute :name, :string {
            allow_nil? false
            public? true
        }
        attribute :email, :string {
            allow_nil? false
            public? true
        }
        attribute :active, :boolean {
            default true
            public? true
        }
        attribute :is_super_admin, :boolean {
            default false
            public? true
        }
        attribute :address_line_1, :string {
            allow_nil? true
            public? true
        }
    }
    relationships {
        has_many :comments, AshTestManifestTodoComment {
            public? true
        }
        has_many :todos, AshTestManifestTodo {
            public? true
        }
        has_many :posts, AshTestManifestPost, destination_attribute: :author_id, public?: true
    }
    actions {
        defaults [:read]
        read :read_with_invalid_arg {
            argument :is_active?, :boolean
        }
        read :get_by_id {
            get_by :id
        }
        create :create {
            accept [:email, :name, :is_super_admin, :address_line_1]
        }
        update :update {
            accept [:name, :is_super_admin, :address_line_1]
        }
        update :update_me {
            description "Update the authenticated user's own information. Actor-scoped action."
            accept [:name, :address_line_1]
            require_atomic? false
            
        }
        destroy :destroy {
            accept []
        }
        destroy :destroy_me {
            description "Delete the authenticated user's own account. Actor-scoped action."
            require_atomic? false
            
        }
    }
    calculations {
        calculate :self, :struct, (support::stub("calculate", "Ash.Test.Manifest.SelfCalculation", support::keyword(Value::list([] as [Value; 0])), &["calculate"])) {
            constraints [instance_of: AshTestManifestUser]
            public? true
            argument :prefix, :string {
                allow_nil? true
                default nil
            }
        }
        calculate :is_active?, :boolean, expr(true) {
            public? true
        }
    }
}

resource! {
    pub AshTestManifestUserSettings, name: "Ash.Test.Manifest.UserSettings", domain: AshTestManifestDomain, data_layer: ::ash::data_layer::ets::Ets, primary_read_warning?: false;
    ets {
        private? true
    }
    multitenancy {
        strategy :attribute
        attribute :user_id
    }
    attributes {
        uuid_primary_key :id
        attribute :user_id, :uuid {
            allow_nil? false
            public? true
        }
        attribute :theme, :atom {
            constraints [one_of: [:light, :dark, :auto]]
            default :light
            public? true
        }
        attribute :language, :string {
            constraints [max_length: 10]
            default "en"
            public? true
        }
        attribute :notifications_enabled, :boolean {
            default true
            public? true
        }
        attribute :email_notifications, :boolean {
            default true
            public? true
        }
        attribute :timezone, :string {
            constraints [max_length: 50]
            default "UTC"
            public? true
        }
        attribute :date_format, :string {
            constraints [max_length: 20]
            default "YYYY-MM-DD"
            public? true
        }
        attribute :preferences, :map {
            default %{}
            public? true
        }
        create_timestamp :created_at {
            public? true
        }
        update_timestamp :updated_at {
            public? true
        }
    }
    relationships {
        belongs_to :user, AshTestManifestUser {
            allow_nil? false
            public? true
            attribute_writable? true
        }
    }
    actions {
        defaults [:read, :destroy]
        create :create {
            primary? true
            accept [:theme, :language, :notifications_enabled, :email_notifications, :timezone, :date_format, :preferences]
            argument :user_id, :uuid {
                allow_nil? false
            }
            change manage_relationship(:user_id, :user, type: :append)
        }
        update :update {
            primary? true
            accept [:theme, :language, :notifications_enabled, :email_notifications, :timezone, :date_format, :preferences]
        }
        read :get_by_user {
            get_by [:user_id]
        }
    }
}

new_type! {
    pub AshTestManifestContentItem, name: "Ash.Test.Manifest.ContentItem", subtype_of: :union, constraints: [types: [article: [type: :struct, constraints: [instance_of: AshTestManifestArticle]]]]
}

support::custom_type!(AshTestManifestCustomIdentifier, "Ash.Test.Manifest.CustomIdentifier", String);

new_type! {
    pub AshTestManifestCustomMetadata, name: "Ash.Test.Manifest.CustomMetadata", subtype_of: :map, constraints: [fields: [field_1: [type: :string, allow_nil?: false], is_active?: [type: :boolean, allow_nil?: false], line_2: [type: :string, allow_nil?: true]]]
}

new_type! {
    pub AshTestManifestTypesEmailString, name: "Ash.Test.Manifest.Types.EmailString", subtype_of: :string
}

domain! {
    pub AshTestSupportPolicyComplexDomain, name: "Ash.Test.Support.PolicyComplex.Domain", authorizers: [::ash::policy::PolicyAuthorizer];
    resources {
        resource AshTestSupportPolicyComplexUser
        resource AshTestSupportPolicyComplexFriendLink
        resource AshTestSupportPolicyComplexPost
        resource AshTestSupportPolicyComplexComment
        resource AshTestSupportPolicyComplexBio
    }
    policies {
        policy always() {
            access_type :strict
            authorize_unless actor_attribute_equals(:forbidden_by_domain, true)
        }
    }
}

resource! {
    pub AshTestSupportPolicyComplexBio, name: "Ash.Test.Support.PolicyComplex.Bio", domain: AshTestSupportPolicyComplexDomain, data_layer: ::ash::data_layer::ets::Ets, authorizers: [::ash::policy::PolicyAuthorizer];
    policies {
        policy always() {
            authorize_if accessing_from(AshTestSupportPolicyComplexUser, :bio)
        }
    }
    ets {
        private? true
    }
    attributes {
        uuid_primary_key :id
        attribute :text, :string {
            public? true
            allow_nil? false
        }
    }
    actions {
        default_accept :*
        defaults [:read, :destroy, create: :*, update: :*]
    }
    code_interface {
        define :create, args: [:text]
    }
    relationships {
        belongs_to :user, AshTestSupportPolicyComplexUser {
            public? true
        }
    }
}

resource! {
    pub AshTestSupportPolicyComplexComment, name: "Ash.Test.Support.PolicyComplex.Comment", domain: AshTestSupportPolicyComplexDomain, data_layer: ::ash::data_layer::ets::Ets, authorizers: [::ash::policy::PolicyAuthorizer];
    policies {
        policy action_type(:read) {
            authorize_if relates_to_actor_via(:author)
            authorize_if relates_to_actor_via([:author, :friends])
        }
        policy action(:always_forbid) {
            access_type :strict
            forbid_if always()
        }
        policy action_type(:create) {
            access_type :runtime
            forbid_unless relating_to_actor(:author)
            authorize_if (support::stub("check", "Ash.Test.Support.PolicyComplex.Comment.Checks.ManualCanSeePost", support::keyword(Value::list([] as [Value; 0])), &[]).check())
        }
        policy action(:read_with_runtime_check) {
            access_type :runtime
            authorize_if (support::stub("check", "Ash.Test.Support.PolicyComplex.Comment.Checks.RuntimeCheck", support::keyword(Value::list([] as [Value; 0])), &[]).check())
        }
    }
    ets {
        private? true
    }
    attributes {
        uuid_primary_key :id
        attribute :text, :string {
            public? true
            allow_nil? false
        }
    }
    actions {
        default_accept :*
        defaults [:read, :destroy, update: :*]
        read :always_forbid
        create :create {
            accept [:text]
            argument :post_id, :uuid {
                allow_nil? false
            }
            change manage_relationship(:post_id, :post, type: :append_and_remove)
            change relate_actor(:author)
        }
        read :read_through_post
        read :read_with_runtime_check
    }
    code_interface {
        define :create, args: [:post_id, :text]
    }
    relationships {
        belongs_to :author, AshTestSupportPolicyComplexUser {
            public? true
        }
        belongs_to :post, AshTestSupportPolicyComplexPost {
            public? true
        }
    }
}

resource! {
    pub AshTestSupportPolicyComplexFriendLink, name: "Ash.Test.Support.PolicyComplex.FriendLink", domain: AshTestSupportPolicyComplexDomain, data_layer: ::ash::data_layer::ets::Ets, authorizers: [::ash::policy::PolicyAuthorizer];
    ets {
        private? true
    }
    policies {
        policy action_type(:create) {
            authorize_if relating_to_actor(:source)
            authorize_if relating_to_actor(:destination)
        }
        policy action_type(:read) {
            authorize_if relates_to_actor_via(:source)
            authorize_if relates_to_actor_via(:destination)
        }
    }
    actions {
        default_accept :*
        read :read {
            primary? true
        }
        create :create {
            change (support::stub("change", "Ash.Test.Support.PolicyComplex.FriendLink.Changes.SortIds", support::keyword(Value::list([] as [Value; 0])), &["change"]))
        }
    }
    relationships {
        belongs_to :source, AshTestSupportPolicyComplexUser {
            public? true
            allow_nil? false
            primary_key? true
        }
        belongs_to :destination, AshTestSupportPolicyComplexUser {
            public? true
            allow_nil? false
            primary_key? true
        }
    }
}

resource! {
    pub AshTestSupportPolicyComplexPost, name: "Ash.Test.Support.PolicyComplex.Post", domain: AshTestSupportPolicyComplexDomain, data_layer: ::ash::data_layer::ets::Ets, authorizers: [::ash::policy::PolicyAuthorizer];
    policies {
        bypass actor_attribute_equals(:super_user, true) {
            authorize_if always()
        }
        policy [action_type(:read)] {
            authorize_if action(:erasable)
            authorize_if relates_to_actor_via(:author)
            authorize_if relates_to_actor_via([:author, :friends])
        }
        policy action_type(:create) {
            authorize_if always()
        }
        policy action([:erase, :erasable]) {
            authorize_if expr(has_context)
        }
        policy action([:update, :destroy]) {
            authorize_if relates_to_actor_via(:author)
        }
    }
    ets {
        private? true
    }
    attributes {
        uuid_primary_key :id
        attribute :text, :string {
            public? true
            allow_nil? false
        }
    }
    actions {
        default_accept :*
        defaults [:destroy, update: :*]
        read :read {
            primary? true
        }
        create :create {
            primary? true
            accept [:text]
            change relate_actor(:author)
        }
        read :erasable
        update :erase {
            change set_attribute(:text, "[deleted]")
        }
    }
    aggregates {
        count :count_of_comments, :comments {
            public? true
        }
        count :always_forbidden_comments, :comments {
            public? true
            read_action :always_forbid
        }
        count :always_forbidden_author, :author {
            public? true
            read_action :always_forbid
        }
        count :count_of_commenters, [:comments, :author] {
            public? true
            uniq? true
        }
    }
    calculations {
        calculate :count_of_comments_calc, :integer, expr(count_of_comments) {
            public? true
        }
        calculate :has_context, :boolean, expr(((id == ^context(:post_id)) and (author_id == ^actor(:id))))
    }
    code_interface {
        define :create, args: [:text]
        define :erase
        define :erasable
    }
    relationships {
        belongs_to :author, AshTestSupportPolicyComplexUser {
            public? true
        }
        belongs_to :forbidden_field_author, AshTestSupportPolicyComplexUser {
            source_attribute :author_id
            define_attribute? false
            authorize_read_with :error
            allow_forbidden_field? true
        }
        has_many :comments, AshTestSupportPolicyComplexComment {
            public? true
        }
    }
}

resource! {
    pub AshTestSupportPolicyComplexUser, name: "Ash.Test.Support.PolicyComplex.User", domain: AshTestSupportPolicyComplexDomain, data_layer: ::ash::data_layer::ets::Ets, authorizers: [::ash::policy::PolicyAuthorizer];
    policies {
        policy action_type(:read) {
            forbid_if selecting(:private_email)
            authorize_if always()
        }
        policy action(:always_forbid) {
            access_type :strict
            forbid_if always()
        }
        policy action(:always_forbid_filter) {
            access_type :strict
            forbid_if always()
        }
        policy action_type(:create) {
            authorize_if always()
        }
        policy action_type(:update) {
            authorize_if always()
        }
    }
    ets {
        private? true
    }
    attributes {
        uuid_primary_key :id
        attribute :name, :string {
            public? true
            allow_nil? false
        }
        attribute :private_email, :string {
            public? true
        }
        attribute :forbidden_by_domain, :boolean, default: false
    }
    actions {
        default_accept :*
        defaults [:read, :destroy, update: :*]
        read :always_forbid
        read :always_forbid_filter
        create :create {
            primary? true
            argument :email, :string
            argument :bio_text, :string
            change manage_relationship(:bio_text, :bio, type: :create, value_is_key: :text)
            change set_attribute(:private_email, arg(:email))
        }
        update :add_friend {
            accept []
            argument :friend_id, :uuid {
                allow_nil? false
            }
            change (support::stub("change", "Ash.Test.Support.PolicyComplex.User.Changes.AddFriend", support::keyword(Value::list([] as [Value; 0])), &["change", "atomic"]))
        }
        update :set_bio {
            require_atomic? false
            argument :bio, :string {
                allow_nil? false
            }
            change manage_relationship(:bio, type: :direct_control, value_is_key: :text)
        }
    }
    code_interface {
        define :create, args: [:name]
        define :add_friend, args: [:friend_id]
        define :set_bio, args: [:bio]
    }
    aggregates {
        first :bio_text, :bio, :text {
            public? true
        }
    }
    relationships {
        has_many :posts, AshTestSupportPolicyComplexPost, destination_attribute: :author_id, public?: true
        has_many :friends, AshTestSupportPolicyComplexUser {
            public? true
            manual (support::stub("manual", "Ash.Test.Support.PolicyComplex.User.Relationships.Friends", support::keyword(Value::list([] as [Value; 0])), &[]))
        }
        has_one :best_friend, AshTestSupportPolicyComplexUser {
            public? true
            manual (support::stub("manual", "Ash.Test.Support.PolicyComplex.User.Relationships.BestFriend", support::keyword(Value::list([] as [Value; 0])), &[]))
        }
        has_one :bio, AshTestSupportPolicyComplexBio {
            public? true
        }
    }
}

domain! {
    pub AshTestSupportPolicyFieldDomain, name: "Ash.Test.Support.PolicyField.Domain";
    resources {
        allow_unregistered? true
    }
}

resource! {
    pub AshTestSupportPolicyFieldAdminNote, name: "Ash.Test.Support.PolicyField.AdminNote", data_layer: :embedded;
    attributes {
        attribute :body, :string {
            public? true
        }
    }
}

resource! {
    pub AshTestSupportPolicyFieldHoursBenchmark, name: "Ash.Test.Support.PolicyField.HoursBenchmark", domain: AshTestSupportPolicyFieldDomain, data_layer: ::ash::data_layer::ets::Ets;
    ets {
        private? true
    }
    attributes {
        integer_primary_key :id, writable?: true
        attribute :hours, :integer, public?: true
    }
    actions {
        defaults [:read, create: [:id, :hours]]
    }
}

resource! {
    pub AshTestSupportPolicyFieldPost, name: "Ash.Test.Support.PolicyField.Post", domain: AshTestSupportPolicyFieldDomain, data_layer: ::ash::data_layer::ets::Ets, authorizers: [::ash::policy::PolicyAuthorizer];
    ets {
        private? true
    }
    actions {
        default_accept :*
        defaults [:read, :destroy, create: :*, update: :*]
    }
    attributes {
        uuid_primary_key :id
        attribute :internal_status, :string {
            public? false
        }
        attribute :title, :string {
            public? true
        }
        attribute :description, :string {
            public? true
        }
        attribute :admin_notes, {:array, AshTestSupportPolicyFieldAdminNote} {
            public? true
            default []
        }
    }
    relationships {
        belongs_to :representative, AshTestSupportPolicyFieldUser {
            public? true
            allow_nil? false
        }
        belongs_to :reporter, AshTestSupportPolicyFieldUser {
            public? true
            allow_nil? false
        }
    }
    policies {
        policy always() {
            authorize_if always()
        }
    }
    field_policies {
        private_fields :include
        field_policy :internal_status {
            authorize_if relates_to_actor_via(:representative)
            authorize_if relates_to_actor_via(:reporter)
        }
        field_policy :reporter_id {
            forbid_if always()
        }
        field_policy :admin_notes {
            authorize_if actor_attribute_equals(:role, :admin)
        }
        field_policy :* {
            authorize_if always()
        }
    }
}

resource! {
    pub AshTestSupportPolicyFieldProject, name: "Ash.Test.Support.PolicyField.Project", domain: AshTestSupportPolicyFieldDomain, data_layer: ::ash::data_layer::ets::Ets;
    ets {
        private? true
    }
    attributes {
        integer_primary_key :id, writable?: true
    }
    relationships {
        has_many :tickets, AshTestSupportPolicyFieldProjectTicket, public?: true
    }
    actions {
        defaults [:read, create: [:id]]
    }
}

resource! {
    pub AshTestSupportPolicyFieldProjectTicket, name: "Ash.Test.Support.PolicyField.ProjectTicket", domain: AshTestSupportPolicyFieldDomain, data_layer: ::ash::data_layer::ets::Ets, authorizers: [::ash::policy::PolicyAuthorizer];
    ets {
        private? true
    }
    attributes {
        integer_primary_key :id, writable?: true
        attribute :hours, :integer, public?: true
        attribute :owner_id, :integer, public?: true
        attribute :project_id, :integer, public?: true
    }
    actions {
        defaults [create: [:id, :hours, :owner_id, :project_id]]
        read :read {
            primary? true
            pagination offset?: true, countable: true, required?: false
        }
    }
    policies {
        policy action_type(:read) {
            authorize_if always()
        }
    }
    field_policies {
        field_policy :hours {
            authorize_if expr((owner_id == ^actor(:id)))
        }
        field_policy :* {
            authorize_if always()
        }
    }
}

resource! {
    pub AshTestSupportPolicyFieldRestrictedNote, name: "Ash.Test.Support.PolicyField.RestrictedNote", domain: AshTestSupportPolicyFieldDomain, data_layer: ::ash::data_layer::ets::Ets, authorizers: [::ash::policy::PolicyAuthorizer];
    ets {
        private? true
    }
    attributes {
        uuid_primary_key :id
        attribute :title, :string, public?: true
        attribute :secret, :string, public?: true
    }
    actions {
        defaults [:read]
    }
    policies {
        policy action_type(:read) {
            authorize_if always()
        }
    }
    field_policies {
        field_policy :secret {
            forbid_if always()
        }
        field_policy :* {
            authorize_if always()
        }
    }
}

resource! {
    pub AshTestSupportPolicyFieldTicket, name: "Ash.Test.Support.PolicyField.Ticket", domain: AshTestSupportPolicyFieldDomain, data_layer: ::ash::data_layer::ets::Ets, authorizers: [::ash::policy::PolicyAuthorizer];
    ets {
        private? true
    }
    actions {
        default_accept :*
        defaults [:read, :destroy, create: :*, update: :*]
    }
    attributes {
        uuid_primary_key :id
        attribute :top_secret, :string {
            public? false
        }
        attribute :internal_status, :string {
            public? true
        }
        attribute :status, :string {
            public? true
        }
        attribute :name, :string {
            public? true
        }
    }
    relationships {
        belongs_to :representative, AshTestSupportPolicyFieldUser {
            public? true
            allow_nil? false
        }
        belongs_to :reporter, AshTestSupportPolicyFieldUser {
            public? true
            allow_nil? false
        }
    }
    policies {
        policy always() {
            authorize_if always()
        }
    }
    field_policies {
        private_fields :hide
        field_policy_bypass :*, actor_attribute_equals(:role, :admin) {
            authorize_if true
        }
        field_policy :status {
            authorize_if relates_to_actor_via(:representative)
            authorize_if relates_to_actor_via(:reporter)
        }
        field_policy :internal_status, actor_attribute_equals(:role, :representative) {
            authorize_if always()
        }
        field_policy :internal_status, [accessing_from(AshTestSupportPolicyFieldUser, :tickets), actor_attribute_equals(:role, :user)] {
            authorize_if always()
        }
        field_policy [:name, :reporter_id, :representative_id] {
            authorize_if always()
        }
    }
}

resource! {
    pub AshTestSupportPolicyFieldUser, name: "Ash.Test.Support.PolicyField.User", domain: AshTestSupportPolicyFieldDomain, data_layer: ::ash::data_layer::ets::Ets, authorizers: [::ash::policy::PolicyAuthorizer];
    ets {
        private? true
    }
    actions {
        default_accept :*
        defaults [:read, :destroy, create: :*, update: :*]
        create :special_create
    }
    attributes {
        uuid_primary_key :id
        attribute :role, :atom {
            public? true
            constraints [one_of: [:user, :representative, :admin]]
        }
        attribute :points, :integer {
            public? true
        }
        attribute :see_if_just_created, :string {
            public? true
            default "was just created with special create"
        }
        attribute :top_secret, :string {
            public? false
        }
    }
    relationships {
        has_many :tickets, AshTestSupportPolicyFieldTicket {
            public? true
            source_attribute :id
            destination_attribute :reporter_id
        }
        belongs_to :manager, AshTestSupportPolicyFieldUser {
            public? true
        }
    }
    aggregates {
        count :ticket_count, :tickets {
            public? true
        }
    }
    policies {
        policy always() {
            authorize_if always()
        }
    }
    field_policies {
        private_fields :show
        field_policy_bypass :* {
            authorize_if actor_attribute_equals(:role, :admin)
        }
        field_policy :see_if_just_created {
            authorize_if just_created_with_action(:special_create)
        }
        field_policy :role {
            authorize_if actor_attribute_equals(:role, :representative)
        }
        field_policy :points {
            authorize_if expr((id == ^actor(:id)))
        }
        field_policy :ticket_count, [actor_attribute_equals(:role, :representative), accessing_from(AshTestSupportPolicyFieldTicket, :reporter)] {
            authorize_if always()
        }
        field_policy :ticket_count, [actor_attribute_equals(:role, :representative), accessing_from(AshTestSupportPolicyFieldUser, :manager)] {
            authorize_if always()
        }
        field_policy :ticket_count, actor_attribute_equals(:role, :reporter) {
            authorize_if always()
        }
    }
}

domain! {
    pub AshTestSupportPolicyRbacDomain, name: "Ash.Test.Support.PolicyRbac.Domain";
    resources {
        resource AshTestSupportPolicyRbacUser
        resource AshTestSupportPolicyRbacOrganization
        resource AshTestSupportPolicyRbacMembership
        resource AshTestSupportPolicyRbacFile
    }
}

resource! {
    pub AshTestSupportPolicyRbacFile, name: "Ash.Test.Support.PolicyRbac.File", domain: AshTestSupportPolicyRbacDomain, data_layer: ::ash::data_layer::ets::Ets, authorizers: [::ash::policy::PolicyAuthorizer];
    policies {
        policy always() {
            authorize_if action_type(:create)
            authorize_if (support::stub("check", "Ash.Test.Support.PolicyRbac.Checks.RoleChecks", support::keyword(Value::list([Value::tuple([Value::atom("resource"), Value::atom("file")])] as [Value; 1])), &[]).check())
        }
        policy actor_attribute_equals(:rel_check, true) {
            forbid_if selecting(:forbidden)
            authorize_if always()
        }
    }
    ets {
        private? true
    }
    actions {
        default_accept :*
        defaults [:read, :destroy, create: :*, update: :*]
        read :get_by_id {
            get? true
            argument :id, :string, allow_nil?: false
            filter expr((id == ^arg(:id)))
        }
    }
    code_interface {
        define :get_by_id, args: [:id]
    }
    attributes {
        uuid_primary_key :id
        attribute :name, :string, public?: true
        attribute :forbidden, :string, public?: true
    }
    relationships {
        belongs_to :organization, AshTestSupportPolicyRbacOrganization, public?: true
    }
}

resource! {
    pub AshTestSupportPolicyRbacMembership, name: "Ash.Test.Support.PolicyRbac.Membership", domain: AshTestSupportPolicyRbacDomain, data_layer: ::ash::data_layer::ets::Ets;
    ets {
        private? true
    }
    attributes {
        uuid_primary_key :id
        attribute :role, :atom {
            allow_nil? false
            public? true
            constraints [one_of: [:admin, :member, :viewer]]
        }
        attribute :resource, :atom {
            allow_nil? false
            public? true
            constraints [one_of: [:file]]
        }
        attribute :resource_id, :uuid {
            allow_nil? false
            public? true
        }
    }
    actions {
        default_accept :*
        defaults [:read, :destroy, create: :*, update: :*]
    }
    relationships {
        belongs_to :user, AshTestSupportPolicyRbacUser {
            public? true
        }
        belongs_to :organization, AshTestSupportPolicyRbacOrganization {
            public? true
        }
    }
}

resource! {
    pub AshTestSupportPolicyRbacOrganization, name: "Ash.Test.Support.PolicyRbac.Organization", domain: AshTestSupportPolicyRbacDomain, data_layer: ::ash::data_layer::ets::Ets;
    ets {
        private? true
    }
    actions {
        default_accept :*
        defaults [:read, :destroy, create: :*, update: :*]
    }
    attributes {
        uuid_primary_key :id
    }
    relationships {
        has_many :memberships, AshTestSupportPolicyRbacMembership {
            public? true
            destination_attribute :organization_id
        }
        has_many :files, AshTestSupportPolicyRbacFile {
            public? true
        }
    }
}

resource! {
    pub AshTestSupportPolicyRbacUser, name: "Ash.Test.Support.PolicyRbac.User", domain: AshTestSupportPolicyRbacDomain, data_layer: ::ash::data_layer::ets::Ets, authorizers: [::ash::policy::PolicyAuthorizer];
    ets {
        private? true
    }
    attributes {
        uuid_primary_key :id
    }
    actions {
        default_accept :*
        defaults [:read, :destroy, create: :*, update: :*]
    }
    relationships {
        has_many :memberships, AshTestSupportPolicyRbacMembership, destination_attribute: :user_id, public?: true
        belongs_to :organization, AshTestSupportPolicyRbacOrganization, public?: true
    }
}

domain! {
    pub AshTestSupportPolicySimpleDomain, name: "Ash.Test.Support.PolicySimple.Domain";
    resources {
        resource AshTestSupportPolicySimpleUser
        resource AshTestSupportPolicySimpleOrganization
        resource AshTestSupportPolicySimplePost
        resource AshTestSupportPolicySimpleCar
        resource AshTestSupportPolicySimpleCarUser
        resource AshTestSupportPolicySimpleTrip
        resource AshTestSupportPolicySimpleTweet
        resource AshTestSupportPolicySimpleFoo
        resource AshTestSupportPolicySimpleContext {
            define :update_context, type: :update, action: :update, args: [:name]
        }
        resource AshTestSupportPolicySimpleAlways
        resource AshTestSupportPolicySimpleTwoFilters
    }
}

resource! {
    pub AshTestSupportPolicySimpleAlways, name: "Ash.Test.Support.PolicySimple.Always", domain: AshTestSupportPolicySimpleDomain, data_layer: ::ash::data_layer::ets::Ets, authorizers: [::ash::policy::PolicyAuthorizer];
    ets {
        private? true
    }
    actions {
        defaults [:read, create: [:user_id]]
    }
    attributes {
        uuid_primary_key :id
    }
    relationships {
        belongs_to :user, AshTestSupportPolicySimpleUser
        belongs_to :user2, AshTestSupportPolicySimpleUser
    }
    policies {
        policy relates_to_actor_via(:user) {
            authorize_if always()
        }
        policy always() {
            access_type :strict
            forbid_if always()
        }
    }
}

resource! {
    pub AshTestSupportPolicySimpleCar, name: "Ash.Test.Support.PolicySimple.Car", domain: AshTestSupportPolicySimpleDomain, data_layer: ::ash::data_layer::ets::Ets, authorizers: [::ash::policy::PolicyAuthorizer];
    ets {
        private? true
    }
    actions {
        default_accept :*
        defaults [:read, :destroy, update: :*]
        create :create {
            primary? true
            argument :users, {:array, :uuid}
            change manage_relationship(:users, type: :append_and_remove)
        }
        create :authorize_unless
        read :with_pagination {
            pagination offset?: true
        }
    }
    attributes {
        uuid_primary_key :id
        attribute :active, :boolean, default: true, public?: true
        timestamps()
    }
    policies {
        policy action(:authorize_unless) {
            authorize_if never()
            authorize_unless never()
            authorize_if never()
        }
        policy action(:with_pagination) {
            authorize_if expr((^actor(:admin) == true))
        }
        policy action_type([:update, :destroy]) {
            authorize_if expr(exists(users, (id == ^actor(:id))))
        }
        policy_group action_type(:read) {
            policy {
                authorize_if expr(exists(users, (id == ^actor(:id))))
            }
            policy [expr((active != true))] {
                forbid_if always()
            }
        }
        policy [action_type(:read), never(), (support::stub("check", "Ash.Test.Support.PolicySimple.Car.Raising", support::keyword(Value::list([] as [Value; 0])), &[]).check())] {
            authorize_if (support::stub("check", "Ash.Test.Support.PolicySimple.Car.Raising", support::keyword(Value::list([] as [Value; 0])), &[]).check())
        }
        policy [action_type(:read), always()] {
            authorize_if always()
        }
        policy action_type([]) {
            authorize_if always()
        }
    }
    relationships {
        many_to_many :users, AshTestSupportPolicySimpleUser {
            public? true
            through AshTestSupportPolicySimpleCarUser
            source_attribute_on_join_resource :car_id
            destination_attribute_on_join_resource :user_id
        }
    }
}

resource! {
    pub AshTestSupportPolicySimpleCarUser, name: "Ash.Test.Support.PolicySimple.CarUser", domain: AshTestSupportPolicySimpleDomain, data_layer: ::ash::data_layer::ets::Ets;
    ets {
        private? true
    }
    actions {
        default_accept :*
        defaults [:read, :destroy, create: :*, update: :*]
    }
    attributes {
        uuid_primary_key :id
    }
    relationships {
        belongs_to :user, AshTestSupportPolicySimpleUser, public?: true
        belongs_to :car, AshTestSupportPolicySimpleCar, public?: true
    }
}

resource! {
    pub AshTestSupportPolicySimpleContext, name: "Ash.Test.Support.PolicySimple.Context", domain: AshTestSupportPolicySimpleDomain, data_layer: ::ash::data_layer::ets::Ets, authorizers: [::ash::policy::PolicyAuthorizer];
    policies {
        policy action_type(:create) {
            authorize_if always()
        }
        policy action_type([:read, :update]) {
            authorize_if expr((^context(:name) == name))
            authorize_if relates_to_actor_via(:user)
        }
    }
    ets {
        private? true
    }
    relationships {
        belongs_to :user, AshTestSupportPolicySimpleUser, public?: true
    }
    attributes {
        uuid_primary_key :id
        attribute :name, :string, public?: true
    }
    actions {
        default_accept :*
        defaults [:read, :destroy, create: :*]
        update :update {
            require_atomic? false
            argument :name, :string
            change (support::stub("change", "Ash.Test.Support.PolicySimple.Context.Changes.DoChange", support::keyword(Value::list([] as [Value; 0])), &["change"]))
        }
    }
}

resource! {
    pub AshTestSupportPolicySimpleFoo, name: "Ash.Test.Support.PolicySimple.Foo", domain: AshTestSupportPolicySimpleDomain, data_layer: ::ash::data_layer::ets::Ets, authorizers: [::ash::policy::PolicyAuthorizer];
    policies {
        policy action_type(:create) {
            authorize_if changing_attributes(name: [to: "Foo"])
        }
        policy action_type(:read) {
            authorize_if always()
        }
    }
    ets {
        private? true
    }
    attributes {
        uuid_primary_key :id
        attribute :name, :string, public?: true
    }
    actions {
        default_accept :*
        defaults [:read, :destroy, create: :*, update: :*]
    }
}

resource! {
    pub AshTestSupportPolicySimpleOrganization, name: "Ash.Test.Support.PolicySimple.Organization", domain: AshTestSupportPolicySimpleDomain, data_layer: ::ash::data_layer::ets::Ets;
    ets {
        private? true
    }
    actions {
        default_accept :*
        defaults [:read, :destroy, update: :*]
        create :create {
            primary? true
            argument :owner, :uuid
            change manage_relationship(:owner, type: :append_and_remove)
        }
    }
    attributes {
        uuid_primary_key :id
    }
    relationships {
        has_many :users, AshTestSupportPolicySimpleUser, public?: true
        has_many :posts, AshTestSupportPolicySimplePost, public?: true
        belongs_to :owner, AshTestSupportPolicySimpleUser, public?: true
    }
}

resource! {
    pub AshTestSupportPolicySimplePost, name: "Ash.Test.Support.PolicySimple.Post", domain: AshTestSupportPolicySimpleDomain, data_layer: ::ash::data_layer::ets::Ets, authorizers: [::ash::policy::PolicyAuthorizer];
    policies {
        policy action_type(:read) {
            description "You can read a post if you created it or if you own the organization"
            authorize_if expr((author.id == ^actor(:id)))
            authorize_if expr((organization.owner_id == ^actor(:id)))
        }
        policy action_type(:create) {
            description "Admins and managers can create posts"
            authorize_if actor_attribute_equals(:admin, true)
            authorize_if actor_attribute_equals(:manager, true)
        }
        policy action(:say_hello) {
            authorize_if expr((^actor(:admin) == true))
            forbid_if expr(^arg(:from_an_admin?))
            authorize_if always()
        }
    }
    ets {
        private? true
    }
    attributes {
        uuid_primary_key :id
        attribute :text, :string {
            public? true
            allow_nil? false
        }
    }
    actions {
        default_accept :*
        defaults [:read, :destroy, update: :*]
        create :create {
            primary? true
            argument :author, :uuid
            change manage_relationship(:author, type: :append_and_remove)
            argument :organization, :uuid
            change manage_relationship(:organization, type: :append_and_remove)
        }
        action :say_hello, :string {
            argument :to, :string, allow_nil?: false
            argument :from_an_admin?, :boolean, allow_nil?: false, default: false
            run |_, _| Ok(::ash::Value::Nil)
        }
    }
    relationships {
        belongs_to :organization, AshTestSupportPolicySimpleOrganization {
            public? true
        }
        belongs_to :author, AshTestSupportPolicySimpleUser {
            public? true
        }
    }
}

resource! {
    pub AshTestSupportPolicySimpleTrip, name: "Ash.Test.Support.PolicySimple.Trip", domain: AshTestSupportPolicySimpleDomain, data_layer: ::ash::data_layer::ets::Ets, authorizers: [::ash::policy::PolicyAuthorizer];
    ets {
        private? true
    }
    policies {
        policy action_type(:read) {
            authorize_if expr((car.users.id == ^actor(:id)))
        }
    }
    actions {
        default_accept :*
        defaults [:read, :destroy, create: :*, update: :*]
    }
    attributes {
        uuid_primary_key :id
    }
    relationships {
        belongs_to :car, AshTestSupportPolicySimpleCar, public?: true
    }
}

resource! {
    pub AshTestSupportPolicySimpleTweet, name: "Ash.Test.Support.PolicySimple.Tweet", domain: AshTestSupportPolicySimpleDomain, data_layer: ::ash::data_layer::ets::Ets, authorizers: [::ash::policy::PolicyAuthorizer];
    ets {
        private? true
    }
    actions {
        default_accept :*
        defaults [:read, :destroy, create: :*, update: :*]
        update :set_user {
            argument :user_id, :uuid, allow_nil?: false
            change atomic_update(:user_id, arg(:user_id))
        }
        create :create_foo {
            argument :foo, :string
        }
        create :create_bar {
            argument :bar, :integer, allow_nil?: false
        }
    }
    attributes {
        uuid_primary_key :id
    }
    policies {
        bypass expr(^actor(:admin)) {
            authorize_if always()
        }
        policy action_type([:read, :update, :destroy]) {
            authorize_if expr((user_id == ^actor(:id)))
        }
        policy action(:create) {
            authorize_if relating_to_actor(:user)
        }
        policy action(:set_user) {
            authorize_if relating_to_actor(:user)
        }
        policy action(:create_foo) {
            authorize_if expr(is_foo(foo: ^arg(:foo)))
        }
        policy action(:create_bar) {
            authorize_if matches("bar is big", |_, _| Ok(true))
            authorize_if matches("bar is even", |_, _| Ok(true))
        }
    }
    calculations {
        calculate :is_foo, :boolean, expr((^arg(:foo) == "foo")) {
            public? true
            argument :foo, :string, allow_nil?: false
        }
    }
    relationships {
        belongs_to :user, AshTestSupportPolicySimpleUser {
            public? true
        }
    }
}

resource! {
    pub AshTestSupportPolicySimpleTwoFilters, name: "Ash.Test.Support.PolicySimple.TwoFilters", domain: AshTestSupportPolicySimpleDomain, data_layer: ::ash::data_layer::ets::Ets, authorizers: [::ash::policy::PolicyAuthorizer];
    ets {
        private? true
    }
    actions {
        defaults [:read, create: [:user_id]]
    }
    attributes {
        uuid_primary_key :id
    }
    relationships {
        belongs_to :user, AshTestSupportPolicySimpleUser
        belongs_to :user2, AshTestSupportPolicySimpleUser
    }
    policies {
        policy relates_to_actor_via(:user) {
            authorize_if always()
        }
        policy relates_to_actor_via(:user2) {
            authorize_if always()
        }
    }
}

resource! {
    pub AshTestSupportPolicySimpleUser, name: "Ash.Test.Support.PolicySimple.User", domain: AshTestSupportPolicySimpleDomain, data_layer: ::ash::data_layer::ets::Ets, authorizers: [::ash::policy::PolicyAuthorizer];
    policies {
        policy action_type(:update) {
            authorize_if expr((id == ^actor(:id)))
        }
        policy action_type(:read) {
            authorize_if always()
        }
    }
    ets {
        private? true
    }
    attributes {
        uuid_primary_key :id
        attribute :admin, :boolean, public?: true
        attribute :manager, :boolean, public?: true
    }
    actions {
        default_accept :*
        defaults [:read, :destroy, create: :*, update: :*]
    }
    aggregates {
        max :most_recent_car, :cars, :inserted_at {
            public? true
        }
    }
    calculations {
        calculate :restricted_from_driving, :boolean, expr(if(is_nil(most_recent_car), do: true, else: false)) {
            public? true
        }
        calculate :has_car, :boolean, expr((not is_nil(most_recent_car))) {
            public? true
        }
        calculate :post_texts, {:array, :string}, (support::stub("calculate", "Ash.Test.Support.PolicySimple.Calculations.PostTexts", support::keyword(Value::list([] as [Value; 0])), &["calculate"]))
    }
    relationships {
        belongs_to :organization, AshTestSupportPolicySimpleOrganization, public?: true
        has_many :posts, AshTestSupportPolicySimplePost, destination_attribute: :author_id, public?: true
        many_to_many :cars, AshTestSupportPolicySimpleCar {
            public? true
            through AshTestSupportPolicySimpleCarUser
            source_attribute_on_join_resource :user_id
            destination_attribute_on_join_resource :car_id
        }
    }
}

resource! {
    pub AshTestTemporalEtsVersioned, name: "Ash.Test.Temporal.EtsVersioned", domain: AshTestDomain, data_layer: ::ash::data_layer::ets::Ets;
    ets {
        private? true
    }
    temporal {
        strategy :context
        attribute :valid_at
    }
    actions {
        defaults [:read, :destroy]
        create :create {
            primary? true
            accept [:id, :name]
        }
        update :update {
            primary? true
            accept [:name]
        }
        update :update_in_memory {
            accept [:name]
            require_atomic? false
            atomic_upgrade? false
        }
        update :update_and_load {
            accept [:name]
            change load(:shout)
        }
        update :update_before_2021 {
            accept [:name]
            change filter(expr((now() < ^(support::datetime("2021-01-01 00:00:00Z")))))
        }
        create :upsert {
            accept [:id, :name]
            upsert? true
        }
        destroy :cancel {
            soft? true
            change set_attribute(:name, "cancelled")
        }
    }
    calculations {
        calculate :shout, :string, expr((name <> "!")), public?: true
        calculate :whisper, :string, (support::stub("calculate", "Ash.Test.Temporal.EtsVersioned.Whisper", support::keyword(Value::list([] as [Value; 0])), &["expression"])), public?: true
    }
    attributes {
        attribute :id, :integer, primary_key?: true, allow_nil?: false, public?: true
        attribute :name, :string, public?: true
        attribute :valid_at, :range, allow_nil?: false, constraints: [inner_type: :datetime, inner_constraints: [precision: :second], lower: [inclusive?: true], upper: [inclusive?: false]]
    }
}

resource! {
    pub AshTestTemporalGated, name: "Ash.Test.Temporal.Gated", domain: AshTestDomain, data_layer: ::ash::data_layer::ets::Ets, authorizers: [::ash::policy::PolicyAuthorizer];
    ets {
        private? true
    }
    actions {
        default_accept :*
        defaults [:read, :destroy, create: :*, update: :*]
    }
    policies {
        policy action_type(:read) {
            authorize_if expr((now() < ^(support::datetime("2026-04-01 00:00:00.000000Z"))))
        }
    }
    attributes {
        uuid_primary_key :id
        attribute :name, :string, public?: true
    }
}

resource! {
    pub AshTestTemporalPrecise, name: "Ash.Test.Temporal.Precise", domain: AshTestDomain, data_layer: ::ash::data_layer::ets::Ets;
    ets {
        private? true
    }
    temporal {
        strategy :context
        attribute :valid_at
    }
    actions {
        defaults [:read, :destroy, create: [:id, :name], update: [:name]]
        read :capture_as_of {
            prepare (support::stub("prepare", "Ash.Test.Temporal.Precise.CaptureAsOf", support::keyword(Value::list([] as [Value; 0])), &[]))
        }
    }
    attributes {
        attribute :id, :integer, primary_key?: true, allow_nil?: false, public?: true
        attribute :name, :string, public?: true
    }
}

support::data_layer!(AshTestTemporalStubDataLayer, "Ash.Test.Temporal.StubDataLayer", [(&["Temporal"], Some(true)), (&["Create", "Update", "Destroy"], Some(true)), (&[], Some(false))]);

resource! {
    pub AshTestTemporalThing, name: "Ash.Test.Temporal.Thing", domain: AshTestDomain, data_layer: ::ash::data_layer::ets::Ets;
    actions {
        default_accept :*
        defaults [:read, :destroy, create: :*, update: :*]
        action :reveal_as_of, :term {
            run |_, _| Ok(::ash::Value::Nil)
        }
        read :capture_as_of {
            prepare |query, _| query
        }
    }
    code_interface {
        define :create_thing, action: :create
        define :read_things, action: :read
        define :capture_as_of, action: :capture_as_of
        define :reveal_as_of, action: :reveal_as_of
    }
    attributes {
        uuid_primary_key :id
        attribute :name, :string, public?: true
        create_timestamp :inserted_at
    }
}

resource! {
    pub AshTestTemporalVersioned, name: "Ash.Test.Temporal.Versioned", domain: AshTestDomain, data_layer: AshTestTemporalStubDataLayer;
    temporal {
        strategy :context
        attribute :valid_at
    }
    actions {
        defaults [:read, :destroy]
        create :create {
            accept [:id, :name]
        }
        update :update {
            accept [:name]
        }
    }
    attributes {
        attribute :id, :integer, primary_key?: true, allow_nil?: false, public?: true
        attribute :name, :string, public?: true
        attribute :valid_at, :range, allow_nil?: false, generated?: true, constraints: [inner_type: :datetime, lower: [inclusive?: true], upper: [inclusive?: false]]
    }
    relationships {
        has_many :notes, AshTestTemporalVersionedNote {
            destination_attribute :versioned_id
            temporal_keys {:valid_at, :valid_at}
        }
    }
}

resource! {
    pub AshTestTemporalVersionedNote, name: "Ash.Test.Temporal.VersionedNote", domain: AshTestDomain, data_layer: AshTestTemporalStubDataLayer;
    temporal {
        strategy :context
        attribute :valid_at
    }
    actions {
        defaults [:read, :destroy]
        create :create {
            accept [:id, :body, :versioned_id]
        }
    }
    attributes {
        attribute :id, :integer, primary_key?: true, allow_nil?: false, public?: true
        attribute :body, :string, public?: true
    }
    relationships {
        belongs_to :versioned, AshTestTemporalVersioned {
            attribute_type :integer
            temporal_keys {:valid_at, :valid_at}
        }
    }
}


}
mod t0 {
// Generated from the definitions in Elixir by tools/differential/definitions.
use ash::prelude::*;
use super::support::{self, Definition};
use super::support_definitions::*;

pub fn definitions() -> Vec<Definition> {
    vec![
        Definition::Resource("Ash.Test.Sort.SortTest.Author", AshTestSortSortTestAuthor::try_resource),
        Definition::Resource("Ash.Test.Sort.SortTest.Post", AshTestSortSortTestPost::try_resource),
        Definition::Resource("Ash.Test.Sort.SortTest.Comment", AshTestSortSortTestComment::try_resource),
        Definition::Resource("Ash.Test.Sort.SortTest.ArgumentPost", AshTestSortSortTestArgumentPost::try_resource),
        Definition::Resource("Ash.Test.Sort.SortTest.ReferenceAuthor", AshTestSortSortTestReferenceAuthor::try_resource),
        Definition::Resource("Ash.Test.Sort.SortTest.ReferencePost", AshTestSortSortTestReferencePost::try_resource),
        Definition::Resource("Ash.Test.Sort.SortTest.PolicyAuthor", AshTestSortSortTestPolicyAuthor::try_resource),
        Definition::Resource("Ash.Test.Sort.SortTest.NicknameAuthor", AshTestSortSortTestNicknameAuthor::try_resource),
        Definition::Resource("Ash.Test.Sort.SortTest.PolicyPost", AshTestSortSortTestPolicyPost::try_resource),
        Definition::Resource("Ash.Test.Sort.SortTest.NoSortAuthor", AshTestSortSortTestNoSortAuthor::try_resource),
        Definition::Resource("Ash.Test.Sort.SortTest.NoSortPost", AshTestSortSortTestNoSortPost::try_resource),
        Definition::Resource("Ash.Test.Sort.SortTest.Rating", AshTestSortSortTestRating::try_resource),
        Definition::Resource("Ash.Test.Sort.SortTest.Embedded", AshTestSortSortTestEmbedded::try_resource),
        Definition::Resource("Ash.Test.Sort.SortTest.FieldKinds", AshTestSortSortTestFieldKinds::try_resource),
        Definition::Resource("Ash.Test.Sort.SortTest.Rated", AshTestSortSortTestRated::try_resource),
    ]
}

resource! {
    pub AshTestSortSortTestAuthor, name: "Ash.Test.Sort.SortTest.Author", domain: AshTestDomain, data_layer: ::ash::data_layer::ets::Ets;
    ets {
        private? true
    }
    attributes {
        uuid_primary_key :id
        attribute :name, :string, public?: true
        attribute :unsortable_name, :string, public?: true, sortable?: false
        attribute :private_name, :string
    }
    calculations {
        calculate :name_and_private_name, :string, expr((name <> (" " <> private_name))) {
            public? true
        }
    }
    actions {
        defaults [:read, :create, :update]
    }
}

resource! {
    pub AshTestSortSortTestPost, name: "Ash.Test.Sort.SortTest.Post", domain: AshTestDomain, data_layer: ::ash::data_layer::ets::Ets;
    ets {
        private? true
    }
    actions {
        default_accept :*
        defaults [:read, :create, :update]
    }
    attributes {
        uuid_primary_key :id
        attribute :title, :string {
            public? true
        }
        attribute :contents, :string {
            public? true
        }
        attribute :unsortable_title, :string, public?: true, sortable?: false
        attribute :points, :integer
        attribute :score, :decimal
    }
    aggregates {
        count :comment_count, :comments_by_author, public?: true, sortable?: false
    }
    calculations {
        calculate :title_calculation, :string, expr(title), public?: true, sortable?: false
        calculate :context_dependent, :string, (support::stub("calculate", "Ash.Test.Sort.SortTest.ContextDependent", support::keyword(Value::list([] as [Value; 0])), &["expression"])) {
            public? true
        }
    }
    relationships {
        belongs_to :author, AshTestSortSortTestAuthor {
            public? true
        }
        belongs_to :unsortable_author, AshTestSortSortTestAuthor {
            public? true
            sortable? false
        }
        belongs_to :private_author, AshTestSortSortTestAuthor
        has_many :comments_by_author, AshTestSortSortTestComment {
            no_attributes? true
            public? true
            filter expr((author_id == parent(author.id)))
        }
    }
}

resource! {
    pub AshTestSortSortTestComment, name: "Ash.Test.Sort.SortTest.Comment", domain: AshTestDomain, data_layer: ::ash::data_layer::ets::Ets;
    ets {
        private? true
    }
    actions {
        default_accept :*
        defaults [:read, :create, :update]
    }
    attributes {
        uuid_primary_key :id
        attribute :contents, :string {
            public? true
        }
    }
    relationships {
        belongs_to :author, AshTestSortSortTestAuthor {
            public? true
        }
        belongs_to :post, AshTestSortSortTestAuthor {
            public? true
        }
    }
}

resource! {
    pub AshTestSortSortTestArgumentPost, name: "Ash.Test.Sort.SortTest.ArgumentPost", domain: AshTestDomain, data_layer: ::ash::data_layer::ets::Ets;
    ets {
        private? true
    }
    actions {
        default_accept :*
        defaults [:create]
        read :read {
            primary? true
            argument :since, :integer, allow_nil?: false
        }
    }
    attributes {
        uuid_primary_key :id
        attribute :title, :string, public?: true
    }
}

resource! {
    pub AshTestSortSortTestReferenceAuthor, name: "Ash.Test.Sort.SortTest.ReferenceAuthor", domain: AshTestDomain, data_layer: ::ash::data_layer::ets::Ets;
    ets {
        private? true
    }
    attributes {
        uuid_primary_key :id
        attribute :name, :string, public?: true
        attribute :internal_score, :string, sortable?: false
    }
    calculations {
        calculate :display_name, :string, expr((name <> internal_score)), public?: true
    }
    actions {
        default_accept :*
        defaults [:read, :create]
    }
}

resource! {
    pub AshTestSortSortTestReferencePost, name: "Ash.Test.Sort.SortTest.ReferencePost", domain: AshTestDomain, data_layer: ::ash::data_layer::ets::Ets;
    ets {
        private? true
    }
    attributes {
        uuid_primary_key :id
        attribute :title, :string, public?: true
        attribute :internal_rank, :string, sortable?: false
    }
    relationships {
        belongs_to :author, AshTestSortSortTestReferenceAuthor, public?: true
        belongs_to :internal_reviewer, AshTestSortSortTestReferenceAuthor, sortable?: false
    }
    calculations {
        calculate :ranked_title, :string, expr((title <> internal_rank)), public?: true
        calculate :reviewed_title, :string, expr((title <> internal_reviewer.name)), public?: true
        calculate :nested_title, :string, expr((ranked_title <> "!")), public?: true
        calculate :shouted_title, :string, expr((title <> "!")), public?: true
    }
    actions {
        default_accept :*
        defaults [:read, :create]
    }
}

resource! {
    pub AshTestSortSortTestPolicyAuthor, name: "Ash.Test.Sort.SortTest.PolicyAuthor", domain: AshTestDomain, data_layer: ::ash::data_layer::ets::Ets, authorizers: [::ash::policy::PolicyAuthorizer];
    ets {
        private? true
    }
    attributes {
        uuid_primary_key :id
        attribute :name, :string, public?: true
        attribute :nickname, :string, public?: true
        attribute :hidden, :boolean, default: false, sortable?: false
        attribute :nickname_hidden, :boolean, default: false, sortable?: false
    }
    policies {
        policy always() {
            authorize_if expr((hidden == false))
        }
    }
    field_policies {
        field_policy :nickname {
            authorize_if expr((nickname_hidden == false))
        }
        field_policy :* {
            authorize_if always()
        }
    }
    actions {
        defaults [:read, create: [:name, :nickname, :hidden, :nickname_hidden]]
    }
}

resource! {
    pub AshTestSortSortTestNicknameAuthor, name: "Ash.Test.Sort.SortTest.NicknameAuthor", domain: AshTestDomain, data_layer: ::ash::data_layer::ets::Ets, authorizers: [::ash::policy::PolicyAuthorizer];
    ets {
        private? true
    }
    attributes {
        uuid_primary_key :id
        attribute :nickname, :string, public?: true
        attribute :nickname_hidden, :boolean, default: false, sortable?: false
    }
    policies {
        policy always() {
            authorize_if always()
        }
    }
    field_policies {
        field_policy :nickname {
            authorize_if expr((nickname_hidden == false))
        }
        field_policy :* {
            authorize_if always()
        }
    }
    actions {
        defaults [:read, create: [:nickname, :nickname_hidden]]
    }
}

resource! {
    pub AshTestSortSortTestPolicyPost, name: "Ash.Test.Sort.SortTest.PolicyPost", domain: AshTestDomain, data_layer: ::ash::data_layer::ets::Ets;
    ets {
        private? true
    }
    attributes {
        uuid_primary_key :id
        attribute :title, :string, public?: true
        attribute :internal_rank, :string, sortable?: false
    }
    relationships {
        belongs_to :author, AshTestSortSortTestPolicyAuthor, public?: true
        belongs_to :nickname_author, AshTestSortSortTestNicknameAuthor, public?: true
    }
    calculations {
        calculate :author_name, :string, expr(author.name) {
            public? true
            authorize? true
        }
        calculate :ranked_title, :string, expr((title <> internal_rank)), public?: true
        calculate :actor_title, :string, (support::stub("calculate", "Ash.Test.Sort.SortTest.ActorTitle", support::keyword(Value::list([] as [Value; 0])), &["expression"])), public?: true
    }
    actions {
        default_accept :*
        defaults [:read, :create, :destroy]
    }
}

support::data_layer!(AshTestSortSortTestNoSortDataLayer, "Ash.Test.Sort.SortTest.NoSortDataLayer", [(&["Read"], Some(true)), (&["Sort"], Some(false)), (&["SortType"], Some(false)), (&[], Some(false))]);

resource! {
    pub AshTestSortSortTestNoSortAuthor, name: "Ash.Test.Sort.SortTest.NoSortAuthor", data_layer: AshTestSortSortTestNoSortDataLayer, domain: AshTestDomain;
    attributes {
        uuid_primary_key :id
        attribute :name, :string, public?: true
    }
    actions {
        defaults [:read]
    }
}

resource! {
    pub AshTestSortSortTestNoSortPost, name: "Ash.Test.Sort.SortTest.NoSortPost", data_layer: AshTestSortSortTestNoSortDataLayer, domain: AshTestDomain;
    attributes {
        uuid_primary_key :id
        attribute :title, :string, public?: true
    }
    relationships {
        belongs_to :author, AshTestSortSortTestNoSortAuthor, public?: true
    }
    actions {
        defaults [:read]
    }
}

resource! {
    pub AshTestSortSortTestRating, name: "Ash.Test.Sort.SortTest.Rating", domain: AshTestDomain, data_layer: ::ash::data_layer::ets::Ets;
    ets {
        private? true
    }
    attributes {
        uuid_primary_key :id
        attribute :score, :integer, public?: true
        attribute :rated_id, :uuid, public?: true
    }
    actions {
        default_accept :*
        defaults [:read, :create]
    }
}

resource! {
    pub AshTestSortSortTestEmbedded, name: "Ash.Test.Sort.SortTest.Embedded", data_layer: :embedded;
    attributes {
        attribute :value, :string, public?: true
    }
}

resource! {
    pub AshTestSortSortTestFieldKinds, name: "Ash.Test.Sort.SortTest.FieldKinds", domain: AshTestDomain, data_layer: ::ash::data_layer::ets::Ets;
    ets {
        private? true
    }
    attributes {
        uuid_primary_key :id
        attribute :title, :string, public?: true
        attribute :secret, :string
        attribute :unsortable, :string, public?: true, sortable?: false
        attribute :embedded, AshTestSortSortTestEmbedded, public?: true
        attribute :tags, {:array, :string}, public?: true
    }
    relationships {
        has_many :ratings, AshTestSortSortTestRating, destination_attribute: :rated_id, public?: true
    }
    aggregates {
        avg :average_score, :ratings, :score, public?: true
    }
    calculations {
        calculate :shout, :string, expr((title <> "!")), public?: true
        calculate :runtime_only, :string, (support::stub("calculate", "Ash.Test.Sort.SortTest.RuntimeOnly", support::keyword(Value::list([] as [Value; 0])), &["calculate"])), public?: true
        calculate :suffixed, :string, expr((title <> ^arg(:suffix))) {
            public? true
            argument :suffix, :string, allow_nil?: false
        }
        calculate :suffixed_or_bang, :string, expr((title <> ^arg(:suffix))) {
            public? true
            argument :suffix, :string, allow_nil?: false, default: "!"
        }
    }
    actions {
        defaults [:read]
    }
}

resource! {
    pub AshTestSortSortTestRated, name: "Ash.Test.Sort.SortTest.Rated", domain: AshTestDomain, data_layer: ::ash::data_layer::ets::Ets;
    ets {
        private? true
    }
    attributes {
        uuid_primary_key :id
        attribute :title, :string, public?: true
    }
    relationships {
        has_many :ratings, AshTestSortSortTestRating, destination_attribute: :rated_id, public?: true
    }
    aggregates {
        avg :average_score, :ratings, :score, public?: true
    }
    actions {
        default_accept :*
        defaults [:read, :create]
    }
}


}
mod t1 {
// Generated from the definitions in Elixir by tools/differential/definitions.
use ash::prelude::*;
use super::support::{self, Definition};
use super::support_definitions::*;

pub fn definitions() -> Vec<Definition> {
    vec![
        Definition::Resource("Ash.Test.Type.AutoTypeTest.Address", AshTestTypeAutoTypeTestAddress::try_resource),
        Definition::Resource("Ash.Test.Type.AutoTypeTest.Metadata", AshTestTypeAutoTypeTestMetadata::try_resource),
        Definition::Resource("Ash.Test.Type.AutoTypeTest.Author", AshTestTypeAutoTypeTestAuthor::try_resource),
        Definition::Resource("Ash.Test.Type.AutoTypeTest.MinimalResource", AshTestTypeAutoTypeTestMinimalResource::try_resource),
    ]
}

enum_type! {
    pub AshTestTypeAutoTypeTestPriority, name: "Ash.Test.Type.AutoTypeTest.Priority" { :low, :medium, :high, :critical }
}

resource! {
    pub AshTestTypeAutoTypeTestAddress, name: "Ash.Test.Type.AutoTypeTest.Address", data_layer: :embedded;
    attributes {
        attribute :street, :string, public?: true
        attribute :city, :string, public?: true
        attribute :zip, :string, public?: true
    }
}

resource! {
    pub AshTestTypeAutoTypeTestMetadata, name: "Ash.Test.Type.AutoTypeTest.Metadata", data_layer: :embedded;
    attributes {
        attribute :source, :string, public?: true
        attribute :version, :integer, public?: true
        attribute :address, AshTestTypeAutoTypeTestAddress, public?: true
    }
}

new_type! {
    pub AshTestTypeAutoTypeTestContent, name: "Ash.Test.Type.AutoTypeTest.Content", subtype_of: :union, constraints: [types: [text: [type: :map, constraints: [fields: [body: [type: :string]]], tag: :type, tag_value: :text], link: [type: :map, constraints: [fields: [url: [type: :string]]], tag: :type, tag_value: :link]]]
}

new_type! {
    pub AshTestTypeAutoTypeTestWrappedString, name: "Ash.Test.Type.AutoTypeTest.WrappedString", subtype_of: :string, constraints: [max_length: 255]
}

resource! {
    pub AshTestTypeAutoTypeTestAuthor, name: "Ash.Test.Type.AutoTypeTest.Author", domain: AshTestDomain, data_layer: ::ash::data_layer::ets::Ets;
    ets {
        private? true
    }
    actions {
        default_accept :*
        defaults [:read, create: :*]
    }
    attributes {
        uuid_primary_key :id
        attribute :name, :string, public?: true
        attribute :age, :integer, public?: true
        attribute :rating, :float, public?: true
        attribute :active, :boolean, public?: true
    }
}

support::data_layer!(AshTestTypeAutoTypeTestMinimalDataLayer, "Ash.Test.Type.AutoTypeTest.MinimalDataLayer", [(&["Read"], Some(true)), (&["NestedExpressions"], Some(true)), (&["FilterExpr"], Some(false)), (&[], Some(false))]);

resource! {
    pub AshTestTypeAutoTypeTestMinimalResource, name: "Ash.Test.Type.AutoTypeTest.MinimalResource", domain: AshTestDomain, data_layer: AshTestTypeAutoTypeTestMinimalDataLayer;
    actions {
        default_accept :*
        defaults [:read]
    }
    attributes {
        uuid_primary_key :id
        attribute :score, :integer, public?: true
    }
    calculations {
        calculate :is_score_nil, :auto, expr(is_nil(score)), public?: true
    }
}


}
mod t3 {
// Generated from the definitions in Elixir by tools/differential/definitions.
use ash::prelude::*;
use super::support::{self, Definition};
use super::support_definitions::*;

pub fn definitions() -> Vec<Definition> {
    vec![
        Definition::Resource("Type.StructTest.Embedded", TypeStructTestEmbedded::try_resource),
        Definition::Resource("Type.StructTest.EmbeddedWithTuple", TypeStructTestEmbeddedWithTuple::try_resource),
        Definition::Resource("Type.StructTest.Post", TypeStructTestPost::try_resource),
        Definition::Resource("Type.StructTest.InvalidPost", TypeStructTestInvalidPost::try_resource),
        Definition::Resource("Type.StructTest.ComplexPost", TypeStructTestComplexPost::try_resource),
    ]
}

support::custom_type!(TypeStructTestExceptionErrorType, "Type.StructTest.ExceptionErrorType", String);

resource! {
    pub TypeStructTestEmbedded, name: "Type.StructTest.Embedded", data_layer: :embedded;
    attributes {
        attribute :name, :string, allow_nil?: false, public?: true
        attribute :title, :string, allow_nil?: false, public?: true
    }
}

resource! {
    pub TypeStructTestEmbeddedWithTuple, name: "Type.StructTest.EmbeddedWithTuple", data_layer: :embedded;
    attributes {
        attribute :name, :string, allow_nil?: false, public?: true
        attribute :metadata, :tuple {
            allow_nil? true
            public? true
            constraints [fields: [key: [type: :string]]]
        }
    }
}

resource! {
    pub TypeStructTestPost, name: "Type.StructTest.Post", domain: AshTestDomain, data_layer: ::ash::data_layer::ets::Ets;
    ets {
        private? true
    }
    actions {
        default_accept :*
        defaults [:read, :destroy, update: :*]
        create :create {
            primary? true
            accept [:*]
            argument :dummy_metadata, :struct, constraints: [instance_of: :"Type.StructTest.Metadata"], allow_nil?: true
        }
    }
    attributes {
        uuid_primary_key :id
        attribute :metadata, :struct {
            public? true
            constraints [instance_of: :"Type.StructTest.Metadata", fields: [foo: [type: :string, allow_nil?: false], bar: [type: :integer, constraints: [min: 0]]]]
        }
    }
}

resource! {
    pub TypeStructTestInvalidPost, name: "Type.StructTest.InvalidPost", domain: AshTestDomain, data_layer: ::ash::data_layer::ets::Ets;
    ets {
        private? true
    }
    actions {
        default_accept :*
        defaults [:read, :destroy, update: :*]
        create :create {
            primary? true
            accept [:*]
            argument :dummy_metadata, :struct, constraints: [instance_of: :"NonExistingModule"], allow_nil?: true
        }
    }
    attributes {
        uuid_primary_key :id
    }
}

resource! {
    pub TypeStructTestComplexPost, name: "Type.StructTest.ComplexPost", domain: AshTestDomain, data_layer: ::ash::data_layer::ets::Ets;
    ets {
        private? true
    }
    actions {
        default_accept :*
        defaults [:read, :destroy, update: :*]
        create :create {
            primary? true
            accept [:*]
        }
    }
    attributes {
        uuid_primary_key :id
        attribute :complex_metadata, :struct {
            public? true
            constraints [instance_of: :"Type.StructTest.ComplexMetadata", fields: [name: [type: :string, allow_nil?: false, constraints: [min_length: 3]], age: [type: :integer, allow_nil?: false, constraints: [min: 0, max: 150]], email: [type: :string, allow_nil?: false, constraints: [match: {"@", ""}]]]]
        }
    }
}


}
mod t4 {
// Generated from the definitions in Elixir by tools/differential/definitions.
use ash::prelude::*;
use super::support::{self, Definition};
use super::support_definitions::*;

pub fn definitions() -> Vec<Definition> {
    vec![
        Definition::Resource("Ash.Type.HMACTest.Person", AshTypeHMACTestPerson::try_resource),
        Definition::Domain("Ash.Type.HMACTest.Domain", AshTypeHMACTestDomain::try_domain),
    ]
}

new_type! {
    pub AshTypeHMACTestSSN, name: "Ash.Type.HMACTest.SSN", subtype_of: :string
}

new_type! {
    pub AshTypeHMACTestSSNLookup, name: "Ash.Type.HMACTest.SSNLookup", subtype_of: :hmac, constraints: [key: (support::keys("Ash.Type.HMACTest.Keys.key", false)), inner_type: AshTypeHMACTestSSN]
}

new_type! {
    pub AshTypeHMACTestIntegerLookup, name: "Ash.Type.HMACTest.IntegerLookup", subtype_of: :hmac, constraints: [key: (support::keys("Ash.Type.HMACTest.Keys.key", false)), inner_type: :integer]
}

resource! {
    pub AshTypeHMACTestPerson, name: "Ash.Type.HMACTest.Person", domain: AshTypeHMACTestDomain, data_layer: ::ash::data_layer::ets::Ets;
    ets {
        private? true
    }
    actions {
        defaults [:read, create: :*, update: :*]
    }
    attributes {
        uuid_primary_key :id
        attribute :name, :string, public?: true
        attribute :ssn_lookup, :hmac, constraints: [key: (support::keys("Ash.Type.HMACTest.Keys.key", false))], public?: true, sensitive?: true
        attribute :normalized_ssn_lookup, AshTypeHMACTestSSNLookup, public?: true, sensitive?: true
        attribute :integer_lookup, AshTypeHMACTestIntegerLookup, public?: true, sensitive?: true
        attribute :date_lookup, :hmac, constraints: [key: (support::keys("Ash.Type.HMACTest.Keys.key", false)), inner_type: :date], public?: true, sensitive?: true
    }
}

domain! {
    pub AshTypeHMACTestDomain, name: "Ash.Type.HMACTest.Domain", validate_config_inclusion?: false;
    resources {
        resource AshTypeHMACTestPerson
    }
}


}
mod t5 {
// Generated from the definitions in Elixir by tools/differential/definitions.
use ash::prelude::*;
use super::support::{self, Definition};
use super::support_definitions::*;

pub fn definitions() -> Vec<Definition> {
    vec![
        Definition::Resource("Ash.Type.EncryptedTest.Person", AshTypeEncryptedTestPerson::try_resource),
        Definition::Domain("Ash.Type.EncryptedTest.Domain", AshTypeEncryptedTestDomain::try_domain),
    ]
}

new_type! {
    pub AshTypeEncryptedTestEncryptedDate, name: "Ash.Type.EncryptedTest.EncryptedDate", subtype_of: :encrypted, constraints: [keys: (support::keys("Ash.Type.EncryptedTest.Keys.v1", true)), inner_type: :date]
}

resource! {
    pub AshTypeEncryptedTestPerson, name: "Ash.Type.EncryptedTest.Person", domain: AshTypeEncryptedTestDomain, data_layer: ::ash::data_layer::ets::Ets;
    ets {
        private? true
    }
    actions {
        defaults [:read, create: [:ssn, :note, :born_on, :ssns]]
        update :require_note {
            require_atomic? false
            validate attribute_equals(:note, "hello")
        }
    }
    attributes {
        uuid_primary_key :id
        attribute :ssn, :encrypted {
            constraints [keys: (support::keys("Ash.Type.EncryptedTest.Keys.v1", true))]
            public? true
            sensitive? true
            filterable? false
            sortable? false
        }
        attribute :note, :encrypted {
            constraints [keys: (support::keys("Ash.Type.EncryptedTest.Keys.v1", true)), decrypt?: false]
            sensitive? true
        }
        attribute :born_on, AshTypeEncryptedTestEncryptedDate, public?: true, sensitive?: true, filterable?: false, sortable?: false
        attribute :ssns, {:array, :encrypted}, constraints: [items: [keys: (support::keys("Ash.Type.EncryptedTest.Keys.v1", true))]], public?: true, sensitive?: true, filterable?: false, sortable?: false
    }
    calculations {
        calculate :ssn_length, :integer, expr(string_length(ssn))
        calculate :ssn_has_dash?, :boolean, expr(contains(ssn, "-"))
        calculate :born_this_millennium?, :boolean, expr((born_on >= type("2000-01-01", :date)))
        calculate :note_length, :integer, expr(string_length(note))
    }
}

new_type! {
    pub AshTypeEncryptedTestUpcased, name: "Ash.Type.EncryptedTest.Upcased", subtype_of: :string
}

domain! {
    pub AshTypeEncryptedTestDomain, name: "Ash.Type.EncryptedTest.Domain", validate_config_inclusion?: false;
    resources {
        resource AshTypeEncryptedTestPerson
    }
}


}
mod t6 {
// Generated from the definitions in Elixir by tools/differential/definitions.
use ash::prelude::*;
use super::support::{self, Definition};
use super::support_definitions::*;

pub fn definitions() -> Vec<Definition> {
    vec![
        Definition::Resource("Ash.Test.Type.TypeTest.Post", AshTestTypeTypeTestPost::try_resource),
    ]
}

support::custom_type!(AshTestTypeTypeTestPostTitle, "Ash.Test.Type.TypeTest.PostTitle", String, [::ash::types::ConstraintSpec::new("max_length", ::ash::types::ConstraintKind::PosInteger, "The maximum length of the title")]);

resource! {
    pub AshTestTypeTypeTestPost, name: "Ash.Test.Type.TypeTest.Post", domain: AshTestDomain, data_layer: ::ash::data_layer::ets::Ets;
    ets {
        private? true
    }
    attributes {
        uuid_primary_key :id
        attribute :title, AshTestTypeTypeTestPostTitle, constraints: [max_length: 10], public?: true
        attribute :post_type, :atom, allow_nil?: false, constraints: [one_of: [:text, :video]], public?: true
    }
    actions {
        default_accept :*
        defaults [:read, create: :*]
    }
}


}
mod t7 {
// Generated from the definitions in Elixir by tools/differential/definitions.
use ash::prelude::*;
use super::support::{self, Definition};
use super::support_definitions::*;

pub fn definitions() -> Vec<Definition> {
    vec![
        Definition::Resource("Ash.Test.Filter.FilterTest.Image", AshTestFilterFilterTestImage::try_resource),
        Definition::Resource("Ash.Test.Filter.FilterTest.EmbeddedBio", AshTestFilterFilterTestEmbeddedBio::try_resource),
        Definition::Resource("Ash.Test.Filter.FilterTest.Profile", AshTestFilterFilterTestProfile::try_resource),
        Definition::Resource("Ash.Test.Filter.FilterTest.User", AshTestFilterFilterTestUser::try_resource),
        Definition::Resource("Ash.Test.Filter.FilterTest.PolicyUser", AshTestFilterFilterTestPolicyUser::try_resource),
        Definition::Resource("Ash.Test.Filter.FilterTest.PostLink", AshTestFilterFilterTestPostLink::try_resource),
        Definition::Resource("Ash.Test.Filter.FilterTest.Post", AshTestFilterFilterTestPost::try_resource),
        Definition::Resource("Ash.Test.Filter.FilterTest.SoftDeletePost", AshTestFilterFilterTestSoftDeletePost::try_resource),
        Definition::Resource("Ash.Test.Filter.FilterTest.NoJoinAuthor", AshTestFilterFilterTestNoJoinAuthor::try_resource),
        Definition::Resource("Ash.Test.Filter.FilterTest.NoJoinComment", AshTestFilterFilterTestNoJoinComment::try_resource),
        Definition::Resource("Ash.Test.Filter.FilterTest.NoJoinPost", AshTestFilterFilterTestNoJoinPost::try_resource),
        Definition::Resource("Ash.Test.Filter.FilterTest.AtPathAddress", AshTestFilterFilterTestAtPathAddress::try_resource),
        Definition::Resource("Ash.Test.Filter.FilterTest.AtPathProfile", AshTestFilterFilterTestAtPathProfile::try_resource),
        Definition::Resource("Ash.Test.Filter.FilterTest.AtPathPerson", AshTestFilterFilterTestAtPathPerson::try_resource),
    ]
}

resource! {
    pub AshTestFilterFilterTestImage, name: "Ash.Test.Filter.FilterTest.Image", domain: AshTestDomain, data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        uuid_primary_key :id
        attribute :meta, :map, allow_nil?: false, default: %{}, public?: true
        attribute :format, :string, allow_nil?: false, default: "jpg", public?: true
    }
    actions {
        default_accept :*
        defaults [:create, :read, :update]
    }
    calculations {
        calculate :viewed?, :boolean, expr((not meta["not-viewed"]))
    }
}

resource! {
    pub AshTestFilterFilterTestEmbeddedBio, name: "Ash.Test.Filter.FilterTest.EmbeddedBio", data_layer: :embedded;
    attributes {
        uuid_primary_key :id
        attribute :bio, :string {
            public? true
        }
        attribute :title, :string {
            public? true
        }
    }
}

resource! {
    pub AshTestFilterFilterTestProfile, name: "Ash.Test.Filter.FilterTest.Profile", domain: AshTestDomain, data_layer: ::ash::data_layer::ets::Ets;
    ets {
        private? true
    }
    actions {
        default_accept :*
        defaults [:read, :destroy, create: :*, update: :*]
        read :get_path_search {
            argument :input, :map
            filter expr((get_path(embedded_bio, [:title]) == get_path(^arg(:input), :title)))
            filter expr((embedded_bio[:title] != "__fake_value_dude__"))
        }
    }
    attributes {
        uuid_primary_key :id
        attribute :bio, :string, public?: true
        attribute :embedded_bio, AshTestFilterFilterTestEmbeddedBio, public?: true
        attribute :private, :string
    }
    calculations {
        calculate :isnt_fred, :string, expr(((not embedded_bio["title"]) == "fred"))
    }
    relationships {
        belongs_to :user, AshTestFilterFilterTestUser {
            public? true
        }
    }
}

resource! {
    pub AshTestFilterFilterTestUser, name: "Ash.Test.Filter.FilterTest.User", domain: AshTestDomain, data_layer: ::ash::data_layer::ets::Ets;
    ets {
        private? true
    }
    actions {
        default_accept :*
        defaults [:read, :destroy, create: :*, update: :*]
        read :with_invalid_value_behind_is_nil_check {
            argument :ids, {:array, :uuid}
            filter expr(if((not is_nil(^arg(:ids))), do: (id in ^arg(:ids)), else: true))
        }
    }
    attributes {
        uuid_primary_key :id
        attribute :name, :string, public?: true
        attribute :allow_second_author, :boolean, public?: true
        attribute :special, :boolean, public?: true
        attribute :roles, {:array, :atom}, public?: true
    }
    relationships {
        has_many :posts, AshTestFilterFilterTestPost, destination_attribute: :author1_id, public?: true
        has_many :second_posts, AshTestFilterFilterTestPost, destination_attribute: :author1_id, public?: true
        has_one :profile, AshTestFilterFilterTestProfile, destination_attribute: :user_id, public?: true
    }
    aggregates {
        count :count_of_posts, :posts, public?: true
    }
    calculations {
        calculate :has_friend, :boolean, expr(true) {
            public? true
        }
        calculate :name_plus_text, :string, expr((name <> ^arg(:text))) {
            argument :text, :string, allow_nil?: false
        }
    }
}

resource! {
    pub AshTestFilterFilterTestPolicyUser, name: "Ash.Test.Filter.FilterTest.PolicyUser", domain: AshTestDomain, data_layer: ::ash::data_layer::ets::Ets, authorizers: [::ash::policy::PolicyAuthorizer];
    ets {
        private? true
    }
    attributes {
        uuid_primary_key :id
    }
    actions {
        defaults [:read]
    }
    policies {
        policy action_type(:read) {
            authorize_if (support::stub("check", "Ash.Test.Filter.FilterTest.InvalidExistsFilterCheck", support::keyword(Value::list([] as [Value; 0])), &[]).check())
        }
    }
}

resource! {
    pub AshTestFilterFilterTestPostLink, name: "Ash.Test.Filter.FilterTest.PostLink", domain: AshTestDomain, data_layer: ::ash::data_layer::ets::Ets;
    ets {
        private? true
    }
    actions {
        default_accept :*
        defaults [:read, :destroy, create: :*, update: :*]
    }
    relationships {
        belongs_to :source_post, AshTestFilterFilterTestPost, primary_key?: true, allow_nil?: false, public?: true
        belongs_to :destination_post, AshTestFilterFilterTestPost, primary_key?: true, allow_nil?: false, public?: true
    }
}

resource! {
    pub AshTestFilterFilterTestPost, name: "Ash.Test.Filter.FilterTest.Post", domain: AshTestDomain, data_layer: ::ash::data_layer::ets::Ets;
    ets {
        private? true
    }
    actions {
        default_accept :*
        defaults [:read, :destroy, create: :*, update: :*]
    }
    attributes {
        uuid_primary_key :id
        attribute :title, :string {
            public? true
        }
        attribute :contents, :string {
            public? true
        }
        attribute :points, :integer {
            public? true
        }
        attribute :approved_at, :datetime {
            public? true
        }
        attribute :category, :ci_string {
            public? true
        }
    }
    calculations {
        calculate :cool_titles, {:array, :string}, expr(["yo", "dawg"]) {
            public? true
        }
        calculate :lucky_numbers, {:array, :integer}, expr([7, 13]) {
            public? true
        }
    }
    relationships {
        belongs_to :author1, AshTestFilterFilterTestUser, destination_attribute: :id, source_attribute: :author1_id, attribute_public?: false, public?: true
        belongs_to :special_author1, AshTestFilterFilterTestUser {
            destination_attribute :id
            source_attribute :author1_id
            define_attribute? false
            public? true
            filter expr((special == true))
        }
        belongs_to :author2, AshTestFilterFilterTestUser, destination_attribute: :id, source_attribute: :author2_id, public?: true
        has_many :source_post_links, AshTestFilterFilterTestPostLink, public?: true, destination_attribute: :source_post_id
        has_many :same_related_posts, AshTestFilterFilterTestPost, through: [:source_post_links, :destination_post], public?: true
        many_to_many :related_posts, AshTestFilterFilterTestPost, through: AshTestFilterFilterTestPostLink, source_attribute_on_join_resource: :source_post_id, destination_attribute_on_join_resource: :destination_post_id, public?: true
    }
}

resource! {
    pub AshTestFilterFilterTestSoftDeletePost, name: "Ash.Test.Filter.FilterTest.SoftDeletePost", domain: AshTestDomain, data_layer: ::ash::data_layer::ets::Ets;
    ets {
        private? true
    }
    resource {
        base_filter [is_nil: :deleted_at]
    }
    actions {
        default_accept :*
        defaults [:read, create: :*, update: :*]
        destroy :destroy {
            primary? true
            soft? true
            change set_attribute(:deleted_at, ::ash::Value::now)
        }
    }
    attributes {
        uuid_primary_key :id
        attribute :deleted_at, :utc_datetime {
            public? true
        }
    }
}

support::data_layer!(AshTestFilterFilterTestNoJoinDataLayer, "Ash.Test.Filter.FilterTest.NoJoinDataLayer", [(&["Join"], Some(false)), (&["FilterRelationship"], Some(true)), (&["FilterExpr"], Some(true)), (&["Filter"], Some(true)), (&["BooleanFilter"], Some(true)), (&["ExpressionCalculation"], Some(true)), (&["NestedExpressions"], Some(true)), (&["Read"], Some(true)), (&[], Some(false))]);

resource! {
    pub AshTestFilterFilterTestNoJoinAuthor, name: "Ash.Test.Filter.FilterTest.NoJoinAuthor", domain: AshTestDomain, data_layer: AshTestFilterFilterTestNoJoinDataLayer;
    attributes {
        uuid_primary_key :id
        attribute :name, :string, public?: true
    }
    actions {
        defaults [:read]
    }
}

resource! {
    pub AshTestFilterFilterTestNoJoinComment, name: "Ash.Test.Filter.FilterTest.NoJoinComment", domain: AshTestDomain, data_layer: AshTestFilterFilterTestNoJoinDataLayer;
    attributes {
        uuid_primary_key :id
        attribute :title, :string, public?: true
        attribute :body, :string, public?: true
        attribute :post_id, :uuid, public?: true
    }
    actions {
        defaults [:read]
    }
}

resource! {
    pub AshTestFilterFilterTestNoJoinPost, name: "Ash.Test.Filter.FilterTest.NoJoinPost", domain: AshTestDomain, data_layer: AshTestFilterFilterTestNoJoinDataLayer;
    attributes {
        uuid_primary_key :id
        attribute :title, :string, public?: true
    }
    actions {
        defaults [:read]
    }
    relationships {
        belongs_to :author, AshTestFilterFilterTestNoJoinAuthor, public?: true
        has_many :comments, AshTestFilterFilterTestNoJoinComment, destination_attribute: :post_id, public?: true
    }
}

resource! {
    pub AshTestFilterFilterTestAtPathAddress, name: "Ash.Test.Filter.FilterTest.AtPathAddress", data_layer: :embedded;
    attributes {
        attribute :city, :string, public?: true
        attribute :door_code, :string, public?: false
    }
    actions {
        defaults [:read, create: [:city, :door_code]]
    }
}

resource! {
    pub AshTestFilterFilterTestAtPathProfile, name: "Ash.Test.Filter.FilterTest.AtPathProfile", data_layer: :embedded;
    attributes {
        attribute :bio, :string, public?: true
        attribute :ssn, :string, public?: false
        attribute :address, AshTestFilterFilterTestAtPathAddress, public?: true
        attribute :secret_address, AshTestFilterFilterTestAtPathAddress, public?: false
    }
    actions {
        defaults [:read, create: [:bio, :ssn, :address, :secret_address]]
    }
}

resource! {
    pub AshTestFilterFilterTestAtPathPerson, name: "Ash.Test.Filter.FilterTest.AtPathPerson", domain: AshTestDomain, data_layer: ::ash::data_layer::ets::Ets;
    ets {
        private? true
    }
    attributes {
        uuid_primary_key :id
        attribute :name, :string, public?: true
        attribute :profile, AshTestFilterFilterTestAtPathProfile, public?: true
        attribute :profiles, {:array, AshTestFilterFilterTestAtPathProfile}, public?: true
        attribute :anything, :union, public?: true, constraints: [types: [profile: [type: AshTestFilterFilterTestAtPathProfile, tag: :type, tag_value: "profile"], text: [type: :string]]]
        attribute :settings, :map, public?: true, constraints: [fields: [theme: [type: :string], token: [type: :string]]]
        attribute :extra, :map, public?: true
    }
    actions {
        defaults [:read, create: :*]
    }
}


}
mod t8 {
// Generated from the definitions in Elixir by tools/differential/definitions.
use ash::prelude::*;
use super::support::{self, Definition};
use super::support_definitions::*;

pub fn definitions() -> Vec<Definition> {
    vec![
        Definition::Resource("Ash.Test.Filter.InputPredicateArgumentTypesTest.Bio", AshTestFilterInputPredicateArgumentTypesTestBio::try_resource),
        Definition::Resource("Ash.Test.Filter.InputPredicateArgumentTypesTest.Post", AshTestFilterInputPredicateArgumentTypesTestPost::try_resource),
    ]
}

new_type! {
    pub AshTestFilterInputPredicateArgumentTypesTestSlug, name: "Ash.Test.Filter.InputPredicateArgumentTypesTest.Slug", subtype_of: :string
}

enum_type! {
    pub AshTestFilterInputPredicateArgumentTypesTestStatus, name: "Ash.Test.Filter.InputPredicateArgumentTypesTest.Status" { :draft, :published }
}

resource! {
    pub AshTestFilterInputPredicateArgumentTypesTestBio, name: "Ash.Test.Filter.InputPredicateArgumentTypesTest.Bio", data_layer: :embedded;
    attributes {
        attribute :title, :string, public?: true
    }
}

support::custom_type!(AshTestFilterInputPredicateArgumentTypesTestEngagement, "Ash.Test.Filter.InputPredicateArgumentTypesTest.Engagement", Map);

resource! {
    pub AshTestFilterInputPredicateArgumentTypesTestPost, name: "Ash.Test.Filter.InputPredicateArgumentTypesTest.Post", domain: AshTestDomain, data_layer: ::ash::data_layer::ets::Ets;
    ets {
        private? true
    }
    attributes {
        uuid_primary_key :id
        attribute :title, :string, public?: true
        attribute :category, :ci_string, public?: true
        attribute :slug, AshTestFilterInputPredicateArgumentTypesTestSlug, public?: true
        attribute :kind, :atom, public?: true
        attribute :status, AshTestFilterInputPredicateArgumentTypesTestStatus, public?: true
        attribute :bio, AshTestFilterInputPredicateArgumentTypesTestBio, public?: true
        attribute :engagement, AshTestFilterInputPredicateArgumentTypesTestEngagement, public?: true
        attribute :score, :integer, public?: true
        attribute :tags, {:array, :string}, public?: true
        create_timestamp :inserted_at
        attribute :valid_at, :range, public?: true, constraints: [inner_type: :integer]
    }
    calculations {
        calculate :likes, :integer, expr(type(get_path(engagement, [:likes]), :integer))
    }
    actions {
        default_accept :*
        defaults [:read, :create]
    }
}

support::custom_type!(AshTestFilterInputPredicateArgumentTypesTestEngagementTuple, "Ash.Test.Filter.InputPredicateArgumentTypesTest.EngagementTuple", Map);


}
mod t9 {
// Generated from the definitions in Elixir by tools/differential/definitions.
use ash::prelude::*;
use super::support::{self, Definition};
use super::support_definitions::*;

pub fn definitions() -> Vec<Definition> {
    vec![
        Definition::Resource("Ash.Test.ManageRelationshipTest.ParentResource", AshTestManageRelationshipTestParentResource::try_resource),
        Definition::Resource("Ash.Test.ManageRelationshipTest.RelatedResource", AshTestManageRelationshipTestRelatedResource::try_resource),
        Definition::Resource("Ash.Test.ManageRelationshipTest.OtherResource", AshTestManageRelationshipTestOtherResource::try_resource),
        Definition::Resource("Ash.Test.ManageRelationshipTest.JoinResource", AshTestManageRelationshipTestJoinResource::try_resource),
        Definition::Resource("Ash.Test.ManageRelationshipTest.ManyToManyResource", AshTestManageRelationshipTestManyToManyResource::try_resource),
        Definition::Resource("Ash.Test.ManageRelationshipTest.ActorFilteredTarget", AshTestManageRelationshipTestActorFilteredTarget::try_resource),
        Definition::Resource("Ash.Test.ManageRelationshipTest.ActorFilteredJoinResource", AshTestManageRelationshipTestActorFilteredJoinResource::try_resource),
        Definition::Resource("Ash.Test.ManageRelationshipTest.ActorFilteredParent", AshTestManageRelationshipTestActorFilteredParent::try_resource),
        Definition::Resource("Ash.Test.ManageRelationshipTest.LookupAuthor", AshTestManageRelationshipTestLookupAuthor::try_resource),
        Definition::Resource("Ash.Test.ManageRelationshipTest.LookupPost", AshTestManageRelationshipTestLookupPost::try_resource),
        Definition::Resource("Ash.Test.ManageRelationshipTest.FilteredProduct", AshTestManageRelationshipTestFilteredProduct::try_resource),
        Definition::Resource("Ash.Test.ManageRelationshipTest.FilteredOrder", AshTestManageRelationshipTestFilteredOrder::try_resource),
    ]
}

resource! {
    pub AshTestManageRelationshipTestParentResource, name: "Ash.Test.ManageRelationshipTest.ParentResource", domain: AshTestDomain, data_layer: ::ash::data_layer::ets::Ets;
    actions {
        defaults [:read, :destroy]
        create :create {
            primary? true
            accept [:name]
            argument :related_resource, :map
            argument :other_resources, {:array, :map}
            argument :many_to_many_resources, {:array, :map}
            change manage_relationship(:related_resource, :related_resource, type: :create)
            change manage_relationship(:other_resources, type: :direct_control)
            change manage_relationship(:many_to_many_resources, type: :direct_control)
        }
        create :debug_error_return_from_manage_relationship {
            accept [:name]
            argument :other_resources, {:array, :map}
            change manage_relationship(:other_resources, type: :direct_control)
        }
        create :create_ordered {
            accept [:name]
            argument :other_resources, {:array, :map}
            change manage_relationship(:other_resources, type: :direct_control, order_is_key: :order)
        }
        update :update {
            require_atomic? false
            primary? true
            accept [:name]
            argument :related_resource, :map
            argument :other_resources, {:array, :map}
            change manage_relationship(:related_resource, :related_resource, type: :direct_control)
            change manage_relationship(:other_resources, type: :direct_control)
        }
        update :update_many_soft {
            require_atomic? false
            argument :many_to_many_resources, {:array, :map}
            change manage_relationship(:many_to_many_resources, type: :direct_control, on_missing: {:destroy, :destroy_soft, :destroy_soft})
        }
        update :update_many_hard {
            require_atomic? false
            argument :many_to_many_resources, {:array, :map}
            change manage_relationship(:many_to_many_resources, type: :direct_control, on_missing: {:destroy, :destroy_hard, :destroy_hard})
        }
        update :update_many_on_match_destroy {
            require_atomic? false
            argument :many_to_many_resources, {:array, :map}
            change manage_relationship(:many_to_many_resources, on_no_match: :error, on_match: :destroy)
        }
        update :update_many_on_match_destroy_join_only {
            require_atomic? false
            argument :many_to_many_resources, {:array, :map}
            change manage_relationship(:many_to_many_resources, on_no_match: :error, on_match: {:destroy, :destroy_hard})
        }
        update :update_many_on_match_destroy_both {
            require_atomic? false
            argument :many_to_many_resources, {:array, :map}
            change manage_relationship(:many_to_many_resources, on_no_match: :error, on_match: {:destroy, :destroy_hard, :destroy_hard})
        }
        update :remove_other_resource {
            require_atomic? false
            argument :other_resource_id, :uuid
            change manage_relationship(:other_resource_id, :other_resources, type: :remove)
        }
        update :remove_other_resource_ignore {
            require_atomic? false
            argument :other_resource_id, :uuid
            change manage_relationship(:other_resource_id, :other_resources, on_no_match: :ignore, on_match: :unrelate)
        }
        update :append_other_resource {
            require_atomic? false
            argument :other_resource_id, :uuid
            change manage_relationship(:other_resource_id, :other_resources, type: :append)
        }
        update :unrelate_with_action {
            require_atomic? false
            argument :other_resource_id, :uuid
            change manage_relationship(:other_resource_id, :other_resources, on_no_match: :error, on_match: {:unrelate, :update})
        }
        update :destroy_with_action {
            require_atomic? false
            argument :other_resource_id, :uuid
            change manage_relationship(:other_resource_id, :other_resources, on_no_match: :error, on_match: {:destroy, :destroy})
        }
        update :create_with_lookup_ignore {
            require_atomic? false
            argument :other_resource_id, :uuid
            change manage_relationship(:other_resource_id, :other_resources, on_lookup: :ignore, on_no_match: :error, on_match: :ignore)
        }
        update :update_other_resource {
            require_atomic? false
            argument :other_resource_id, :uuid
            change manage_relationship(:other_resource_id, :other_resources, on_no_match: :error, on_match: :update)
        }
        update :update_other_resource_with_action {
            require_atomic? false
            argument :other_resource_id, :uuid
            change manage_relationship(:other_resource_id, :other_resources, on_no_match: :error, on_match: {:update, :update})
        }
        update :add_filtered_many_to_many {
            require_atomic? false
            argument :many_to_many_resources, {:array, :map}
            change manage_relationship(:many_to_many_resources, type: :append_and_remove, on_lookup: {:relate, :create, expr((name == "Allowed")), []}, on_no_match: :error)
        }
        destroy :destroy_with_related {
            require_atomic? false
            argument :other_resources, {:array, :map}
            change manage_relationship(:other_resources, type: :direct_control)
        }
        destroy :destroy_with_hard_related {
            require_atomic? false
            argument :other_resources, {:array, :map}
            change manage_relationship(:other_resources, type: :direct_control, on_missing: {:destroy, :hard_destroy})
        }
        destroy :destroy_and_create_related {
            require_atomic? false
            argument :related_resource, :map
            change manage_relationship(:related_resource, :related_resource, type: :create)
        }
        destroy :soft_destroy_with_related {
            soft? true
            require_atomic? false
            argument :other_resources, {:array, :map}
            change set_attribute(:archived_at, ::ash::Value::now)
            change manage_relationship(:other_resources, type: :direct_control)
        }
        destroy :soft_destroy_and_create_related {
            soft? true
            require_atomic? false
            argument :related_resource, :map
            change set_attribute(:archived_at, ::ash::Value::now)
            change manage_relationship(:related_resource, :related_resource, type: :create)
        }
    }
    changes {
        change |changeset, _| changeset
    }
    attributes {
        uuid_primary_key :id
        attribute :name, :string
        attribute :archived_at, :utc_datetime_usec, public?: true
    }
    relationships {
        has_one :related_resource, AshTestManageRelationshipTestRelatedResource, destination_attribute: :parent_resource_id
        has_many :other_resources, AshTestManageRelationshipTestOtherResource
        has_many :join_resources, AshTestManageRelationshipTestJoinResource
        many_to_many :many_to_many_resources, AshTestManageRelationshipTestManyToManyResource {
            join_relationship :join_resources
        }
    }
}

resource_fragment! {
    pub AshTestManageRelationshipTestRelatedResourceFragment, of: AshTestManageRelationshipTestRelatedResource;
    actions {
        read :another_read
    }
}

resource! {
    pub AshTestManageRelationshipTestRelatedResource, name: "Ash.Test.ManageRelationshipTest.RelatedResource", domain: AshTestDomain, data_layer: ::ash::data_layer::ets::Ets, fragments: [AshTestManageRelationshipTestRelatedResourceFragment];
    actions {
        defaults [:read, :destroy, create: :*, update: :*]
        create :create_with_parent {
            accept [:required_attribute]
            argument :parent_resource, :map, allow_nil?: false
            change manage_relationship(:parent_resource, type: :direct_control)
            change after_action(|_, record, _| Ok(record))
        }
        create :create_with_existing_parent {
            accept [:required_attribute]
            argument :parent_resource, :map, allow_nil?: false
            change manage_relationship(:parent_resource, on_lookup: :relate_and_update)
        }
        update :update_with_existing_parent {
            argument :parent_resource, :map, allow_nil?: false
            require_atomic? false
            change manage_relationship(:parent_resource, on_match: :update)
        }
        update :update_create_parent_in_hook {
            require_atomic? false
            change |changeset, _| changeset
        }
    }
    attributes {
        uuid_primary_key :id
        attribute :required_attribute, :string, allow_nil?: false, public?: true
    }
    relationships {
        belongs_to :parent_resource, AshTestManageRelationshipTestParentResource
    }
}

resource! {
    pub AshTestManageRelationshipTestOtherResource, name: "Ash.Test.ManageRelationshipTest.OtherResource", domain: AshTestDomain, data_layer: ::ash::data_layer::ets::Ets, fragments: [AshTestManageRelationshipTestRelatedResourceFragment];
    actions {
        defaults [:read, create: :*, update: :*]
        destroy :archive {
            primary? true
            soft? true
            change set_attribute(:archived_at, ::ash::Value::now)
        }
        destroy :hard_destroy
    }
    attributes {
        uuid_primary_key :id
        attribute :required_attribute, :string, allow_nil?: false, public?: true
        attribute :archived_at, :utc_datetime_usec
        attribute :order, :integer, public?: true
    }
    relationships {
        belongs_to :parent_resource, AshTestManageRelationshipTestParentResource
    }
}

resource! {
    pub AshTestManageRelationshipTestJoinResource, name: "Ash.Test.ManageRelationshipTest.JoinResource", domain: AshTestDomain, data_layer: ::ash::data_layer::ets::Ets;
    actions {
        defaults [:read, create: :*, update: :*]
        destroy :destroy_soft {
            soft? true
            change set_attribute(:archived_at, ::ash::Value::now)
        }
        destroy :destroy_hard {
            primary? true
        }
    }
    attributes {
        uuid_primary_key :id
        attribute :archived_at, :utc_datetime_usec
    }
    relationships {
        belongs_to :parent_resource, AshTestManageRelationshipTestParentResource
        belongs_to :many_to_many_resource, AshTestManageRelationshipTestManyToManyResource
    }
}

resource! {
    pub AshTestManageRelationshipTestManyToManyResource, name: "Ash.Test.ManageRelationshipTest.ManyToManyResource", domain: AshTestDomain, data_layer: ::ash::data_layer::ets::Ets;
    actions {
        defaults [:read, create: :*, update: :*]
        destroy :destroy_soft {
            soft? true
            change set_attribute(:archived_at, ::ash::Value::now)
        }
        destroy :destroy_hard {
            primary? true
        }
    }
    attributes {
        uuid_primary_key :id
        attribute :name, :string, allow_nil?: false, public?: true
        attribute :archived_at, :utc_datetime_usec
    }
    relationships {
        has_many :join_resources, AshTestManageRelationshipTestJoinResource
        many_to_many :parent_resources, AshTestManageRelationshipTestParentResource {
            join_relationship :join_resources
        }
    }
}

resource! {
    pub AshTestManageRelationshipTestActorFilteredTarget, name: "Ash.Test.ManageRelationshipTest.ActorFilteredTarget", domain: AshTestDomain, data_layer: ::ash::data_layer::ets::Ets;
    actions {
        defaults [:read, create: :*]
    }
    attributes {
        uuid_primary_key :id
        attribute :name, :string, allow_nil?: false, public?: true
    }
    relationships {
        has_many :actor_join_resources, AshTestManageRelationshipTestActorFilteredJoinResource
    }
}

resource! {
    pub AshTestManageRelationshipTestActorFilteredJoinResource, name: "Ash.Test.ManageRelationshipTest.ActorFilteredJoinResource", domain: AshTestDomain, data_layer: ::ash::data_layer::ets::Ets;
    actions {
        defaults [:read, :destroy, create: :*]
    }
    attributes {
        uuid_primary_key :id
    }
    relationships {
        belongs_to :actor_filtered_parent, AshTestManageRelationshipTestActorFilteredParent
        belongs_to :actor_filtered_target, AshTestManageRelationshipTestActorFilteredTarget
    }
}

resource! {
    pub AshTestManageRelationshipTestActorFilteredParent, name: "Ash.Test.ManageRelationshipTest.ActorFilteredParent", domain: AshTestDomain, data_layer: ::ash::data_layer::ets::Ets;
    actions {
        defaults [:read, create: :*]
        update :assign_targets {
            require_atomic? false
            argument :target_ids, {:array, :uuid}
            change manage_relationship(:target_ids, :actor_filtered_targets, type: :append_and_remove, on_no_match: :error, on_match: :ignore, on_lookup: :relate)
        }
    }
    attributes {
        uuid_primary_key :id
        attribute :name, :string, allow_nil?: false, public?: true
    }
    relationships {
        has_many :actor_join_resources, AshTestManageRelationshipTestActorFilteredJoinResource
        many_to_many :actor_filtered_targets, AshTestManageRelationshipTestActorFilteredTarget {
            join_relationship :actor_join_resources
            filter expr(is_nil(^actor(:tenant_id)))
        }
    }
}

resource! {
    pub AshTestManageRelationshipTestLookupAuthor, name: "Ash.Test.ManageRelationshipTest.LookupAuthor", domain: AshTestDomain, data_layer: ::ash::data_layer::ets::Ets;
    actions {
        defaults [:read, create: :*]
    }
    attributes {
        uuid_primary_key :id
        attribute :name, :string, public?: true
    }
}

resource! {
    pub AshTestManageRelationshipTestLookupPost, name: "Ash.Test.ManageRelationshipTest.LookupPost", domain: AshTestDomain, data_layer: ::ash::data_layer::ets::Ets;
    actions {
        defaults [:read]
        create :create {
            accept [:title]
            argument :author, :map, public?: true
            change manage_relationship(:author, type: :append_and_remove, on_lookup: :relate, on_no_match: :error)
        }
        create :create_with_lookup_filter {
            accept [:title]
            argument :author, :map, public?: true
            change manage_relationship(:author, type: :append_and_remove, on_lookup: {:relate, :create, expr((name == "Allowed"))}, on_no_match: :error)
        }
        create :create_with_query {
            accept [:title]
        }
    }
    attributes {
        uuid_primary_key :id
        attribute :title, :string, public?: true
    }
    relationships {
        belongs_to :author, AshTestManageRelationshipTestLookupAuthor, public?: true
    }
}

resource! {
    pub AshTestManageRelationshipTestFilteredProduct, name: "Ash.Test.ManageRelationshipTest.FilteredProduct", domain: AshTestDomain, data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        uuid_primary_key :id
        attribute :name, :string, public?: true
        attribute :published, :boolean, public?: true
        attribute :filtered_order_id, :uuid
    }
    actions {
        defaults [:read, create: :*, update: :*]
    }
}

resource! {
    pub AshTestManageRelationshipTestFilteredOrder, name: "Ash.Test.ManageRelationshipTest.FilteredOrder", domain: AshTestDomain, data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        uuid_primary_key :id
        attribute :name, :string, public?: true
    }
    relationships {
        has_many :products, AshTestManageRelationshipTestFilteredProduct
    }
    actions {
        defaults [:read, create: :*]
        update :add_products {
            require_atomic? false
            argument :products, {:array, :map}
            change manage_relationship(:products, :products, type: :append_and_remove, on_lookup: {:relate, :update, expr((published == true))}, on_no_match: :error)
        }
    }
}


}
mod t10 {
// Generated from the definitions in Elixir by tools/differential/definitions.
use ash::prelude::*;
use super::support::{self, Definition};
use super::support_definitions::*;

pub fn definitions() -> Vec<Definition> {
    vec![
        Definition::Domain("Ash.Test.Resource.DomainTest.Domain", AshTestResourceDomainTestDomain::try_domain),
        Definition::Resource("Ash.Test.Resource.DomainTest.Foo", AshTestResourceDomainTestFoo::try_resource),
        Definition::Resource("Ash.Test.Resource.DomainTest.FragmentResource", AshTestResourceDomainTestFragmentResource::try_resource),
        Definition::Domain("Ash.Test.Resource.DomainTest.FragmentDomain", AshTestResourceDomainTestFragmentDomain::try_domain),
    ]
}

domain! {
    pub AshTestResourceDomainTestDomain, name: "Ash.Test.Resource.DomainTest.Domain";
    resources {
        allow_unregistered? true
    }
}

resource! {
    pub AshTestResourceDomainTestFoo, name: "Ash.Test.Resource.DomainTest.Foo", domain: AshTestResourceDomainTestDomain;
    actions {
        default_accept :*
        defaults [:read, create: :*]
    }
    attributes {
        uuid_primary_key :id
    }
}

resource! {
    pub AshTestResourceDomainTestFragmentResource, name: "Ash.Test.Resource.DomainTest.FragmentResource", domain: AshTestResourceDomainTestFragmentDomain, data_layer: ::ash::data_layer::ets::Ets;
    actions {
        action :first_action, :string {
            run |_, _| Ok(::ash::Value::Nil)
        }
        action :second_action, :string {
            run |_, _| Ok(::ash::Value::Nil)
        }
    }
    attributes {
        uuid_primary_key :id
    }
}

domain_fragment! {
    pub AshTestResourceDomainTestFragmentDomainFragment, of: AshTestResourceDomainTestFragmentDomain;
    resources {
        resource AshTestResourceDomainTestFragmentResource {
            define :second_action, type: :action
        }
    }
}

domain! {
    pub AshTestResourceDomainTestFragmentDomain, name: "Ash.Test.Resource.DomainTest.FragmentDomain", fragments: [AshTestResourceDomainTestFragmentDomainFragment];
    resources {
        resource AshTestResourceDomainTestFragmentResource {
            define :first_action, type: :action
        }
    }
}


}
mod t11 {
// Generated from the definitions in Elixir by tools/differential/definitions.
use ash::prelude::*;
use super::support::{self, Definition};
use super::support_definitions::*;

pub fn definitions() -> Vec<Definition> {
    vec![
        Definition::Resource("Ash.Test.CodeInterfaceTest.NonStreamable", AshTestCodeInterfaceTestNonStreamable::try_resource),
        Definition::Resource("Ash.Test.CodeInterfaceTest.User", AshTestCodeInterfaceTestUser::try_resource),
        Definition::Domain("Ash.Test.CodeInterfaceTest.Domain", AshTestCodeInterfaceTestDomain::try_domain),
        Definition::Resource("Ash.Test.CodeInterfaceTest.ScopedResource", AshTestCodeInterfaceTestScopedResource::try_resource),
        Definition::Resource("Ash.Test.CodeInterfaceTest.LogEvent", AshTestCodeInterfaceTestLogEvent::try_resource),
        Definition::Resource("Ash.Test.CodeInterfaceTest.ContextUser", AshTestCodeInterfaceTestContextUser::try_resource),
    ]
}

resource! {
    pub AshTestCodeInterfaceTestNonStreamable, name: "Ash.Test.CodeInterfaceTest.NonStreamable", domain: AshTestDomain, data_layer: ::ash::data_layer::ets::Ets, notifiers: [(support::NamedNotifier("Ash.Test.CodeInterfaceTest.Notifier"))];
    ets {
        private? true
    }
    attributes {
        uuid_primary_key :id
        attribute :name, :string, public?: true
    }
    actions {
        defaults [create: [:name]]
        update :update {
            primary? true
            require_atomic? false
            accept [:name]
            change |changeset, _| changeset
        }
        read :read {
            primary? true
        }
    }
    code_interface {
        define :update
    }
}

resource! {
    pub AshTestCodeInterfaceTestUser, name: "Ash.Test.CodeInterfaceTest.User", domain: AshTestDomain, data_layer: ::ash::data_layer::ets::Ets, notifiers: [(support::NamedNotifier("Ash.Test.CodeInterfaceTest.Notifier"))];
    ets {
        private? true
    }
    code_interface {
        define :get_user, action: :read, get_by: :id
        define :get_user_safely, action: :read, get_by: :id, not_found_error?: false
        define :get_user_by_first_name, action: :read, get_by: :first_name
        define :update_user_by_id, action: :update, get_by: :id, get?: true
        define :destroy_user_by_id, action: :destroy, get_by: :id
        define :read_users, action: :read
        define :get_by_id, action: :by_id, get?: true, args: [:id]
        define :update_by_id, action: :update_by_id_without_filter, get?: true, args: [:id]
        define :destroy_by_id, action: :destroy_by_id_without_filter, get?: true, args: [:id]
        define :create, args: [optional: :first_name]
        define :insert, action: :create
        define :hello, args: [:name]
        define :user_exists?, args: [:first_name]
        define :update_by_id_map {
            action :update_by_id_without_filter
            get? true
            args [:map]
            custom_input :map, :map {
                transform to: :id, using: |value| Ok(value)
            }
        }
        define :hello_excluded {
            action :hello
            exclude_inputs [:name]
        }
        define :hello_to_user {
            action :hello
            args [:user]
            custom_input :user, :map {
                allow_nil? false
                transform to: :name, using: |value| Ok(value)
            }
        }
        define :hello_actor_with_default, default_options: [actor: %{name: "William Shatner"}], action: :hello_actor
        define :hello_actor_with_function_default, default_options: || ::ash::Opts::default(), action: :hello_actor
        define :get_user_with_invalid_load, default_options: [load: [invalid: :load]], action: :read, get_by: :id
        define :hello_actor
        define :create_with_map, args: [:map]
        define :update_with_map, args: [:map]
        define :bulk_create, action: :create
        define :update, action: :update
        define :destroy, action: :destroy
        define :create_with_private, action: :create_with_private
        define :update_with_private, action: :update_with_private
        define :atomic_update_with_private, action: :atomic_update_with_private
        define :assign_with_private, action: :assign_with_private
        define :destroy_with_private, action: :destroy_with_private
        define :soft_destroy_with_private, action: :soft_destroy_with_private
        define_calculation :full_name, args: [:first_name, :last_name]
        define_calculation :full_name_excluded, exclude_inputs: [:first_name], calculation: :full_name
        define_calculation :full_name_opt, calculation: :full_name, args: [:first_name, :last_name, optional: :separator]
        define_calculation :full_name_record, calculation: :full_name, args: [:_record]
        define_calculation :full_name_functional_record, calculation: :full_name_functional, args: [:_record]
    }
    actions {
        default_accept :*
        read :read {
            primary? true
            pagination keyset?: true, required?: false
        }
        create :create
        create :create_with_map {
            argument :map, :map, allow_nil?: false
        }
        update :update
        update :update_with_map {
            argument :map, :map, allow_nil?: false
        }
        destroy :destroy
        read :by_id {
            argument :id, :uuid, allow_nil?: false
            filter expr((id == ^arg(:id)))
        }
        update :update_by_id_without_filter {
            argument :id, :string, allow_nil?: false
        }
        destroy :destroy_by_id_without_filter {
            argument :id, :string, allow_nil?: false
        }
        action :hello, :string {
            argument :name, :string, allow_nil?: false
            run |_, _| Ok(::ash::Value::Nil)
        }
        action :user_exists?, :boolean {
            argument :first_name, :string, allow_nil?: false
            run |_, _| Ok(::ash::Value::Nil)
        }
        action :hello_actor, :string {
            run |_, _| Ok(::ash::Value::Nil)
        }
        create :create_with_private {
            argument :private_tag, :string, allow_nil?: false, public?: false
            accept [:first_name, :last_name]
            change |changeset, _| changeset
        }
        update :update_with_private {
            require_atomic? false
            argument :private_flag, :string, allow_nil?: false, public?: false
            accept [:first_name, :last_name]
            change |changeset, _| changeset
        }
        update :atomic_update_with_private {
            require_atomic? false
            argument :private_flag, :string, allow_nil?: false, public?: false
            accept [:first_name, :last_name]
            change atomic_update(:last_name, expr((^arg(:private_flag) <> "_flagged")))
        }
        update :assign_with_private {
            argument :trigger_side_effect?, :boolean, allow_nil?: false, public?: false, default: true
            accept [:first_name]
            change set_attribute(:last_name, "side_effect") {
                where argument_equals(:trigger_side_effect?, true)
            }
        }
        destroy :destroy_with_private {
            argument :private_reason, :string, allow_nil?: false, public?: false
            accept []
        }
        destroy :soft_destroy_with_private {
            require_atomic? false
            soft? true
            argument :private_reason, :string, allow_nil?: false, public?: false
            accept []
            change |changeset, _| changeset
        }
    }
    calculations {
        calculate :full_name, :string, expr((first_name <> (^arg(:separator) <> last_name))) {
            public? true
            argument :separator, :string, default: " ", allow_nil?: false, constraints: [allow_empty?: true, trim?: false]
        }
        calculate :full_name_functional, :string, |records, _| Ok(::std::vec![::ash::Value::Nil; records.len()]), load: [:first_name, :last_name]
    }
    attributes {
        uuid_primary_key :id
        attribute :first_name, :string {
            public? true
            allow_nil? false
            default "fred"
        }
        attribute :last_name, :string {
            public? true
        }
        attribute :deleted_at, :utc_datetime {
            public? true
        }
    }
}

domain! {
    pub AshTestCodeInterfaceTestDomain, name: "Ash.Test.CodeInterfaceTest.Domain";
    resources {
        resource AshTestCodeInterfaceTestUser {
            define :get_user, type: :read, action: :read, get_by: :id
            define :hello_to_user, type: :action {
                action :hello
                args [:user]
                custom_input :user, :map {
                    allow_nil? false
                    transform to: :name, using: |value| Ok(value)
                }
            }
            define_calculation :full_name, args: [:first_name, :last_name]
        }
    }
}

resource! {
    pub AshTestCodeInterfaceTestScopedResource, name: "Ash.Test.CodeInterfaceTest.ScopedResource", domain: AshTestDomain, data_layer: ::ash::data_layer::ets::Ets, authorizers: [::ash::policy::PolicyAuthorizer], primary_read_warning?: false;
    ets {
        private? true
    }
    attributes {
        uuid_primary_key :id
        attribute :name, :string, public?: true
    }
    code_interface {
        define :create
        define :read
        define :update
        define :destroy
        define :hello
        define :update_by_id, action: :atomic_update, get_by: :id
    }
    policies {
        policy always() {
            access_type :strict
            authorize_if actor_attribute_equals(:allowed?, true)
        }
    }
    actions {
        create :create {
            primary? true
            change |changeset, _| changeset
        }
        read :read {
            primary? true
            prepare |query, _| query
        }
        update :update {
            require_atomic? false
            change |changeset, _| changeset
        }
        update :atomic_update {
            change set_attribute(:name, actor(:name))
        }
        destroy :destroy {
            require_atomic? false
            change |changeset, _| changeset
        }
        action :hello, :string {
            prepare |query, _| query
            run |_, _| Ok(::ash::Value::Nil)
        }
    }
}

resource! {
    pub AshTestCodeInterfaceTestLogEvent, name: "Ash.Test.CodeInterfaceTest.LogEvent", data_layer: ::ash::data_layer::ets::Ets, domain: AshTestDomain;
    ets {
        private? true
    }
    code_interface {
        define :create, args: [:event]
    }
    attributes {
        uuid_primary_key :id
        attribute :user_id, :uuid, public?: true
        attribute :org_id, :uuid, public?: true
        attribute :product_id, :integer, public?: true
        attribute :event, :string, public?: true
    }
    actions {
        defaults [:read]
        create :create {
            accept [:event]
            change set_attribute(:user_id, actor(:id))
            change set_attribute(:org_id, context(:org_id))
            change set_attribute(:product_id, context(:product_id))
        }
    }
}

resource! {
    pub AshTestCodeInterfaceTestContextUser, name: "Ash.Test.CodeInterfaceTest.ContextUser", data_layer: ::ash::data_layer::ets::Ets, domain: AshTestDomain;
    ets {
        private? true
    }
    code_interface {
        define :enable_product, args: [:product_id]
    }
    actions {
        create :create {
            primary? true
            accept [:last_used_product_id]
        }
        update :enable_product {
            require_atomic? false
            argument :product_id, :integer
            change set_attribute(:last_used_product_id, arg(:product_id))
            change after_action(|_, record, _| Ok(record))
        }
    }
    attributes {
        uuid_primary_key :id
        attribute :last_used_product_id, :integer, public?: true
    }
}


}
mod t12 {
// Generated from the definitions in Elixir by tools/differential/definitions.
use ash::prelude::*;
use super::support::{self, Definition};
use super::support_definitions::*;

pub fn definitions() -> Vec<Definition> {
    vec![
        Definition::Resource("Ash.Test.CodeInterfaceNamespaceTest.ResourceNamespacedUser", AshTestCodeInterfaceNamespaceTestResourceNamespacedUser::try_resource),
    ]
}

resource! {
    pub AshTestCodeInterfaceNamespaceTestResourceNamespacedUser, name: "Ash.Test.CodeInterfaceNamespaceTest.ResourceNamespacedUser", domain: AshTestDomain, data_layer: ::ash::data_layer::ets::Ets;
    ets {
        private? true
    }
    attributes {
        uuid_primary_key :id
        attribute :name, :string, public?: true
    }
    actions {
        default_accept [:name]
        defaults [:read, :create, :update, :destroy]
    }
    code_interface {
        namespace Iface
        define :create_user, action: :create
        define :read_users, action: :read
        define :read_alt, action: :read, namespace: Alt
    }
}


}
mod t13 {
// Generated from the definitions in Elixir by tools/differential/definitions.
use ash::prelude::*;
use super::support::{self, Definition};
use super::support_definitions::*;

pub fn definitions() -> Vec<Definition> {
    vec![
        Definition::Resource("Ash.Test.CalculationTest.FriendLink", AshTestCalculationTestFriendLink::try_resource),
        Definition::Resource("Ash.Test.CalculationTest.Role", AshTestCalculationTestRole::try_resource),
        Definition::Resource("Ash.Test.CalculationTest.Bio", AshTestCalculationTestBio::try_resource),
        Definition::Resource("Ash.Test.CalculationTest.Pause", AshTestCalculationTestPause::try_resource),
        Definition::Resource("Ash.Test.CalculationTest.Rule", AshTestCalculationTestRule::try_resource),
        Definition::Resource("Ash.Test.CalculationTest.Toy", AshTestCalculationTestToy::try_resource),
        Definition::Resource("Ash.Test.CalculationTest.Child", AshTestCalculationTestChild::try_resource),
        Definition::Resource("Ash.Test.CalculationTest.Parent", AshTestCalculationTestParent::try_resource),
        Definition::Resource("Ash.Test.CalculationTest.Grandparent", AshTestCalculationTestGrandparent::try_resource),
        Definition::Resource("Ash.Test.CalculationTest.User", AshTestCalculationTestUser::try_resource),
        Definition::Resource("Ash.Test.CalculationTest.Actor", AshTestCalculationTestActor::try_resource),
        Definition::Resource("Ash.Test.CalculationTest.Product", AshTestCalculationTestProduct::try_resource),
        Definition::Resource("Ash.Test.CalculationTest.Warranty", AshTestCalculationTestWarranty::try_resource),
        Definition::Resource("Ash.Test.CalculationTest.ContextTestPost", AshTestCalculationTestContextTestPost::try_resource),
    ]
}

resource! {
    pub AshTestCalculationTestFriendLink, name: "Ash.Test.CalculationTest.FriendLink", domain: AshTestDomain, data_layer: ::ash::data_layer::ets::Ets;
    ets {
        private? true
    }
    actions {
        default_accept :*
        defaults [:read, :destroy, create: :*, update: :*]
    }
    relationships {
        belongs_to :source, AshTestCalculationTestUser {
            public? true
            allow_nil? false
            primary_key? true
        }
        belongs_to :target, AshTestCalculationTestUser {
            public? true
            allow_nil? false
            primary_key? true
        }
    }
}

resource! {
    pub AshTestCalculationTestRole, name: "Ash.Test.CalculationTest.Role", domain: AshTestDomain, data_layer: ::ash::data_layer::ets::Ets;
    actions {
        default_accept :*
        defaults [:read, :destroy, create: :*, update: :*]
        read :by_user_name {
            argument :user_name, :string, allow_nil?: false
            filter expr((user_name == ^arg(:user_name)))
        }
    }
    ets {
        private? true
    }
    aggregates {
        first :user_is_active, :user, :is_active {
            public? true
            default false
        }
        list :names, :user, :first_name {
            public? true
        }
    }
    attributes {
        uuid_primary_key :id
        attribute :name, :string, public?: true
        attribute :is_active, :boolean {
            public? true
            allow_nil? false
            default false
        }
    }
    calculations {
        calculate :active, :boolean {
            public? true
            calculation expr((is_active && user_is_active))
        }
        calculate :active_elixir, :boolean {
            calculation |records, _| Ok(::std::vec![::ash::Value::Nil; records.len()])
        }
        calculate :has_user, :boolean, (support::stub("calculate", "Ash.Test.CalculationTest.RoleHasUser", support::keyword(Value::list([] as [Value; 0])), &["calculate"]))
        calculate :user_is_active_with_calc, :boolean, expr((user.is_active || false))
        calculate :user_name, :string, expr(if(is_nil(^actor(:id)), do: "no actor", else: at(names, 0)))
        calculate :active_string, :string, expr("Is active: #{is_active}")
    }
    relationships {
        belongs_to :user, AshTestCalculationTestUser {
            public? true
        }
    }
}

resource! {
    pub AshTestCalculationTestBio, name: "Ash.Test.CalculationTest.Bio", data_layer: :embedded;
    attributes {
        attribute :greeting, :string {
            public? true
        }
    }
    calculations {
        calculate :say_hello, :string, expr((greeting <> (" " <> ^arg(:to)))) {
            public? true
            argument :to, :string, allow_nil?: false
        }
    }
}

resource! {
    pub AshTestCalculationTestPause, name: "Ash.Test.CalculationTest.Pause", domain: AshTestDomain, data_layer: ::ash::data_layer::ets::Ets;
    ets {
        private? true
    }
    actions {
        defaults [:read, create: :*]
    }
    attributes {
        uuid_primary_key :id
        attribute :month, :integer, public?: true
    }
    relationships {
        belongs_to :parent, AshTestCalculationTestParent, public?: true, attribute_writable?: true
    }
}

resource! {
    pub AshTestCalculationTestRule, name: "Ash.Test.CalculationTest.Rule", domain: AshTestDomain, data_layer: ::ash::data_layer::ets::Ets;
    ets {
        private? true
    }
    actions {
        defaults [:read, create: :*]
    }
    attributes {
        uuid_primary_key :id
    }
    relationships {
        belongs_to :parent, AshTestCalculationTestParent, public?: true, attribute_writable?: true
    }
}

resource! {
    pub AshTestCalculationTestToy, name: "Ash.Test.CalculationTest.Toy", domain: AshTestDomain, data_layer: ::ash::data_layer::ets::Ets;
    ets {
        private? true
    }
    actions {
        default_accept :*
        defaults [:read, :destroy, create: :*, update: :*]
    }
    relationships {
        belongs_to :child, AshTestCalculationTestChild, public?: true
    }
    attributes {
        uuid_primary_key :id
    }
}

resource! {
    pub AshTestCalculationTestChild, name: "Ash.Test.CalculationTest.Child", domain: AshTestDomain, data_layer: ::ash::data_layer::ets::Ets;
    ets {
        private? true
    }
    relationships {
        belongs_to :parent, AshTestCalculationTestParent, public?: true
        belongs_to :rule, AshTestCalculationTestRule, public?: true
        has_many :toys, AshTestCalculationTestToy, public?: true
    }
    actions {
        default_accept :*
        defaults [:read, :destroy, create: :*, update: :*]
    }
    attributes {
        uuid_primary_key :id
    }
    calculations {
        calculate :calc_foo, :string, (support::stub("calculate", "Ash.Test.CalculationTest.Child.CalcFoo", support::keyword(Value::list([] as [Value; 0])), &["calculate"]))
        calculate :calc_bar, :string, (support::stub("calculate", "Ash.Test.CalculationTest.Child.CalcBar", support::keyword(Value::list([] as [Value; 0])), &["calculate"]))
        calculate :calc_baz, :string, (support::stub("calculate", "Ash.Test.CalculationTest.Child.CalcBaz", support::keyword(Value::list([] as [Value; 0])), &["calculate"]))
        calculate :one, :integer, (support::stub("calculate", "Ash.Test.CalculationTest.Constant", support::keyword(Value::list([Value::tuple([Value::atom("value"), Value::from(1)])] as [Value; 1])), &["calculate"]))
        calculate :two, :integer, (support::stub("calculate", "Ash.Test.CalculationTest.Constant", support::keyword(Value::list([Value::tuple([Value::atom("value"), Value::from(2)])] as [Value; 1])), &["calculate"]))
        calculate :window, :map, (support::stub("calculate", "Ash.Test.CalculationTest.Window", support::keyword(Value::list([] as [Value; 0])), &["calculate"])) {
            argument :with_pauses?, :boolean, allow_nil?: false
        }
        calculate :timetable, :map, (support::stub("calculate", "Ash.Test.CalculationTest.WithWindow", support::keyword(Value::list([Value::tuple([Value::atom("with_pauses?"), Value::Bool(false)])] as [Value; 1])), &["calculate"]))
        calculate :todos, :map, (support::stub("calculate", "Ash.Test.CalculationTest.WithWindow", support::keyword(Value::list([Value::tuple([Value::atom("with_pauses?"), Value::Bool(true)])] as [Value; 1])), &["calculate"]))
        calculate :forwarded_todos, :map, (support::stub("calculate", "Ash.Test.CalculationTest.Forward", support::keyword(Value::list([Value::tuple([Value::atom("calc"), Value::atom("todos")])] as [Value; 1])), &["calculate"]))
        calculate :pause_ids, {:array, :uuid}, (support::stub("calculate", "Ash.Test.CalculationTest.PauseIds", support::keyword(Value::list([] as [Value; 0])), &["calculate"]))
        calculate :pause_months_since_jan, {:array, :integer}, (support::stub("calculate", "Ash.Test.CalculationTest.PauseMonthsSince", support::keyword(Value::list([Value::tuple([Value::atom("month"), Value::from(1)])] as [Value; 1])), &["calculate"]))
        calculate :pause_months_since_jun, {:array, :integer}, (support::stub("calculate", "Ash.Test.CalculationTest.PauseMonthsSince", support::keyword(Value::list([Value::tuple([Value::atom("month"), Value::from(6)])] as [Value; 1])), &["calculate"]))
    }
}

resource! {
    pub AshTestCalculationTestParent, name: "Ash.Test.CalculationTest.Parent", domain: AshTestDomain, data_layer: ::ash::data_layer::ets::Ets;
    ets {
        private? true
    }
    actions {
        default_accept :*
        defaults [:read, :destroy, create: :*, update: :*]
    }
    attributes {
        uuid_primary_key :id
        attribute :timezone, :string, public?: true
    }
    relationships {
        has_many :children, AshTestCalculationTestChild, public?: true
        has_many :pauses, AshTestCalculationTestPause, public?: true
        belongs_to :grandparent, AshTestCalculationTestGrandparent, public?: true
    }
    calculations {
        calculate :one, {:array, :integer}, (support::stub("calculate", "Ash.Test.CalculationTest.LoadChildren", support::keyword(Value::list([Value::tuple([Value::atom("calc"), Value::atom("one")])] as [Value; 1])), &["calculate"]))
        calculate :two, {:array, :integer}, (support::stub("calculate", "Ash.Test.CalculationTest.LoadChildren", support::keyword(Value::list([Value::tuple([Value::atom("calc"), Value::atom("two")])] as [Value; 1])), &["calculate"]))
        calculate :timetable, {:array, :map}, (support::stub("calculate", "Ash.Test.CalculationTest.LoadChildren", support::keyword(Value::list([Value::tuple([Value::atom("calc"), Value::atom("timetable")])] as [Value; 1])), &["calculate"]))
        calculate :todos, {:array, :map}, (support::stub("calculate", "Ash.Test.CalculationTest.LoadChildren", support::keyword(Value::list([Value::tuple([Value::atom("calc"), Value::atom("todos")])] as [Value; 1])), &["calculate"]))
        calculate :children_pause_ids, {:array, {:array, :uuid}}, (support::stub("calculate", "Ash.Test.CalculationTest.LoadChildren", support::keyword(Value::list([Value::tuple([Value::atom("calc"), Value::atom("pause_ids")])] as [Value; 1])), &["calculate"]))
        calculate :children_pause_months_since_jan, {:array, {:array, :integer}}, (support::stub("calculate", "Ash.Test.CalculationTest.LoadChildren", support::keyword(Value::list([Value::tuple([Value::atom("calc"), Value::atom("pause_months_since_jan")])] as [Value; 1])), &["calculate"]))
        calculate :children_pause_months_since_jun, {:array, {:array, :integer}}, (support::stub("calculate", "Ash.Test.CalculationTest.LoadChildren", support::keyword(Value::list([Value::tuple([Value::atom("calc"), Value::atom("pause_months_since_jun")])] as [Value; 1])), &["calculate"]))
    }
}

resource! {
    pub AshTestCalculationTestGrandparent, name: "Ash.Test.CalculationTest.Grandparent", domain: AshTestDomain, data_layer: ::ash::data_layer::ets::Ets;
    ets {
        private? true
    }
    actions {
        default_accept :*
        defaults [:read, :destroy, create: :*, update: :*]
    }
    attributes {
        uuid_primary_key :id
    }
    relationships {
        has_many :parents, AshTestCalculationTestParent, public?: true, destination_attribute: :grandparent_id
        has_many :grandchild_toys, AshTestCalculationTestToy {
            no_attributes? true
            public? true
            filter expr((child.parent.grandparent_id == parent(id)))
        }
    }
}

resource! {
    pub AshTestCalculationTestUser, name: "Ash.Test.CalculationTest.User", domain: AshTestDomain, data_layer: ::ash::data_layer::ets::Ets;
    ets {
        private? true
    }
    actions {
        default_accept :*
        defaults [:read, :destroy, create: :*, update: :*]
        read :paginated {
            pagination {
                keyset? true
                default_limit 10
            }
        }
        read :start_conversations {
            argument :with, :string
            prepare build(load: [said_hello_to: {%{first_name: arg(:with)}, [:full_name]}])
        }
    }
    attributes {
        uuid_primary_key :id
        attribute :first_name, :string, public?: true
        attribute :last_name, :string, public?: true
        attribute :prefix, :string, public?: true
        attribute :special, :boolean, public?: true
        attribute :is_active, :boolean, public?: true
        attribute :bio, AshTestCalculationTestBio, public?: true
        attribute :year_of_birth, :integer, public?: true
    }
    changes {
        change |changeset, _| changeset
    }
    calculations {
        calculate :say_hello_to_fred, :string {
            public? true
            calculation |records, _| Ok(::std::vec![::ash::Value::Nil; records.len()])
            load [bio: [say_hello: %{to: "Fred"}]]
        }
        calculate :bio_greeting, :string, expr(bio[:greeting])
        calculate :say_hello_to_fred_expr, :string, expr(record.bio.say_hello(to: "Fred"))
        calculate :say_hello_to_george_expr, :string, expr(record.bio.say_hello(to: "George"))
        calculate :say_hello_to_george, :string {
            public? true
            calculation |records, _| Ok(::std::vec![::ash::Value::Nil; records.len()])
            load [bio: [say_hello: %{to: "George"}]]
        }
        calculate :example_metadata, :string, (support::stub("calculate", "Ash.Test.CalculationTest.Metadata", support::keyword(Value::list([] as [Value; 0])), &["calculate"])) {
            public? true
        }
        calculate :metadata_plus_metadata, :string, concat([:example_metadata, :example_metadata]) {
            public? true
        }
        calculate :active, :boolean, expr(is_active) {
            public? true
        }
        calculate :full_name, :string, (support::stub("calculate", "Ash.Test.CalculationTest.Concat", support::keyword(Value::list([Value::tuple([Value::atom("keys"), Value::list([Value::atom("first_name"), Value::atom("last_name")] as [Value; 2])])] as [Value; 1])), &["calculate", "expression"])) {
            public? true
            load [:first_name, :last_name]
            argument :separator, :string, default: " ", allow_expr?: true, constraints: [allow_empty?: true, trim?: false]
        }
        calculate :full_name_with_select, :string, (support::stub("calculate", "Ash.Test.CalculationTest.FullNameWithSelect", support::keyword(Value::list([] as [Value; 0])), &["calculate"])) {
            public? true
            argument :separator, :string, default: " ", constraints: [allow_empty?: true, trim?: false]
        }
        calculate :full_name_with_select_plus_something, :string, expr((full_name_with_select <> "_something")) {
            public? true
        }
        calculate :best_friends_best_friends_first_name, :string, (support::stub("calculate", "Ash.Test.CalculationTest.BestFriendsBestFriendsFirstName", support::keyword(Value::list([] as [Value; 0])), &["calculate"])) {
            public? true
        }
        calculate :best_friends_first_name_plus_stuff, :string, (support::stub("calculate", "Ash.Test.CalculationTest.BestFriendsFirstNamePlusStuff", support::keyword(Value::list([] as [Value; 0])), &["calculate"])) {
            public? true
        }
        calculate :best_friends_first_name_that_fails, :string, (support::stub("calculate", "Ash.Test.CalculationTest.BestFriendsFirstNameThatFails", support::keyword(Value::list([] as [Value; 0])), &["calculate"])) {
            public? true
        }
        calculate :full_name_plus_first_name, :string, (support::stub("calculate", "Ash.Test.CalculationTest.FullNamePlusFirstName", support::keyword(Value::list([] as [Value; 0])), &["calculate"])) {
            public? true
        }
        calculate :full_name_plus_full_name, :string, (support::stub("calculate", "Ash.Test.CalculationTest.ConcatWithLoad", support::keyword(Value::list([Value::tuple([Value::atom("keys"), Value::list([Value::atom("full_name"), Value::atom("full_name")] as [Value; 2])])] as [Value; 1])), &["calculate"])) {
            public? true
        }
        calculate :full_name_plus_full_name_plus_full_name, :string, (support::stub("calculate", "Ash.Test.CalculationTest.ConcatWithLoad", support::keyword(Value::list([Value::tuple([Value::atom("keys"), Value::list([Value::atom("full_name"), Value::atom("full_name_plus_full_name")] as [Value; 2])])] as [Value; 1])), &["calculate"])) {
            public? true
        }
        calculate :slug, :string, expr((full_name <> "123")) {
            public? true
        }
        calculate :friends_names, :string, (support::stub("calculate", "Ash.Test.CalculationTest.FriendsNames", support::keyword(Value::list([] as [Value; 0])), &["calculate"])) {
            public? true
        }
        calculate :expr_full_name, :string, expr((first_name <> (" " <> last_name))) {
            public? true
        }
        calculate :string_join_full_name, :string, expr(string_join([first_name, last_name], " ")) {
            public? true
        }
        calculate :string_join_full_name_ci, :ci_string, expr(string_join([first_name, last_name], ^(support::ci(" ")))) {
            public? true
        }
        calculate :best_friends_name, :string, (support::stub("calculate", "Ash.Test.CalculationTest.BestFriendsName", support::keyword(Value::list([] as [Value; 0])), &["calculate"])) {
            public? true
        }
        calculate :best_friends_name_different, :string, (support::stub("calculate", "Ash.Test.CalculationTest.BestFriendsNameDifferent", support::keyword(Value::list([] as [Value; 0])), &["calculate"])) {
            public? true
        }
        calculate :best_friends_active, :boolean, (support::stub("calculate", "Ash.Test.CalculationTest.BestFriendsActive", support::keyword(Value::list([] as [Value; 0])), &["calculate"])) {
            public? true
        }
        calculate :names_of_best_friends_of_me, :string, (support::stub("calculate", "Ash.Test.CalculationTest.NamesOfBestFriendsOfMe", support::keyword(Value::list([] as [Value; 0])), &["calculate"])) {
            public? true
            argument :only_special, :boolean, default: false
        }
        calculate :name_with_users_name, :string, (support::stub("calculate", "Ash.Test.CalculationTest.NameWithUsersName", support::keyword(Value::list([] as [Value; 0])), &["calculate"])) {
            public? true
        }
        calculate :full_name_with_salutation, :string, expr((^arg(:salutation) <> (" " <> conditional_full_name))) {
            argument :salutation, :string, allow_nil?: false
            public? true
        }
        calculate :email_salutation, :string, expr(if(is_nil(^arg(:salutation)), do: "Hello,", else: (full_name_with_salutation(salutation: ^arg(:salutation)) <> ","))) {
            argument :salutation, :string
        }
        calculate :conditional_full_name, :string, expr(if(((not is_nil(first_name)) and (not is_nil(last_name))), (first_name <> (" " <> last_name)), "(none)")) {
            public? true
        }
        calculate :conditional_full_name_block, :string, expr(if(((not is_nil(first_name)) and (not is_nil(last_name))), do: (first_name <> (" " <> last_name)), else: "(none)")) {
            public? true
        }
        calculate :conditional_full_name_cond, :string, expr(cond { ((not is_nil(first_name)) and (not is_nil(last_name))) => (first_name <> (" " <> last_name)), (not is_nil(first_name)) => first_name, true => "(none)" }) {
            public? true
        }
        calculate :role_user_name_from_agg, :string, expr(role_user_name) {
            public? true
        }
        calculate :roles_have_user, :boolean, (support::stub("calculate", "Ash.Test.CalculationTest.RolesHaveUser", support::keyword(Value::list([] as [Value; 0])), &["calculate"])) {
            public? true
        }
        calculate :dummy_calc, :string, (support::stub("calculate", "Ash.Test.CalculationTest.DummyCalc", support::keyword(Value::list([] as [Value; 0])), &["calculate"])) {
            public? true
        }
        calculate :dummy_calc2, :string, (support::stub("calculate", "Ash.Test.CalculationTest.DummyCalc2", support::keyword(Value::list([] as [Value; 0])), &["calculate"])) {
            public? true
        }
        calculate :said_hello_to, :struct, (support::stub("calculate", "Ash.Test.CalculationTest.SaidHelloTo", support::keyword(Value::list([] as [Value; 0])), &["calculate"])) {
            public? true
            argument :first_name, :string
            constraints [instance_of: AshTestCalculationTestUser]
        }
        calculate :yob_string, :string, expr(("Born in: " <> year_of_birth))
        calculate :non_field_full_name, :string, expr((first_name <> (" " <> last_name))) {
            public? true
            field? false
        }
    }
    aggregates {
        first :best_friends_first_name, :best_friend, :first_name {
            public? true
        }
        first :role_user_name, :roles, :user_name {
            public? true
        }
    }
    relationships {
        belongs_to :best_friend, AshTestCalculationTestUser {
            public? true
        }
        has_many :best_friends_of_me, AshTestCalculationTestUser {
            public? true
            destination_attribute :best_friend_id
        }
        has_many :roles, AshTestCalculationTestRole {
            public? true
        }
        many_to_many :friends, AshTestCalculationTestUser {
            public? true
            through AshTestCalculationTestFriendLink
            destination_attribute_on_join_resource :target_id
            source_attribute_on_join_resource :source_id
        }
        has_many :source_friend_links, AshTestCalculationTestFriendLink {
            public? true
            destination_attribute :source_id
        }
        has_many :friends_named_zach, AshTestCalculationTestUser {
            public? true
            through [:source_friend_links, :target]
            filter expr((first_name == "zach"))
        }
        has_many :friends_named_brian, AshTestCalculationTestUser {
            public? true
            through [:source_friend_links, :target]
            filter expr((first_name == "brian"))
        }
    }
    code_interface {
        define :start_conversations, args: [:with]
    }
}

resource! {
    pub AshTestCalculationTestActor, name: "Ash.Test.CalculationTest.Actor", domain: AshTestDomain, data_layer: ::ash::data_layer::ets::Ets;
    actions {
        default_accept :*
        defaults [:read, :destroy, create: :*, update: :*]
    }
    ets {
        private? true
    }
    attributes {
        uuid_primary_key :id
    }
    calculations {
        calculate :active, :boolean, (support::stub("calculate", "Ash.Test.CalculationTest.ActorActive", support::keyword(Value::list([] as [Value; 0])), &["calculate"])) {
            public? true
        }
    }
    relationships {
        belongs_to :user, AshTestCalculationTestUser {
            public? true
        }
        belongs_to :role, AshTestCalculationTestRole {
            public? true
        }
    }
}

resource! {
    pub AshTestCalculationTestProduct, name: "Ash.Test.CalculationTest.Product", domain: AshTestDomain, data_layer: ::ash::data_layer::ets::Ets;
    actions {
        default_accept :*
        defaults [:read, :destroy, update: :*]
        create :create {
            primary? true
            accept [:name, :user_id]
        }
    }
    preparations {
        prepare |query, _| query
    }
    ets {
        private? true
    }
    attributes {
        uuid_primary_key :id
        attribute :name, :string
    }
    relationships {
        belongs_to :user, AshTestCalculationTestUser
    }
}

resource! {
    pub AshTestCalculationTestWarranty, name: "Ash.Test.CalculationTest.Warranty", domain: AshTestDomain, data_layer: ::ash::data_layer::ets::Ets;
    actions {
        default_accept :*
        defaults [:read, :destroy, update: :*]
        create :create {
            primary? true
            accept [:expiry, :product_id]
        }
    }
    ets {
        private? true
    }
    attributes {
        uuid_primary_key :id
        attribute :expiry, :datetime
    }
    calculations {
        calculate :user_first_name, :string, (support::stub("calculate", "Ash.Test.CalculationTest.UserFirstNameForWarranty", support::keyword(Value::list([] as [Value; 0])), &["calculate"])) {
            argument :assert_strict?, :boolean, default: false
            public? true
        }
        calculate :reversed_user_first_name, :string, (support::stub("calculate", "Ash.Test.CalculationTest.ReversedUserFirstNameForWarranty", support::keyword(Value::list([] as [Value; 0])), &["calculate"])) {
            public? true
        }
    }
    relationships {
        belongs_to :product, AshTestCalculationTestProduct
    }
}

resource! {
    pub AshTestCalculationTestContextTestPost, name: "Ash.Test.CalculationTest.ContextTestPost", domain: AshTestDomain, data_layer: ::ash::data_layer::ets::Ets;
    ets {
        private? true
    }
    actions {
        default_accept :*
        defaults [:read, :destroy, create: :*, update: :*]
        read :context_read {
            prepare (support::stub("prepare", "Ash.Test.CalculationTest.ContextTestPost.Preparations.PreparationTime", support::keyword(Value::list([] as [Value; 0])), &[]))
            prepare (support::stub("prepare", "Ash.Test.CalculationTest.ContextTestPost.Preparations.BeforeTransaction", support::keyword(Value::list([] as [Value; 0])), &[]))
        }
    }
    attributes {
        uuid_v7_primary_key :id
        attribute :title, :string, public?: true
    }
    calculations {
        calculate :query_contexts, :map, (support::stub("calculate", "Ash.Test.CalculationTest.QueryContextsCalc", support::keyword(Value::list([] as [Value; 0])), &["calculate"])) {
            public? true
        }
    }
}


}
mod t14 {
// Generated from the definitions in Elixir by tools/differential/definitions.
use ash::prelude::*;
use super::support::{self, Definition};
use super::support_definitions::*;

pub fn definitions() -> Vec<Definition> {
    vec![
        Definition::Domain("Ash.Test.Calculations.CalculationArgumentExprTest.Domain", AshTestCalculationsCalculationArgumentExprTestDomain::try_domain),
        Definition::Resource("Ash.Test.Calculations.CalculationArgumentExprTest.Post", AshTestCalculationsCalculationArgumentExprTestPost::try_resource),
        Definition::Domain("Ash.Test.Calculations.CalculationArgumentErrorsTest.Domain", AshTestCalculationsCalculationArgumentErrorsTestDomain::try_domain),
        Definition::Resource("Ash.Test.Calculations.CalculationArgumentErrorsTest.Post", AshTestCalculationsCalculationArgumentErrorsTestPost::try_resource),
    ]
}

domain! {
    pub AshTestCalculationsCalculationArgumentExprTestDomain, name: "Ash.Test.Calculations.CalculationArgumentExprTest.Domain";
    resources {
        allow_unregistered? true
    }
}

support::custom_type!(AshTestCalculationsCalculationArgumentExprTestLabel, "Ash.Test.Calculations.CalculationArgumentExprTest.Label", Map);

resource! {
    pub AshTestCalculationsCalculationArgumentExprTestPost, name: "Ash.Test.Calculations.CalculationArgumentExprTest.Post", domain: AshTestCalculationsCalculationArgumentExprTestDomain, data_layer: ::ash::data_layer::ets::Ets;
    ets {
        private? true
    }
    actions {
        default_accept :*
        defaults [:read, :destroy, create: :*]
    }
    attributes {
        uuid_primary_key :id, writable?: true, public?: true
        attribute :title, :string, public?: true
        attribute :published_at, :utc_datetime_usec, public?: true
        attribute :cutoff, :utc_datetime_usec, public?: true
        attribute :tags, {:array, :string}, public?: true
    }
    calculations {
        calculate :cutoff_calc, :utc_datetime_usec, expr(cutoff), public?: true
        calculate :tags_are?, :boolean, expr((tags == ^arg(:tags))) {
            public? true
            argument :tags, {:array, :string}, allow_nil?: true, allow_expr?: true
        }
        calculate :in_ids_after?, :boolean, expr(((id in ^arg(:ids)) and (published_at > ^arg(:after)))) {
            public? true
            argument :ids, {:array, :uuid}, allow_nil?: false
            argument :after, :utc_datetime_usec, allow_nil?: false, allow_expr?: true
        }
        calculate :in_expr_ids_after?, :boolean, expr(((id in ^arg(:ids)) and (published_at > ^arg(:after)))) {
            public? true
            argument :ids, {:array, :uuid}, allow_nil?: false, allow_expr?: true
            argument :after, :utc_datetime_usec, allow_nil?: false, allow_expr?: true
        }
        calculate :titled_after?, :boolean, expr(((title == ^arg(:title)) and (published_at > ^arg(:after)))) {
            public? true
            argument :title, :string, allow_nil?: false
            argument :after, :utc_datetime_usec, allow_nil?: false, allow_expr?: true
        }
        calculate :optional_title_after?, :boolean, expr((is_nil(^arg(:title)) and (published_at > ^arg(:after)))) {
            argument :title, :string
            argument :after, :utc_datetime_usec, allow_nil?: false, allow_expr?: true
        }
        calculate :default_title_after?, :boolean, expr(((title == ^arg(:title)) and (published_at > ^arg(:after)))) {
            argument :title, :string, allow_nil?: false, default: || ::ash::Value::Nil
            argument :after, :utc_datetime_usec, allow_nil?: false, allow_expr?: true
        }
        calculate :label_after?, :boolean, expr(((get_path(^arg(:label), [:value]) == title) and (published_at > ^arg(:after)))) {
            argument :label, AshTestCalculationsCalculationArgumentExprTestLabel, allow_nil?: false
            argument :after, :utc_datetime_usec, allow_nil?: false, allow_expr?: true
        }
        calculate :matches_in_ids_after?, :boolean, expr(in_ids_after?(ids: ^(Value::list([Value::str("7f6f4c9c-49a8-4c5e-9d43-3a8e7d6bb9f0"), Value::str("0b0d0a5e-22a8-4f3e-9a9c-7d1f0f6c4e11")] as [Value; 2])), after: cutoff_calc)), public?: true
        calculate :matches_in_expr_ids_after?, :boolean, expr(in_expr_ids_after?(ids: ^(Value::list([Value::str("7f6f4c9c-49a8-4c5e-9d43-3a8e7d6bb9f0"), Value::str("0b0d0a5e-22a8-4f3e-9a9c-7d1f0f6c4e11")] as [Value; 2])), after: cutoff_calc)), public?: true
        calculate :matches_titled_after?, :boolean, expr(titled_after?(title: "match", after: cutoff_calc)), public?: true
    }
}

domain! {
    pub AshTestCalculationsCalculationArgumentErrorsTestDomain, name: "Ash.Test.Calculations.CalculationArgumentErrorsTest.Domain";
    resources {
        allow_unregistered? true
    }
}

support::custom_type!(AshTestCalculationsCalculationArgumentErrorsTestLabel, "Ash.Test.Calculations.CalculationArgumentErrorsTest.Label", String);

resource! {
    pub AshTestCalculationsCalculationArgumentErrorsTestPost, name: "Ash.Test.Calculations.CalculationArgumentErrorsTest.Post", domain: AshTestCalculationsCalculationArgumentErrorsTestDomain, data_layer: ::ash::data_layer::ets::Ets;
    ets {
        private? true
    }
    actions {
        defaults [:read, create: :*]
    }
    attributes {
        uuid_primary_key :id
        attribute :title, :string, public?: true
    }
    calculations {
        calculate :scalar_matches?, :boolean, expr((title == ^arg(:values))) {
            public? true
            argument :values, AshTestCalculationsCalculationArgumentErrorsTestLabel, allow_nil?: false
        }
        calculate :array_matches?, :boolean, expr((title in ^arg(:values))) {
            public? true
            argument :values, {:array, AshTestCalculationsCalculationArgumentErrorsTestLabel}, allow_nil?: false
        }
        calculate :nested_matches?, :boolean, expr(((^arg(:values) == [["match"]]) and (title == "match"))) {
            public? true
            argument :values, {:array, {:array, AshTestCalculationsCalculationArgumentErrorsTestLabel}}, allow_nil?: false
        }
    }
}


}
mod t15 {
// Generated from the definitions in Elixir by tools/differential/definitions.
use ash::prelude::*;
use super::support::{self, Definition};
use super::support_definitions::*;

pub fn definitions() -> Vec<Definition> {
    vec![
        Definition::Resource("Ash.Query.Operator.OperatorOverloadsTest.Item", AshQueryOperatorOperatorOverloadsTestItem::try_resource),
    ]
}

new_type! {
    pub AshQueryOperatorOperatorOverloadsTestTypeWithOverloads, name: "Ash.Query.Operator.OperatorOverloadsTest.TypeWithOverloads", subtype_of: :datetime
}

new_type! {
    pub AshQueryOperatorOperatorOverloadsTestMoneyLike, name: "Ash.Query.Operator.OperatorOverloadsTest.MoneyLike", subtype_of: :map
}

new_type! {
    pub AshQueryOperatorOperatorOverloadsTestInverted, name: "Ash.Query.Operator.OperatorOverloadsTest.Inverted", subtype_of: :integer
}

new_type! {
    pub AshQueryOperatorOperatorOverloadsTestResolvesToBoolean, name: "Ash.Query.Operator.OperatorOverloadsTest.ResolvesToBoolean", subtype_of: :integer
}

resource! {
    pub AshQueryOperatorOperatorOverloadsTestItem, name: "Ash.Query.Operator.OperatorOverloadsTest.Item";
    attributes {
        uuid_primary_key :id
        attribute :price, AshQueryOperatorOperatorOverloadsTestMoneyLike, public?: true
        attribute :quantity, :decimal, public?: true
    }
}

new_type! {
    pub AshQueryOperatorOperatorOverloadsTestRecompiled, name: "Ash.Query.Operator.OperatorOverloadsTest.Recompiled", subtype_of: :integer
}

new_type! {
    pub AshQueryOperatorOperatorOverloadsTestResolvesLater, name: "Ash.Query.Operator.OperatorOverloadsTest.ResolvesLater", subtype_of: :integer
}


}
mod t16 {
// Generated from the definitions in Elixir by tools/differential/definitions.
use ash::prelude::*;
use super::support::{self, Definition};
use super::support_definitions::*;

pub fn definitions() -> Vec<Definition> {
    vec![
        Definition::Resource("Ash.Actions.MultitenancyTest.User", AshActionsMultitenancyTestUser::try_resource),
        Definition::Resource("Ash.Actions.MultitenancyTest.Like", AshActionsMultitenancyTestLike::try_resource),
        Definition::Resource("Ash.Actions.MultitenancyTest.Post", AshActionsMultitenancyTestPost::try_resource),
        Definition::Resource("Ash.Actions.MultitenancyTest.Comment", AshActionsMultitenancyTestComment::try_resource),
        Definition::Resource("Ash.Actions.MultitenancyTest.Tenant", AshActionsMultitenancyTestTenant::try_resource),
        Definition::Resource("Ash.Actions.MultitenancyTest.MultitenantThing", AshActionsMultitenancyTestMultitenantThing::try_resource),
        Definition::Resource("Ash.Actions.MultitenancyTest.ManualPost", AshActionsMultitenancyTestManualPost::try_resource),
        Definition::Resource("Ash.Actions.MultitenancyTest.TenantFromAttributeThing", AshActionsMultitenancyTestTenantFromAttributeThing::try_resource),
        Definition::Resource("Ash.Actions.MultitenancyTest.UpsertTicket", AshActionsMultitenancyTestUpsertTicket::try_resource),
    ]
}

resource! {
    pub AshActionsMultitenancyTestUser, name: "Ash.Actions.MultitenancyTest.User", domain: AshTestDomain, data_layer: ::ash::data_layer::ets::Ets, authorizers: [::ash::policy::PolicyAuthorizer];
    ets {
        private? true
    }
    multitenancy {
        strategy :attribute
        attribute :org_id
    }
    policies {
        policy action(:bypass_tenant_with_policy) {
            authorize_if (support::stub("check", "Ash.Actions.MultitenancyTest.PassingIfTenantIsNotNil", support::keyword(Value::list([] as [Value; 0])), &[]).check())
        }
        policy action(:bypass_all_tenant_with_policy) {
            authorize_if (support::stub("check", "Ash.Actions.MultitenancyTest.PassingIfTenantIsNotNil", support::keyword(Value::list([] as [Value; 0])), &[]).check())
        }
        policy action(:has_policies) {
            authorize_if relates_to_actor_via(:self)
        }
        policy always() {
            authorize_if always()
        }
    }
    actions {
        default_accept :*
        defaults [:read, :destroy, create: :*, update: :*]
        read :has_policies
        read :allow_global {
            multitenancy :allow_global
        }
        read :bypass_tenant {
            multitenancy :bypass
        }
        read :bypass_tenant_with_policy {
            multitenancy :bypass
        }
        read :bypass_all_tenant_with_policy {
            multitenancy :bypass_all
        }
        read :bypass_all {
            multitenancy :bypass_all
        }
        create :create_bypass {
            multitenancy :bypass
        }
        create :create_allow_global {
            multitenancy :allow_global
        }
        destroy :destroy_bypass {
            multitenancy :bypass
        }
        destroy :destroy_allow_global {
            multitenancy :allow_global
        }
        update :update_bypass {
            multitenancy :bypass
        }
        update :update_allow_global {
            multitenancy :allow_global
        }
    }
    attributes {
        uuid_primary_key :id
        attribute :name, :string {
            public? true
        }
        attribute :org_id, :uuid {
            public? true
        }
    }
    calculations {
        calculate :name_lower, :string, expr(string_downcase(name)), public?: true
        calculate :name_lower_bypass, :string, expr(string_downcase(name)), public?: true, multitenancy: :bypass
        calculate :name_lower_allow_global, :string, expr(string_downcase(name)), public?: true, multitenancy: :allow_global
        calculate :cross_tenant_post_count, :integer, (support::stub("calculate", "Ash.Actions.MultitenancyTest.CrossTenantPostCount", support::keyword(Value::list([] as [Value; 0])), &["calculate"])), public?: true, multitenancy: :bypass
    }
    relationships {
        has_many :posts, AshActionsMultitenancyTestPost, destination_attribute: :author_id, public?: true
        has_many :comments, AshActionsMultitenancyTestComment, destination_attribute: :commenter_id, public?: true
        has_one :self, AshActionsMultitenancyTestUser, destination_attribute: :id, source_attribute: :id
    }
}

resource! {
    pub AshActionsMultitenancyTestLike, name: "Ash.Actions.MultitenancyTest.Like", domain: AshTestDomain, data_layer: ::ash::data_layer::ets::Ets;
    multitenancy {
        strategy :attribute
        attribute :org_id
    }
    actions {
        default_accept :*
        defaults [:read, :create]
    }
    attributes {
        uuid_primary_key :id
        attribute :org_id, :uuid {
            public? true
        }
    }
    relationships {
        belongs_to :post, AshActionsMultitenancyTestPost {
            public? true
        }
    }
}

resource! {
    pub AshActionsMultitenancyTestPost, name: "Ash.Actions.MultitenancyTest.Post", domain: AshTestDomain, data_layer: ::ash::data_layer::ets::Ets;
    ets {
        private? true
    }
    attributes {
        uuid_primary_key :id
        attribute :name, :string {
            public? true
        }
        attribute :org_id, :uuid {
            public? true
        }
    }
    actions {
        default_accept :*
        defaults [:read, :destroy, create: :*, update: :*]
    }
    relationships {
        has_many :comments, AshActionsMultitenancyTestComment, destination_attribute: :post_id, public?: true
        has_many :likes, AshActionsMultitenancyTestLike, destination_attribute: :post_id, public?: true
        belongs_to :author, AshActionsMultitenancyTestUser {
            public? true
        }
    }
}

resource! {
    pub AshActionsMultitenancyTestComment, name: "Ash.Actions.MultitenancyTest.Comment", domain: AshTestDomain, data_layer: ::ash::data_layer::ets::Ets;
    ets {
        private? true
    }
    multitenancy {
        strategy :context
        global? false
    }
    actions {
        default_accept :*
        defaults [:read, :destroy, create: :*, update: :*]
        read :allow_global {
            multitenancy :allow_global
        }
        read :bypass_tenant {
            multitenancy :bypass
        }
        create :create_bypass {
            multitenancy :bypass
        }
        create :create_allow_global {
            multitenancy :allow_global
        }
        destroy :destroy_bypass {
            multitenancy :bypass
        }
        destroy :destroy_allow_global {
            multitenancy :allow_global
        }
        update :update_bypass {
            multitenancy :bypass
        }
        update :update_allow_global {
            multitenancy :allow_global
        }
    }
    attributes {
        uuid_primary_key :id
        attribute :name, :string {
            public? true
        }
        attribute :org_id, :uuid {
            public? true
        }
    }
    calculations {
        calculate :name_lower_bypass, :string, expr(string_downcase(name)), public?: true, multitenancy: :bypass
    }
    relationships {
        belongs_to :commenter, AshActionsMultitenancyTestUser {
            public? true
        }
        belongs_to :post, AshActionsMultitenancyTestPost {
            public? true
        }
    }
}

resource! {
    pub AshActionsMultitenancyTestTenant, name: "Ash.Actions.MultitenancyTest.Tenant", domain: AshTestDomain, data_layer: ::ash::data_layer::ets::Ets;
    ets {
        private? true
    }
    actions {
        default_accept :*
        defaults [:read, :destroy, create: :*, update: :*]
    }
    attributes {
        integer_primary_key :id, writable?: true
    }
}

resource! {
    pub AshActionsMultitenancyTestMultitenantThing, name: "Ash.Actions.MultitenancyTest.MultitenantThing", domain: AshTestDomain, data_layer: ::ash::data_layer::ets::Ets;
    ets {
        private? true
    }
    multitenancy {
        strategy :attribute
        attribute :tenant_id
        parse_attribute |value| value.clone()
    }
    actions {
        default_accept :*
        defaults [:read, :destroy, create: :*, update: :*]
    }
    attributes {
        uuid_primary_key :id
        attribute :tenant_id, :string {
            public? true
        }
        attribute :name, :string {
            public? true
        }
    }
    relationships {
        belongs_to :other_thing, AshActionsMultitenancyTestMultitenantThing, public?: true
    }
    calculations {
        calculate :other_thing_name, :string, (support::stub("calculate", "Ash.Actions.MultitenancyTest.OtherThingName", support::keyword(Value::list([] as [Value; 0])), &["calculate"])), public?: true
        calculate :other_thing_name_reversed, :string, (support::stub("calculate", "Ash.Actions.MultitenancyTest.OtherThingNameReversed", support::keyword(Value::list([] as [Value; 0])), &["calculate"])), public?: true
    }
}

resource! {
    pub AshActionsMultitenancyTestManualPost, name: "Ash.Actions.MultitenancyTest.ManualPost", domain: AshTestDomain, data_layer: ::ash::data_layer::ets::Ets;
    ets {
        private? true
    }
    multitenancy {
        strategy :attribute
        attribute :org_id
    }
    actions {
        default_accept :*
        defaults [:read, :destroy, create: :*, update: :*]
        create :manual_create {
            manual |changeset, _| Ok(::ash::Record::new(changeset.resource))
        }
        create :manual_create_with_notifications {
            manual |changeset, _| Ok(::ash::Record::new(changeset.resource))
        }
        create :manual_bulk_create {
            manual (support::stub("manual", "Ash.Actions.MultitenancyTest.ManualBulkCreate", support::keyword(Value::list([] as [Value; 0])), &[]))
        }
        create :create_with_result_and_notifications {
            change before_action(|changeset, _| changeset)
        }
        update :manual_update {
            require_atomic? false
            manual |changeset, _| Ok(::ash::Record::new(changeset.resource))
        }
        update :manual_update_with_result {
            require_atomic? false
            change before_action(|changeset, _| changeset)
            manual |changeset, _| Ok(::ash::Record::new(changeset.resource))
        }
        update :update_with_result_and_notifications {
            require_atomic? false
            change before_action(|changeset, _| changeset)
        }
    }
    attributes {
        uuid_primary_key :id
        attribute :name, :string, public?: true
        attribute :org_id, :uuid, public?: true
    }
}

resource! {
    pub AshActionsMultitenancyTestTenantFromAttributeThing, name: "Ash.Actions.MultitenancyTest.TenantFromAttributeThing", domain: AshTestDomain, data_layer: ::ash::data_layer::ets::Ets;
    ets {
        private? true
    }
    multitenancy {
        strategy :attribute
        attribute :tenant_id
        parse_attribute |value| value.clone()
        tenant_from_attribute |value| value.clone()
    }
    actions {
        default_accept :*
        defaults [:read, :destroy, create: :*, update: :*]
    }
    attributes {
        uuid_primary_key :id
        attribute :tenant_id, :integer {
            public? true
        }
        attribute :name, :string {
            public? true
        }
    }
}

resource! {
    pub AshActionsMultitenancyTestUpsertTicket, name: "Ash.Actions.MultitenancyTest.UpsertTicket", domain: AshTestDomain, data_layer: ::ash::data_layer::ets::Ets;
    ets {
        private? true
    }
    multitenancy {
        strategy :attribute
        attribute :org_id
        global? true
    }
    identities {
        identity :unique_email, [:email], all_tenants?: true, pre_check_with: AshTestDomain
    }
    actions {
        defaults [:read]
        create :open {
            primary? true
            accept [:id, :subject, :email, :secret]
        }
        create :save {
            accept [:id, :subject]
            upsert? true
            upsert_fields [:subject]
        }
        create :save_all_fields {
            accept [:id, :subject]
            upsert? true
        }
        create :save_by_email {
            accept [:email, :subject]
            upsert? true
            upsert_identity :unique_email
            upsert_fields [:subject]
        }
        create :save_unless_locked {
            accept [:id, :subject]
            upsert? true
            upsert_fields [:subject]
            upsert_condition expr((subject != "locked"))
        }
        create :save_bypass {
            accept [:id, :subject, :org_id]
            multitenancy :bypass
            upsert? true
            upsert_fields [:subject]
        }
    }
    attributes {
        uuid_primary_key :id, writable?: true, public?: true
        attribute :org_id, :string, allow_nil?: false, public?: true
        attribute :subject, :string, public?: true
        attribute :email, :string, public?: true
        attribute :secret, :string, public?: true
    }
}


}
mod t17 {
// Generated from the definitions in Elixir by tools/differential/definitions.
use ash::prelude::*;
use super::support::{self, Definition};
use super::support_definitions::*;

pub fn definitions() -> Vec<Definition> {
    vec![
        Definition::Resource("Ash.Test.Actions.UpdateManyMultitenancyTest.Invoice", AshTestActionsUpdateManyMultitenancyTestInvoice::try_resource),
    ]
}

support::data_layer!(AshTestActionsUpdateManyMultitenancyTestRecordingDataLayer, "Ash.Test.Actions.UpdateManyMultitenancyTest.RecordingDataLayer", [(&["UpdateMany", "Update", "Filter", "ChangesetFilter", "BooleanFilter", "NestedExpressions", "Multitenancy", "CompositePrimaryKey"], Some(true)), (&["AtomicUpdate"], Some(true)), (&["FilterExpr"], Some(true)), (&[], Some(false))]);

resource! {
    pub AshTestActionsUpdateManyMultitenancyTestInvoice, name: "Ash.Test.Actions.UpdateManyMultitenancyTest.Invoice", domain: AshTestDomain, data_layer: AshTestActionsUpdateManyMultitenancyTestRecordingDataLayer;
    multitenancy {
        strategy :attribute
        attribute :tenant_id
    }
    actions {
        defaults [update: [:amount]]
    }
    attributes {
        attribute :id, :integer, primary_key?: true, allow_nil?: false, public?: true
        attribute :tenant_id, :string, allow_nil?: false, public?: true
        attribute :amount, :integer, allow_nil?: false, public?: true
    }
}


}
mod t18 {
// Generated from the definitions in Elixir by tools/differential/definitions.
use ash::prelude::*;
use super::support::{self, Definition};
use super::support_definitions::*;

pub fn definitions() -> Vec<Definition> {
    vec![
        Definition::Resource("Ash.Test.Actions.BulkCreateTest.PostWithBulkValidationOrdering", AshTestActionsBulkCreateTestPostWithBulkValidationOrdering::try_resource),
        Definition::Resource("Ash.Test.Actions.BulkCreateTest.PostWithContextPreparation", AshTestActionsBulkCreateTestPostWithContextPreparation::try_resource),
        Definition::Resource("Ash.Test.Actions.BulkCreateTest.Org", AshTestActionsBulkCreateTestOrg::try_resource),
        Definition::Resource("Ash.Test.Actions.BulkCreateTest.Author", AshTestActionsBulkCreateTestAuthor::try_resource),
        Definition::Resource("Ash.Test.Actions.BulkCreateTest.PostLink", AshTestActionsBulkCreateTestPostLink::try_resource),
        Definition::Resource("Ash.Test.Actions.BulkCreateTest.Post", AshTestActionsBulkCreateTestPost::try_resource),
        Definition::Resource("Ash.Test.Actions.BulkCreateTest.Tenant", AshTestActionsBulkCreateTestTenant::try_resource),
        Definition::Resource("Ash.Test.Actions.BulkCreateTest.MultitenantTagLink", AshTestActionsBulkCreateTestMultitenantTagLink::try_resource),
        Definition::Resource("Ash.Test.Actions.BulkCreateTest.MultitenantTag", AshTestActionsBulkCreateTestMultitenantTag::try_resource),
        Definition::Resource("Ash.Test.Actions.BulkCreateTest.Product", AshTestActionsBulkCreateTestProduct::try_resource),
        Definition::Resource("Ash.Test.Actions.BulkCreateTest.Price", AshTestActionsBulkCreateTestPrice::try_resource),
        Definition::Resource("Ash.Test.Actions.BulkCreateTest.RefOnlyPost", AshTestActionsBulkCreateTestRefOnlyPost::try_resource),
        Definition::Resource("Ash.Test.Actions.BulkCreateTest.PartialSuccessPost", AshTestActionsBulkCreateTestPartialSuccessPost::try_resource),
    ]
}

resource! {
    pub AshTestActionsBulkCreateTestPostWithBulkValidationOrdering, name: "Ash.Test.Actions.BulkCreateTest.PostWithBulkValidationOrdering", domain: AshTestDomain, data_layer: ::ash::data_layer::ets::Ets, authorizers: [::ash::policy::PolicyAuthorizer];
    ets {
        private? true
    }
    actions {
        default_accept :*
        defaults [:read]
        create :create {
            primary? true
            accept [:title]
        }
        create :with_deferred_validation {
            accept [:title]
            argument :refuse?, :boolean, default: false
            change before_transaction(|changeset, _| Ok(changeset))
            validate attribute_equals(:status, "admitted"), before_action?: true
        }
        create :with_deferred_global_validation {
            accept [:title]
            change before_action(|changeset, _| changeset)
        }
        create :with_code_argument {
            accept [:title]
            argument :code, :string
            validate (support::stub("validate", "Ash.Test.Actions.BulkCreateTest.ValidateCodeArgument", support::keyword(Value::list([] as [Value; 0])), &["validate"]))
        }
        create :with_code_argument_message {
            accept [:title]
            argument :code, :string
            validate (support::stub("validate", "Ash.Test.Actions.BulkCreateTest.ValidateCodeArgument", support::keyword(Value::list([] as [Value; 0])), &["validate"])), message: "code is overridden"
        }
    }
    changes {
        change (support::stub("change", "Ash.Test.Actions.BulkCreateTest.CopyTitleToStatusChange", support::keyword(Value::list([] as [Value; 0])), &["change"]))
    }
    validations {
        validate (support::stub("validate", "Ash.Test.Actions.BulkCreateTest.ValidateStatusPresenceAndNotBad", support::keyword(Value::list([] as [Value; 0])), &["validate"]))
        validate (support::stub("validate", "Ash.Test.Actions.BulkCreateTest.ValidateStatusNotUgly", support::keyword(Value::list([] as [Value; 0])), &["validate"])), before_action?: true
    }
    policies {
        policy always() {
            authorize_if actor_attribute_equals(:allowed?, true)
        }
    }
    attributes {
        uuid_primary_key :id
        attribute :title, :string, allow_nil?: false, public?: true
        attribute :status, :string, public?: true
    }
}

resource! {
    pub AshTestActionsBulkCreateTestPostWithContextPreparation, name: "Ash.Test.Actions.BulkCreateTest.PostWithContextPreparation", domain: AshTestDomain, data_layer: ::ash::data_layer::ets::Ets;
    ets {
        private? true
    }
    actions {
        default_accept :*
        defaults [:read, create: :*]
    }
    preparations {
        prepare (support::stub("prepare", "Ash.Test.Actions.BulkCreateTest.CaptureContext", support::keyword(Value::list([] as [Value; 0])), &[]))
    }
    attributes {
        uuid_primary_key :id
        attribute :title, :string, public?: true
    }
}

resource! {
    pub AshTestActionsBulkCreateTestOrg, name: "Ash.Test.Actions.BulkCreateTest.Org", domain: AshTestDomain, data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        uuid_primary_key :id
    }
    actions {
        default_accept :*
        defaults [create: :*]
    }
}

resource! {
    pub AshTestActionsBulkCreateTestAuthor, name: "Ash.Test.Actions.BulkCreateTest.Author", domain: AshTestDomain, data_layer: ::ash::data_layer::ets::Ets;
    ets {
        private? true
    }
    actions {
        default_accept :*
        defaults [:read, :create, :update, :destroy]
        create :create_with_posts {
            argument :post_ids, {:array, :uuid} {
                allow_nil? false
                constraints [min_length: 1]
            }
            change manage_relationship(:post_ids, :posts, type: :append)
        }
    }
    attributes {
        uuid_primary_key :id
        attribute :name, :string {
            public? true
        }
    }
    relationships {
        has_many :posts, AshTestActionsBulkCreateTestPost, destination_attribute: :author_id, public?: true
    }
}

resource! {
    pub AshTestActionsBulkCreateTestPostLink, name: "Ash.Test.Actions.BulkCreateTest.PostLink", domain: AshTestDomain, data_layer: ::ash::data_layer::ets::Ets;
    ets {
        private? true
    }
    attributes {
        attribute :type, :string {
            public? true
        }
    }
    actions {
        default_accept :*
        defaults [:read, :destroy, create: :*, update: :*]
    }
    relationships {
        belongs_to :source_post, AshTestActionsBulkCreateTestPost, primary_key?: true, allow_nil?: false, public?: true
        belongs_to :destination_post, AshTestActionsBulkCreateTestPost, primary_key?: true, allow_nil?: false, public?: true
    }
}

resource! {
    pub AshTestActionsBulkCreateTestPost, name: "Ash.Test.Actions.BulkCreateTest.Post", domain: AshTestDomain, data_layer: ::ash::data_layer::ets::Ets, notifiers: [(support::NamedNotifier("Ash.Test.Actions.BulkCreateTest.Notifier"))], authorizers: [::ash::policy::PolicyAuthorizer];
    ets {
        private? true
    }
    multitenancy {
        strategy :attribute
        attribute :org_id
        global? true
    }
    calculations {
        calculate :hidden_calc, :string, expr("something") {
            public? true
        }
    }
    actions {
        default_accept :*
        defaults [:read, :destroy, create: :*, update: :*]
        create :create_with_before_action {
            accept [:title]
            change (support::stub("change", "Ash.Test.Actions.BulkCreateTest.ChangeTitleBeforeAction", support::keyword(Value::list([] as [Value; 0])), &["change"]))
        }
        create :create_with_before_action_phase {
            accept [:title]
            change (support::stub("change", "Ash.Test.Actions.BulkCreateTest.ChangeTitleInBeforeActionPhase", support::keyword(Value::list([] as [Value; 0])), &["change"]))
        }
        create :create_with_actor_referencing_upsert_condition {
            upsert? true
            upsert_condition expr((upsert_conflict(:title) != ^actor(:title)))
        }
        create :create_with_related_posts {
            argument :related_post_ids, {:array, :uuid} {
                allow_nil? false
                constraints [min_length: 1]
            }
            change manage_relationship(:related_post_ids, :related_posts, type: :append)
        }
        create :create_with_change {
            change |changeset, _| changeset, only_when_valid?: true
        }
        create :create_with_argument {
            argument :a_title, :string {
                allow_nil? false
            }
            change set_attribute(:title, arg(:a_title))
        }
        create :create_with_before_transaction {
            change before_transaction(|changeset, _| Ok(changeset))
        }
        create :create_with_after_action {
            change after_action(|_, record, _| Ok(record))
        }
        create :create_with_after_batch {
            change (support::stub("change", "Ash.Test.Actions.BulkCreateTest.AddAfterToTitle", support::keyword(Value::list([Value::tuple([Value::atom("thing"), Value::expr(::ash::expr!(^context(:thing)))])] as [Value; 1])), &["batch_change"]))
            change (support::stub("change", "Ash.Test.Actions.BulkCreateTest.AddBeforeToTitle", support::keyword(Value::list([] as [Value; 0])), &["batch_change"]))
        }
        create :create_with_after_transaction {
            change after_transaction(|_, result, _| result)
        }
        create :create_with_policy {
            argument :authorize?, :boolean, allow_nil?: false
            change set_context(%{authorize?: arg(:authorize?)})
        }
        create :create_with_atomic_only_validation {
            validate (support::stub("validate", "Ash.Test.Actions.BulkCreateTest.AtomicOnlyValidation", support::keyword(Value::list([] as [Value; 0])), &["atomic"]))
        }
        create :create_message {
            change (support::stub("change", "Ash.Test.Actions.BulkCreateTest.ChangeMessage", support::keyword(Value::list([] as [Value; 0])), &["change", "batch_change"]))
        }
        create :create_with_conditional_after_action_error {
            accept [:title, :author_id]
            change (support::stub("change", "Ash.Test.BulkTestChanges.ConditionalAfterActionErrorWithAfterTransaction", support::keyword(Value::list([] as [Value; 0])), &["change", "atomic"]))
        }
        create :create_with_nested_bulk_update {
            change after_action(|_, record, _| Ok(record))
        }
        create :create_with_nested_bulk_create {
            change after_action(|_, record, _| Ok(record))
        }
        create :create_with_atomic_set {
            accept [:title]
            argument :title_suffix, :string, allow_nil?: false
            change atomic_set(:title2, expr((^arg(:title_suffix) <> "_computed")))
        }
        create :create_with_atomic_only_change {
            accept [:title]
            argument :suffix, :string, allow_nil?: false
            change (support::stub("change", "Ash.Test.Actions.BulkCreateTest.AtomicOnlyChange", support::keyword(Value::list([Value::tuple([Value::atom("attribute"), Value::atom("title2")]), Value::tuple([Value::atom("expr"), Value::expr(::ash::expr!((^arg(:suffix) <> "_atomic_only")))])] as [Value; 2])), &["atomic"]))
        }
        create :create_with_not_atomic_change {
            accept [:title]
            change (support::stub("change", "Ash.Test.Actions.BulkCreateTest.NotAtomicChange", support::keyword(Value::list([] as [Value; 0])), &["atomic"]))
        }
    }
    identities {
        identity :unique_title, :title {
            pre_check_with AshTestDomain
        }
    }
    field_policies {
        field_policy [:hidden_calc, :hidden_attribute] {
            forbid_if always()
        }
        field_policy :* {
            authorize_if always()
        }
    }
    policies {
        policy action(:create_with_policy) {
            authorize_if context_equals(:authorize?, true)
        }
    }
    attributes {
        uuid_primary_key :id
        attribute :title, :string, allow_nil?: false, public?: true
        attribute :title2, :string, public?: true
        attribute :title3, :string, public?: true
        attribute :hidden_attribute, :string, public?: true
        timestamps()
    }
    relationships {
        belongs_to :org, AshTestActionsBulkCreateTestOrg {
            public? true
            allow_nil? false
            attribute_public? false
        }
        belongs_to :author, AshTestActionsBulkCreateTestAuthor, public?: true
        many_to_many :related_posts, AshTestActionsBulkCreateTestPost, through: AshTestActionsBulkCreateTestPostLink, source_attribute_on_join_resource: :source_post_id, destination_attribute_on_join_resource: :destination_post_id, public?: true
    }
}

resource! {
    pub AshTestActionsBulkCreateTestTenant, name: "Ash.Test.Actions.BulkCreateTest.Tenant", domain: AshTestDomain, data_layer: ::ash::data_layer::ets::Ets;
    ets {
        private? true
    }
    actions {
        default_accept :*
        defaults [:read, :create, :update, :destroy]
    }
    attributes {
        uuid_primary_key :id, writable?: true
    }
}

resource! {
    pub AshTestActionsBulkCreateTestMultitenantTagLink, name: "Ash.Test.Actions.BulkCreateTest.MultitenantTagLink", domain: AshTestDomain, data_layer: ::ash::data_layer::ets::Ets;
    ets {
        private? true
    }
    multitenancy {
        strategy :attribute
        attribute :tenant_id
    }
    attributes {
        attribute :type, :string {
            public? true
        }
    }
    actions {
        default_accept :*
        defaults [:read, :destroy, create: :*, update: :*]
    }
    relationships {
        belongs_to :tenant, AshTestActionsBulkCreateTestTenant, allow_nil?: false, primary_key?: true
        belongs_to :source_tag, AshTestActionsBulkCreateTestMultitenantTag, primary_key?: true, allow_nil?: false, public?: true
        belongs_to :destination_tag, AshTestActionsBulkCreateTestMultitenantTag, primary_key?: true, allow_nil?: false, public?: true
    }
}

resource! {
    pub AshTestActionsBulkCreateTestMultitenantTag, name: "Ash.Test.Actions.BulkCreateTest.MultitenantTag", domain: AshTestDomain, data_layer: ::ash::data_layer::ets::Ets;
    ets {
        private? true
    }
    multitenancy {
        strategy :attribute
        attribute :tenant_id
    }
    actions {
        default_accept :*
        defaults [:read, :destroy, create: :*, update: :*]
        create :create_with_related_tags {
            argument :related_tags, {:array, :string} {
                allow_nil? false
                constraints [min_length: 1, items: [min_length: 1]]
            }
            change manage_relationship(:related_tags, on_lookup: :relate, on_no_match: :create, value_is_key: :name, use_identities: [:name])
        }
    }
    attributes {
        uuid_primary_key :id
        attribute :name, :string, allow_nil?: false, public?: true
        timestamps()
    }
    relationships {
        belongs_to :tenant, AshTestActionsBulkCreateTestTenant, allow_nil?: false
        many_to_many :related_tags, AshTestActionsBulkCreateTestMultitenantTag, through: AshTestActionsBulkCreateTestMultitenantTagLink, source_attribute_on_join_resource: :source_tag_id, destination_attribute_on_join_resource: :destination_tag_id, public?: true
    }
    identities {
        identity :name, [:name], pre_check_with: AshTestDomain
    }
}

resource! {
    pub AshTestActionsBulkCreateTestProduct, name: "Ash.Test.Actions.BulkCreateTest.Product", domain: AshTestDomain, data_layer: ::ash::data_layer::ets::Ets;
    ets {
        private? true
    }
    actions {
        default_accept [:gtin, :title]
        defaults [:read, :update, :destroy]
        create :create {
            primary? true
            argument :price, :map
            change manage_relationship(:price, type: :create)
            upsert? true
            upsert_fields {:replace_all_except, [:gtin, :id, :inserted_at]}
            upsert_identity :unique_gtin
            upsert_condition expr(false)
        }
    }
    attributes {
        uuid_v7_primary_key :id
        attribute :gtin, :string {
            allow_nil? false
            public? true
        }
        attribute :title, :string, public?: true
        timestamps()
    }
    relationships {
        has_one :price, AshTestActionsBulkCreateTestPrice, public?: true
    }
    identities {
        identity :unique_gtin, :gtin {
            pre_check_with AshTestDomain
        }
    }
}

resource! {
    pub AshTestActionsBulkCreateTestPrice, name: "Ash.Test.Actions.BulkCreateTest.Price", domain: AshTestDomain, data_layer: ::ash::data_layer::ets::Ets;
    ets {
        private? true
    }
    actions {
        default_accept [:max, :min, :rrp]
        defaults [:read, :update, :destroy]
        create :create {
            primary? true
            upsert? true
            upsert_fields {:replace_all_except, [:inserted_at]}
        }
    }
    attributes {
        attribute :max, :integer, public?: true
        attribute :min, :integer, public?: true
        attribute :rrp, :integer, public?: true
        timestamps()
    }
    relationships {
        belongs_to :product, AshTestActionsBulkCreateTestProduct {
            allow_nil? false
            primary_key? true
            public? false
        }
    }
}

support::data_layer!(AshTestActionsBulkCreateTestRefOnlyDataLayer, "Ash.Test.Actions.BulkCreateTest.RefOnlyDataLayer", [(&["Create"], Some(true)), (&["BulkCreate"], Some(true)), (&["Read"], Some(true)), (&[], Some(false))]);

resource! {
    pub AshTestActionsBulkCreateTestRefOnlyPost, name: "Ash.Test.Actions.BulkCreateTest.RefOnlyPost", data_layer: AshTestActionsBulkCreateTestRefOnlyDataLayer, domain: AshTestDomain;
    attributes {
        uuid_primary_key :id
        attribute :title, :string, allow_nil?: false, public?: true
    }
    actions {
        default_accept :*
        defaults [:create]
        create :create_only_when_valid {
            change (support::stub("change", "Ash.Test.Actions.BulkCreateTest.AddAfterToTitle", support::keyword(Value::list([] as [Value; 0])), &["batch_change"])), only_when_valid?: true
        }
        create :create_where_title_is_keep {
            change (support::stub("change", "Ash.Test.Actions.BulkCreateTest.AddAfterToTitle", support::keyword(Value::list([] as [Value; 0])), &["batch_change"])), where: [attribute_equals(:title, "keep")]
        }
    }
}

support::data_layer!(AshTestActionsBulkCreateTestPartialSuccessDataLayer, "Ash.Test.Actions.BulkCreateTest.PartialSuccessDataLayer", [(&["Create"], Some(true)), (&["BulkCreate"], Some(true)), (&["BulkCreateWithPartialSuccess"], Some(true)), (&["Read"], Some(true)), (&[], Some(false))]);

resource! {
    pub AshTestActionsBulkCreateTestPartialSuccessPost, name: "Ash.Test.Actions.BulkCreateTest.PartialSuccessPost", data_layer: AshTestActionsBulkCreateTestPartialSuccessDataLayer, domain: AshTestDomain, notifiers: [(support::NamedNotifier("Ash.Test.Actions.BulkCreateTest.Notifier"))];
    attributes {
        uuid_primary_key :id
        attribute :title, :string, allow_nil?: false, public?: true
    }
    actions {
        default_accept :*
        defaults [:create]
    }
}


}
mod t19 {
// Generated from the definitions in Elixir by tools/differential/definitions.
use ash::prelude::*;
use super::support::{self, Definition};
use super::support_definitions::*;

pub fn definitions() -> Vec<Definition> {
    vec![
        Definition::Resource("Ash.Test.Actions.BulkUpdateTest.Address", AshTestActionsBulkUpdateTestAddress::try_resource),
        Definition::Resource("Ash.Test.Actions.BulkUpdateTest.Contact", AshTestActionsBulkUpdateTestContact::try_resource),
        Definition::Resource("Ash.Test.Actions.BulkUpdateTest.Author", AshTestActionsBulkUpdateTestAuthor::try_resource),
        Definition::Resource("Ash.Test.Actions.BulkUpdateTest.PostLink", AshTestActionsBulkUpdateTestPostLink::try_resource),
        Definition::Resource("Ash.Test.Actions.BulkUpdateTest.PostWithBulkValidationOrdering", AshTestActionsBulkUpdateTestPostWithBulkValidationOrdering::try_resource),
        Definition::Resource("Ash.Test.Actions.BulkUpdateTest.Post", AshTestActionsBulkUpdateTestPost::try_resource),
        Definition::Resource("Ash.Test.Actions.BulkUpdateTest.MnesiaComment", AshTestActionsBulkUpdateTestMnesiaComment::try_resource),
        Definition::Resource("Ash.Test.Actions.BulkUpdateTest.MnesiaPost", AshTestActionsBulkUpdateTestMnesiaPost::try_resource),
        Definition::Resource("Ash.Test.Actions.BulkUpdateTest.Tenant", AshTestActionsBulkUpdateTestTenant::try_resource),
        Definition::Resource("Ash.Test.Actions.BulkUpdateTest.MultitenantTagLink", AshTestActionsBulkUpdateTestMultitenantTagLink::try_resource),
        Definition::Resource("Ash.Test.Actions.BulkUpdateTest.MultitenantTag", AshTestActionsBulkUpdateTestMultitenantTag::try_resource),
        Definition::Resource("Ash.Test.Actions.BulkUpdateTest.PrivateArgResource", AshTestActionsBulkUpdateTestPrivateArgResource::try_resource),
    ]
}

resource! {
    pub AshTestActionsBulkUpdateTestAddress, name: "Ash.Test.Actions.BulkUpdateTest.Address", domain: AshTestDomain, data_layer: :embedded;
    attributes {
        attribute :line1, :string, allow_nil?: false, public?: true
        attribute :line2, :string, allow_nil?: true, public?: true
        attribute :city, :string, allow_nil?: false, public?: true
        attribute :state, :string, allow_nil?: false, public?: true
        attribute :zip_code, :string, allow_nil?: false, public?: true
        attribute :country, :string, allow_nil?: false, public?: true
    }
}

resource! {
    pub AshTestActionsBulkUpdateTestContact, name: "Ash.Test.Actions.BulkUpdateTest.Contact", domain: AshTestDomain, data_layer: :embedded;
    attributes {
        attribute :email, :string, allow_nil?: false, public?: true
        attribute :address, AshTestActionsBulkUpdateTestAddress, allow_nil?: false, public?: true
    }
}

resource! {
    pub AshTestActionsBulkUpdateTestAuthor, name: "Ash.Test.Actions.BulkUpdateTest.Author", domain: AshTestDomain, data_layer: ::ash::data_layer::ets::Ets;
    ets {
        private? true
    }
    actions {
        default_accept :*
        defaults [:read, :create, :update, :destroy]
    }
    attributes {
        uuid_primary_key :id
        attribute :name, :string {
            public? true
        }
        attribute :contact, AshTestActionsBulkUpdateTestContact {
            public? true
        }
    }
    relationships {
        has_many :posts, AshTestActionsBulkUpdateTestPost, destination_attribute: :author_id, public?: true
    }
}

resource! {
    pub AshTestActionsBulkUpdateTestPostLink, name: "Ash.Test.Actions.BulkUpdateTest.PostLink", domain: AshTestDomain, data_layer: ::ash::data_layer::ets::Ets;
    ets {
        private? true
    }
    attributes {
        attribute :type, :string {
            public? true
        }
    }
    actions {
        default_accept :*
        defaults [:read, :destroy, create: :*, update: :*]
    }
    relationships {
        belongs_to :source_post, AshTestActionsBulkUpdateTestPost, primary_key?: true, allow_nil?: false, public?: true
        belongs_to :destination_post, AshTestActionsBulkUpdateTestPost, primary_key?: true, allow_nil?: false, public?: true
    }
}

resource! {
    pub AshTestActionsBulkUpdateTestPostWithBulkValidationOrdering, name: "Ash.Test.Actions.BulkUpdateTest.PostWithBulkValidationOrdering", domain: AshTestDomain, data_layer: ::ash::data_layer::ets::Ets;
    ets {
        private? true
    }
    actions {
        default_accept :*
        defaults [:read, create: :*]
        update :update {
            primary? true
            accept [:title]
            require_atomic? false
        }
        update :update_with_code_argument {
            accept [:title]
            argument :code, :string
            require_atomic? false
            validate (support::stub("validate", "Ash.Test.Actions.BulkUpdateTest.ValidateCodeArgument", support::keyword(Value::list([] as [Value; 0])), &["validate"]))
        }
    }
    changes {
        change (support::stub("change", "Ash.Test.Actions.BulkUpdateTest.CopyTitleToStatusChange", support::keyword(Value::list([] as [Value; 0])), &["change"])), on: [:update]
    }
    validations {
        validate (support::stub("validate", "Ash.Test.Actions.BulkUpdateTest.ValidateStatusPresenceAndNotBad", support::keyword(Value::list([] as [Value; 0])), &["validate"])), on: [:update]
        validate (support::stub("validate", "Ash.Test.Actions.BulkUpdateTest.ValidateStatusNotUgly", support::keyword(Value::list([] as [Value; 0])), &["validate"])), on: [:update], before_action?: true
    }
    attributes {
        uuid_primary_key :id
        attribute :title, :string, allow_nil?: false, public?: true
        attribute :status, :string, public?: true
    }
}

resource! {
    pub AshTestActionsBulkUpdateTestPost, name: "Ash.Test.Actions.BulkUpdateTest.Post", domain: AshTestDomain, data_layer: ::ash::data_layer::ets::Ets, notifiers: [(support::NamedNotifier("Ash.Test.Actions.BulkUpdateTest.Notifier"))], authorizers: [::ash::policy::PolicyAuthorizer];
    ets {
        private? true
    }
    validations {
        validate (support::stub("validate", "Ash.Test.Actions.BulkUpdateTest.AtomicOnlyValidation", support::keyword(Value::list([] as [Value; 0])), &["atomic"])), on: [:update]
    }
    actions {
        default_accept :*
        defaults [:read, :destroy, create: :*, update: :*]
        update :update_requiring_atomic {
            require_atomic? false
            minimum_bulk_strategy :atomic
            change after_action(|_, record, _| Ok(record))
        }
        update :update_requiring_atomic_batches {
            require_atomic? false
            minimum_bulk_strategy :atomic_batches
            change after_action(|_, record, _| Ok(record))
        }
        update :update_requiring_stream {
            require_atomic? false
            minimum_bulk_strategy :stream
            change after_action(|_, record, _| Ok(record))
        }
        read :query_with_after_action {
            pagination keyset?: true
            prepare |query, _| query
        }
        update :update_manual {
            manual (support::stub("manual", "Ash.Test.Actions.BulkUpdateTest.ManualUpdate", support::keyword(Value::list([] as [Value; 0])), &[]))
        }
        update :update_unless_locked
        update :update_with_change {
            require_atomic? false
            change |changeset, _| changeset
        }
        update :update_with_argument {
            require_atomic? false
            argument :a_title, :string {
                allow_nil? false
            }
            change set_attribute(:title2, arg(:a_title))
        }
        update :update_with_context {
            require_atomic? false
            change |changeset, _| changeset
        }
        update :update_with_before_transaction {
            require_atomic? false
            change before_transaction(|changeset, _| Ok(changeset))
        }
        update :update_with_after_action {
            require_atomic? false
            change after_action(|_, record, _| Ok(record))
        }
        update :update_with_after_batch {
            require_atomic? false
            change (support::stub("change", "Ash.Test.Actions.BulkUpdateTest.AddAfterToTitle", support::keyword(Value::list([] as [Value; 0])), &["change", "batch_change"]))
            change (support::stub("change", "Ash.Test.Actions.BulkUpdateTest.AddBeforeToTitle", support::keyword(Value::list([] as [Value; 0])), &["batch_change"]))
        }
        update :update_with_batch_sizes {
            require_atomic? false
            change (support::stub("change", "Ash.Test.Actions.BulkUpdateTest.RecordBatchSizes", support::keyword(Value::list([] as [Value; 0])), &["batch_change"]))
        }
        update :update_with_after_transaction {
            require_atomic? false
            change after_transaction(|_, result, _| result)
        }
        update :update_with_policy {
            require_atomic? false
            argument :authorize?, :boolean, allow_nil?: false
            change set_context(%{authorize?: arg(:authorize?)})
            change (support::stub("change", "Ash.Test.Actions.BulkUpdateTest.AtomicallyRequireActor", support::keyword(Value::list([] as [Value; 0])), &["change", "atomic"]))
        }
        update :update_with_policy_user_sets_context {
            require_atomic? false
            change (support::stub("change", "Ash.Test.Actions.BulkUpdateTest.AtomicallyRequireActor", support::keyword(Value::list([] as [Value; 0])), &["change", "atomic"]))
        }
        update :update_with_policy_without_requiring_actor {
            argument :authorize?, :boolean, allow_nil?: false
            change set_context(%{authorize?: arg(:authorize?)})
        }
        update :update_with_match {
            validate match(:title4, "^[a-z]+$"), message: "Title must be lowercase"
        }
        update :update_with_filter {
            change filter(expr((title == "foo")))
        }
        update :update_fails_on_title2 {
            require_atomic? false
            change |changeset, _| changeset
        }
        update :update_with_conditional_after_action_error {
            change (support::stub("change", "Ash.Test.BulkTestChanges.ConditionalAfterActionErrorWithAfterTransaction", support::keyword(Value::list([] as [Value; 0])), &["change", "atomic"]))
        }
        read :forbidden_read
        read :read_unhidden
        update :update_as_actor
        update :set_forbidden_parent {
            require_atomic? false
            argument :parent_id, :uuid, allow_nil?: false
            change manage_relationship(:parent_id, :forbidden_parent, type: :append)
        }
        update :remove_related_posts {
            require_atomic? false
            argument :related_posts, {:array, :uuid} {
                allow_nil? false
            }
            change manage_relationship(:related_posts, type: :remove)
        }
        update :update_with_ignored_relationship {
            argument :related_posts, {:array, :uuid}
            change manage_relationship(:related_posts, type: :append, ignore?: true)
        }
    }
    identities {
        identity :unique_title, :title {
            pre_check_with AshTestDomain
        }
    }
    calculations {
        calculate :hidden_calc, :string, expr("something") {
            public? true
        }
        calculate :reload_context, :term, |records, _| Ok(::std::vec![::ash::Value::Nil; records.len()])
    }
    field_policies {
        field_policy [:hidden_calc, :hidden_attribute] {
            forbid_if always()
        }
        field_policy :* {
            authorize_if always()
        }
    }
    code_interface {
        define :update_with_policy_without_requiring_actor
    }
    policies {
        policy action(:forbidden_read) {
            access_type :strict
            forbid_if always()
        }
        policy action(:update_with_policy) {
            authorize_if context_equals(:authorize?, true)
        }
        policy action(:update_unless_locked) {
            forbid_if (support::stub("check", "Ash.Test.Actions.BulkUpdateTest.TitleIsLocked", support::keyword(Value::list([] as [Value; 0])), &[]).check())
            authorize_if always()
        }
        policy action(:read_unhidden) {
            authorize_if expr((title != "hidden"))
        }
        policy action(:update_as_actor) {
            authorize_if actor_present()
        }
        policy action(:update_with_policy_without_requiring_actor) {
            authorize_if context_equals(:authorize?, true)
        }
        policy action(:update_with_policy_user_sets_context) {
            authorize_if context_equals(:authorize?, true)
        }
        policy always() {
            authorize_if always()
        }
    }
    attributes {
        uuid_primary_key :id
        attribute :title, :string, allow_nil?: false, public?: true
        attribute :title2, :string, public?: true
        attribute :title3, :string, public?: true
        attribute :title4, :string, public?: true
        attribute :hidden_attribute, :string, public?: true
        attribute :score, :integer, public?: true, constraints: [min: 0]
        attribute :before_batch_size, :integer
        attribute :after_batch_size, :integer
        attribute :change_batch_size, :integer
        timestamps()
    }
    relationships {
        belongs_to :author, AshTestActionsBulkUpdateTestAuthor, public?: true
        belongs_to :forbidden_parent, AshTestActionsBulkUpdateTestPost, read_action: :forbidden_read
        many_to_many :related_posts, AshTestActionsBulkUpdateTestPost, through: AshTestActionsBulkUpdateTestPostLink, source_attribute_on_join_resource: :source_post_id, destination_attribute_on_join_resource: :destination_post_id, public?: true
    }
}

resource! {
    pub AshTestActionsBulkUpdateTestMnesiaComment, name: "Ash.Test.Actions.BulkUpdateTest.MnesiaComment", domain: AshTestDomain, data_layer: ::ash::data_layer::mnesia::Mnesia, notifiers: [(support::NamedNotifier("Ash.Test.Actions.BulkUpdateTest.Notifier"))];
    attributes {
        uuid_primary_key :id
        attribute :body, :string, public?: true
    }
    relationships {
        belongs_to :post, AshTestActionsBulkUpdateTestMnesiaPost, public?: true
    }
    actions {
        defaults [:read, create: [:body, :post_id]]
    }
}

resource! {
    pub AshTestActionsBulkUpdateTestMnesiaPost, name: "Ash.Test.Actions.BulkUpdateTest.MnesiaPost", domain: AshTestDomain, data_layer: ::ash::data_layer::mnesia::Mnesia, notifiers: [(support::NamedNotifier("Ash.Test.Actions.BulkUpdateTest.Notifier"))];
    mnesia {
        table :mnesia_post_updates
    }
    attributes {
        uuid_primary_key :id
        attribute :title, :string, allow_nil?: false, public?: true
        attribute :title2, :string, public?: true
        timestamps()
    }
    relationships {
        has_many :comments, AshTestActionsBulkUpdateTestMnesiaComment, destination_attribute: :post_id, public?: true
    }
    code_interface {
        define :add_comments, args: [:comments]
    }
    actions {
        default_accept :*
        defaults [:read, :destroy, :create, :update]
        update :add_comments {
            require_atomic? false
            touches_resources [AshTestActionsBulkUpdateTestMnesiaComment]
            argument :comments, {:array, :map}, allow_nil?: false
            change manage_relationship(:comments, :comments, type: :create)
            change after_action(|_, record, _| Ok(record))
        }
        update :error_in_before_action_on_title2 {
            atomic_upgrade? false
            change before_action(|changeset, _| changeset)
        }
        update :update_with_after_action {
            atomic_upgrade? false
            change after_action(|_, record, _| Ok(record))
        }
        update :other_update
        update :update_with_nested_bulk_update {
            atomic_upgrade? false
            change after_action(|_, record, _| Ok(record))
        }
    }
}

resource! {
    pub AshTestActionsBulkUpdateTestTenant, name: "Ash.Test.Actions.BulkUpdateTest.Tenant", domain: AshTestDomain, data_layer: ::ash::data_layer::ets::Ets;
    ets {
        private? true
    }
    actions {
        default_accept :*
        defaults [:read, :create, :update, :destroy]
    }
    attributes {
        uuid_primary_key :id, writable?: true
    }
}

resource! {
    pub AshTestActionsBulkUpdateTestMultitenantTagLink, name: "Ash.Test.Actions.BulkUpdateTest.MultitenantTagLink", domain: AshTestDomain, data_layer: ::ash::data_layer::ets::Ets;
    ets {
        private? true
    }
    multitenancy {
        strategy :attribute
        attribute :tenant_id
    }
    attributes {
        attribute :type, :string {
            public? true
        }
    }
    actions {
        default_accept :*
        defaults [:read, :destroy, create: :*, update: :*]
    }
    relationships {
        belongs_to :tenant, AshTestActionsBulkUpdateTestTenant, allow_nil?: false, primary_key?: true
        belongs_to :source_tag, AshTestActionsBulkUpdateTestMultitenantTag, primary_key?: true, allow_nil?: false, public?: true
        belongs_to :destination_tag, AshTestActionsBulkUpdateTestMultitenantTag, primary_key?: true, allow_nil?: false, public?: true
    }
}

resource! {
    pub AshTestActionsBulkUpdateTestMultitenantTag, name: "Ash.Test.Actions.BulkUpdateTest.MultitenantTag", domain: AshTestDomain, data_layer: ::ash::data_layer::ets::Ets;
    ets {
        private? true
    }
    multitenancy {
        strategy :attribute
        attribute :tenant_id
    }
    actions {
        default_accept :*
        defaults [:read, :destroy, create: :*, update: :*]
        update :add_related_tags {
            require_atomic? false
            argument :related_tags, {:array, :string} {
                allow_nil? false
                constraints [min_length: 1, items: [min_length: 1]]
            }
            change manage_relationship(:related_tags, on_lookup: :relate, on_no_match: :create, value_is_key: :name, use_identities: [:name])
        }
    }
    attributes {
        uuid_primary_key :id
        attribute :name, :string, allow_nil?: false, public?: true
        timestamps()
    }
    relationships {
        belongs_to :tenant, AshTestActionsBulkUpdateTestTenant, allow_nil?: false
        many_to_many :related_tags, AshTestActionsBulkUpdateTestMultitenantTag, through: AshTestActionsBulkUpdateTestMultitenantTagLink, source_attribute_on_join_resource: :source_tag_id, destination_attribute_on_join_resource: :destination_tag_id, public?: true
    }
    identities {
        identity :name, [:name], pre_check_with: AshTestDomain
    }
}

resource! {
    pub AshTestActionsBulkUpdateTestPrivateArgResource, name: "Ash.Test.Actions.BulkUpdateTest.PrivateArgResource", domain: AshTestDomain, data_layer: ::ash::data_layer::ets::Ets;
    ets {
        private? true
    }
    attributes {
        uuid_primary_key :id
        attribute :audit_note, :string, public?: true
    }
    actions {
        default_accept :*
        defaults [:read, :create]
        update :relabel {
            require_atomic? false
            argument :internal_reason, :string, public?: false
            change set_attribute(:audit_note, arg(:internal_reason))
        }
    }
}


}
mod t20 {
// Generated from the definitions in Elixir by tools/differential/definitions.
use ash::prelude::*;
use super::support::{self, Definition};
use super::support_definitions::*;

pub fn definitions() -> Vec<Definition> {
    vec![
        Definition::Resource("Ash.Test.Actions.CreateTest.Authorized", AshTestActionsCreateTestAuthorized::try_resource),
        Definition::Resource("Ash.Test.Actions.CreateTest.Profile", AshTestActionsCreateTestProfile::try_resource),
        Definition::Resource("Ash.Test.Actions.CreateTest.ProfileWithBelongsTo", AshTestActionsCreateTestProfileWithBelongsTo::try_resource),
        Definition::Resource("Ash.Test.Actions.CreateTest.Author", AshTestActionsCreateTestAuthor::try_resource),
        Definition::Resource("Ash.Test.Actions.CreateTest.AuthorWithRequiredId", AshTestActionsCreateTestAuthorWithRequiredId::try_resource),
        Definition::Resource("Ash.Test.Actions.CreateTest.PostLink", AshTestActionsCreateTestPostLink::try_resource),
        Definition::Resource("Ash.Test.Actions.CreateTest.Post", AshTestActionsCreateTestPost::try_resource),
        Definition::Resource("Ash.Test.Actions.CreateTest.PostRequiringAuthorId", AshTestActionsCreateTestPostRequiringAuthorId::try_resource),
        Definition::Resource("Ash.Test.Actions.CreateTest.GeneratedPkey", AshTestActionsCreateTestGeneratedPkey::try_resource),
        Definition::Resource("Ash.Test.Actions.CreateTest.GlobalValidation", AshTestActionsCreateTestGlobalValidation::try_resource),
        Definition::Resource("Ash.Test.Actions.CreateTest.Tenant", AshTestActionsCreateTestTenant::try_resource),
        Definition::Resource("Ash.Test.Actions.CreateTest.MultitenantTagLink", AshTestActionsCreateTestMultitenantTagLink::try_resource),
        Definition::Resource("Ash.Test.Actions.CreateTest.MultitenantTag", AshTestActionsCreateTestMultitenantTag::try_resource),
    ]
}

resource! {
    pub AshTestActionsCreateTestAuthorized, name: "Ash.Test.Actions.CreateTest.Authorized", data_layer: ::ash::data_layer::ets::Ets, authorizers: [AshTestAuthorizer], domain: AshTestDomain;
    ets {
        private? true
    }
    attributes {
        uuid_primary_key :id
        attribute :name, :string, public?: true
    }
    actions {
        default_accept :*
        defaults [:read, :destroy, create: :*, update: :*]
    }
}

resource! {
    pub AshTestActionsCreateTestProfile, name: "Ash.Test.Actions.CreateTest.Profile", data_layer: ::ash::data_layer::ets::Ets, domain: AshTestDomain;
    ets {
        private? true
    }
    actions {
        default_accept :*
        defaults [:read, :destroy, create: :*, update: :*]
    }
    attributes {
        uuid_primary_key :id
        attribute :bio, :string, public?: true
        attribute :date, :date, public?: true
    }
    relationships {
        belongs_to :author, AshTestActionsCreateTestAuthor {
            public? true
        }
    }
}

resource! {
    pub AshTestActionsCreateTestProfileWithBelongsTo, name: "Ash.Test.Actions.CreateTest.ProfileWithBelongsTo", data_layer: ::ash::data_layer::ets::Ets, domain: AshTestDomain;
    ets {
        private? true
    }
    actions {
        default_accept [:bio, :date]
        defaults [:read, :destroy, :create, :update]
    }
    attributes {
        uuid_primary_key :id
        attribute :bio, :string, public?: true
        attribute :date, :date, public?: true
    }
    relationships {
        belongs_to :author, AshTestActionsCreateTestAuthor, allow_nil?: false, public?: true
    }
}

resource! {
    pub AshTestActionsCreateTestAuthor, name: "Ash.Test.Actions.CreateTest.Author", data_layer: ::ash::data_layer::ets::Ets, domain: AshTestDomain;
    ets {
        private? true
    }
    actions {
        default_accept [:bio, :name]
        defaults [:read, :destroy, :create, :update]
        create :only_allow_name {
            accept [:name]
        }
        create :duplicate_name {
            change (support::stub("change", "Ash.Test.Actions.CreateTest.DuplicateName", support::keyword(Value::list([] as [Value; 0])), &["change"]))
        }
        create :create_with_no_accepts {
            accept [:bio]
        }
        create :testing {
            change |changeset, _| changeset
        }
        create :required_error_and_other_errors {
            argument :required, :string, allow_nil?: false
            change |changeset, _| changeset
        }
        create :manual_create {
            manual |changeset, _| Ok(::ash::Record::new(changeset.resource))
        }
    }
    attributes {
        uuid_primary_key :id
        attribute :name, :string, public?: true
        attribute :bio, :string, public?: true
        attribute :private_name, :string
    }
    relationships {
        has_one :profile, AshTestActionsCreateTestProfile, destination_attribute: :author_id, public?: true
        has_many :posts, AshTestActionsCreateTestPost, destination_attribute: :author_id, public?: true
    }
}

resource! {
    pub AshTestActionsCreateTestAuthorWithRequiredId, name: "Ash.Test.Actions.CreateTest.AuthorWithRequiredId", data_layer: ::ash::data_layer::ets::Ets, domain: AshTestDomain;
    ets {
        private? true
    }
    actions {
        default_accept :*
        defaults [:read, :destroy, create: :*, update: :*]
        create :manual_create {
            accept []
            manual |changeset, _| Ok(::ash::Record::new(changeset.resource))
        }
    }
    attributes {
        uuid_primary_key :id, generated?: false, default: nil
        attribute :name, :string, allow_nil?: false, public?: true
        attribute :bio, :string, public?: true
    }
}

resource! {
    pub AshTestActionsCreateTestPostLink, name: "Ash.Test.Actions.CreateTest.PostLink", data_layer: ::ash::data_layer::ets::Ets, domain: AshTestDomain;
    ets {
        private? true
    }
    actions {
        default_accept :*
        defaults [:read, :destroy, create: :*, update: :*]
    }
    relationships {
        belongs_to :source_post, AshTestActionsCreateTestPost, primary_key?: true, allow_nil?: false, public?: true
        belongs_to :destination_post, AshTestActionsCreateTestPost, primary_key?: true, allow_nil?: false, public?: true
    }
}

resource! {
    pub AshTestActionsCreateTestPost, name: "Ash.Test.Actions.CreateTest.Post", data_layer: ::ash::data_layer::ets::Ets, domain: AshTestDomain;
    ets {
        private? true
    }
    actions {
        default_accept [:list_attribute_with_constraints, :required_boolean_with_default, :required_with_default, :binary, :date, :list_attribute, :tag3, :tag2, :tag, :contents, :title]
        defaults [:read, :destroy, :create, :update]
        create :create_with_required {
            require_attributes [:tag]
        }
        create :create_with_private_argument {
            argument :private_name, :string, allow_nil?: false, public?: false
            accept [:title]
            change set_attribute(:private_name, arg(:private_name))
        }
        create :create_with_nested_array_argument {
            argument :array_of_names, {:array, {:array, :string}}
        }
        create :create_with_set_attribute {
            accept [:title, :tag]
            change set_attribute(:tag, "not_default", new?: true)
        }
        create :with_atomic_only_validations {
            validate (support::stub("validate", "Ash.Test.Actions.CreateTest.AtomicOnlyValidation", support::keyword(Value::list([] as [Value; 0])), &["atomic"]))
        }
    }
    changes {
        change |changeset, _| changeset
    }
    attributes {
        uuid_primary_key :id
        attribute :title, :string, allow_nil?: false, public?: true
        attribute :contents, :string, public?: true
        attribute :tag, :string, default: "garbage", public?: true
        attribute :tag2, :string, default: || ::ash::Value::Nil, public?: true
        attribute :tag3, :string, default: || ::ash::Value::Nil, public?: true
        attribute :list_attribute, {:array, :integer}, public?: true
        attribute :date, :date, public?: true
        attribute :binary, :binary, public?: true
        attribute :private_name, :string
        attribute :required_with_default, :string, allow_nil?: false, default: "string", public?: true
        attribute :required_boolean_with_default, :boolean, allow_nil?: false, default: false, public?: true
        attribute :list_attribute_with_constraints, {:array, :integer}, public?: true, constraints: [min_length: 2, max_length: 10, items: [min: -10, max: 10]]
        timestamps()
    }
    identities {
        identity :unique_title, :title {
            pre_check_with AshTestDomain
        }
    }
    relationships {
        belongs_to :author, AshTestActionsCreateTestAuthor, public?: true
        many_to_many :related_posts, AshTestActionsCreateTestPost, through: AshTestActionsCreateTestPostLink, source_attribute_on_join_resource: :source_post_id, destination_attribute_on_join_resource: :destination_post_id, public?: true
    }
}

resource! {
    pub AshTestActionsCreateTestPostRequiringAuthorId, name: "Ash.Test.Actions.CreateTest.PostRequiringAuthorId", data_layer: ::ash::data_layer::ets::Ets, domain: AshTestDomain;
    ets {
        private? true
    }
    actions {
        default_accept [:author_id, :title]
        defaults [:read, :destroy, create: :*, update: :*]
    }
    attributes {
        uuid_primary_key :id
        attribute :title, :string, allow_nil?: false, public?: true
        timestamps()
    }
    relationships {
        belongs_to :author, AshTestActionsCreateTestAuthor, public?: true, allow_nil?: false
    }
}

resource! {
    pub AshTestActionsCreateTestGeneratedPkey, name: "Ash.Test.Actions.CreateTest.GeneratedPkey", data_layer: ::ash::data_layer::ets::Ets, domain: AshTestDomain;
    ets {
        private? true
    }
    actions {
        default_accept :*
        defaults [:read, :destroy, create: :*, update: :*]
    }
    attributes {
        uuid_primary_key :id
    }
}

resource! {
    pub AshTestActionsCreateTestGlobalValidation, name: "Ash.Test.Actions.CreateTest.GlobalValidation", data_layer: ::ash::data_layer::ets::Ets, domain: AshTestDomain;
    ets {
        private? true
    }
    actions {
        default_accept :*
        defaults [:read, :destroy, create: :*, update: :*]
        create :manual {
            skip_global_validations? true
            manual |changeset, _| Ok(::ash::Record::new(changeset.resource))
        }
    }
    validations {
        validate compare(:foo, greater_than: 10)
    }
    attributes {
        uuid_primary_key :id
        attribute :foo, :integer {
            public? true
            allow_nil? false
        }
    }
}

resource! {
    pub AshTestActionsCreateTestTenant, name: "Ash.Test.Actions.CreateTest.Tenant", domain: AshTestDomain, data_layer: ::ash::data_layer::ets::Ets;
    ets {
        private? true
    }
    actions {
        default_accept :*
        defaults [:read, :create, :update, :destroy]
    }
    attributes {
        uuid_primary_key :id, writable?: true
    }
}

resource! {
    pub AshTestActionsCreateTestMultitenantTagLink, name: "Ash.Test.Actions.CreateTest.MultitenantTagLink", domain: AshTestDomain, data_layer: ::ash::data_layer::ets::Ets;
    ets {
        private? true
    }
    multitenancy {
        strategy :attribute
        attribute :tenant_id
    }
    attributes {
        attribute :type, :string {
            public? true
        }
    }
    actions {
        default_accept :*
        defaults [:read, :destroy, create: :*, update: :*]
    }
    relationships {
        belongs_to :tenant, AshTestActionsCreateTestTenant, allow_nil?: false, primary_key?: true
        belongs_to :source_tag, AshTestActionsCreateTestMultitenantTag, primary_key?: true, allow_nil?: false, public?: true
        belongs_to :destination_tag, AshTestActionsCreateTestMultitenantTag, primary_key?: true, allow_nil?: false, public?: true
    }
}

resource! {
    pub AshTestActionsCreateTestMultitenantTag, name: "Ash.Test.Actions.CreateTest.MultitenantTag", domain: AshTestDomain, data_layer: ::ash::data_layer::ets::Ets;
    ets {
        private? true
    }
    multitenancy {
        strategy :attribute
        attribute :tenant_id
    }
    actions {
        default_accept :*
        defaults [:read, :destroy, create: :*, update: :*]
        create :create_with_related_tags {
            argument :related_tags, {:array, :string} {
                allow_nil? false
                constraints [min_length: 1, items: [min_length: 1]]
            }
            change manage_relationship(:related_tags, on_lookup: :relate, on_no_match: :create, value_is_key: :name, use_identities: [:name])
        }
    }
    attributes {
        uuid_primary_key :id
        attribute :name, :string, allow_nil?: false, public?: true
        timestamps()
    }
    relationships {
        belongs_to :tenant, AshTestActionsCreateTestTenant, allow_nil?: false
        many_to_many :related_tags, AshTestActionsCreateTestMultitenantTag, through: AshTestActionsCreateTestMultitenantTagLink, source_attribute_on_join_resource: :source_tag_id, destination_attribute_on_join_resource: :destination_tag_id, public?: true
    }
    identities {
        identity :name, [:name], pre_check_with: AshTestDomain
    }
}


}
mod t21 {
// Generated from the definitions in Elixir by tools/differential/definitions.
use ash::prelude::*;
use super::support::{self, Definition};
use super::support_definitions::*;

pub fn definitions() -> Vec<Definition> {
    vec![
        Definition::Resource("Ash.Test.Actions.DestroyTest.Profile", AshTestActionsDestroyTestProfile::try_resource),
        Definition::Resource("Ash.Test.Actions.DestroyTest.Author", AshTestActionsDestroyTestAuthor::try_resource),
        Definition::Resource("Ash.Test.Actions.DestroyTest.PostLink", AshTestActionsDestroyTestPostLink::try_resource),
        Definition::Resource("Ash.Test.Actions.DestroyTest.Post", AshTestActionsDestroyTestPost::try_resource),
    ]
}

resource! {
    pub AshTestActionsDestroyTestProfile, name: "Ash.Test.Actions.DestroyTest.Profile", domain: AshTestDomain, data_layer: ::ash::data_layer::ets::Ets;
    ets {
        private? true
    }
    actions {
        default_accept :*
        defaults [:read, :destroy, create: :*, update: :*]
    }
    attributes {
        uuid_primary_key :id
        attribute :bio, :string {
            public? true
        }
    }
    relationships {
        belongs_to :author, AshTestActionsDestroyTestAuthor {
            public? true
        }
    }
}

resource! {
    pub AshTestActionsDestroyTestAuthor, name: "Ash.Test.Actions.DestroyTest.Author", domain: AshTestDomain, data_layer: ::ash::data_layer::ets::Ets, authorizers: [AshTestAuthorizer];
    ets {
        private? true
    }
    actions {
        default_accept :*
        defaults [:read, :destroy, create: :*, update: :*]
        destroy :soft_with_confirm {
            accept []
            soft? true
            require_atomic? false
            argument :confirm, :string, allow_nil?: false
            change |changeset, _| changeset
        }
        destroy :manual {
            accept []
            manual |changeset, _| Ok(::ash::Record::new(changeset.resource))
        }
    }
    attributes {
        uuid_primary_key :id
        attribute :name, :string, public?: true
    }
    relationships {
        has_one :profile, AshTestActionsDestroyTestProfile, destination_attribute: :author_id, public?: true
        has_many :posts, AshTestActionsDestroyTestPost, destination_attribute: :author_id, public?: true
    }
}

resource! {
    pub AshTestActionsDestroyTestPostLink, name: "Ash.Test.Actions.DestroyTest.PostLink", domain: AshTestDomain, data_layer: ::ash::data_layer::ets::Ets;
    ets {
        private? true
    }
    attributes {
        attribute :type, :string {
            public? true
        }
    }
    actions {
        default_accept :*
        defaults [:read, :destroy, create: :*, update: :*]
    }
    relationships {
        belongs_to :source_post, AshTestActionsDestroyTestPost, primary_key?: true, allow_nil?: false, public?: true
        belongs_to :destination_post, AshTestActionsDestroyTestPost, primary_key?: true, allow_nil?: false, public?: true
    }
}

resource! {
    pub AshTestActionsDestroyTestPost, name: "Ash.Test.Actions.DestroyTest.Post", domain: AshTestDomain, data_layer: ::ash::data_layer::ets::Ets, notifiers: [(support::NamedNotifier("Ash.Test.Actions.DestroyTest.Notifier"))];
    ets {
        private? true
    }
    validations {
        validate (support::stub("validate", "Ash.Test.Actions.DestroyTest.AtomicOnlyValidation", support::keyword(Value::list([] as [Value; 0])), &["atomic"])), on: [:destroy]
    }
    actions {
        default_accept :*
        defaults [:read, :destroy, create: :*, update: :*]
        destroy :soft {
            soft? true
            require_atomic? false
            change set_attribute(:tag, "archived")
        }
    }
    attributes {
        uuid_primary_key :id
        attribute :title, :string, public?: true
        attribute :contents, :string, public?: true
        attribute :tag, :string, default: "garbage", public?: true
        attribute :tag2, :string, default: || ::ash::Value::Nil, public?: true
        attribute :tag3, :string, default: || ::ash::Value::Nil, public?: true
    }
    calculations {
        calculate :reload_context, :term, |records, _| Ok(::std::vec![::ash::Value::Nil; records.len()])
    }
    relationships {
        belongs_to :author, AshTestActionsDestroyTestAuthor {
            public? true
        }
        many_to_many :related_posts, AshTestActionsDestroyTestPost, through: AshTestActionsDestroyTestPostLink, source_attribute_on_join_resource: :source_post_id, destination_attribute_on_join_resource: :destination_post_id, public?: true
    }
}


}
mod t22 {
// Generated from the definitions in Elixir by tools/differential/definitions.
use ash::prelude::*;
use super::support::{self, Definition};
use super::support_definitions::*;

pub fn definitions() -> Vec<Definition> {
    vec![
        Definition::Resource("Ash.Test.Actions.GenericActionErrorHandlerTest.Post", AshTestActionsGenericActionErrorHandlerTestPost::try_resource),
    ]
}

resource! {
    pub AshTestActionsGenericActionErrorHandlerTestPost, name: "Ash.Test.Actions.GenericActionErrorHandlerTest.Post", domain: AshTestDomain, data_layer: ::ash::data_layer::ets::Ets;
    ets {
        private? true
    }
    actions {
        default_accept :*
        defaults [:read]
        action :with_fun_handler, :string {
            argument :name, :string, allow_nil?: false
            error_handler |_, error| error
            run |_, _| Ok(::ash::Value::Nil)
        }
        action :with_mfa_handler, :string {
            argument :name, :string, allow_nil?: false
            error_handler |_, error| error
            run |_, _| Ok(::ash::Value::Nil)
        }
        action :with_ignoring_handler, :string {
            argument :name, :string, allow_nil?: false
            error_handler |_, error| error
            run |_, _| Ok(::ash::Value::Nil)
        }
        action :run_errors_with_fun_handler, :string {
            error_handler |_, error| error
            run |_, _| Ok(::ash::Value::Nil)
        }
        action :raises_with_handler, :string {
            error_handler |_, error| error
            run |_, _| Ok(::ash::Value::Nil)
        }
    }
    attributes {
        uuid_primary_key :id
    }
}


}
mod t23 {
// Generated from the definitions in Elixir by tools/differential/definitions.
use ash::prelude::*;
use super::support::{self, Definition};
use super::support_definitions::*;

pub fn definitions() -> Vec<Definition> {
    vec![
        Definition::Resource("Ash.Test.Actions.StreamTest.Author", AshTestActionsStreamTestAuthor::try_resource),
        Definition::Resource("Ash.Test.Actions.StreamTest.Post", AshTestActionsStreamTestPost::try_resource),
        Definition::Resource("Ash.Test.Actions.StreamTest.CappedPost", AshTestActionsStreamTestCappedPost::try_resource),
        Definition::Resource("Ash.Test.Actions.StreamTest.UnpaginatedPost", AshTestActionsStreamTestUnpaginatedPost::try_resource),
    ]
}

resource! {
    pub AshTestActionsStreamTestAuthor, name: "Ash.Test.Actions.StreamTest.Author", domain: AshTestDomain, data_layer: ::ash::data_layer::ets::Ets;
    ets {
        private? true
    }
    actions {
        default_accept :*
        defaults [:read, :destroy, create: :*, update: :*]
    }
    attributes {
        uuid_primary_key :id
    }
}

resource! {
    pub AshTestActionsStreamTestPost, name: "Ash.Test.Actions.StreamTest.Post", domain: AshTestDomain, data_layer: ::ash::data_layer::ets::Ets, authorizers: [::ash::policy::PolicyAuthorizer];
    ets {
        private? true
    }
    actions {
        default_accept :*
        defaults [:destroy, update: :*]
        read :read {
            primary? true
            pagination keyset?: true, offset?: true, required?: false
        }
        read :read_with_no_pagination
        create :create {
            primary? true
            change relate_actor(:author, allow_nil?: true)
        }
    }
    attributes {
        uuid_primary_key :id
        attribute :title, :string, allow_nil?: false, public?: true
        timestamps()
    }
    relationships {
        belongs_to :author, AshTestActionsStreamTestAuthor, public?: true
    }
    policies {
        policy action_type(:read) {
            authorize_if always()
        }
        policy action_type(:create) {
            authorize_if always()
        }
        policy action_type(:update) {
            authorize_if relates_to_actor_via(:author)
        }
    }
}

resource! {
    pub AshTestActionsStreamTestCappedPost, name: "Ash.Test.Actions.StreamTest.CappedPost", domain: AshTestDomain, data_layer: ::ash::data_layer::ets::Ets;
    ets {
        private? true
    }
    actions {
        default_accept :*
        defaults [:destroy, create: :*, update: :*]
        read :read {
            primary? true
            pagination keyset?: true, offset?: true, required?: false, max_page_size: 2
        }
    }
    attributes {
        uuid_primary_key :id
        attribute :title, :string, allow_nil?: false, public?: true
    }
}

support::data_layer!(AshTestActionsStreamTestNoLimitOffsetEts, "Ash.Test.Actions.StreamTest.NoLimitOffsetEts", [(&["Limit"], Some(false)), (&["Offset"], Some(false)), (&[], None)]);

resource! {
    pub AshTestActionsStreamTestUnpaginatedPost, name: "Ash.Test.Actions.StreamTest.UnpaginatedPost", domain: AshTestDomain, data_layer: AshTestActionsStreamTestNoLimitOffsetEts;
    actions {
        defaults [:destroy, create: [:title], update: [:title]]
        read :read {
            primary? true
        }
    }
    attributes {
        uuid_primary_key :id
        attribute :title, :string, public?: true
    }
}


}
mod t24 {
// Generated from the definitions in Elixir by tools/differential/definitions.
use ash::prelude::*;
use super::support::{self, Definition};
use super::support_definitions::*;

pub fn definitions() -> Vec<Definition> {
    vec![
        Definition::Resource("Ash.Test.Actions.AtomicUpdateTest.Author", AshTestActionsAtomicUpdateTestAuthor::try_resource),
        Definition::Resource("Ash.Test.Actions.AtomicUpdateTest.Book", AshTestActionsAtomicUpdateTestBook::try_resource),
        Definition::Resource("Ash.Test.Actions.AtomicUpdateTest.Order", AshTestActionsAtomicUpdateTestOrder::try_resource),
    ]
}

resource! {
    pub AshTestActionsAtomicUpdateTestAuthor, name: "Ash.Test.Actions.AtomicUpdateTest.Author", domain: AshTestDomain, data_layer: ::ash::data_layer::ets::Ets;
    ets {
        private? true
    }
    actions {
        default_accept :*
        defaults [:read, :destroy, create: :*, update: :*]
        update :only_allow_name {
            accept [:name]
        }
        update :with_validation {
            accept [:name]
            validate attribute_equals(:name, "fred")
            validate compare(:score, greater_than_or_equal_to: 0, less_than_or_equal_to: 10)
        }
        update :with_conditional_validation {
            accept [:bio, :name, :score]
            validate present(:bio) {
                where [(support::stub("validate", "Ash.Test.Actions.AtomicUpdateTest.AtomicOnlyValidation", support::keyword(Value::list([] as [Value; 0])), &["atomic"])), attribute_equals(:name, "Bill S. Preston, Esq."), changing(:score), compare(:score, greater_than_or_equal_to: 0, less_than_or_equal_to: 10)]
                message "If your name is Bill S. Preston, Esq. and you're providing a new score between 0 and 10, you most provide a bio!"
            }
        }
        update :with_around_action {
            require_atomic? false
            change |changeset, _| changeset
        }
        update :increment_score {
            accept []
            change increment(:score, amount: 1, overflow_limit: 5), always_atomic?: true
        }
        update :sometimes_atomic {
            accept []
            require_atomic? true
            change (support::stub("change", "Ash.Test.Actions.AtomicUpdateTest.Atomic", support::keyword(Value::list([] as [Value; 0])), &["atomic"]))
        }
        update :relate_actor {
            accept []
            change relate_actor(:owner)
        }
        update :update_if_no_bio {
            accept [:name]
            change filter(expr(is_nil(bio)))
        }
        update :require_no_bio {
            accept []
            validate attribute_equals(:bio, nil)
        }
        update :require_bio {
            accept []
            validate attribute_does_not_equal(:bio, nil)
        }
        update :change_if_no_bio {
            accept []
            change set_attribute(:name, "changed") {
                where attribute_equals(:bio, nil)
            }
        }
        update :change_if_bio {
            accept []
            change set_attribute(:name, "changed") {
                where attribute_does_not_equal(:bio, nil)
            }
        }
        update :require_hello_bio {
            accept []
            validate attribute_equals(:bio, "hello")
        }
        update :forbid_hello_bio {
            accept []
            validate attribute_does_not_equal(:bio, "hello")
        }
        update :change_if_hello_bio {
            accept []
            change set_attribute(:name, "changed") {
                where attribute_equals(:bio, "hello")
            }
        }
        update :change_unless_hello_bio {
            accept []
            change set_attribute(:name, "changed") {
                where attribute_does_not_equal(:bio, "hello")
            }
        }
    }
    attributes {
        uuid_primary_key :id
        attribute :name, :string {
            public? true
        }
        attribute :bio, :string {
            public? true
        }
        attribute :score, :integer {
            public? true
        }
        update_timestamp :updated_at
    }
    relationships {
        belongs_to :owner, AshTestActionsAtomicUpdateTestAuthor
    }
    code_interface {
        define :increment_score
        define :sometimes_atomic
    }
}

resource! {
    pub AshTestActionsAtomicUpdateTestBook, name: "Ash.Test.Actions.AtomicUpdateTest.Book", domain: AshTestDomain, data_layer: ::ash::data_layer::ets::Ets;
    resource {
        atomic_validation_default_target_attribute :title
    }
    ets {
        private? true
    }
    actions {
        default_accept :*
        defaults [:read, :destroy, create: :*, update: :*]
        update :validation_with_update {
            validate compare(:year, greater_than_or_equal_to: 2000)
            change atomic_update(:year, expr((year + 1)))
        }
        update :validation_without_update {
            accept [:title, :year]
            validate compare(:year, greater_than_or_equal_to: 2000)
        }
    }
    attributes {
        uuid_primary_key :id
        attribute :title, :string {
            public? true
        }
        attribute :year, :integer {
            public? true
        }
    }
    code_interface {
        define :validation_with_update
        define :validation_without_update
    }
}

support::data_layer!(AshTestActionsAtomicUpdateTestTransactionalEts, "Ash.Test.Actions.AtomicUpdateTest.TransactionalEts", [(&["Transact"], Some(true)), (&[], None)]);

resource! {
    pub AshTestActionsAtomicUpdateTestOrder, name: "Ash.Test.Actions.AtomicUpdateTest.Order", domain: AshTestDomain, data_layer: AshTestActionsAtomicUpdateTestTransactionalEts;
    ets {
        private? true
    }
    attributes {
        uuid_primary_key :id
        attribute :state, :atom, allow_nil?: false, default: :open, public?: true
    }
    actions {
        defaults [:read, create: [:state]]
        update :pay {
            change set_attribute(:state, :paid)
            change (support::stub("change", "Ash.Test.Actions.AtomicUpdateTest.FailingAfterAction", support::keyword(Value::list([] as [Value; 0])), &["change", "atomic"]))
        }
        update :pay_without_transaction {
            transaction? false
            change set_attribute(:state, :paid)
            change (support::stub("change", "Ash.Test.Actions.AtomicUpdateTest.FailingAfterAction", support::keyword(Value::list([] as [Value; 0])), &["change", "atomic"]))
        }
    }
}


}
mod t25 {
// Generated from the definitions in Elixir by tools/differential/definitions.
use ash::prelude::*;
use super::support::{self, Definition};
use super::support_definitions::*;

pub fn definitions() -> Vec<Definition> {
    vec![
        Definition::Resource("Ash.Test.Ash.DataLayer.KeysetPaginationTest.KeysetResource", AshTestAshDataLayerKeysetPaginationTestKeysetResource::try_resource),
        Definition::Resource("Ash.Test.Ash.DataLayer.KeysetPaginationTest.ExplicitKeysetResource", AshTestAshDataLayerKeysetPaginationTestExplicitKeysetResource::try_resource),
        Definition::Resource("Ash.Test.Ash.DataLayer.KeysetPaginationTest.NoKeysetResource", AshTestAshDataLayerKeysetPaginationTestNoKeysetResource::try_resource),
    ]
}

support::data_layer!(AshTestAshDataLayerKeysetPaginationTestKeysetDataLayer, "Ash.Test.Ash.DataLayer.KeysetPaginationTest.KeysetDataLayer", [(&["Read"], Some(true)), (&["Create"], Some(true)), (&["Limit"], Some(true)), (&["Sort"], Some(true)), (&["SortType"], Some(true)), (&["Filter"], Some(true)), (&["FilterExpr"], Some(true)), (&["Keyset"], Some(true)), (&[], Some(false))]);

support::data_layer!(AshTestAshDataLayerKeysetPaginationTestNoKeysetDataLayer, "Ash.Test.Ash.DataLayer.KeysetPaginationTest.NoKeysetDataLayer", [(&["Create"], Some(true)), (&["Read"], Some(true)), (&["Limit"], Some(true)), (&["Sort"], Some(true)), (&["SortType"], Some(true)), (&["Filter"], Some(true)), (&["FilterExpr"], Some(true)), (&["Keyset"], Some(false)), (&[], Some(false))]);

support::data_layer!(AshTestAshDataLayerKeysetPaginationTestExplicitKeysetDataLayer, "Ash.Test.Ash.DataLayer.KeysetPaginationTest.ExplicitKeysetDataLayer", [(&["Read"], Some(true)), (&["Create"], Some(true)), (&["Limit"], Some(true)), (&["Sort"], Some(true)), (&["SortType"], Some(true)), (&["Filter"], Some(true)), (&["FilterExpr"], Some(true)), (&["Keyset"], Some(true)), (&[], Some(false))]);

resource! {
    pub AshTestAshDataLayerKeysetPaginationTestKeysetResource, name: "Ash.Test.Ash.DataLayer.KeysetPaginationTest.KeysetResource", domain: AshTestDomain, data_layer: AshTestAshDataLayerKeysetPaginationTestKeysetDataLayer;
    attributes {
        uuid_primary_key :id
        attribute :name, :string, public?: true
    }
    actions {
        defaults [create: :*]
        read :read {
            pagination keyset?: true, via_data_layer?: :data_layer_default
        }
    }
}

resource! {
    pub AshTestAshDataLayerKeysetPaginationTestExplicitKeysetResource, name: "Ash.Test.Ash.DataLayer.KeysetPaginationTest.ExplicitKeysetResource", domain: AshTestDomain, data_layer: AshTestAshDataLayerKeysetPaginationTestExplicitKeysetDataLayer;
    attributes {
        uuid_primary_key :id
        attribute :name, :string, public?: true
    }
    actions {
        defaults [create: :*]
        read :read {
            pagination keyset?: true, via_data_layer?: true
        }
    }
}

resource! {
    pub AshTestAshDataLayerKeysetPaginationTestNoKeysetResource, name: "Ash.Test.Ash.DataLayer.KeysetPaginationTest.NoKeysetResource", domain: AshTestDomain, data_layer: AshTestAshDataLayerKeysetPaginationTestNoKeysetDataLayer;
    attributes {
        uuid_primary_key :id
        attribute :name, :string, public?: true
    }
    actions {
        defaults [create: :*]
        read :read {
            pagination keyset?: true, via_data_layer?: false
        }
    }
}


}
mod t26 {
// Generated from the definitions in Elixir by tools/differential/definitions.
use ash::prelude::*;
use super::support::{self, Definition};
use super::support_definitions::*;

pub fn definitions() -> Vec<Definition> {
    vec![
        Definition::Resource("Ash.Test.PageTest.Person", AshTestPageTestPerson::try_resource),
        Definition::Resource("Ash.Test.PageTest.Obj", AshTestPageTestObj::try_resource),
        Definition::Resource("Ash.Test.PageTest.Scored", AshTestPageTestScored::try_resource),
        Definition::Resource("Ash.Test.PageTest.ScoredChild", AshTestPageTestScoredChild::try_resource),
        Definition::Domain("Ash.Test.PageTest.Domain", AshTestPageTestDomain::try_domain),
    ]
}

new_type! {
    pub AshTestPageTestSealedBinary, name: "Ash.Test.PageTest.SealedBinary", subtype_of: :binary
}

new_type! {
    pub AshTestPageTestSettings, name: "Ash.Test.PageTest.Settings", subtype_of: :map
}

new_type! {
    pub AshTestPageTestSlug, name: "Ash.Test.PageTest.Slug", subtype_of: :string
}

enum_type! {
    pub AshTestPageTestStatus, name: "Ash.Test.PageTest.Status" { :open, :closed }
}

resource! {
    pub AshTestPageTestPerson, name: "Ash.Test.PageTest.Person", domain: AshTestPageTestDomain, data_layer: ::ash::data_layer::ets::Ets;
    ets {
        private? true
    }
    actions {
        defaults [create: :*]
        read :read {
            primary? true
            pagination keyset?: true, required?: false
        }
    }
    attributes {
        uuid_primary_key :id
        attribute :name, :string, public?: true
        attribute :ssn_lookup, :hmac {
            constraints [key: (support::keys("Ash.Test.PageTest.HMACKeys.key", false))]
            sensitive? true
            public? true
        }
    }
}

resource! {
    pub AshTestPageTestObj, name: "Ash.Test.PageTest.Obj", domain: AshTestDomain, data_layer: ::ash::data_layer::ets::Ets;
    actions {
        defaults [:read, create: :*]
        read :list_objs {
            prepare after_action(|_, records, _| Ok(records))
            pagination {
                keyset? true
                offset? true
                default_limit 3
                max_page_size 5
            }
        }
    }
    attributes {
        uuid_v7_primary_key :id
        attribute :name, :string, allow_nil?: false, public?: true
        attribute :email, :ci_string, public?: true
        attribute :data, :term, public?: true
        attribute :kind, :atom, public?: true
        attribute :status, AshTestPageTestStatus, public?: true
        attribute :blob, :binary, public?: true
        attribute :blobs, {:array, :binary}, public?: true
        attribute :sealed_blob, AshTestPageTestSealedBinary, public?: true
        attribute :settings, AshTestPageTestSettings, public?: true
        attribute :slug, AshTestPageTestSlug, public?: true
    }
}

resource! {
    pub AshTestPageTestScored, name: "Ash.Test.PageTest.Scored", domain: AshTestDomain, data_layer: ::ash::data_layer::ets::Ets;
    actions {
        defaults [:read, create: :*]
    }
    attributes {
        uuid_v7_primary_key :id
        attribute :score, :integer, allow_nil?: false, public?: true
    }
    relationships {
        has_many :children, AshTestPageTestScoredChild, public?: true
    }
    calculations {
        calculate :strict_score, :integer, expr(score), allow_nil?: false, public?: true
        calculate :loose_score, :integer, expr(score), public?: true
    }
    aggregates {
        count :child_count, :children, public?: true
        sum :child_total, :children, :score, default: 0, public?: true
        sum :child_total_nullable, :children, :score, public?: true
    }
}

resource! {
    pub AshTestPageTestScoredChild, name: "Ash.Test.PageTest.ScoredChild", domain: AshTestDomain, data_layer: ::ash::data_layer::ets::Ets;
    actions {
        defaults [:read, create: :*]
    }
    attributes {
        uuid_v7_primary_key :id
        attribute :score, :integer, public?: true
    }
    relationships {
        belongs_to :scored, AshTestPageTestScored, public?: true
    }
}

domain! {
    pub AshTestPageTestDomain, name: "Ash.Test.PageTest.Domain";
    resources {
        resource AshTestPageTestObj {
            define :create_obj, action: :create
            define :list_objs, type: :read, action: :list_objs
        }
        resource AshTestPageTestPerson
    }
}


}
mod t27 {
// Generated from the definitions in Elixir by tools/differential/definitions.
use ash::prelude::*;
use super::support::{self, Definition};
use super::support_definitions::*;

pub fn definitions() -> Vec<Definition> {
    vec![
        Definition::Resource("Ash.Test.Resource.AggregatesTest.Comment", AshTestResourceAggregatesTestComment::try_resource),
        Definition::Resource("Ash.Test.Resource.AggregatesTest.Like", AshTestResourceAggregatesTestLike::try_resource),
        Definition::Resource("Ash.Test.Resource.AggregatesTest.AggOfAggLike", AshTestResourceAggregatesTestAggOfAggLike::try_resource),
        Definition::Resource("Ash.Test.Resource.AggregatesTest.AggOfAggComment", AshTestResourceAggregatesTestAggOfAggComment::try_resource),
        Definition::Resource("Ash.Test.Resource.AggregatesTest.Leg", AshTestResourceAggregatesTestLeg::try_resource),
        Definition::Resource("Ash.Test.Resource.AggregatesTest.Pants", AshTestResourceAggregatesTestPants::try_resource),
        Definition::Domain("Ash.Test.Resource.AggregatesTest.Clothing", AshTestResourceAggregatesTestClothing::try_domain),
        Definition::Resource("Ash.Test.Resource.AggregatesTest.MultitenantComment", AshTestResourceAggregatesTestMultitenantComment::try_resource),
        Definition::Resource("Ash.Test.Resource.AggregatesTest.MultitenantPost", AshTestResourceAggregatesTestMultitenantPost::try_resource),
        Definition::Resource("Ash.Test.Resource.AggregatesTest.ContextPost", AshTestResourceAggregatesTestContextPost::try_resource),
        Definition::Resource("Ash.Test.Resource.AggregatesTest.ContextPostNormal", AshTestResourceAggregatesTestContextPostNormal::try_resource),
        Definition::Resource("Ash.Test.Resource.AggregatesTest.ContextLike", AshTestResourceAggregatesTestContextLike::try_resource),
        Definition::Resource("Ash.Test.Resource.AggregatesTest.AttributeComment", AshTestResourceAggregatesTestAttributeComment::try_resource),
        Definition::Resource("Ash.Test.Resource.AggregatesTest.AttributePost", AshTestResourceAggregatesTestAttributePost::try_resource),
        Definition::Resource("Ash.Test.Resource.AggregatesTest.MixedContextLike", AshTestResourceAggregatesTestMixedContextLike::try_resource),
        Definition::Resource("Ash.Test.Resource.AggregatesTest.MixedAttributeComment", AshTestResourceAggregatesTestMixedAttributeComment::try_resource),
        Definition::Resource("Ash.Test.Resource.AggregatesTest.MixedAttributePost", AshTestResourceAggregatesTestMixedAttributePost::try_resource),
    ]
}

resource! {
    pub AshTestResourceAggregatesTestComment, name: "Ash.Test.Resource.AggregatesTest.Comment", domain: AshTestDomain, data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        uuid_primary_key :id
        attribute :post_id, :uuid {
            public? true
        }
    }
    relationships {
        has_many :likes, AshTestResourceAggregatesTestLike, destination_attribute: :comment_id, public?: true
    }
}

resource! {
    pub AshTestResourceAggregatesTestLike, name: "Ash.Test.Resource.AggregatesTest.Like", domain: AshTestDomain, data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        uuid_primary_key :id
        attribute :comment_id, :uuid {
            public? true
        }
    }
}

resource! {
    pub AshTestResourceAggregatesTestAggOfAggLike, name: "Ash.Test.Resource.AggregatesTest.AggOfAggLike", domain: AshTestDomain, data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        uuid_primary_key :id
        attribute :comment_id, :uuid
    }
    actions {
        defaults [:read]
    }
}

resource! {
    pub AshTestResourceAggregatesTestAggOfAggComment, name: "Ash.Test.Resource.AggregatesTest.AggOfAggComment", domain: AshTestDomain, data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        uuid_primary_key :id
        attribute :post_id, :uuid
    }
    actions {
        defaults [:read]
    }
    relationships {
        has_many :likes, AshTestResourceAggregatesTestAggOfAggLike, destination_attribute: :comment_id
    }
    aggregates {
        count :like_count, :likes
    }
}

resource! {
    pub AshTestResourceAggregatesTestLeg, name: "Ash.Test.Resource.AggregatesTest.Leg", data_layer: ::ash::data_layer::ets::Ets, validate_domain_inclusion?: false;
    attributes {
        uuid_primary_key :id
        attribute :side, :string, allow_nil?: false, public?: true
    }
    relationships {
        belongs_to :pants, AshTestResourceAggregatesTestPants {
            attribute_writable? true
            public? true
        }
    }
    actions {
        defaults [:create, :read]
        default_accept :*
    }
}

resource! {
    pub AshTestResourceAggregatesTestPants, name: "Ash.Test.Resource.AggregatesTest.Pants", data_layer: ::ash::data_layer::ets::Ets, validate_domain_inclusion?: false;
    attributes {
        uuid_primary_key :id
    }
    relationships {
        has_many :legs, AshTestResourceAggregatesTestLeg
    }
    aggregates {
        count :leg_count, :legs
    }
    actions {
        defaults [:create, :read]
        default_accept :*
    }
}

domain! {
    pub AshTestResourceAggregatesTestClothing, name: "Ash.Test.Resource.AggregatesTest.Clothing", validate_config_inclusion?: false;
    resources {
        allow_unregistered? true
    }
}

resource! {
    pub AshTestResourceAggregatesTestMultitenantComment, name: "Ash.Test.Resource.AggregatesTest.MultitenantComment", domain: AshTestDomain, data_layer: ::ash::data_layer::ets::Ets;
    multitenancy {
        strategy :attribute
        attribute :tenant_id
    }
    attributes {
        uuid_primary_key :id
        attribute :tenant_id, :string {
            public? true
        }
        attribute :post_id, :uuid {
            public? true
        }
        attribute :status, :string {
            public? true
        }
        attribute :rating, :integer {
            public? true
        }
        attribute :author_name, :string {
            public? true
        }
        attribute :created_at, :utc_datetime {
            public? true
        }
    }
    actions {
        default_accept :*
        defaults [:read, :destroy, update: :*, create: :*]
    }
    relationships {
        belongs_to :post, AshTestResourceAggregatesTestMultitenantPost {
            public? true
        }
    }
}

resource! {
    pub AshTestResourceAggregatesTestMultitenantPost, name: "Ash.Test.Resource.AggregatesTest.MultitenantPost", domain: AshTestDomain, data_layer: ::ash::data_layer::ets::Ets;
    multitenancy {
        strategy :attribute
        attribute :tenant_id
    }
    attributes {
        uuid_primary_key :id
        attribute :tenant_id, :string {
            public? true
        }
        attribute :title, :string {
            public? true
        }
    }
    actions {
        default_accept :*
        defaults [:destroy, update: :*, create: :*]
        read :read {
            primary? true
        }
        read :read_all_tenants {
            multitenancy :bypass
        }
        read :read_bypass {
            multitenancy :bypass
        }
    }
    relationships {
        has_many :comments, AshTestResourceAggregatesTestMultitenantComment, destination_attribute: :post_id, public?: true
    }
    aggregates {
        count :total_comments_all_tenants, :comments {
            public? true
            multitenancy :bypass
        }
        count :active_comments_all_tenants, :comments {
            public? true
            multitenancy :bypass
            filter expr((status == "active"))
        }
        count :count_all_tenants, :comments {
            public? true
            multitenancy :bypass
        }
        exists :has_comments_all_tenants, :comments {
            public? true
            multitenancy :bypass
        }
        first :first_comment_author_all_tenants, :comments, :author_name {
            public? true
            multitenancy :bypass
        }
        sum :total_rating_all_tenants, :comments, :rating {
            public? true
            multitenancy :bypass
        }
        list :comment_authors_all_tenants, :comments, :author_name {
            public? true
            multitenancy :bypass
        }
        max :max_rating_all_tenants, :comments, :rating {
            public? true
            multitenancy :bypass
        }
        min :min_rating_all_tenants, :comments, :rating {
            public? true
            multitenancy :bypass
        }
        avg :avg_rating_all_tenants, :comments, :rating {
            public? true
            multitenancy :bypass
        }
        count :total_comments_current_tenant, :comments {
            public? true
        }
        count :active_comments_current_tenant, :comments {
            public? true
            filter expr((status == "active"))
        }
        count :count_current_tenant, :comments {
            public? true
        }
        exists :has_comments_current_tenant, :comments {
            public? true
        }
        first :first_comment_author_current_tenant, :comments, :author_name {
            public? true
        }
        sum :total_rating_current_tenant, :comments, :rating {
            public? true
        }
        list :comment_authors_current_tenant, :comments, :author_name {
            public? true
        }
        max :max_rating_current_tenant, :comments, :rating {
            public? true
        }
        min :min_rating_current_tenant, :comments, :rating {
            public? true
        }
        avg :avg_rating_current_tenant, :comments, :rating {
            public? true
        }
    }
}

resource! {
    pub AshTestResourceAggregatesTestContextPost, name: "Ash.Test.Resource.AggregatesTest.ContextPost", domain: AshTestDomain, data_layer: ::ash::data_layer::ets::Ets;
    multitenancy {
        strategy :context
    }
    attributes {
        uuid_primary_key :id
        attribute :title, :string, public?: true
    }
    actions {
        default_accept :*
        defaults [:read, :destroy, update: :*, create: :*]
        read :read_bypass {
            multitenancy :bypass
        }
    }
    relationships {
        has_many :comments, AshTestResourceAggregatesTestMultitenantComment, destination_attribute: :post_id, public?: true
    }
    aggregates {
        count :comment_count_bypass, :comments {
            public? true
            multitenancy :bypass
        }
    }
}

resource! {
    pub AshTestResourceAggregatesTestContextPostNormal, name: "Ash.Test.Resource.AggregatesTest.ContextPostNormal", domain: AshTestDomain, data_layer: ::ash::data_layer::ets::Ets;
    multitenancy {
        strategy :context
    }
    attributes {
        uuid_primary_key :id
        attribute :title, :string, public?: true
    }
    actions {
        default_accept :*
        defaults [:read, :destroy, update: :*, create: :*]
    }
    relationships {
        has_many :comments, AshTestResourceAggregatesTestMultitenantComment, destination_attribute: :post_id, public?: true
    }
    aggregates {
        count :comment_count_normal, :comments {
            public? true
        }
    }
}

resource! {
    pub AshTestResourceAggregatesTestContextLike, name: "Ash.Test.Resource.AggregatesTest.ContextLike", domain: AshTestDomain, data_layer: ::ash::data_layer::ets::Ets;
    multitenancy {
        strategy :context
    }
    attributes {
        uuid_primary_key :id
        attribute :comment_id, :uuid, public?: true
    }
    actions {
        default_accept :*
        defaults [:read, :destroy, update: :*, create: :*]
    }
}

resource! {
    pub AshTestResourceAggregatesTestAttributeComment, name: "Ash.Test.Resource.AggregatesTest.AttributeComment", domain: AshTestDomain, data_layer: ::ash::data_layer::ets::Ets;
    multitenancy {
        strategy :attribute
        attribute :tenant_id
    }
    attributes {
        uuid_primary_key :id
        attribute :tenant_id, :string, public?: true
        attribute :post_id, :uuid, public?: true
    }
    actions {
        default_accept :*
        defaults [:read, :destroy, update: :*, create: :*]
    }
    relationships {
        has_many :likes, AshTestResourceAggregatesTestContextLike, destination_attribute: :comment_id, public?: true
    }
}

resource! {
    pub AshTestResourceAggregatesTestAttributePost, name: "Ash.Test.Resource.AggregatesTest.AttributePost", domain: AshTestDomain, data_layer: ::ash::data_layer::ets::Ets;
    multitenancy {
        strategy :attribute
        attribute :tenant_id
    }
    attributes {
        uuid_primary_key :id
        attribute :tenant_id, :string, public?: true
        attribute :title, :string, public?: true
    }
    actions {
        default_accept :*
        defaults [:read, :destroy, update: :*, create: :*]
    }
    relationships {
        has_many :comments, AshTestResourceAggregatesTestAttributeComment, destination_attribute: :post_id, public?: true
    }
    aggregates {
        count :like_count_bypass, [:comments, :likes] {
            public? true
            multitenancy :bypass
        }
    }
}

resource! {
    pub AshTestResourceAggregatesTestMixedContextLike, name: "Ash.Test.Resource.AggregatesTest.MixedContextLike", domain: AshTestDomain, data_layer: ::ash::data_layer::ets::Ets;
    multitenancy {
        strategy :context
    }
    attributes {
        uuid_primary_key :id
        attribute :comment_id, :uuid, public?: true
    }
    actions {
        default_accept :*
        defaults [:read, :destroy, update: :*, create: :*]
    }
}

resource! {
    pub AshTestResourceAggregatesTestMixedAttributeComment, name: "Ash.Test.Resource.AggregatesTest.MixedAttributeComment", domain: AshTestDomain, data_layer: ::ash::data_layer::ets::Ets;
    multitenancy {
        strategy :attribute
        attribute :tenant_id
    }
    attributes {
        uuid_primary_key :id
        attribute :tenant_id, :string, public?: true
        attribute :post_id, :uuid, public?: true
    }
    actions {
        default_accept :*
        defaults [:read, :destroy, update: :*, create: :*]
    }
    relationships {
        has_many :likes, AshTestResourceAggregatesTestMixedContextLike, destination_attribute: :comment_id, public?: true
    }
}

resource! {
    pub AshTestResourceAggregatesTestMixedAttributePost, name: "Ash.Test.Resource.AggregatesTest.MixedAttributePost", domain: AshTestDomain, data_layer: ::ash::data_layer::ets::Ets;
    multitenancy {
        strategy :attribute
        attribute :tenant_id
    }
    attributes {
        uuid_primary_key :id
        attribute :tenant_id, :string, public?: true
        attribute :title, :string, public?: true
    }
    actions {
        default_accept :*
        defaults [:read, :destroy, update: :*, create: :*]
    }
    relationships {
        has_many :comments, AshTestResourceAggregatesTestMixedAttributeComment, destination_attribute: :post_id, public?: true
        has_many :comment_likes, AshTestResourceAggregatesTestMixedContextLike, through: [:comments, :likes]
    }
    aggregates {
        count :comment_count_bypass, :comments {
            public? true
            multitenancy :bypass
        }
        count :like_count_normal, [:comments, :likes] {
            public? true
        }
    }
}


}
mod t28 {
// Generated from the definitions in Elixir by tools/differential/definitions.
use ash::prelude::*;
use super::support::{self, Definition};
use super::support_definitions::*;

pub fn definitions() -> Vec<Definition> {
    vec![
        Definition::Resource("Ash.Test.Resource.Changes.RelateActorTest.Author", AshTestResourceChangesRelateActorTestAuthor::try_resource),
        Definition::Resource("Ash.Test.Resource.Changes.RelateActorTest.Account", AshTestResourceChangesRelateActorTestAccount::try_resource),
        Definition::Resource("Ash.Test.Resource.Changes.RelateActorTest.Post", AshTestResourceChangesRelateActorTestPost::try_resource),
        Definition::Resource("Ash.Test.Resource.Changes.RelateActorTest.PostRequiringActor", AshTestResourceChangesRelateActorTestPostRequiringActor::try_resource),
        Definition::Resource("Ash.Test.Resource.Changes.RelateActorTest.User", AshTestResourceChangesRelateActorTestUser::try_resource),
        Definition::Resource("Ash.Test.Resource.Changes.RelateActorTest.UserAuthor", AshTestResourceChangesRelateActorTestUserAuthor::try_resource),
        Definition::Resource("Ash.Test.Resource.Changes.RelateActorTest.CommentData", AshTestResourceChangesRelateActorTestCommentData::try_resource),
        Definition::Resource("Ash.Test.Resource.Changes.RelateActorTest.Child", AshTestResourceChangesRelateActorTestChild::try_resource),
        Definition::Resource("Ash.Test.Resource.Changes.RelateActorTest.Parent", AshTestResourceChangesRelateActorTestParent::try_resource),
    ]
}

resource! {
    pub AshTestResourceChangesRelateActorTestAuthor, name: "Ash.Test.Resource.Changes.RelateActorTest.Author", domain: AshTestDomain, data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        uuid_primary_key :id
    }
    actions {
        default_accept :*
        defaults [:read, create: :*]
        create :create_with_account {
            argument :account, :map
            change manage_relationship(:account, type: :append_and_remove)
        }
    }
    relationships {
        belongs_to :account, AshTestResourceChangesRelateActorTestAccount {
            public? true
        }
    }
}

resource! {
    pub AshTestResourceChangesRelateActorTestAccount, name: "Ash.Test.Resource.Changes.RelateActorTest.Account", domain: AshTestDomain, data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        uuid_primary_key :id
    }
    actions {
        default_accept :*
        defaults [:read, create: :*]
    }
}

resource! {
    pub AshTestResourceChangesRelateActorTestPost, name: "Ash.Test.Resource.Changes.RelateActorTest.Post", domain: AshTestDomain, data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        uuid_primary_key :id
        attribute :text, :string {
            public? true
        }
    }
    relationships {
        belongs_to :author, AshTestResourceChangesRelateActorTestAuthor {
            public? true
            allow_nil? true
        }
        belongs_to :account, AshTestResourceChangesRelateActorTestAccount {
            public? true
            allow_nil? true
        }
    }
    actions {
        default_accept :*
        defaults [:read]
        create :create_with_actor {
            change relate_actor(:author)
        }
        create :create_with_actor_field {
            change relate_actor(:account, field: :account)
        }
        create :create_possibly_without_actor {
            change relate_actor(:author, allow_nil?: true)
        }
        create :create_with_actor_scalar_field {
            change relate_actor(:author, field: :author_id)
        }
    }
}

resource! {
    pub AshTestResourceChangesRelateActorTestPostRequiringActor, name: "Ash.Test.Resource.Changes.RelateActorTest.PostRequiringActor", domain: AshTestDomain, data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        uuid_primary_key :id
        attribute :text, :string {
            public? true
        }
    }
    relationships {
        belongs_to :author, AshTestResourceChangesRelateActorTestAuthor {
            public? true
            allow_nil? false
        }
        belongs_to :account, AshTestResourceChangesRelateActorTestAccount {
            public? true
            allow_nil? true
        }
    }
    actions {
        default_accept :*
        defaults [:read]
        create :create_with_actor {
            change relate_actor(:author)
        }
        create :create_with_actor_field {
            change relate_actor(:account, field: :account)
        }
        create :create_possibly_without_actor {
            change relate_actor(:author, allow_nil?: true)
        }
    }
}

resource! {
    pub AshTestResourceChangesRelateActorTestUser, name: "Ash.Test.Resource.Changes.RelateActorTest.User", domain: AshTestDomain, data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        uuid_primary_key :id
    }
    actions {
        defaults [:read, create: :*]
    }
}

resource! {
    pub AshTestResourceChangesRelateActorTestUserAuthor, name: "Ash.Test.Resource.Changes.RelateActorTest.UserAuthor", domain: AshTestDomain, data_layer: :embedded;
    actions {
        defaults [:read, :destroy]
        create :create {
            primary? true
            change relate_actor(:user)
        }
    }
    relationships {
        belongs_to :user, AshTestResourceChangesRelateActorTestUser {
            allow_nil? false
            attribute_type :uuid
        }
    }
}

new_type! {
    pub AshTestResourceChangesRelateActorTestAuthorUnion, name: "Ash.Test.Resource.Changes.RelateActorTest.AuthorUnion", subtype_of: :union, constraints: [include_source?: true, storage: :map_with_tag, types: [user_author: [type: AshTestResourceChangesRelateActorTestUserAuthor, tag: :__type__, tag_value: "user_author"]]]
}

resource! {
    pub AshTestResourceChangesRelateActorTestCommentData, name: "Ash.Test.Resource.Changes.RelateActorTest.CommentData", domain: AshTestDomain, data_layer: :embedded;
    actions {
        defaults [:read, create: [:text, :author]]
    }
    attributes {
        attribute :text, :string, allow_nil?: false, public?: true
        attribute :author, AshTestResourceChangesRelateActorTestAuthorUnion, allow_nil?: false, public?: true
    }
}

new_type! {
    pub AshTestResourceChangesRelateActorTestEntryData, name: "Ash.Test.Resource.Changes.RelateActorTest.EntryData", subtype_of: :union, constraints: [include_source?: true, storage: :map_with_tag, types: [comment: [type: AshTestResourceChangesRelateActorTestCommentData, tag: :__type__, tag_value: "comment"]]]
}

resource! {
    pub AshTestResourceChangesRelateActorTestChild, name: "Ash.Test.Resource.Changes.RelateActorTest.Child", domain: AshTestDomain, data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        uuid_primary_key :id
        attribute :data, AshTestResourceChangesRelateActorTestEntryData, allow_nil?: false, public?: true
    }
    actions {
        defaults [:read, create: [:data, :parent_id]]
    }
    relationships {
        belongs_to :parent, AshTestResourceChangesRelateActorTestParent {
            allow_nil? false
            public? true
        }
    }
}

resource! {
    pub AshTestResourceChangesRelateActorTestParent, name: "Ash.Test.Resource.Changes.RelateActorTest.Parent", domain: AshTestDomain, data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        uuid_primary_key :id
        attribute :name, :string {
            public? true
        }
    }
    actions {
        defaults [:read, create: [:name]]
        update :add_child {
            require_atomic? false
            argument :children, {:array, :map}
            change manage_relationship(:children, type: :create)
        }
    }
    relationships {
        has_many :children, AshTestResourceChangesRelateActorTestChild {
            destination_attribute :parent_id
        }
    }
}


}
mod t29 {
// Generated from the definitions in Elixir by tools/differential/definitions.
use ash::prelude::*;
use super::support::{self, Definition};
use super::support_definitions::*;

pub fn definitions() -> Vec<Definition> {
    vec![
        Definition::Resource("Ash.Test.Resource.Validation.ChangingTest.Author", AshTestResourceValidationChangingTestAuthor::try_resource),
        Definition::Resource("Ash.Test.Resource.Validation.ChangingTest.Comment", AshTestResourceValidationChangingTestComment::try_resource),
        Definition::Resource("Ash.Test.Resource.Validation.ChangingTest.Post", AshTestResourceValidationChangingTestPost::try_resource),
        Definition::Resource("Ash.Test.Resource.Validation.ChangingTest.TestPost", AshTestResourceValidationChangingTestTestPost::try_resource),
    ]
}

resource! {
    pub AshTestResourceValidationChangingTestAuthor, name: "Ash.Test.Resource.Validation.ChangingTest.Author", domain: AshTestDomain, data_layer: ::ash::data_layer::ets::Ets;
    actions {
        default_accept :*
        defaults [:read, create: :*, update: :*]
    }
    attributes {
        uuid_primary_key :id
        attribute :name, :string, public?: true
    }
}

resource! {
    pub AshTestResourceValidationChangingTestComment, name: "Ash.Test.Resource.Validation.ChangingTest.Comment", domain: AshTestDomain, data_layer: ::ash::data_layer::ets::Ets;
    actions {
        default_accept :*
        defaults [:read, create: :*, update: :*]
    }
    attributes {
        uuid_primary_key :id
        attribute :text, :string, public?: true
    }
    relationships {
        belongs_to :post, AshTestResourceValidationChangingTestPost, public?: true
    }
}

resource! {
    pub AshTestResourceValidationChangingTestPost, name: "Ash.Test.Resource.Validation.ChangingTest.Post", domain: AshTestDomain, data_layer: ::ash::data_layer::ets::Ets;
    actions {
        default_accept :*
        defaults [:read, create: :*, update: :*]
        create :create_order_from_one {
            validate changing(:order, from: 1)
        }
        update :ensure_order_changing {
            require_atomic? false
            validate changing(:order)
        }
        update :ensure_author_changing {
            require_atomic? false
            validate changing(:author), message: "change is inevitable!"
        }
        update :ensure_comments_changing {
            validate changing(:comments)
        }
        update :ensure_order_to_two {
            require_atomic? false
            validate changing(:order, to: 2)
        }
        update :ensure_order_from_one {
            require_atomic? false
            validate changing(:order, from: 1)
        }
        update :ensure_order_from_one_to_two {
            require_atomic? false
            validate changing(:order, from: 1, to: 2)
        }
        update :ensure_order_from_nil_to_one {
            require_atomic? false
            validate changing(:order, from: nil, to: 1)
        }
    }
    attributes {
        uuid_primary_key :id
        attribute :title, :string, public?: true
        attribute :order, :integer, public?: true
    }
    relationships {
        belongs_to :author, AshTestResourceValidationChangingTestAuthor, public?: true
        has_many :comments, AshTestResourceValidationChangingTestComment, public?: true
    }
}

resource! {
    pub AshTestResourceValidationChangingTestTestPost, name: "Ash.Test.Resource.Validation.ChangingTest.TestPost", domain: AshTestDomain, data_layer: ::ash::data_layer::ets::Ets;
    actions {
        default_accept :*
        defaults [:read, create: :*, update: :*]
        update :close_task {
            validate absent(:outcome) {
                where [changing(:outcome)]
                message "Task already closed"
            }
        }
    }
    attributes {
        uuid_primary_key :id
        attribute :title, :string, public?: true
        attribute :outcome, :string, public?: true
    }
}


}
mod t30 {
// Generated from the definitions in Elixir by tools/differential/definitions.
use ash::prelude::*;
use super::support::{self, Definition};
use super::support_definitions::*;

pub fn definitions() -> Vec<Definition> {
    vec![
        Definition::Resource("Ash.Test.ReactorGetTest.Post", AshTestReactorGetTestPost::try_resource),
        Definition::Resource("Ash.Test.ReactorGetTest.Comment", AshTestReactorGetTestComment::try_resource),
    ]
}

resource! {
    pub AshTestReactorGetTestPost, name: "Ash.Test.ReactorGetTest.Post", data_layer: ::ash::data_layer::ets::Ets, domain: AshTestDomain;
    ets {
        private? true
    }
    attributes {
        uuid_primary_key :id
        attribute :title, :string, allow_nil?: false, public?: true
        attribute :number, :integer, public?: true
        attribute :metadata, :map, public?: true
        attribute :private_title, :string
    }
    relationships {
        has_many :comments, AshTestReactorGetTestComment, public?: true
    }
    actions {
        default_accept :*
        defaults [:read, create: [:title, :number, :metadata, :private_title]]
        read :with_title {
            argument :title, :string, allow_nil?: false
            filter expr((title == ^arg(:title)))
        }
    }
    code_interface {
        define :create
        define :by_metadata, action: :read, get_by: :metadata
    }
}

resource! {
    pub AshTestReactorGetTestComment, name: "Ash.Test.ReactorGetTest.Comment", data_layer: ::ash::data_layer::ets::Ets, domain: AshTestDomain;
    ets {
        private? true
    }
    attributes {
        uuid_primary_key :id
        attribute :comment, :string, allow_nil?: false, public?: true
    }
    relationships {
        belongs_to :post, AshTestReactorGetTestPost, public?: true
    }
    actions {
        default_accept :*
        defaults [:read, create: :*]
    }
    code_interface {
        define :create
    }
}


}
mod t31 {
// Generated from the definitions in Elixir by tools/differential/definitions.
use ash::prelude::*;
use super::support::{self, Definition};
use super::support_definitions::*;

pub fn definitions() -> Vec<Definition> {
    vec![
        Definition::Resource("Ash.Test.ReactorLoadTest.Post", AshTestReactorLoadTestPost::try_resource),
        Definition::Resource("Ash.Test.ReactorLoadTest.Comment", AshTestReactorLoadTestComment::try_resource),
    ]
}

resource! {
    pub AshTestReactorLoadTestPost, name: "Ash.Test.ReactorLoadTest.Post", data_layer: ::ash::data_layer::ets::Ets, domain: AshTestDomain;
    ets {
        private? true
    }
    attributes {
        uuid_primary_key :id
        attribute :title, :string, allow_nil?: false, public?: true
    }
    relationships {
        has_many :comments, AshTestReactorLoadTestComment, public?: true
    }
    actions {
        default_accept :*
        defaults [:read, create: :*]
    }
    code_interface {
        define :create
    }
}

resource! {
    pub AshTestReactorLoadTestComment, name: "Ash.Test.ReactorLoadTest.Comment", data_layer: ::ash::data_layer::ets::Ets, domain: AshTestDomain;
    ets {
        private? true
    }
    attributes {
        uuid_primary_key :id
        attribute :comment, :string, allow_nil?: false, public?: true
    }
    relationships {
        belongs_to :post, AshTestReactorLoadTestPost, public?: true
    }
    actions {
        default_accept :*
        defaults [:read, create: :*]
    }
    code_interface {
        define :create
    }
}


}
pub fn definitions() -> Vec<support::Definition> {
    let mut all = support_definitions::definitions();
    all.extend(t0::definitions());
    all.extend(t1::definitions());
    all.extend(t3::definitions());
    all.extend(t4::definitions());
    all.extend(t5::definitions());
    all.extend(t6::definitions());
    all.extend(t7::definitions());
    all.extend(t8::definitions());
    all.extend(t9::definitions());
    all.extend(t10::definitions());
    all.extend(t11::definitions());
    all.extend(t12::definitions());
    all.extend(t13::definitions());
    all.extend(t14::definitions());
    all.extend(t15::definitions());
    all.extend(t16::definitions());
    all.extend(t17::definitions());
    all.extend(t18::definitions());
    all.extend(t19::definitions());
    all.extend(t20::definitions());
    all.extend(t21::definitions());
    all.extend(t22::definitions());
    all.extend(t23::definitions());
    all.extend(t24::definitions());
    all.extend(t25::definitions());
    all.extend(t26::definitions());
    all.extend(t27::definitions());
    all.extend(t28::definitions());
    all.extend(t29::definitions());
    all.extend(t30::definitions());
    all.extend(t31::definitions());
    all
}
