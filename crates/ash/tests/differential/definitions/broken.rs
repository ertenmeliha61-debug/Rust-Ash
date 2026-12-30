// Generated from the definitions in Elixir by tools/differential/definitions.
use ash::prelude::*;
use super::support::{self, Definition};

pub fn definitions() -> Vec<Definition> {
    vec![
        Definition::Domain("World.Domain", WorldDomain::try_domain),
        Definition::Resource("World.Address", WorldAddress::try_resource),
        Definition::Resource("World.Author", WorldAuthor::try_resource),
        Definition::Resource("World.Comment", WorldComment::try_resource),
        Definition::Resource("World.Link", WorldLink::try_resource),
        Definition::Resource("Broken1", Broken1::try_resource),
        Definition::Resource("Broken2", Broken2::try_resource),
        Definition::Resource("Broken3", Broken3::try_resource),
        Definition::Resource("Broken4", Broken4::try_resource),
        Definition::Resource("Broken5", Broken5::try_resource),
        Definition::Resource("Broken6", Broken6::try_resource),
        Definition::Resource("Broken7", Broken7::try_resource),
        Definition::Resource("Broken8", Broken8::try_resource),
        Definition::Resource("Broken9", Broken9::try_resource),
        Definition::Resource("Broken10", Broken10::try_resource),
        Definition::Resource("Broken11", Broken11::try_resource),
        Definition::Resource("Broken12", Broken12::try_resource),
        Definition::Resource("Broken13", Broken13::try_resource),
        Definition::Resource("Broken14", Broken14::try_resource),
        Definition::Resource("Broken15", Broken15::try_resource),
        Definition::Resource("Broken16", Broken16::try_resource),
        Definition::Resource("Broken17", Broken17::try_resource),
        Definition::Resource("Broken18", Broken18::try_resource),
        Definition::Resource("Broken19", Broken19::try_resource),
        Definition::Resource("Broken20", Broken20::try_resource),
        Definition::Resource("Broken21", Broken21::try_resource),
        Definition::Resource("Broken22", Broken22::try_resource),
        Definition::Resource("Broken23", Broken23::try_resource),
        Definition::Resource("Broken24", Broken24::try_resource),
        Definition::Resource("Broken25", Broken25::try_resource),
        Definition::Resource("Broken26", Broken26::try_resource),
        Definition::Resource("Broken27", Broken27::try_resource),
        Definition::Resource("Broken28", Broken28::try_resource),
        Definition::Resource("Broken29", Broken29::try_resource),
        Definition::Resource("Broken30", Broken30::try_resource),
        Definition::Resource("Broken31", Broken31::try_resource),
        Definition::Resource("Broken32", Broken32::try_resource),
        Definition::Resource("Broken33", Broken33::try_resource),
        Definition::Resource("Broken34", Broken34::try_resource),
        Definition::Resource("Broken35", Broken35::try_resource),
        Definition::Resource("Broken36", Broken36::try_resource),
        Definition::Resource("Broken37", Broken37::try_resource),
        Definition::Resource("Broken38", Broken38::try_resource),
        Definition::Resource("Broken39", Broken39::try_resource),
        Definition::Resource("Broken40", Broken40::try_resource),
        Definition::Resource("Broken41", Broken41::try_resource),
        Definition::Resource("Broken42", Broken42::try_resource),
        Definition::Resource("Broken43", Broken43::try_resource),
        Definition::Resource("Broken44", Broken44::try_resource),
        Definition::Resource("Broken45", Broken45::try_resource),
        Definition::Resource("Broken46", Broken46::try_resource),
        Definition::Resource("Broken47", Broken47::try_resource),
        Definition::Resource("Broken48", Broken48::try_resource),
        Definition::Resource("Broken49", Broken49::try_resource),
        Definition::Resource("Broken50", Broken50::try_resource),
        Definition::Resource("Broken51", Broken51::try_resource),
        Definition::Resource("Broken52", Broken52::try_resource),
        Definition::Resource("Broken53", Broken53::try_resource),
        Definition::Resource("Broken54", Broken54::try_resource),
        Definition::Resource("Broken55", Broken55::try_resource),
        Definition::Resource("Broken56", Broken56::try_resource),
        Definition::Resource("Broken57", Broken57::try_resource),
        Definition::Resource("Broken58", Broken58::try_resource),
        Definition::Resource("Broken59", Broken59::try_resource),
        Definition::Resource("Broken60", Broken60::try_resource),
    ]
}

domain! {
    pub WorldDomain, name: "World.Domain", validate_config_inclusion?: false;
    resources {
        allow_unregistered? true
    }
}

enum_type! {
    pub WorldStatus, name: "World.Status" { :draft, :open, "On hold", closed: "It is over" }
}

new_type! {
    pub WorldEmail, name: "World.Email", subtype_of: :string, constraints: [max_length: 40, match: r"@"]
}

resource! {
    pub WorldAddress, name: "World.Address", data_layer: :embedded;
    attributes {
        attribute :street, :string, public?: true
        attribute :zip, :string, public?: true, constraints: [max_length: 5]
    }
}

typed_struct! {
    pub WorldMoney, name: "World.Money" {
        field :amount, :decimal, allow_nil?: false
        field :currency, :string, default: "EUR"
    }
}

resource! {
    pub WorldAuthor, name: "World.Author", domain: WorldDomain, data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        uuid_primary_key :id
        attribute :name, :string, public?: true
        attribute :age, :integer, public?: true
        attribute :secret, :string, sensitive?: true
        attribute :a_id, :uuid, public?: true
        attribute :data, :map
    }
    relationships {
        has_many :comments, WorldComment, public?: true
    }
    calculations {
        calculate :shout, :string, expr((name <> "!")), public?: true
    }
    aggregates {
        count :comment_count, :comments, public?: true
    }
    identities {
        identity :unique_name, [:name], pre_check_with: WorldDomain
    }
    actions {
        defaults [:read, :destroy, create: :*, update: :*]
        read :by_age {
            argument :min, :integer
            filter expr((age > ^arg(:min)))
        }
    }
}

resource! {
    pub WorldComment, name: "World.Comment", domain: WorldDomain, data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        uuid_primary_key :id
        attribute :body, :string, public?: true
        attribute :likes, :integer, public?: true, default: 0
        attribute :a_id, :uuid, public?: true
    }
    relationships {
        belongs_to :author, WorldAuthor, public?: true
    }
    actions {
        defaults [:read, :destroy, create: :*, update: :*]
    }
}

resource! {
    pub WorldLink, name: "World.Link", domain: WorldDomain, data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        uuid_primary_key :id
        attribute :a_id, :uuid, public?: true
    }
    relationships {
        belongs_to :author, WorldAuthor
    }
    actions {
        defaults [:read, :destroy, create: :*, update: :*]
    }
}

signals! {
    pub WorldSignals, name: "World.Signals" {
        signal :created {
            argument :id, :uuid
            argument :title, :string
        }
        signal :changed {
            phase :after_transaction
            argument :id, :uuid, allow_nil?: false
            argument :count, :integer, allow_nil?: false, default: 1
        }
    }
}

resource! {
    pub Broken1, name: "Broken1", domain: WorldDomain, data_layer: ::ash::data_layer::ets::Ets, authorizers: [::ash::policy::PolicyAuthorizer];
    attributes {
        uuid_primary_key :id
        attribute :flag, :boolean {
            public? true
            default false
            writable? false
            filterable? false
        }
        attribute :calc_a, :integer {
            public? true
            writable? true
        }
        attribute :address, WorldAddress {
            sortable? false
        }
        attribute :tags, {:array, :string} {
            default []
        }
        attribute :nothing, :integer {
            public? true
            constraints [min: -10, max: 100]
        }
    }
    relationships {
        has_many :links, WorldLink {
            destination_attribute :a_id
        }
        belongs_to :nothing, WorldAuthor {
            source_attribute :writer_id
            attribute_public? true
            validate_destination_attribute? false
            public? false
            filterable? false
        }
        many_to_many :authors, WorldAuthor {
            join_relationship :links
            destination_attribute_on_join_resource :author_id
            validate_destination_attribute? true
        }
    }
    calculations {
        calculate :calc_a, :integer, (support::stub("calculate", "World.Calculation", support::keyword(Value::list([Value::tuple([Value::atom("a"), Value::from(1)]), Value::tuple([Value::atom("b"), Value::str("c")])] as [Value; 2])), &["calculate"])) {
            argument :suffix, :string {
                default "a text"
            }
        }
    }
    aggregates {
        list :agg_a, WorldComment, :body {
            sort [id: :asc]
        }
    }
    actions {
        defaults [:create, :destroy, :update]
        read :read2 {
            prepare before_action(|query, _| query)
            multitenancy :allow_global
        }
        read :read4 {
            pagination {
                offset? true
                keyset? true
            }
            description "with \"quotes\""
            touches_resources [WorldAuthor]
        }
    }
    pipelines {
        pipeline :audit {
            change debug_log(:here)
            validate argument_equals(:nothing, 1)
            prepare set_context(%{a: 1})
        }
    }
    policies {
        bypass expr((id == ^actor(:id))) {
            access_type :filter
            authorize_if actor_present()
            forbid_unless changing_attributes([:count])
            forbid_unless selecting(:flag)
        }
        policy {
            authorize_unless always()
        }
        policy_group accessing_from(WorldAuthor, :comments) {
            policy actor_present() {
                access_type :runtime
                authorize_if expr((id == ^actor(:id)))
            }
            policy context_equals(:a, 1) {
                authorize_if changing_attributes([:address])
            }
        }
    }
    field_policies {
        private_fields :show
        field_policy :* {
            authorize_if always()
        }
    }
}

resource! {
    pub Broken2, name: "Broken2", domain: WorldDomain, data_layer: ::ash::data_layer::ets::Ets;
    resource {
        short_name :one
        require_primary_key? true
    }
    attributes {
        uuid_primary_key :id
        attribute :born, :date {
            public? true
            default ~D[2024-02-29]
        }
        attribute :tags, {:array, :string}
        attribute :flag, :boolean {
            public? true
            sortable? false
            match_other_defaults? true
        }
        attribute :body, :string {
            public? true
            constraints [allow_empty?: true]
            always_select? true
        }
        attribute :status, WorldStatus {
            public? true
            writable? true
        }
        attribute :price, :decimal {
            public? true
            constraints [precision: 5, scale: 2]
        }
        attribute :code, :ci_string {
            public? true
            default "Abc"
            always_select? false
            sortable? false
        }
        attribute :born, :date {
            public? true
            default ~D[2024-02-29]
        }
    }
    calculations {
        calculate :calc_c?, :auto, expr(id)
    }
    identities {
        identity :unique1, [:code] {
            pre_check_with WorldDomain
            field_names [:flag]
        }
        identity :unique2, [:body] {
            pre_check_with WorldDomain
        }
    }
    actions {
        defaults [:destroy]
        action :action1, :string {
            run (support::stub("run", "World.Action", support::keyword(Value::list([Value::tuple([Value::atom("a"), Value::from(1)])] as [Value; 1])), &[]))
            prepare build(sort: [id: :desc], limit: 3)
            skip_unknown_inputs [:born, :price]
        }
        action :action4, :integer {
            run (support::stub("run", "World.Action", support::keyword(Value::list([Value::tuple([Value::atom("a"), Value::from(1)])] as [Value; 1])), &[]))
            argument :min, :integer
            validate present([:tags, :code], at_least: 1)
            description "with \"quotes\""
        }
        read :read5 {
            argument :limit, :integer {
                default -5
                description "two\nlines"
            }
            argument :reason, :string {
                description "with \"quotes\""
                allow_nil? true
                public? false
            }
            prepare set_context(%{a: 1})
            prepare (support::stub("prepare", "World.Preparation", support::keyword(Value::list([] as [Value; 0])), &[])) {
                where [argument_in(:limit, [1])]
            }
        }
    }
}

resource! {
    pub Broken3, name: "Broken3", domain: WorldDomain, data_layer: ::ash::data_layer::mnesia::Mnesia;
    resource {
        trace_name "a:b"
        atomic_validation_default_target_attribute :born
    }
    attributes {
        uuid_v7_primary_key :id
        attribute :body, :string {
            public? true
            default ""
        }
        attribute :born, :boolean {
            public? true
            allow_nil? false
        }
    }
    actions {
        default_accept [:body, :born]
        defaults [update: [], :read]
        action :action4, WorldStatus {
            run |_, _| Ok(::ash::Value::Nil)
            prepare before_action(|query, _| query)
            allow_nil? true
        }
        destroy :destroy5 {
            accept [:body, :born]
            argument :destroy5, :integer {
                public? false
            }
            skip_global_validations? false
        }
    }
    validations {
        validate string_length(:born, min: 1, max: 5) {
            where [action_is(:create), match(:born, r"^a")]
        }
    }
}

resource! {
    pub Broken4, name: "Broken4", domain: WorldDomain, data_layer: ::ash::data_layer::mnesia::Mnesia, primary_read_warning?: false;
    resource {
    }
    attributes {
        attribute :id, :string, primary_key?: true, allow_nil?: false, public?: true
        attribute :status, WorldStatus {
            public? true
            allow_nil? false
        }
        attribute :born, :date {
            sortable? false
        }
    }
    relationships {
        belongs_to :limit, WorldAuthor {
            filter expr((age > 3))
            writable? true
        }
        has_one :first_comment, WorldComment {
            destination_attribute :a_id
            sort :likes
        }
        many_to_many :authors, WorldAuthor {
            through WorldLink
            source_attribute_on_join_resource :a_id
            destination_attribute_on_join_resource :author_id
            domain WorldDomain
        }
    }
    actions {
        defaults [:create, :destroy]
        read :read {
            filter expr((id == "x"))
            pagination {
                offset? true
                keyset? true
                default_limit 9
                paginate_by_default? true
            }
            manual (support::stub("manual", "World.ManualRead", support::keyword(Value::list([] as [Value; 0])), &[]))
            argument :notes, {:array, :string}
            argument :limit, :integer
            validate string_length(:status, min: 0, max: 5) {
                where [attribute_in(:born, [1, 2]), all([present(:born), (support::stub("validate", "World.Validation", support::keyword(Value::list([] as [Value; 0])), &["validate"]))])]
                only_when_valid? false
            }
            timeout 1
            primary? false
        }
        update :update {
            accept [:status, :born]
            require_attributes [:status]
            argument :min, :integer {
                public? false
            }
            change (support::stub("change", "World.Change", support::keyword(Value::list([Value::tuple([Value::atom("a"), Value::from(1)]), Value::tuple([Value::atom("b"), Value::list([Value::tuple([Value::atom("c"), Value::atom("d")])] as [Value; 1])])] as [Value; 2])), &["change"]))
            atomic_upgrade_with nil
        }
        action :action4, :integer {
            run |_, _| Ok(::ash::Value::Nil)
        }
    }
    signals_in {
        from WorldSignals {
            on :created, :update {
                description "Listens"
                get_by [id: :id]
            }
        }
    }
}

resource! {
    pub Broken5, name: "Broken5", domain: WorldDomain, data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        uuid_primary_key :id, public?: false
        attribute :seen, :utc_datetime_usec {
            public? true
            default ::ash::Value::now
            writable? true
        }
        attribute :count, :integer {
            public? true
            select_by_default? false
        }
        attribute :born, :integer {
            public? true
            sensitive? false
            always_select? true
        }
        attribute :email, WorldEmail
        attribute :money, WorldMoney
        update_timestamp :touched_at, type: :utc_datetime
    }
    calculations {
        calculate :calc_a, :auto, expr(money) {
            argument :suffix, :string {
                allow_nil? false
            }
        }
        calculate :calc_c?, :string, expr(if(is_nil(id), do: "a", else: "b")) {
            sortable? true
        }
    }
    actions {
        default_accept [:born, :count]
        defaults [update: [], :read, create: :*]
        create :create2 {
            accept [:seen, :money, :count, :email]
            require_attributes [:money]
            argument :min, :integer
            metadata :token, :string {
                constraints [min_length: 1, trim?: false]
            }
            emit WorldSignals, :changed, phase: :after_transaction, dynamic?: true
            emit WorldSignals, :changed, phase: :after_transaction, values: [id: "x"]
            error_handler |_, error| error
        }
        create :calc_a {
            change after_transaction(|_, result, _| result, prepend?: true) {
                description "with \"quotes\""
            }
            primary? false
            touches_resources [WorldAuthor]
        }
        destroy :destroy5 {
            accept [:seen, :born, :money]
            error_handler |_, error| error
        }
    }
}

resource! {
    pub Broken6, name: "Broken6", domain: WorldDomain, data_layer: ::ash::data_layer::ets::Ets, authorizers: [::ash::policy::PolicyAuthorizer], simple_notifiers: [(support::NamedNotifier("World.Notifier"))];
    resource {
        atomic_validation_default_target_attribute :read3
    }
    attributes {
        uuid_primary_key :id {
            writable? true
        }
        attribute :status, WorldStatus {
            public? true
            filterable? false
        }
        attribute :code, :ci_string {
            allow_nil? false
        }
        attribute :price, :decimal {
            public? true
            sensitive? true
        }
    }
    actions {
        defaults [create: :*, update: []]
        create :create1 {
            argument :min, :integer
            argument :limit, :integer
        }
        update :update2 {
            accept []
            manual (support::stub("manual", "World.ManualUpdate", support::keyword(Value::list([] as [Value; 0])), &[]))
            argument :notes, {:array, :string} {
                default ["a", "b"]
                constraints [nil_items?: true]
                sensitive? true
            }
            argument :min, :integer {
                allow_nil? true
            }
            change prevent_change(:status) {
                description "two\nlines"
            }
            notifiers [(support::NamedNotifier("World.Notifier"))]
        }
        read :read3 {
            get_by :price
            validate action_is(:create)
            skip_unknown_inputs [:code]
            public? true
        }
    }
    preparations {
        prepare build(sort: [id: :desc], limit: 3) {
            only_when_valid? true
        }
        prepare (support::stub("prepare", "World.Preparation", support::keyword(Value::list([] as [Value; 0])), &[])) {
            only_when_valid? true
        }
    }
    temporal {
        strategy :context
        attribute :during
        recorded_at :noted_at
    }
    policies {
    }
    field_policies {
        field_policy :* {
            authorize_if always()
        }
    }
}

resource! {
    pub Broken7, name: "Broken7", domain: WorldDomain, data_layer: ::ash::data_layer::ets::Ets, authorizers: [::ash::policy::PolicyAuthorizer];
    ets {
        transaction_group :a_group
    }
    attributes {
        uuid_primary_key :id
        attribute :email, WorldEmail {
            public? true
            default "a@b"
            writable? true
        }
        attribute :address, WorldAddress {
            description "A text"
            writable? false
        }
        attribute :status, WorldStatus {
            public? true
            description "two\nlines"
        }
        attribute :born, :date {
            default "2024-02-29"
        }
        timestamps()
        attribute :born, :date {
            default "2024-02-29"
        }
    }
    relationships {
        has_many :comments, WorldComment {
            destination_attribute :a_id
            filter expr((body == "a"))
            domain WorldDomain
            authorize_read_with :filter
        }
    }
    calculations {
        calculate :calc_b, :boolean, expr((is_nil(id) and (not is_nil(id)))) {
            async? true
            filterable? false
        }
    }
    actions {
        default_accept [:status]
        defaults [:update, create: :*, :read]
        read :read3 {
            filter expr((is_nil(id) or (id != "a")))
            filter expr((is_nil(id) or (id != "a")))
            prepare build(sort: [id: :desc], limit: 3) {
                only_when_valid? true
            }
            description "ünïcödé"
            skip_unknown_inputs [:born]
        }
        create :create4 {
            validate match(:email, r"^a")
            upsert? false
            upsert_condition [id: "x"]
            allow_post_action_authorization? false
        }
        destroy :destroy5 {
            argument :reason, :string {
                public? true
            }
            pipe_through [:guard]
            change |changeset, _| changeset {
                only_when_valid? false
            }
            change select([:id])
            action_select [:id, :email]
        }
    }
    pipelines {
        pipeline :audit {
            change atomic_update(:born, expr((1 + 1)))
            prepare (support::stub("prepare", "World.Preparation", support::keyword(Value::list([Value::tuple([Value::atom("a"), Value::from(1)])] as [Value; 1])), &[]))
        }
        pipeline :guard {
            description "Often used"
        }
    }
    policies {
        policy {
            forbid_unless (support::stub("check", "World.Check", support::keyword(Value::list([Value::tuple([Value::atom("a"), Value::from(1)])] as [Value; 1])), &[]).check())
            forbid_if always()
        }
    }
    field_policies {
        field_policy :* {
            authorize_if always()
        }
    }
}

resource! {
    pub Broken8, name: "Broken8", domain: WorldDomain, data_layer: ::ash::data_layer::ets::Ets, notifiers: [::ash::notifier::pub_sub::PubSub];
    resource {
    }
    attributes {
        uuid_primary_key :id
        attribute :seen, :utc_datetime_usec {
            public? true
        }
        attribute :title, :string {
            constraints [max_length: 10]
        }
        attribute :title, :string {
            allow_nil? true
            public? false
            match_other_defaults? true
        }
        attribute :address, WorldAddress {
            public? true
        }
        attribute :score, :integer {
            public? true
        }
        attribute :born, :date {
            public? true
            sensitive? true
            allow_nil? false
        }
        attribute :email, WorldEmail {
            public? true
            sortable? false
        }
    }
    calculations {
        calculate :calc_a, :string, expr(if(is_nil(id), do: "a", else: "b"))
        calculate :calc_b, :string, |records, _| Ok(::std::vec![::ash::Value::Nil; records.len()]) {
            argument :suffix, :string {
                default "a text"
                constraints [min_length: 1, trim?: false]
            }
            load [:id]
            public? true
        }
    }
    actions {
        defaults [update: [], :destroy]
        action :action1, :integer {
            run (support::stub("run", "World.Action", support::keyword(Value::list([Value::tuple([Value::atom("a"), Value::from(2)])] as [Value; 1])), &[]))
            transaction? true
            touches_resources [WorldAuthor, WorldComment]
        }
        read :read2 {
            filter expr((id == "x"))
            prepare set_context(%{a: 1}) {
                only_when_valid? true
            }
        }
        destroy :address {
            accept [:score, :born]
            allow_nil_input [:born]
            metadata :token, :string
            change filter(expr((not is_nil(id))))
            soft? true
            atomic_upgrade_with nil
            transaction? true
        }
    }
    pub_sub {
        module (support::Broker)
        prefix "traced"
        delimiter "-"
        filter |notification| true
        publish :destroy3, [[:id, nil], "b"]
        publish :destroy3, [[:id, nil], "b"]
        publish :destroy3, [[:id, nil], "b"] {
            public? false
            load [:id, author: [:name]]
            dispatcher :one
        }
    }
}

resource! {
    pub Broken9, name: "Broken9", domain: WorldDomain, data_layer: ::ash::data_layer::ets::Ets, primary_read_warning?: false;
    resource {
        base_filter expr((not is_nil(id)))
        short_name :one
    }
    attributes {
        uuid_primary_key :id
        attribute :money, WorldMoney {
            public? true
        }
        attribute :status, WorldStatus {
            public? true
            description "ünïcödé"
        }
        attribute :address, WorldAddress {
            public? true
            writable? true
        }
        attribute :born, :date {
            public? true
        }
        attribute :email, WorldEmail {
            public? true
        }
        attribute :body, :string {
            public? true
            constraints [min_length: 0, trim?: false]
        }
    }
    relationships {
        has_one :first_comment, WorldComment {
            destination_attribute :a_id
            allow_forbidden_field? false
        }
        has_many :links, WorldLink {
            destination_attribute :a_id
        }
    }
    calculations {
        calculate :calc_a, :integer, expr((1 + 2)) {
            public? false
            sensitive? true
        }
        calculate :calc_c?, :auto, expr(id) {
            argument :suffix, :string
        }
    }
    actions {
        default_accept []
        read :read1 {
            pagination {
                offset? false
                keyset? true
            }
            argument :reason, :string
            prepare (support::stub("prepare", "World.Preparation", support::keyword(Value::list([] as [Value; 0])), &[]))
            modify_query |_, query| Ok(query)
            skip_unknown_inputs [:email, :status, :id]
        }
        action :action2, :map {
            run |_, _| Ok(::ash::Value::Nil)
            emit WorldSignals, :changed, phase: :after_transaction, values: [id: "x"]
        }
        update :update {
            accept [:born, :email, :status, :body]
            transaction? true
        }
    }
    changes {
        change (support::stub("change", "World.Change", support::keyword(Value::list([] as [Value; 0])), &["change"])) {
            always_atomic? true
        }
    }
}

resource! {
    pub Broken10, name: "Broken10", domain: WorldDomain, data_layer: ::ash::data_layer::ets::Ets, notifiers: [::ash::notifier::pub_sub::PubSub];
    attributes {
        uuid_primary_key :id
        attribute :seen, :utc_datetime_usec {
            public? true
            description "with \"quotes\""
            sortable? false
        }
        attribute :tags, {:array, :string} {
            default ["a", "b"]
            sensitive? true
            match_other_defaults? true
        }
        attribute :email, WorldEmail
        attribute :score, :integer {
            public? true
        }
        attribute :flag, :boolean {
            public? true
            allow_nil? true
        }
    }
    relationships {
        many_to_many :authors, WorldAuthor {
            through WorldLink
            source_attribute_on_join_resource :a_id
            destination_attribute_on_join_resource :author_id
            sortable? false
        }
        has_one :first_comment, WorldComment {
            destination_attribute :a_id
            sort :likes
            filterable? false
            authorize_read_with :filter
        }
    }
    calculations {
        calculate :calc_c?, :string, expr(if(is_nil(email), do: "a", else: "b")) {
            public? false
            filterable? true
            multitenancy :enforce
        }
    }
    aggregates {
        avg :agg_b, WorldComment, :a_id
        avg :agg_c, :comments, :likes {
            filter [id: "x"]
            join_filter :comments, expr((likes > 1))
        }
    }
    actions {
        defaults [create: :*, :destroy]
        update :update2 {
            accept [:seen, :score, :tags]
        }
    }
    preparations {
    }
    pub_sub {
        module (support::Broker)
        prefix "a:b"
        filter |notification| true
    }
}

resource! {
    pub Broken11, name: "Broken11", domain: WorldDomain, data_layer: ::ash::data_layer::ets::Ets, primary_read_warning?: false;
    attributes {
        uuid_primary_key :author
        attribute :born, :date {
            public? true
            match_other_defaults? false
        }
        attribute :tags, {:array, :string} {
            public? true
            always_select? true
        }
        attribute :count, :integer {
            public? true
            default -5
            constraints [min: -10, max: 100]
        }
        attribute :price, :decimal {
            public? true
            sensitive? false
        }
        attribute :status, WorldStatus {
            public? true
            default :nope
            sortable? false
        }
        attribute :email, WorldEmail {
            public? true
        }
    }
    relationships {
        belongs_to :author, WorldAuthor {
            violation_message "A text"
        }
        has_many :comments, WorldComment {
            destination_attribute :a_id
            filter expr((body == "a"))
            read_action_arguments %{min: 5}
            domain WorldDomain
            allow_forbidden_field? false
        }
    }
    calculations {
        calculate :calc_b, :integer, expr((1 + 2)) {
            argument :suffix, :string {
                constraints [length_count: :bytes]
            }
            sensitive? true
            authorize? true
        }
        calculate :calc_c?, :integer, |records, _| Ok(::std::vec![::ash::Value::Nil; records.len()]) {
            sensitive? false
            filterable? :simple_equality
        }
    }
    identities {
        identity :unique1, [:status] {
            pre_check_with WorldDomain
            all_tenants? false
        }
    }
    actions {
        defaults [:update]
        read :read1 {
            argument :limit, :integer {
                default 0
            }
            prepare build(load: [:id])
        }
        read :read2 {
            prepare before_action(|query, _| query)
            prepare (support::stub("prepare", "World.Preparation", support::keyword(Value::list([Value::tuple([Value::atom("a"), Value::from(1)])] as [Value; 1])), &[])) {
                only_when_valid? false
            }
            touches_resources [WorldAuthor, WorldComment]
        }
    }
    validations {
    }
}

resource! {
    pub Broken12, name: "Broken12", domain: WorldDomain, data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        uuid_primary_key :id, public?: false
        attribute :born, :date {
            public? true
        }
        attribute :body, :string {
            constraints [allow_empty?: true]
            select_by_default? false
            sortable? false
            match_other_defaults? false
        }
        attribute :code, :ci_string {
            public? true
            default "Abc"
            constraints [casing: :upper]
        }
        attribute :flag, :boolean {
            public? true
        }
        attribute :status, WorldStatus {
            public? true
            select_by_default? true
        }
    }
    relationships {
        has_one :first_comment, WorldComment {
            destination_attribute :a_id
        }
    }
    calculations {
        calculate :calc_a, :auto, expr(id) {
            argument :suffix, :string {
                default ""
                allow_expr? true
            }
            field? true
        }
        calculate :calc_c?, :string, expr(if(is_nil(id), do: "a", else: "b"))
    }
    aggregates {
        avg :agg_b, WorldComment, :a_id {
            sortable? false
        }
        count :agg_c, :comments
    }
    identities {
        identity :unique1, [:id, :born] {
            pre_check_with WorldDomain
        }
        identity :unique2, [:id, :flag] {
            pre_check_with WorldDomain
        }
    }
    actions {
        defaults [create: :*, update: :*, :destroy]
        read :read2 {
            filter expr((id == ^arg(:notes)))
            pagination {
                keyset? true
                via_data_layer? false
            }
            argument :notes, {:array, :string} {
                description "ünïcödé"
                public? true
            }
        }
        update :update3 {
            accept [:flag, :born]
            argument :min, :integer {
                sensitive? false
            }
            emit WorldSignals, :changed, phase: :after_transaction, values: [id: "x"]
            change (support::stub("change", "World.AtomicChange", support::keyword(Value::list([] as [Value; 0])), &["change", "atomic"])) {
                description "A text"
            }
            change (support::stub("change", "World.Change", support::keyword(Value::list([Value::tuple([Value::atom("a"), Value::from(0)]), Value::tuple([Value::atom("b"), Value::list([Value::tuple([Value::atom("c"), Value::atom("d")])] as [Value; 1])])] as [Value; 2])), &["change"]))
        }
        update :update4 {
            accept [:code, :flag, :status, :born]
            require_attributes [:status]
            argument :min, :integer
            change after_transaction(|_, result, _| result, prepend?: false) {
                description "with \"quotes\""
                always_atomic? false
            }
        }
    }
    preparations {
        prepare (support::stub("prepare", "World.Preparation", support::keyword(Value::list([] as [Value; 0])), &[])) {
            on [:read, :action]
        }
    }
}

resource! {
    pub Broken13, name: "Broken13", domain: WorldDomain, data_layer: ::ash::data_layer::ets::Ets, simple_notifiers: [(support::NamedNotifier("World.Notifier"))];
    attributes {
        uuid_primary_key :id
        attribute :price, :decimal {
            public? true
        }
        attribute :born, :date {
            allow_nil? true
        }
        attribute :meta, :map {
            public? true
            default %{"a" => 1}
        }
        attribute :count, :integer {
            public? true
            constraints [min: -10, max: 100]
        }
        attribute :status, WorldStatus {
            public? true
        }
        attribute :code, :ci_string {
            public? true
            constraints [casing: :upper]
            match_other_defaults? false
        }
    }
    calculations {
        calculate :calc_a, :string, expr(if(is_nil(meta), do: "a", else: "b")) {
            allow_nil? false
        }
        calculate :calc_b, :auto, expr(update2) {
            field? false
        }
    }
    identities {
        identity :unique1, [:count, :meta, :born] {
            pre_check_with WorldDomain
            where [id: "x"]
        }
        identity :unique2, [:id, :code] {
            pre_check_with WorldDomain
            message "A text"
        }
    }
    actions {
        defaults [:update]
        create :create1 {
            argument :notes, {:array, :string} {
                description "with \"quotes\""
                public? true
            }
            argument :reason, :string {
                constraints [max_length: 10]
                description "two\nlines"
                public? false
                sensitive? false
            }
            metadata :token, :string
        }
        update :update2 {
            accept []
            change load([:id])
            change (support::stub("change", "World.Change", support::keyword(Value::list([] as [Value; 0])), &["change"])) {
                only_when_valid? true
            }
            atomic_upgrade? true
        }
        read :read {
            argument :notes, {:array, :string} {
                constraints [items: [max_length: 3]]
            }
            argument :limit, :integer {
                allow_nil? true
                public? false
                sensitive? false
            }
            validate numericality(:status, greater_than: 0)
        }
    }
}

resource! {
    pub Broken14, name: "Broken14", domain: WorldDomain, data_layer: ::ash::data_layer::simple::Simple;
    attributes {
        uuid_primary_key :id
        attribute :code, :ci_string {
            public? true
            default "Abc"
        }
        attribute :score, :integer {
            default -5
            public? false
            filterable? true
        }
        attribute :count, :integer {
            public? true
            sortable? false
        }
        attribute :seen, :utc_datetime_usec {
            public? true
        }
        attribute :email, WorldEmail {
            public? true
        }
        attribute :born, :date {
            public? true
            filterable? :simple_equality
        }
        attribute :address, WorldAddress {
            always_select? false
            allow_nil? true
        }
        timestamps()
    }
    relationships {
        has_one :first_comment, WorldComment {
            destination_attribute :a_id
        }
    }
    calculations {
        calculate :calc_a, :boolean, expr((is_nil(id) and (not is_nil(id))))
    }
    actions {
        default_accept [:email]
        defaults [update: :*, :destroy]
        action :action1, :map {
            run |_, _| Ok(::ash::Value::Nil)
            argument :notes, {:array, :string} {
                sensitive? false
            }
            prepare set_context(%{a: 1}) {
                only_when_valid? false
            }
        }
        read :calc_a {
            filter expr((is_nil(id) or (id != "a")))
            prepare (support::stub("prepare", "World.Preparation", support::keyword(Value::list([] as [Value; 0])), &[])) {
                only_when_valid? true
            }
            multitenancy :allow_global
            touches_resources [WorldAuthor, WorldComment]
        }
        destroy :destroy3 {
            accept [:seen, :address]
            argument :reason, :string
            argument :min, :integer {
                public? true
            }
            metadata :token, :string {
                description "ünïcödé"
            }
            validate attribute_does_not_equal(:address, "x")
        }
    }
    preparations {
    }
    pipelines {
        pipeline :audit {
            change prevent_change(:calc_a)
        }
        pipeline :guard {
            change (support::stub("change", "World.Change", support::keyword(Value::list([] as [Value; 0])), &["change"]))
            validate present(:address)
            prepare (support::stub("prepare", "World.Preparation", support::keyword(Value::list([] as [Value; 0])), &[]))
        }
    }
}

resource! {
    pub Broken15, name: "Broken15", data_layer: :embedded, authorizers: [::ash::policy::PolicyAuthorizer];
    attributes {
        attribute :born, :date {
            default "2024-02-29"
            allow_nil? false
        }
        attribute :flag, :boolean {
            public? false
            sortable? false
        }
        attribute :body, :string {
            public? true
        }
        attribute :reason, :map {
            public? true
        }
    }
    relationships {
        belongs_to :author, WorldAuthor {
            source_attribute :writer_id
            attribute_public? false
            filterable? true
            authorize_read_with :error
        }
        has_one :first_comment, WorldComment {
            destination_attribute :a_id
            sort :likes
            from_many? false
            violation_message "ünïcödé"
        }
    }
    calculations {
        calculate :calc_b, :auto, expr(is_nil(id))
    }
    actions {
        default_accept :*
        defaults [:destroy]
        action :action1, {:array, :string} {
            run (support::stub("run", "World.Action", support::keyword(Value::list([Value::tuple([Value::atom("a"), Value::from(1)])] as [Value; 1])), &[]))
        }
        destroy :destroy3 {
            accept [:flag, :meta, :body]
            argument :reason, :string
            change before_transaction(|changeset, _| Ok(changeset)) {
                description "two\nlines"
            }
            require_atomic? true
            transaction? false
        }
    }
    policies {
        bypass always() {
            description "two\nlines"
            access_type :filter
            authorize_if relates_to_actor_via(:nothing)
            forbid_unless expr((id == ^actor(:id)))
            authorize_unless never()
        }
        policy [context_equals(:a, 2), (support::stub("check", "World.Check", support::keyword(Value::list([] as [Value; 0])), &[]).check())] {
            authorize_unless always()
            authorize_if (support::stub("check", "World.Check", support::keyword(Value::list([Value::tuple([Value::atom("a"), Value::from(1)])] as [Value; 1])), &[]).check())
        }
    }
    field_policies {
        field_policy [:body] {
            authorize_if changing_attributes([:meta])
        }
        field_policy :* {
            authorize_if always()
        }
    }
}

resource! {
    pub Broken16, name: "Broken16", domain: WorldDomain, data_layer: ::ash::data_layer::ets::Ets;
    resource {
        short_name :one
        plural_name :other
    }
    attributes {
        uuid_primary_key :id
        attribute :email, WorldEmail {
            default "a@b"
            public? false
            filterable? false
        }
        attribute :money, WorldMoney {
            public? true
            writable? false
            sortable? true
        }
        attribute :count, :integer {
            public? true
            default -5
        }
        attribute :body, :string {
            public? true
        }
        attribute :flag, :boolean {
            public? true
            select_by_default? false
        }
        attribute :title, :string {
            public? true
        }
        attribute :part, :integer, primary_key?: true, allow_nil?: false
    }
    relationships {
        has_many :comments, WorldComment {
            destination_attribute :a_id
        }
    }
    aggregates {
        exists :agg_a, :comments {
            filter expr((not is_nil(id)))
            description "with \"quotes\""
        }
    }
    actions {
        defaults [update: [], :read]
        destroy :destroy1 {
            accept [:email, :flag, :title, :money]
            argument :reason, :string {
                constraints [match: r"^a/b$"]
            }
            argument :notes, {:array, :string}
            validate all([present(:email), (support::stub("validate", "World.Validation", support::keyword(Value::list([] as [Value; 0])), &["validate"]))])
            validate action_is(:create) {
                message "A text"
            }
            delay_global_validations? true
            notifiers [(support::NamedNotifier("World.Notifier"))]
        }
        create :create {
            accept [:title]
            argument :reason, :string {
                constraints [max_length: 10]
            }
            argument :limit, :integer {
                default "7"
                constraints [min: -10, max: 0]
                public? true
            }
            change set_new_attribute(:body, nil)
            change cascade_destroy(:comments, after_action?: false)
            argument :reason, :string {
                constraints [max_length: 10]
            }
        }
        create :create3 {
            accept [:flag, :count, :email, :title]
            error_handler |_, error| error
        }
        destroy :destroy4 {
            accept [:body, :money, :title, :flag]
            metadata :token, :string {
                allow_nil? true
            }
            delay_global_validations? true
            skip_global_validations? false
        }
        destroy :destroy5 {
            argument :reason, :string
            argument :min, :integer {
                description "ünïcödé"
                sensitive? true
            }
            emit WorldSignals, :created
        }
    }
}

resource! {
    pub Broken17, name: "Broken17", domain: WorldDomain, data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        uuid_v7_primary_key :id
        attribute :code, :ci_string {
            public? true
        }
        attribute :seen, :utc_datetime_usec {
            default ::ash::Value::now
            select_by_default? false
            always_select? false
        }
        attribute :body, :string {
            public? false
            always_select? false
            filterable? false
        }
        attribute :status, WorldStatus {
            public? true
        }
    }
    actions {
        defaults [create: :*, update: []]
        update :update1 {
            accept [:status, :body]
            argument :notes, {:array, :string}
            skip_unknown_inputs []
        }
        action :action3 {
            run (support::stub("run", "World.Action", support::keyword(Value::list([Value::tuple([Value::atom("a"), Value::from(1)])] as [Value; 1])), &[]))
            argument :reason, :string {
                default ""
                constraints [match: r"^a/b$"]
                allow_nil? true
            }
        }
        destroy :destroy4 {
            accept []
            argument :min, :integer {
                allow_nil? true
            }
            validate confirm(:code, :status) {
                message "ünïcödé"
                description "with \"quotes\""
                always_atomic? false
            }
            minimum_bulk_strategy :atomic
            description "two\nlines"
        }
    }
}

resource! {
    pub Broken18, name: "Broken18", domain: WorldDomain, data_layer: ::ash::data_layer::ets::Ets;
    resource {
        plural_name :other
    }
    ets {
    }
    attributes {
        uuid_primary_key :id
        attribute :count, :integer {
            public? true
        }
        attribute :status, WorldStatus {
            public? true
            writable? false
        }
    }
    calculations {
        calculate :calc_a, :string, expr(if(is_nil(id), do: "a", else: "b")) {
            argument :suffix, :date {
                constraints [length_count: :bytes]
                allow_expr? true
            }
            load [:id]
        }
    }
    actions {
        default_accept :*
        defaults [:update]
        create :create4 {
            upsert? true
            upsert_identity :unique1
            argument :limit, :integer {
                default 0
                description "A text"
                sensitive? true
            }
            pipe_through [:guard]
            validate present(:count) {
                before_action? true
            }
            upsert_condition expr((is_nil(id) or (status != "a")))
            action_select []
        }
    }
    pipelines {
        pipeline :guard {
            change (support::stub("change", "World.Change", support::keyword(Value::list([] as [Value; 0])), &["change"]))
        }
        pipeline :audit {
            description "Often used"
            change debug_log(:here)
            validate byte_size(:count, max: 5)
        }
    }
}

resource! {
    pub Broken19, name: "Broken19", domain: WorldDomain, data_layer: ::ash::data_layer::ets::Ets;
    resource {
        require_primary_key? false
    }
    attributes {
        uuid_primary_key :id
        attribute :count, :integer {
            public? true
            allow_nil? false
        }
        attribute :price, :decimal {
            public? true
            default "1.50"
        }
        attribute :body, :string {
            public? true
        }
        attribute :email, WorldEmail {
            public? true
        }
        attribute :part, :integer, primary_key?: true, allow_nil?: false
    }
    calculations {
        calculate :calc_a, :string, expr((id <> ^arg(:suffix))) {
            argument :min, :string {
                default "a text"
            }
            load [:id]
            sensitive? false
            field? true
        }
    }
    identities {
        identity :unique1, [:body] {
            pre_check_with WorldDomain
            nils_distinct? true
        }
        identity :min, [:body, :id] {
            pre_check_with WorldDomain
        }
    }
    actions {
        destroy :destroy1 {
            accept [:count, :price]
            argument :reason, :string {
                default "a text"
                constraints [length_count: :bytes]
            }
            metadata :token, :string {
                constraints [allow_empty?: true]
                allow_nil? true
            }
            change set_new_attribute(:count, nil) {
                description "A text"
            }
            change (support::stub("change", "World.AtomicChange", support::keyword(Value::list([] as [Value; 0])), &["change", "atomic"]))
            change select([:id]) {
                only_when_valid? true
            }
            transaction? true
            skip_unknown_inputs [:body, :price, :count]
        }
        create :create2 {
            accept []
            argument :reason, :string {
                allow_nil? false
                sensitive? false
            }
            change (support::stub("change", "World.Change", support::keyword(Value::list([Value::tuple([Value::atom("a"), Value::from(1)]), Value::tuple([Value::atom("b"), Value::list([Value::tuple([Value::atom("c"), Value::atom("d")])] as [Value; 1])])] as [Value; 2])), &["change"]))
            upsert? true
            description "ünïcödé"
            transaction? true
            public? true
        }
        destroy :destroy {
            accept [:body, :price, :email]
            argument :min, :integer {
                default -5
                public? true
            }
            change ensure_selected([:id])
            description "ünïcödé"
            public? false
            notifiers [(support::NamedNotifier("World.Notifier"))]
        }
    }
    validations {
        validate argument_in(:nothing, [1]) {
            where [argument_in(:nothing, [1])]
            always_atomic? true
        }
        validate argument_equals(:nothing, 1)
    }
    pipelines {
        pipeline :guard {
            description "Often used"
            change (support::stub("change", "World.AtomicChange", support::keyword(Value::list([] as [Value; 0])), &["change", "atomic"]))
        }
        pipeline :audit {
            validate (support::stub("validate", "World.Validation", support::keyword(Value::list([] as [Value; 0])), &["validate"]))
            prepare build(load: [:id])
        }
    }
}

resource! {
    pub Broken20, name: "Broken20", domain: WorldDomain, data_layer: ::ash::data_layer::ets::Ets, simple_notifiers: [(support::NamedNotifier("World.Notifier"))];
    attributes {
        uuid_primary_key :id
        attribute :meta, :map {
            public? true
            constraints [fields: [a: [type: :integer, allow_nil?: false], b: [type: {:array, :string}, constraints: [min_length: 1000]]]]
        }
        attribute :body, :string {
            public? true
            sortable? false
        }
        attribute :email, WorldEmail {
            select_by_default? true
            sortable? true
        }
        attribute :status, WorldStatus {
            public? true
            select_by_default? false
        }
        attribute :title, :string
        attribute :count, :integer
    }
    calculations {
        calculate :calc_b, :string, |records, _| Ok(::std::vec![::ash::Value::Nil; records.len()])
        calculate :calc_a, :auto, expr(id) {
            filterable? true
        }
    }
    identities {
        identity :unique2, [:email] {
            pre_check_with WorldDomain
            eager_check? true
            pre_check? true
        }
    }
    actions {
        default_accept [:body]
        create :create2 {
            accept [:email, :body]
            change set_attribute(:email, nil)
        }
        update :update3 {
            argument :limit, :integer
            argument :reason, :string {
                public? false
            }
            change debug_log(:here) {
                description "with \"quotes\""
            }
            require_atomic? false
            notifiers [(support::NamedNotifier("World.Notifier"))]
        }
        create :create4 {
            accept []
            change (support::stub("change", "World.Change", support::keyword(Value::list([] as [Value; 0])), &["change"]))
            allow_post_action_authorization? false
            description "with \"quotes\""
            public? false
            skip_global_validations? true
        }
        update :update5
    }
    preparations {
        prepare before_action(|query, _| query) {
            where [all([present(:email), (support::stub("validate", "World.Validation", support::keyword(Value::list([] as [Value; 0])), &["validate"]))])]
        }
    }
}

resource! {
    pub Broken21, name: "Broken21", domain: WorldDomain, data_layer: ::ash::data_layer::ets::Ets, notifiers: [::ash::notifier::pub_sub::PubSub];
    resource {
        inspect_private_fields? true
        plural_name :one
        require_primary_key? false
    }
    ets {
        private? false
    }
    attributes {
        attribute :id, :string, primary_key?: true, allow_nil?: false, public?: true
        attribute :count, :integer {
            public? true
            default "7"
            allow_nil? false
            filterable? true
        }
        attribute :meta, :map {
            public? true
            default %{"a" => 1}
        }
        attribute :price, :decimal {
            description "two\nlines"
            writable? false
        }
        attribute :count, :integer {
            public? true
            default "7"
            allow_nil? false
            filterable? true
        }
    }
    relationships {
        has_many :links, WorldLink {
            destination_attribute :a_id
        }
        has_one :first_comment, WorldComment {
            destination_attribute :a_id
            offset 27
        }
        belongs_to :author, WorldAuthor {
            relationship_context %{"a" => [1, 2]}
            public? false
            read_action_arguments %{min: 5}
            authorize_read_with :error
        }
    }
    calculations {
        calculate :calc_c?, :integer, expr((1 + 2)) {
            authorize? false
        }
    }
    identities {
        identity :unique1, [:price] {
            pre_check_with WorldDomain
            eager_check_with WorldDomain
        }
        identity :unique2, [:min, :price]
    }
    actions {
        defaults [:destroy, :update]
        read :read1 {
            metadata :token, :string {
                description "two\nlines"
            }
            validate numericality(:count, greater_than: 0)
            prepare (support::stub("prepare", "World.Preparation", support::keyword(Value::list([Value::tuple([Value::atom("a"), Value::from(1)])] as [Value; 1])), &[]))
            timeout 5000
        }
        create :create {
            accept [:meta, :price]
            allow_nil_input [:price]
        }
        read :read5 {
            argument :reason, :string {
                default " x "
                sensitive? false
            }
            argument :nothing, :integer
        }
    }
    changes {
        change filter(expr((not is_nil(id))))
        change |changeset, _| changeset
    }
    pub_sub {
        module (support::Broker)
        transform |notification| ::ash::Value::Nil
        broadcast_type :notification
        publish :create, ["a", :_tenant] {
            transform :calc_c?
            event "an_event"
        }
        publish_all :create, "topic" {
            load [:id]
        }
    }
}

resource! {
    pub Broken22, name: "Broken22", domain: WorldDomain, data_layer: ::ash::data_layer::ets::Ets, authorizers: [::ash::policy::PolicyAuthorizer];
    attributes {
        uuid_primary_key :id {
            writable? true
        }
        attribute :seen, :utc_datetime_usec {
            public? true
            sensitive? true
            writable? true
        }
        attribute :price, :decimal {
            public? true
            default 2
            sensitive? false
        }
        attribute :count, :integer {
            public? true
        }
        attribute :body, :string {
            public? true
            default " x "
            writable? false
        }
        attribute :code, :ci_string {
            public? true
        }
        attribute :score, :integer
        attribute :tags, {:array, :string} {
            public? true
            default []
        }
    }
    calculations {
        calculate :calc_b, :string, |records, _| Ok(::std::vec![::ash::Value::Nil; records.len()]) {
            argument :suffix, :string {
                default " x "
                constraints [length_count: :bytes]
            }
        }
        calculate :price, :string, expr(suffix)
    }
    actions {
        read :read {
            pagination {
                offset? true
                required? true
            }
            argument :reason, :string {
                default "a text"
                constraints [allow_empty?: true]
                description "A text"
            }
            argument :min, :integer {
                sensitive? false
            }
            get? true
            modify_query |_, query| Ok(query)
            public? true
        }
        action :run5, WorldStatus {
            run (support::stub("run", "World.Action", support::keyword(Value::list([] as [Value; 0])), &[]))
            argument :notes, {:array, :string} {
                default []
                constraints [items: [max_length: 3]]
            }
            prepare (support::stub("prepare", "World.Preparation", support::keyword(Value::list([] as [Value; 0])), &[])) {
                where [argument_equals(:notes, 1), string_length(:code, min: 1, max: 5)]
            }
            transaction? true
        }
    }
    policies {
        policy {
            description "ünïcödé"
            authorize_if context_equals(:a, 2)
            authorize_unless always()
        }
        bypass always() {
            authorize_if (support::stub("check", "World.Check", support::keyword(Value::list([] as [Value; 0])), &[]).check())
            authorize_if selecting(:count)
            forbid_if (support::stub("check", "World.Check", support::keyword(Value::list([] as [Value; 0])), &[]).check())
            authorize_unless action(:read)
        }
    }
}

resource! {
    pub Broken23, name: "Broken23", domain: WorldDomain, data_layer: ::ash::data_layer::simple::Simple, notifiers: [::ash::notifier::pub_sub::PubSub, (support::NamedNotifier("World.Notifier"))];
    attributes {
        uuid_primary_key :id
        attribute :code, :ci_string {
            select_by_default? true
        }
        attribute :code, :date
        attribute :count, :integer {
            public? true
        }
        attribute :score, :integer {
            public? true
            select_by_default? true
            writable? true
        }
        attribute :flag, :boolean {
            public? true
        }
        attribute :title, :string {
            public? true
            default "a text"
            filterable? true
        }
        attribute :money, WorldMoney {
            public? true
        }
    }
    relationships {
        belongs_to :author, WorldAuthor {
            public? true
            sortable? true
        }
    }
    calculations {
        calculate :calc_c?, :auto, expr(is_nil(id)) {
            sensitive? false
            allow_nil? true
        }
        calculate :calc_a, :string, expr((id <> ^arg(:suffix))) {
            argument :suffix, :string {
                default " x "
                allow_nil? false
            }
            multitenancy :bypass_all
        }
    }
    actions {
        default_accept :*
        defaults [:update, :create]
        update :update1 {
            accept [:flag]
            argument :notes, {:array, :string}
            emit WorldSignals, :changed, phase: :after_transaction, values: [id: "x"]
            change select([:id])
            description "two\nlines"
            transaction? false
        }
        read :read4 {
            filter [id: "x"]
            filter expr((not is_nil(id)))
            transaction? true
        }
        destroy :destroy5 {
            accept [:title, :code]
            manual (support::stub("manual", "World.ManualDestroy", support::keyword(Value::list([Value::tuple([Value::atom("a"), Value::from(1)])] as [Value; 1])), &[]))
        }
        update :update1 {
            accept [:flag]
            argument :notes, {:array, :string}
            emit WorldSignals, :changed, phase: :after_transaction, values: [id: "x"]
            change select([:id])
            description "two\nlines"
            transaction? false
        }
    }
    preparations {
        prepare build(sort: [id: :desc], limit: 3)
    }
    multitenancy {
        attribute :born
    }
    pub_sub {
        module (support::Broker)
        prefix "-"
        delimiter "traced"
        publish_all :destroy, ["a", :_tenant] {
            load [:id, author: [:name]]
        }
    }
}

resource! {
    pub Broken24, name: "Broken24", domain: WorldDomain, data_layer: ::ash::data_layer::ets::Ets, notifiers: [::ash::notifier::pub_sub::PubSub];
    attributes {
        uuid_primary_key :id
        attribute :flag, :boolean {
            public? true
            writable? false
        }
        attribute :email, WorldEmail
        attribute :comments, :map {
            public? true
        }
        attribute :born, :date {
            public? true
            allow_nil? true
        }
        attribute :address, WorldAddress {
            public? true
            description "ünïcödé"
        }
        timestamps()
        update_timestamp :touched_at, type: :utc_datetime
    }
    relationships {
        has_many :comments, WorldComment {
            destination_attribute :a_id
            temporal_keys {:valid_at, nil}
            read_action_arguments %{min: 5}
        }
        many_to_many :authors, WorldAuthor {
            through WorldLink
            source_attribute_on_join_resource :a_id
            destination_attribute_on_join_resource :author_id
            relationship_context %{a: 1}
        }
        has_many :links, WorldLink {
            destination_attribute :a_id
            temporal_keys {:valid_at, nil}
        }
    }
    aggregates {
        first :agg_c, [:comments, :author], :age {
            read_action :read
        }
    }
    identities {
        identity :unique1, [:meta, :email] {
            pre_check_with WorldDomain
            nils_distinct? false
            pre_check? false
        }
    }
    actions {
        default_accept [:address, :email]
        defaults [:read, :destroy, update: :*, :create]
        destroy :destroy2 {
            accept [:address]
            emit WorldSignals, :changed, phase: :after_transaction, dynamic?: true
            validate one_of(:born, [:a, :b])
        }
    }
    pipelines {
        pipeline :audit {
            change set_attribute(:born, nil)
            validate (support::stub("validate", "World.Validation", support::keyword(Value::list([] as [Value; 0])), &["validate"]))
        }
        pipeline :guard {
            change optimistic_lock(:address)
            validate one_of(:flag, [:a, :b])
        }
    }
    temporal {
        strategy :context
        attribute :valid_at
    }
    pub_sub {
        module (support::Broker)
        prefix "a:b"
        publish_all :destroy, ["x", ["y", :_pkey]] {
            event "an_event"
        }
        publish_all :update, "topic" {
            dispatcher :other
        }
    }
}

resource! {
    pub Broken25, name: "Broken25", domain: WorldDomain, data_layer: ::ash::data_layer::ets::Ets, authorizers: [::ash::policy::PolicyAuthorizer];
    attributes {
        uuid_primary_key :id
        attribute :status, WorldStatus {
            match_other_defaults? true
        }
        attribute :reason, :string {
            public? true
        }
        attribute :address, WorldAddress {
            public? true
        }
        attribute :code, :ci_string {
            public? true
        }
        attribute :tags, {:array, :string} {
            default []
            sensitive? false
            filterable? true
        }
        attribute :flag, :boolean {
            public? true
            select_by_default? true
            filterable? true
        }
        attribute :score, :integer {
            public? true
            sensitive? true
            always_select? true
        }
        timestamps()
    }
    calculations {
        calculate :calc_c?, :auto, expr((1 + 0))
        calculate :calc_b, :auto, expr((1 + 2)) {
            argument :suffix, :string {
                default " x "
                allow_expr? true
            }
            sensitive? true
            field? true
        }
    }
    actions {
        defaults [update: [], :read, :destroy]
        update :update1 {
            accept [:code, :body, :status]
            argument :min, :integer {
                constraints [min: -10, max: 100]
            }
            argument :notes, {:array, :string} {
                constraints [nil_items?: true]
                sensitive? false
            }
            metadata :token, :string {
                constraints [min_length: 1, trim?: false]
            }
        }
        read :read3 {
            argument :reason, :string {
                default "a text"
            }
            argument :min, :integer {
                public? false
            }
            validate attribute_does_not_equal(:tags, "x") {
                only_when_valid? false
            }
            primary? false
        }
        create :create4 {
            accept [:flag, :code]
            manual (support::stub("manual", "World.ManualCreate", support::keyword(Value::list([] as [Value; 0])), &[]))
            argument :min, :integer {
                default -5
                public? true
            }
            change |changeset, _| changeset
            return_skipped_upsert? false
        }
        update :update5 {
            change select([:id])
            change atomic_update(:body, expr((1 + 1))) {
                always_atomic? true
            }
            atomic_upgrade? false
            primary? false
        }
    }
    policies {
        policy changing_attributes([:score]) {
            error_message |_, _| ::std::string::String::new()
            forbid_if action_type([:read, :create])
            forbid_unless accessing_from(WorldAuthor, :comments)
            forbid_unless (support::stub("check", "World.Check", support::keyword(Value::list([] as [Value; 0])), &[]).check())
        }
        bypass always() {
            authorize_if selecting(:flag)
            authorize_if actor_attribute_equals(:admin, true)
            forbid_if selecting(:tags)
            authorize_if always()
        }
        policy {
            description "two\nlines"
            error_message |_, _| ::std::string::String::new()
            forbid_if selecting(:code)
            forbid_unless always()
        }
        policy_group never() {
            policy [actor_present(), accessing_from(WorldAuthor, :comments)] {
                forbid_if actor_attribute_equals(:admin, true)
                forbid_if actor_attribute_equals(:admin, true)
                forbid_if action(:read3)
            }
            policy always() {
                authorize_if (support::stub("check", "World.Check", support::keyword(Value::list([] as [Value; 0])), &[]).check())
                authorize_unless action(:update5)
                forbid_unless (support::stub("check", "World.Check", support::keyword(Value::list([Value::tuple([Value::atom("a"), Value::from(1)])] as [Value; 1])), &[]).check())
            }
        }
    }
    field_policies {
        field_policy :* {
            authorize_if always()
        }
    }
}

resource! {
    pub Broken26, name: "Broken26", domain: WorldDomain, data_layer: ::ash::data_layer::ets::Ets, authorizers: [::ash::policy::PolicyAuthorizer], primary_read_warning?: false;
    resource {
        default_context %{a: 1, b: %{c: "d"}}
        plural_name :one
    }
    attributes {
        uuid_primary_key :id
        attribute :status, WorldStatus {
            public? true
            default :nope
            select_by_default? false
            always_select? true
        }
        attribute :address, WorldAddress {
            select_by_default? true
        }
    }
    relationships {
        has_many :comments, WorldComment {
            destination_attribute :a_id
        }
    }
    identities {
        identity :unique1, [:address, :status] {
            eager_check? true
        }
    }
    actions {
        defaults [:destroy, :update, :read]
        destroy :destroy1 {
            accept [:unique1, :address]
            metadata :token, :string {
                description "ünïcödé"
            }
            minimum_bulk_strategy :atomic_batches
            primary? false
            error_handler |_, error| error
        }
        destroy :destroy2 {
            accept []
            change optimistic_lock(:status) {
                description "ünïcödé"
            }
            emit WorldSignals, :changed, phase: :after_transaction, values: [id: "x"]
            atomic_upgrade_with :read
        }
        create :create {
            accept [:status, :address]
            argument :limit, :integer
            change after_action(|_, record, _| Ok(record))
            delay_global_validations? false
        }
    }
    preparations {
    }
    pipelines {
        pipeline :guard {
            change cascade_destroy(:comments, after_action?: false)
            prepare (support::stub("prepare", "World.Preparation", support::keyword(Value::list([Value::tuple([Value::atom("a"), Value::from(1)])] as [Value; 1])), &[]))
        }
        pipeline :audit {
            change cascade_destroy(:comments, after_action?: false)
        }
    }
    policies {
        policy [actor_attribute_equals(:admin, true), (support::stub("check", "World.Check", support::keyword(Value::list([Value::tuple([Value::atom("a"), Value::from(1)])] as [Value; 1])), &[]).check())] {
            access_type :filter
            authorize_if actor_attribute_equals(:admin, true)
            authorize_unless relates_to_actor_via(:comments)
            authorize_unless accessing_from(WorldAuthor, :comments)
        }
        policy accessing_from(WorldAuthor, :comments) {
            authorize_unless actor_present()
            authorize_if (support::stub("check", "World.Check", support::keyword(Value::list([] as [Value; 0])), &[]).check())
        }
        policy [relates_to_actor_via(:comments), context_equals(:a, 1)] {
            authorize_if action(:destroy2)
            authorize_unless context_equals(:a, 1)
        }
        policy_group relates_to_actor_via(:comments) {
            policy {
                description "ünïcödé"
                forbid_unless expr((id == ^actor(:id)))
            }
            policy always() {
                authorize_if never()
                forbid_if always()
            }
        }
    }
}

resource! {
    pub Broken27, name: "Broken27", domain: WorldDomain, data_layer: ::ash::data_layer::ets::Ets;
    ets {
    }
    attributes {
        uuid_primary_key :id
        attribute :price, :decimal
        attribute :score, :integer {
            public? true
            default -5
            writable? true
            sortable? false
        }
        attribute :tags, {:array, :string} {
            public? true
        }
        attribute :code, :ci_string {
            public? true
            sensitive? false
        }
        attribute :money, WorldMoney {
            public? true
        }
        attribute :address, WorldAddress {
            public? true
            select_by_default? false
            sortable? false
        }
    }
    relationships {
        has_one :first_comment, WorldComment {
            destination_attribute :a_id
            relationship_context %{"a" => [1, 2]}
            read_action_arguments %{min: 5}
        }
    }
    actions {
        default_accept :*
        defaults [update: [], :create]
        destroy :destroy {
            argument :min, :integer
            change set_attribute(:code, nil)
            description "two\nlines"
            skip_global_validations? true
        }
        create :create1 {
            accept []
            argument :notes, {:array, :string}
            argument :min, :integer {
                constraints [min: -10, max: 100]
            }
            change after_action(|_, record, _| Ok(record)) {
                always_atomic? false
            }
            multitenancy :bypass
            touches_resources [WorldAuthor]
        }
    }
}

resource! {
    pub Broken28, name: "Broken28", domain: WorldDomain, data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        attribute :id, :string, primary_key?: true, allow_nil?: false, public?: true
        attribute :count, :integer {
            default 0
            writable? false
            sortable? false
        }
        attribute :status, WorldStatus
        attribute :tags, {:array, :string} {
            public? true
            default ["a", "b"]
            constraints [items: [max_length: 3]]
        }
        attribute :id, :string, primary_key?: true, allow_nil?: false, public?: true
    }
    calculations {
        calculate :calc_a, :boolean, expr((is_nil(id) and (not is_nil(id)))) {
            sensitive? true
        }
        calculate :calc_c?, :string, expr(id)
    }
    identities {
        identity :unique1, [:id, :status]
        identity :unique2, [:id, :unique1] {
            pre_check_with WorldDomain
            where expr((is_nil(id) or (id != "a")))
        }
    }
    actions {
        defaults [update: :*, :destroy]
        action :action1, {:array, :string} {
            run (support::stub("run", "World.Action", support::keyword(Value::list([Value::tuple([Value::atom("a"), Value::from(1)])] as [Value; 1])), &[]))
            emit WorldSignals, :created
        }
        read :read {
            get_by :status
            pagination {
                keyset? true
            }
            argument :min, :integer {
                constraints [min: -10, max: 100]
            }
            prepare after_action(|_, records, _| Ok(records))
        }
        destroy :destroy3 {
            accept [:status, :tags, :count]
            require_attributes [:count]
            argument :min, :integer {
                sensitive? true
            }
            argument :notes, {:array, :string}
            action_select [:count, :id, :status]
        }
        update :update5 {
            argument :notes, {:array, :string} {
                constraints [remove_nil_items?: true, max_length: 4]
                allow_nil? false
            }
            argument :reason, :string {
                description "A text"
            }
            change set_new_attribute(:count, nil)
            skip_unknown_inputs []
        }
    }
    changes {
        change get_and_lock_for_update()
        change load([:id])
    }
    validations {
        validate any([present(:count), changing(:count)]) {
            on [:update, :action, :read]
        }
    }
    multitenancy {
        attribute :tags
    }
}

resource! {
    pub Broken29, name: "Broken29", domain: WorldDomain, data_layer: ::ash::data_layer::ets::Ets;
    ets {
    }
    attributes {
        integer_primary_key :id
        attribute :email, WorldEmail {
            sensitive? true
        }
        attribute :calc_c?, :ci_string {
            public? true
        }
    }
    calculations {
        calculate :calc_c?, :string, |records, _| Ok(::std::vec![::ash::Value::Nil; records.len()])
    }
    actions {
        read :read1 {
            get_by :nothing
            filter expr((id == ^arg(:reason)))
            argument :reason, :string {
                default " x "
                sensitive? true
            }
            prepare (support::stub("prepare", "World.Preparation", support::keyword(Value::list([Value::tuple([Value::atom("a"), Value::from(0)])] as [Value; 1])), &[]))
            touches_resources [WorldAuthor]
        }
        action :action4, :string {
            run (support::stub("run", "World.Action", support::keyword(Value::list([] as [Value; 0])), &[]))
            allow_nil? true
            argument :min, :integer {
                default -5
            }
            argument :reason, :string {
                constraints [min_length: 1, trim?: false]
            }
            error_handler |_, error| error
        }
        read :read5 {
            argument :reason, :string
            argument :notes, {:array, :string} {
                default []
            }
            metadata :token, :string
            prepare (support::stub("prepare", "World.Preparation", support::keyword(Value::list([] as [Value; 0])), &[]))
        }
    }
}

resource! {
    pub Broken30, name: "Broken30", domain: WorldDomain, data_layer: ::ash::data_layer::ets::Ets;
    resource {
        default_context %{a: 1, b: %{c: "d"}}
        inspect_private_fields? false
    }
    attributes {
        uuid_primary_key :id
        attribute :count, :integer {
            public? true
            always_select? true
        }
        attribute :status, WorldStatus {
            public? true
        }
        attribute :title, :string {
            public? true
        }
        attribute :title, :decimal {
            public? true
            default "1.50"
            always_select? true
        }
        attribute :body, :string {
            public? true
            default " x "
            constraints [allow_empty?: true]
            always_select? false
        }
        attribute :tags, {:array, :string} {
            public? true
        }
        attribute :address, WorldAddress {
            public? true
            description "A text"
        }
    }
    calculations {
        calculate :calc_b, :integer, (support::stub("calculate", "World.Calculation", support::keyword(Value::list([Value::tuple([Value::atom("a"), Value::from(1)]), Value::tuple([Value::atom("b"), Value::str("c")])] as [Value; 2])), &["calculate"]))
    }
    identities {
        identity :unique1, [:tags, :id] {
            pre_check_with WorldDomain
            eager_check_with WorldDomain
            description "ünïcödé"
            all_tenants? false
        }
    }
    actions {
        default_accept [:count]
        defaults [update: [], create: :*, :destroy]
        action :action1, :integer {
            run |_, _| Ok(::ash::Value::Nil)
            prepare (support::stub("prepare", "World.Preparation", support::keyword(Value::list([] as [Value; 0])), &[]))
        }
    }
}

resource! {
    pub Broken31, name: "Broken31", domain: WorldDomain, data_layer: ::ash::data_layer::ets::Ets;
    ets {
        transaction_group :a_group
    }
    attributes {
        uuid_primary_key :id {
            writable? true
        }
        attribute :money, WorldMoney
        attribute :title, :string {
            public? true
            filterable? false
        }
        attribute :born, :date {
            sensitive? true
            allow_nil? false
        }
        attribute :code, :ci_string {
            public? true
            writable? false
        }
        attribute :tags, {:array, :string} {
            public? true
            writable? false
        }
        timestamps()
    }
    relationships {
        belongs_to :author, WorldAuthor {
            primary_key? true
        }
    }
    identities {
        identity :unique1, [:id, :tags, :born] {
            where expr((not is_nil(code)))
            message "A text"
        }
    }
    actions {
        default_accept :*
        defaults [update: []]
        update :update1 {
            accept [:tags]
            argument :min, :integer
            change optimistic_lock(:money) {
                description "ünïcödé"
                always_atomic? true
            }
        }
        create :create2 {
            accept [:money, :tags, :born, :code]
            argument :limit, :integer {
                description "with \"quotes\""
            }
            multitenancy :bypass
            primary? false
        }
        update :update5 {
            accept [:tags, :notes]
            argument :min, :integer
            argument :notes, {:array, :string}
            description "A text"
        }
    }
}

resource! {
    pub Broken32, name: "Broken32", domain: WorldDomain, data_layer: ::ash::data_layer::simple::Simple, notifiers: [::ash::notifier::pub_sub::PubSub, (support::NamedNotifier("World.Notifier"))];
    resource {
    }
    attributes {
        attribute :nothing, :string, primary_key?: true, allow_nil?: false, public?: true
        attribute :seen, :utc_datetime_usec {
            public? true
            default ::ash::Value::now
            update_default ::ash::Value::now
            match_other_defaults? true
        }
        attribute :email, WorldEmail {
            public? true
            default "wrong"
            filterable? false
        }
    }
    relationships {
        many_to_many :authors, WorldAuthor {
            through WorldLink
            source_attribute_on_join_resource :a_id
            destination_attribute_on_join_resource :author_id
        }
        belongs_to :author, WorldAuthor {
            validate_destination_attribute? false
        }
    }
    calculations {
        calculate :calc_a, :auto, expr(id)
        calculate :calc_b, :string, expr(id) {
            argument :suffix, :string {
                default ""
                constraints [min_length: 1, trim?: false]
            }
            sortable? false
            argument :suffix, :string {
                default ""
                constraints [min_length: 1, trim?: false]
            }
        }
    }
    actions {
        defaults [:destroy, :read]
        update :update {
            accept [:email, :seen]
            atomic_upgrade? true
        }
    }
    pub_sub {
        module (support::Broker)
        name :a_server
        publish_all :destroy, ["a", :id]
    }
}

resource! {
    pub Broken33, name: "Broken33", domain: WorldDomain, data_layer: ::ash::data_layer::ets::Ets, notifiers: [::ash::notifier::pub_sub::PubSub];
    resource {
    }
    ets {
    }
    attributes {
        uuid_primary_key :id
        attribute :price, :decimal {
            public? true
            sortable? true
        }
        attribute :tags, {:array, :string} {
            description "with \"quotes\""
        }
        attribute :body, :string {
            public? true
            sortable? false
        }
    }
    relationships {
        has_many :links, WorldLink {
            destination_attribute :a_id
        }
    }
    calculations {
        calculate :calc_b, :auto, expr(id)
        calculate :calc_a, :string, expr((id <> ^arg(:id))) {
            argument :suffix, :string {
                default "a text"
            }
        }
    }
    aggregates {
        max :agg_a, WorldComment, :body {
            public? false
            filterable? :simple_equality
        }
    }
    identities {
        identity :unique1, [:tags] {
            pre_check_with WorldDomain
            eager_check_with WorldDomain
        }
        identity :unique2, [:tags, :price, :id] {
            pre_check_with WorldDomain
            all_tenants? true
        }
    }
    actions {
        default_accept [:tags]
        defaults [create: :*, :update, :destroy]
        action :action2, WorldStatus {
            run |_, _| Ok(::ash::Value::Nil)
            argument :limit, :integer {
                public? true
            }
            prepare build(sort: [id: :desc], limit: 3)
        }
    }
    validations {
        validate attribute_equals(:price, 1) {
            description "two\nlines"
            always_atomic? true
        }
    }
    pub_sub {
        module (support::Broker)
        delimiter "a:b"
        publish_all :create, "topic" {
            dispatcher :other
        }
    }
}

resource! {
    pub Broken34, name: "Broken34", domain: WorldDomain, data_layer: ::ash::data_layer::ets::Ets;
    ets {
        transaction_group :a_group
    }
    attributes {
        uuid_primary_key :id
        attribute :meta, :map {
            default %{"a" => 1}
            constraints [fields: [a: [type: :integer, allow_nil?: false], b: [type: {:array, :string}, constraints: [min_length: 1]]]]
        }
        attribute :born, :date {
            public? true
        }
        attribute :email, WorldEmail
        attribute :status, WorldStatus {
            public? true
            always_select? false
            writable? true
        }
        attribute :address, WorldAddress {
            public? true
            description "A text"
        }
    }
    relationships {
        has_one :first_comment, WorldComment {
            destination_attribute :a_id
            public? true
        }
    }
    calculations {
        calculate :calc_a, :integer, expr((1 + 2)) {
            argument :suffix, :string {
                default " x "
            }
            allow_nil? false
        }
        calculate :calc_b, :integer, (support::stub("calculate", "World.Calculation", support::keyword(Value::list([Value::tuple([Value::atom("a"), Value::from(1)]), Value::tuple([Value::atom("b"), Value::str("c")])] as [Value; 2])), &["calculate"])) {
            async? false
            sortable? true
        }
    }
    actions {
        defaults [create: :*, update: [], :destroy, :read]
        read :read1 {
            filter expr((read1 == ^arg(:notes)))
            pagination {
                offset? true
                keyset? true
                required? true
            }
            manual (support::stub("manual", "World.ManualRead", support::keyword(Value::list([] as [Value; 0])), &[]))
            argument :notes, {:array, :string} {
                default ["a", "b"]
            }
        }
        destroy :destroy5 {
            argument :limit, :integer
            argument :reason, :map {
                default ""
                allow_nil? false
            }
            multitenancy :allow_global
        }
    }
    preparations {
        prepare (support::stub("prepare", "World.Preparation", support::keyword(Value::list([Value::tuple([Value::atom("a"), Value::from(1)])] as [Value; 1])), &[]))
    }
    multitenancy {
    }
}

resource! {
    pub Broken35, name: "Broken35", domain: WorldDomain, data_layer: ::ash::data_layer::ets::Ets, authorizers: [::ash::policy::PolicyAuthorizer], notifiers: [::ash::notifier::pub_sub::PubSub, (support::NamedNotifier("World.Notifier"))], primary_read_warning?: false;
    resource {
        show_inspect_fields [:count, :email, :id]
    }
    ets {
        table :a_table
    }
    attributes {
        uuid_v7_primary_key :id
        attribute :count, :integer {
            public? true
            constraints [min: -10, max: 100]
        }
        attribute :email, WorldEmail {
            public? true
        }
    }
    calculations {
        calculate :calc_a, :boolean, expr((is_nil(id) and (not is_nil(id))))
        calculate :calc_c?, :auto, expr(is_nil(id)) {
            argument :suffix, :string {
                default "a text"
                allow_expr? true
            }
            public? true
            sortable? true
        }
    }
    actions {
        default_accept [:count, :email]
        defaults [create: :*, :update]
        read :read1 {
            argument :reason, :string {
                constraints [match: r"^a/b$"]
                allow_nil? true
            }
            prepare (support::stub("prepare", "World.Preparation", support::keyword(Value::list([] as [Value; 0])), &[]))
            prepare before_action(|query, _| query)
            modify_query |_, query| Ok(query)
        }
        read :read {
            argument :notes, {:array, :string} {
                allow_nil? true
                public? true
            }
            argument :min, :integer {
                public? false
            }
            metadata :token, :string
            get? true
        }
        update :update3 {
            argument :limit, :integer
            argument :notes, {:array, :string} {
                constraints [nil_items?: true]
            }
            metadata :token, :string {
                default " x "
            }
        }
        destroy :destroy4 {
            validate any([present(:count), changing(:count)]) {
                message "two\nlines"
                before_action? true
            }
        }
    }
    pipelines {
        pipeline :audit {
            description "Often used"
            change cascade_destroy(:nothing, after_action?: true)
        }
        pipeline :guard {
            change set_context(%{a: 1})
            validate one_of(:email, [:a, :b])
        }
    }
    policies {
        default_access_type :strict
        policy [context_equals(:a, 1000), action_type([:read, :create])] {
            authorize_unless never()
        }
        bypass [selecting(:count), never()] {
            authorize_if never()
            forbid_if always()
        }
    }
    pub_sub {
        module (support::Broker)
        prefix "-"
        transform |notification| ::ash::Value::Nil
        name :a_server
    }
}

resource! {
    pub Broken36, name: "Broken36", data_layer: :embedded;
    attributes {
        attribute :id, :string, primary_key?: true, allow_nil?: false, public?: true
        attribute :seen, :utc_datetime_usec {
            public? true
        }
        attribute :email, WorldEmail {
            public? true
            description "ünïcödé"
            sensitive? true
        }
        attribute :born, :date {
            public? true
            default "2024-02-29"
        }
        attribute :title, :string {
            public? true
        }
        attribute :price, :decimal {
            allow_nil? false
            writable? false
        }
        attribute :tags, {:array, :string} {
            public? true
            default []
            sensitive? false
        }
    }
    calculations {
        calculate :calc_a, :auto, expr(is_nil(id)) {
            sortable? true
        }
        calculate :calc_b, :string, expr(if(is_nil(id), do: "a", else: "b")) {
            argument :suffix, :string {
                default " x "
                allow_expr? true
            }
        }
    }
    actions {
        default_accept [:born, :email]
        action :action1, :string {
            run (support::stub("run", "World.Action", support::keyword(Value::list([] as [Value; 0])), &[]))
            argument :limit, :integer {
                public? true
                sensitive? false
            }
            argument :notes, {:array, :string} {
                allow_nil? true
                public? false
            }
            prepare (support::stub("prepare", "World.Preparation", support::keyword(Value::list([Value::tuple([Value::atom("a"), Value::from(1)])] as [Value; 1])), &[]))
            validate action_is(:create)
        }
        action :action2 {
            run (support::stub("run", "World.Action", support::keyword(Value::list([] as [Value; 0])), &[]))
            argument :limit, :integer {
                constraints [min: -10, max: 100]
                description "two\nlines"
            }
            prepare build(load: [:id])
            prepare (support::stub("prepare", "World.Preparation", support::keyword(Value::list([Value::tuple([Value::atom("a"), Value::from(1)])] as [Value; 1])), &[]))
            transaction? false
        }
        create :create5 {
            accept [:seen, :title, :meta, :tags]
            change filter(expr((not is_nil(id))))
        }
    }
    pipelines {
        pipeline :audit {
            change cascade_destroy(:nothing, after_action?: false)
        }
        pipeline :guard {
            change select([:id])
        }
    }
}

resource! {
    pub Broken37, name: "Broken37", domain: WorldDomain, data_layer: ::ash::data_layer::ets::Ets, authorizers: [::ash::policy::PolicyAuthorizer], primary_read_warning?: false;
    attributes {
        uuid_primary_key :money
        attribute :status, :string {
            public? true
            sensitive? true
        }
        attribute :status, WorldStatus {
            default :nope
        }
        attribute :money, WorldMoney {
            public? true
            sensitive? false
        }
        attribute :score, :integer {
            constraints [min: 0]
            filterable? :simple_equality
        }
        attribute :code, :ci_string {
            public? true
        }
        attribute :seen, :utc_datetime_usec {
            public? true
            default ::ash::Value::now
            sortable? false
        }
    }
    relationships {
        has_many :comments, WorldComment {
            destination_attribute :a_id
            sort [likes: :desc]
            default_sort [likes: :asc]
        }
    }
    identities {
        identity :unique1, [:id] {
            pre_check_with WorldDomain
        }
    }
    actions {
        default_accept [:money, :score, :body, :seen]
        update :update1 {
            accept [:seen, :status]
            require_attributes [:status]
            allow_nil_input [:seen]
            argument :notes, {:array, :map} {
                public? true
            }
            atomic_upgrade? false
        }
        read :read2 {
            pagination {
                offset? true
                max_page_size 17
            }
            argument :notes, {:array, :string} {
                constraints [min_length: 1, items: [match: r"x"]]
            }
            metadata :token, :string
            validate match(:score, r"^a") {
                message "ünïcödé"
                before_action? true
            }
        }
    }
    multitenancy {
        attribute :status
    }
    policies {
        default_access_type :runtime
        bypass always() {
            authorize_if (support::stub("check", "World.Check", support::keyword(Value::list([] as [Value; 0])), &[]).check())
            authorize_if selecting(:money)
            authorize_unless never()
        }
    }
}

resource! {
    pub Broken38, name: "Broken38", domain: WorldDomain, data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        uuid_primary_key :id
        attribute :title, :string {
            public? true
        }
        attribute :limit, WorldStatus {
            public? true
            sensitive? true
            writable? false
            match_other_defaults? true
        }
        attribute :count, :integer {
            public? true
            sortable? true
        }
        attribute :email, WorldEmail {
            public? true
        }
        attribute :money, WorldMoney {
            description "A text"
            sortable? true
        }
        attribute :price, :decimal
    }
    relationships {
        has_one :first_comment, WorldComment {
            destination_attribute :a_id
            sort :likes
            relationship_context %{a: 1}
            allow_forbidden_field? true
        }
        has_many :comments, WorldComment {
            destination_attribute :a_id
            filter expr((likes > 0))
            filterable? true
        }
        has_many :links, WorldLink {
            destination_attribute :a_id
        }
    }
    calculations {
        calculate :calc_b, :string, |records, _| Ok(::std::vec![::ash::Value::Nil; records.len()]) {
            argument :suffix, :string {
                constraints [match: r"^a/b$"]
            }
            load [:id]
        }
    }
    aggregates {
        exists :agg_c, [:comments, :author] {
            public? true
        }
    }
    identities {
        identity :unique2, [:title, :price, :count] {
            pre_check_with WorldDomain
        }
    }
    actions {
        defaults [:update]
        create :create3 {
            accept [:status, :title, :count, :money]
            change (support::stub("change", "World.Change", support::keyword(Value::list([] as [Value; 0])), &["change"]))
        }
        update :update4 {
            accept [:email]
            argument :limit, :integer {
                default 0
            }
            change (support::stub("change", "World.AtomicChange", support::keyword(Value::list([] as [Value; 0])), &["change", "atomic"])) {
                where [changing(:status)]
            }
            skip_global_validations? false
        }
    }
}

resource! {
    pub Broken39, name: "Broken39", domain: WorldDomain, data_layer: ::ash::data_layer::simple::Simple;
    attributes {
        uuid_primary_key :id
        attribute :meta, :map {
            public? true
            default %{"a" => 1}
            allow_nil? false
            writable? true
        }
        attribute :address, WorldAddress {
            allow_nil? false
            public? true
        }
        attribute :price, :decimal {
            public? true
            description "with \"quotes\""
        }
        attribute :flag, :boolean {
            public? true
        }
        attribute :money, WorldMoney {
            public? true
        }
        attribute :email, WorldEmail {
            public? true
        }
        attribute :seen, :utc_datetime_usec {
            public? true
        }
    }
    relationships {
        has_many :comments, WorldComment {
            destination_attribute :a_id
            limit 26
            read_action_arguments %{min: 5}
            allow_forbidden_field? true
        }
    }
    calculations {
        calculate :calc_c?, :boolean, expr((is_nil(id) and (not is_nil(id))))
        calculate :calc_b, :boolean, expr((is_nil(id) and (not is_nil(id)))) {
            argument :suffix, :string
            public? false
        }
    }
    aggregates {
        list :agg_b, [:comments], :a_id
    }
    identities {
        identity :unique1, [:money, :flag, :price] {
            pre_check_with WorldDomain
            field_names []
        }
        identity :unique2, [:meta, :id, :money] {
            pre_check_with WorldDomain
        }
    }
    actions {
        defaults [:read]
        destroy :destroy1 {
            argument :notes, {:array, :string}
            metadata :token, :string {
                default ""
            }
        }
        destroy :destroy
        read :read4 {
            get_by :money
            prepare set_context(%{a: 1})
            modify_query |_, query| Ok(query)
            prepare set_context(%{a: 1})
        }
        create :unique2 {
            accept [:seen, :email, :money]
            require_attributes [:seen]
            emit WorldSignals, :changed, phase: :after_transaction, values: [id: "x"]
            validate all([present(:price), (support::stub("validate", "World.Validation", support::keyword(Value::list([] as [Value; 0])), &["validate"]))]) {
                where [present(:flag)]
            }
            skip_unknown_inputs [:price, :money, :email]
        }
    }
    preparations {
        prepare before_action(|query, _| query)
    }
}

resource! {
    pub Broken40, name: "Broken40", domain: WorldDomain, data_layer: ::ash::data_layer::ets::Ets, authorizers: [::ash::policy::PolicyAuthorizer], simple_notifiers: [(support::NamedNotifier("World.Notifier"))];
    attributes {
        integer_primary_key :id
        attribute :code, :ci_string {
            description "ünïcödé"
        }
        attribute :address, WorldAddress {
            description "A text"
            select_by_default? true
            public? true
        }
        attribute :flag, :boolean {
            public? true
            description "A text"
            select_by_default? true
            always_select? true
            writable? false
        }
        attribute :born, :date {
            public? true
        }
        attribute :seen, :utc_datetime_usec {
            public? true
            default ::ash::Value::now
            writable? true
        }
        attribute :score, :integer {
            public? true
            description "with \"quotes\""
        }
        attribute :title, :string {
            allow_nil? false
            sortable? true
        }
    }
    relationships {
        belongs_to :author, WorldAuthor {
            writable? false
        }
        has_many :comments, WorldComment {
            destination_attribute :a_id
            description "with \"quotes\""
        }
        many_to_many :authors, WorldAuthor {
            through WorldLink
            source_attribute_on_join_resource :a_id
            destination_attribute_on_join_resource :author_id
            violation_message "with \"quotes\""
        }
    }
    aggregates {
        first :agg_c, [:comments, :author], :age
        min :agg_b, [:comments, :author], :age {
            sortable? true
        }
    }
    actions {
        defaults [update: [], :destroy]
        create :create2 {
            argument :reason, :string
            argument :min, :integer {
                public? false
            }
            validate match(:code, r"^a") {
                always_atomic? false
            }
            upsert? false
        }
        create :create {
            accept [:score, :born]
            argument :min, :integer {
                sensitive? false
            }
            pipe_through [:guard]
            change before_transaction(|changeset, _| Ok(changeset))
        }
        read :read4 {
            filter [id: "x"]
            prepare (support::stub("prepare", "World.Preparation", support::keyword(Value::list([Value::tuple([Value::atom("a"), Value::from(1)])] as [Value; 1])), &[]))
            transaction? true
            prepare (support::stub("prepare", "World.Preparation", support::keyword(Value::list([Value::tuple([Value::atom("a"), Value::from(1)])] as [Value; 1])), &[]))
        }
        destroy :destroy5 {
            argument :reason, :string {
                description "with \"quotes\""
            }
            argument :notes, {:array, :string}
            metadata :token, :string {
                allow_nil? true
            }
            emit WorldSignals, :changed, phase: :after_transaction, values: [id: "x"]
        }
    }
    pipelines {
        pipeline :audit {
            change debug_log(:here)
            prepare build(load: [:id])
        }
        pipeline :guard {
            change debug_log(:here)
            validate any([present(:seen), changing(:seen)])
        }
    }
    multitenancy {
        attribute :born
    }
    policies {
        bypass always() {
            authorize_if always()
            authorize_if always()
            forbid_unless changing_attributes([:score])
        }
        policy_group expr((destroy5 == ^actor(:id))) {
            policy {
                forbid_if accessing_from(WorldAuthor, :comments)
            }
            policy always() {
                access_type :runtime
                forbid_unless action_type([:read, :create])
            }
        }
    }
}

resource! {
    pub Broken41, name: "Broken41", domain: WorldDomain, data_layer: ::ash::data_layer::ets::Ets, simple_notifiers: [(support::NamedNotifier("World.Notifier"))];
    attributes {
        uuid_primary_key :id {
            writable? true
        }
        attribute :meta, :map {
            public? true
        }
        attribute :body, :string {
            constraints [match: r"^a/b$"]
            filterable? true
            match_other_defaults? true
        }
        attribute :flag, :boolean {
            public? true
        }
        attribute :title, :string {
            public? true
            always_select? false
            allow_nil? false
        }
    }
    relationships {
        many_to_many :authors, WorldAuthor {
            through WorldLink
            source_attribute_on_join_resource :a_id
            destination_attribute_on_join_resource :author_id
            allow_forbidden_field? false
        }
    }
    actions {
        default_accept :*
        defaults [create: :*, :read]
        destroy :destroy1 {
            accept [:meta]
            argument :limit, :integer
            argument :min, :integer
            emit WorldSignals, :changed, phase: :after_transaction, dynamic?: true
        }
        destroy :destroy {
            accept []
            argument :min, :integer {
                default 0
            }
            argument :reason, :string {
                default ""
                sensitive? false
            }
        }
        action :action4, {:array, :string} {
            run (support::stub("run", "World.Action", support::keyword(Value::list([Value::tuple([Value::atom("a"), Value::from(1)])] as [Value; 1])), &[]))
            argument :notes, {:array, :string}
            argument :destroy1, :string {
                constraints [match: r"^a/b$"]
            }
            prepare after_action(|_, records, _| Ok(records))
            skip_unknown_inputs [:body, :meta]
        }
    }
    pipelines {
        pipeline :guard {
            change filter(expr((not is_nil(id))))
        }
        pipeline :audit {
            change load([:id])
            validate absent(:title)
            prepare (support::stub("prepare", "World.Preparation", support::keyword(Value::list([] as [Value; 0])), &[]))
        }
    }
}

resource! {
    pub Broken42, name: "Broken42", domain: WorldDomain, data_layer: ::ash::data_layer::ets::Ets, notifiers: [::ash::notifier::pub_sub::PubSub];
    resource {
    }
    ets {
    }
    attributes {
        uuid_primary_key :id
        attribute :tags, {:array, :string} {
            constraints [items: [max_length: 3]]
            sensitive? false
        }
        attribute :status, WorldStatus
        attribute :email, WorldEmail {
            public? true
            description "two\nlines"
            allow_nil? false
            filterable? true
        }
        attribute :born, :date {
            public? true
            sensitive? false
            select_by_default? false
        }
        attribute :body, :string {
            public? true
            default " x "
        }
        attribute :money, WorldMoney {
            public? true
            filterable? :simple_equality
        }
        attribute :title, :string {
            public? true
            constraints [min_length: 1, trim?: false]
            description "with \"quotes\""
            allow_nil? true
        }
        timestamps()
    }
    relationships {
        has_one :first_comment, WorldComment {
            destination_attribute :a_id
            sort :likes
            allow_nil? true
            relationship_context %{"a" => [1, 2]}
        }
        has_many :comments, WorldComment {
            destination_attribute :nothing
            filter expr((likes > 0))
            read_action_arguments %{min: 5}
        }
    }
    calculations {
        calculate :calc_c?, :integer, expr((1 + 2))
    }
    aggregates {
        min :agg_c, [:comments], :likes {
            read_action :read
            sensitive? false
        }
        exists :agg_b, [:comments, :author] {
            description "ünïcödé"
        }
    }
    actions {
        update :update2 {
            argument :limit, :integer {
                constraints [min: -10, max: 100]
            }
            metadata :token, :string {
                default " x "
                allow_nil? true
            }
            change select([:id])
        }
        update :update4 {
            argument :comments, :integer {
                constraints [min: 0]
                allow_nil? true
            }
            argument :reason, :uuid {
                description "with \"quotes\""
            }
        }
    }
    pub_sub {
        module (support::Broker)
        filter |notification| true
        transform |notification| ::ash::Value::Nil
        publish :update2, ["a", :id] {
            filter |notification| true
        }
        publish :update4, [[:id, nil], "b"] {
            previous_values? true
            filter |notification| true
        }
    }
}

resource! {
    pub Broken43, name: "Broken43", domain: WorldDomain, data_layer: ::ash::data_layer::ets::Ets, authorizers: [::ash::policy::PolicyAuthorizer];
    resource {
        default_context %{a: 1, b: %{c: "d"}}
    }
    ets {
        table :a_table
    }
    attributes {
        uuid_primary_key :id
        attribute :meta, :map {
            default %{"a" => 1}
        }
        attribute :seen, :utc_datetime_usec {
            public? true
            default ::ash::Value::now
            sortable? false
            match_other_defaults? false
        }
        attribute :calc_b, :integer {
            public? true
            constraints [min: -10, max: 100]
        }
        attribute :flag, :boolean {
            public? true
            default "true"
            writable? false
        }
        attribute :code, :ci_string {
            public? true
            constraints [casing: :upper]
            sortable? false
        }
        attribute :title, :string {
            public? true
        }
        attribute :status, WorldStatus {
            filterable? false
        }
    }
    calculations {
        calculate :calc_a, :integer, expr((1 + 2)) {
            argument :suffix, :string {
                constraints [max_length: 10]
            }
        }
        calculate :calc_b, :string, expr(id) {
            load [:id]
            async? true
            authorize? false
        }
    }
    actions {
        read :read3 {
            argument :min, :integer {
                public? true
            }
            argument :reason, :string
            prepare (support::stub("prepare", "World.Preparation", support::keyword(Value::list([] as [Value; 0])), &[])) {
                where [argument_in(:min, [1]), (support::stub("validate", "World.Validation", support::keyword(Value::list([Value::tuple([Value::atom("a"), Value::atom("b")])] as [Value; 1])), &["validate"]))]
            }
        }
        action :action4, WorldStatus {
            run (support::stub("run", "World.Action", support::keyword(Value::list([Value::tuple([Value::atom("a"), Value::from(1)])] as [Value; 1])), &[]))
            argument :limit, :integer {
                default -5
                sensitive? true
            }
            argument :reason, :string {
                default " x "
            }
            prepare set_context(%{a: 1})
            prepare after_action(|_, records, _| Ok(records)) {
                where [string_length(:title, min: 1, max: 5)]
            }
            prepare set_context(%{a: 1})
        }
        destroy :destroy5 {
            primary? false
            delay_global_validations? true
        }
    }
    changes {
        change optimistic_lock(:score) {
            description "with \"quotes\""
        }
    }
    validations {
    }
    multitenancy {
        attribute :nothing
        strategy :context
    }
    policies {
        policy [action(:action4), changing_attributes([:flag])] {
            forbid_if context_equals(:a, 1)
            authorize_if actor_present()
            forbid_unless actor_present()
        }
        bypass [action_type([:read, :create]), (support::stub("check", "World.Check", support::keyword(Value::list([] as [Value; 0])), &[]).check())] {
            authorize_if context_equals(:a, 1)
            forbid_unless (support::stub("check", "World.Check", support::keyword(Value::list([] as [Value; 0])), &[]).check())
        }
        policy_group (support::stub("check", "World.Check", support::keyword(Value::list([] as [Value; 0])), &[]).check()) {
            policy [(support::stub("check", "World.Check", support::keyword(Value::list([] as [Value; 0])), &[]).check()), actor_attribute_equals(:admin, true)] {
                forbid_unless accessing_from(WorldAuthor, :comments)
            }
            policy always() {
                error_message |_, _| ::std::string::String::new()
                forbid_if expr((id == ^actor(:id)))
                authorize_unless accessing_from(WorldAuthor, :comments)
                authorize_if expr((id == ^actor(:id)))
            }
        }
    }
    field_policies {
        field_policy :* {
            authorize_if always()
        }
    }
}

resource! {
    pub Broken44, name: "Broken44", domain: WorldDomain, data_layer: ::ash::data_layer::ets::Ets, authorizers: [::ash::policy::PolicyAuthorizer], primary_read_warning?: false;
    ets {
    }
    attributes {
        uuid_v7_primary_key :id
        attribute :code, :ci_string {
            public? false
            sensitive? true
        }
        attribute :meta, :map {
            public? true
            allow_nil? true
        }
        attribute :email, WorldEmail {
            select_by_default? false
        }
        attribute :body, :string {
            public? true
            constraints [match: r"^a/b$"]
            description "two\nlines"
            sortable? true
            match_other_defaults? true
        }
        attribute :address, WorldAddress {
            public? true
        }
    }
    relationships {
        has_many :links, WorldLink {
            destination_attribute :a_id
        }
        has_many :comments, WorldComment {
            destination_attribute :a_id
            sortable? false
        }
        has_one :first_comment, WorldComment {
            destination_attribute :a_id
            allow_nil? true
        }
    }
    aggregates {
        list :agg_a, [:comments, :author], :shout {
            filter [id: "x"]
            sort :id
            public? false
            authorize? true
        }
    }
    actions {
        create :create {
            accept []
            change optimistic_lock(:address)
            validate action_is(:create)
        }
        destroy :destroy5 {
            argument :reason, :string {
                default ""
                description "ünïcödé"
            }
            argument :min, :integer
            change debug_log(:here)
            emit WorldSignals, :changed, phase: :after_transaction, values: [id: "x"]
            change |changeset, _| changeset
        }
    }
    pipelines {
        pipeline :audit {
            description "Often used"
            change set_attribute(:email, nil)
            prepare build(sort: [id: :desc], limit: 3)
        }
    }
    multitenancy {
        attribute :code
    }
    policies {
        policy [never(), changing_attributes([:code])] {
            description "with \"quotes\""
            authorize_unless changing_attributes([:meta])
        }
        policy always() {
            access_type :runtime
            authorize_if selecting(:body)
            authorize_unless (support::stub("check", "World.Check", support::keyword(Value::list([] as [Value; 0])), &[]).check())
        }
    }
}

resource! {
    pub Broken45, name: "Broken45", domain: WorldDomain, data_layer: ::ash::data_layer::ets::Ets, notifiers: [::ash::notifier::pub_sub::PubSub], primary_read_warning?: false;
    attributes {
        uuid_primary_key :id
        attribute :body, :string {
            public? true
            constraints [length_count: :bytes]
        }
        attribute :tags, {:array, :string}
        attribute :money, WorldMoney {
            description "A text"
            sortable? false
        }
        attribute :seen, :utc_datetime_usec {
            default ::ash::Value::now
            match_other_defaults? false
        }
    }
    relationships {
        has_many :comments, WorldComment {
            destination_attribute :a_id
            authorize_read_with :error
        }
    }
    calculations {
        calculate :calc_a, :boolean, expr((is_nil(id) and (not is_nil(id)))) {
            argument :suffix, :string {
                constraints [min_length: 1, trim?: false]
            }
            allow_nil? false
        }
    }
    aggregates {
        sum :agg_a, [:comments, :author], :age
    }
    identities {
        identity :unique1, [:tags, :nothing] {
            pre_check_with WorldDomain
            pre_check? false
            all_tenants? true
        }
    }
    actions {
        default_accept :*
        defaults [:destroy]
        destroy :destroy3 {
            accept []
            argument :min, :integer {
                default "7"
                allow_nil? true
                sensitive? false
            }
            argument :limit, :integer {
                public? false
            }
            validate argument_equals(:limit, 1)
        }
        action :action4, {:array, :string} {
            run (support::stub("run", "World.Action", support::keyword(Value::list([] as [Value; 0])), &[]))
        }
        destroy :destroy5 {
            accept [:tags, :money]
            require_attributes [:money]
            argument :notes, {:array, :string} {
                constraints [nil_items?: true]
                allow_nil? false
            }
            change set_context(%{a: 1})
            atomic_upgrade? true
            notifiers [(support::NamedNotifier("World.Notifier"))]
        }
    }
    pub_sub {
        module (support::Broker)
        prefix "a:b"
        delimiter "traced"
        filter |notification| true
        publish_all :destroy, "topic" {
            event "an_event"
        }
        publish_all :create, "topic"
        publish_all :update, "topic" {
            except [:action4]
        }
    }
}

resource! {
    pub Broken46, name: "Broken46", domain: WorldDomain, data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        uuid_primary_key :id
        attribute :money, WorldMoney {
            public? true
            description "ünïcödé"
            sortable? false
        }
        attribute :body, :float {
            public? true
            default "a text"
            match_other_defaults? false
        }
        attribute :born, :date {
            public? true
            default "2024-02-29"
            writable? true
            sortable? false
        }
        attribute :price, :decimal {
            default "1.50"
            match_other_defaults? false
        }
    }
    calculations {
        calculate :calc_c?, :string, expr(if(is_nil(price), do: "a", else: "b")) {
            description "A text"
        }
    }
    actions {
        action :action1, {:array, :string} {
            run |_, _| Ok(::ash::Value::Nil)
            allow_nil? true
            argument :reason, :string {
                public? true
                sensitive? false
            }
            emit WorldSignals, :changed, phase: :after_transaction, dynamic?: true
            transaction? true
        }
        destroy :calc_c? {
            accept []
            pipe_through [:audit]
            change prevent_change(:born)
            transaction? false
        }
    }
    changes {
    }
    pipelines {
        pipeline :audit {
            change (support::stub("change", "World.AtomicChange", support::keyword(Value::list([] as [Value; 0])), &["change", "atomic"]))
            prepare (support::stub("prepare", "World.Preparation", support::keyword(Value::list([] as [Value; 0])), &[]))
        }
    }
}

resource! {
    pub Broken47, name: "Broken47", domain: WorldDomain, data_layer: ::ash::data_layer::ets::Ets, authorizers: [::ash::policy::PolicyAuthorizer];
    attributes {
        integer_primary_key :id
        attribute :score, :integer {
            allow_nil? false
        }
        attribute :meta, :map {
            constraints [preserve_nil_values?: true]
        }
        attribute :body, :string {
            public? true
            default "a text"
        }
        attribute :tags, {:array, :string} {
            public? true
        }
        attribute :action2, :integer {
            public? true
        }
        attribute :title, :string {
            default "a text"
            constraints [match: r"^a/b$"]
            description "A text"
            writable? true
        }
        create_timestamp :made_at, public?: true
        attribute :part, :integer, primary_key?: true, allow_nil?: false
    }
    relationships {
        has_one :first_comment, WorldComment {
            destination_attribute :a_id
        }
        many_to_many :authors, WorldAuthor {
            through WorldLink
            source_attribute_on_join_resource :a_id
            destination_attribute_on_join_resource :author_id
            description "two\nlines"
            writable? true
            domain WorldDomain
        }
        belongs_to :author, WorldAuthor {
            read_action :by_age
        }
    }
    calculations {
        calculate :calc_c?, :boolean, expr((is_nil(id) and (not is_nil(id)))) {
            argument :suffix, :string
            filterable? :simple_equality
            multitenancy :allow_global
        }
    }
    actions {
        defaults [update: :*]
        update :update1 {
            accept [:meta, :title, :count]
            argument :body, :integer
            argument :reason, :string {
                description "ünïcödé"
            }
            emit WorldSignals, :created
        }
        action :action2, :string {
            run |_, _| Ok(::ash::Value::Nil)
            argument :reason, :string {
                default "a text"
            }
            argument :min, :integer {
                allow_nil? true
            }
            prepare (support::stub("prepare", "World.Preparation", support::keyword(Value::list([] as [Value; 0])), &[]))
        }
        action :action3, :string {
            run (support::stub("run", "World.Action", support::keyword(Value::list([Value::tuple([Value::atom("a"), Value::from(1)])] as [Value; 1])), &[]))
            touches_resources [WorldAuthor, WorldComment]
            public? true
        }
    }
    policies {
        policy {
            authorize_unless (support::stub("check", "World.Check", support::keyword(Value::list([Value::tuple([Value::atom("a"), Value::from(1)])] as [Value; 1])), &[]).check())
            authorize_unless always()
        }
    }
    field_policies {
        field_policy :* {
            authorize_if always()
        }
    }
}

resource! {
    pub Broken48, name: "Broken48", domain: WorldDomain, data_layer: ::ash::data_layer::ets::Ets;
    resource {
    }
    ets {
        private? true
    }
    attributes {
        uuid_primary_key :id {
            writable? true
        }
        attribute :code, :ci_string {
            public? true
            constraints [casing: :upper]
        }
        attribute :body, :string {
            public? true
            default " x "
            constraints [match: r"^a/b$"]
        }
        attribute :flag, :boolean {
            public? true
        }
        timestamps()
    }
    relationships {
        has_many :links, WorldAuthor, through: [:comments, :author]
        has_many :comments, WorldComment {
            destination_attribute :a_id
            filter expr((likes > 0))
            filterable? true
        }
        many_to_many :authors, WorldAuthor {
            join_relationship :links
            destination_attribute_on_join_resource :author_id
        }
    }
    calculations {
        calculate :authors, :string, expr(id) {
            argument :suffix, :string {
                allow_expr? true
                allow_nil? false
            }
            async? false
            allow_nil? false
        }
    }
    aggregates {
        avg :agg_c, [:comments, :author], :age {
            description "with \"quotes\""
            authorize? false
        }
        first :agg_a, :comments, :a_id {
            filter [id: "x"]
            multitenancy :bypass
        }
    }
    actions {
        defaults [create: :*, :destroy]
        create :create1 {
            accept [:body]
            argument :min, :integer {
                constraints [min: 0]
                allow_nil? true
                sensitive? false
            }
            argument :limit, :integer {
                allow_nil? true
            }
            upsert? true
            skip_global_validations? true
        }
        create :create3 {
            accept [:body]
            require_attributes [:body]
            allow_nil_input [:body]
            argument :min, :integer {
                description "two\nlines"
            }
            change after_transaction(|_, result, _| result, prepend?: true) {
                where [changing(:links), data_one_of(:body, [1])]
            }
            primary? true
        }
        create :create4 {
            argument :notes, {:array, :string} {
                constraints [nil_items?: true]
            }
        }
    }
    signals_in {
        from WorldSignals {
            on :created, :create1
            on :created, :create3
            on :created, :create4 {
                description "Listens"
            }
        }
    }
}

resource! {
    pub Broken49, name: "Broken49", domain: WorldDomain, data_layer: ::ash::data_layer::ets::Ets;
    ets {
        private? true
        table :a_table
    }
    attributes {
        attribute :id, :string, primary_key?: true, allow_nil?: false, public?: true
        attribute :tags, {:array, :string} {
            public? true
        }
        attribute :address, WorldAddress {
            public? true
        }
        attribute :score, :integer
        attribute :score, :decimal {
            public? true
        }
        attribute :email, WorldEmail
        attribute :body, :string {
            public? true
            constraints [max_length: 10]
            sortable? false
        }
        attribute :code, :ci_string {
            public? true
            constraints [casing: :upper]
            always_select? false
        }
        timestamps()
    }
    relationships {
        has_many :links, WorldLink {
            destination_attribute :a_id
        }
        has_one :first_comment, WorldComment {
            destination_attribute :a_id
            not_found_message "two\nlines"
            authorize_read_with :error
        }
        belongs_to :author, WorldAuthor {
            primary_key? false
            allow_nil? true
        }
    }
    actions {
        defaults [:read, create: :*]
        action :action2, {:array, :string} {
            run |_, _| Ok(::ash::Value::Nil)
            argument :notes, :integer {
                sensitive? false
            }
            argument :notes, {:array, :string} {
                allow_nil? false
            }
            emit WorldSignals, :changed, phase: :after_transaction, dynamic?: true
        }
    }
}

resource! {
    pub Broken50, name: "Broken50", domain: WorldDomain, data_layer: ::ash::data_layer::ets::Ets, authorizers: [::ash::policy::PolicyAuthorizer], notifiers: [::ash::notifier::pub_sub::PubSub], primary_read_warning?: false;
    resource {
        inspect_private_fields? true
        show_inspect_fields [:seen]
        plural_name :one
    }
    attributes {
        uuid_primary_key :id
        attribute :seen, :utc_datetime_usec {
            public? true
            description "ünïcödé"
        }
        attribute :code, :ci_string {
            public? true
            default "Abc"
            constraints [casing: :upper]
            description "two\nlines"
        }
        attribute :status, WorldStatus {
            public? true
            writable? true
            match_other_defaults? false
        }
        attribute :count, :integer {
            public? true
            default "7"
        }
        attribute :title, :string {
            public? true
            default "a text"
        }
    }
    relationships {
        many_to_many :authors, WorldAuthor {
            join_relationship :links
            destination_attribute_on_join_resource :author_id
            public? true
        }
        has_many :links, WorldLink {
            destination_attribute :a_id
        }
    }
    aggregates {
        sum :agg_a, WorldComment, :body {
            default nil
        }
        sum :agg_b, :links, :id
        sum :agg_b, :links, :id
    }
    actions {
        defaults [:destroy, :read]
        create :create2 {
            accept [:status, :seen, :code, :count]
            argument :limit, :integer
            change after_action(|_, record, _| Ok(record))
            skip_unknown_inputs [:seen, :id]
        }
        create :create3 {
            accept [:code]
            upsert? true
            upsert_identity :unique1
            argument :reason, :string {
                constraints [length_count: :bytes]
            }
            emit WorldSignals, :changed, phase: :after_transaction, values: [id: "x"]
            multitenancy :bypass_all
            primary? true
            description "with \"quotes\""
        }
    }
    policies {
        policy always() {
            description "A text"
            access_type :strict
            forbid_unless never()
            authorize_if context_equals(:a, 1)
        }
        policy always() {
            forbid_unless expr((id == ^actor(:id)))
            forbid_if actor_attribute_equals(:admin, true)
        }
        policy action(:create2) {
            description "with \"quotes\""
            authorize_unless expr((id == ^actor(:agg_a)))
            authorize_if expr((id == ^actor(:id)))
        }
    }
    pub_sub {
        module (support::Broker)
        delimiter "traced"
        publish :create2, ["a", :_tenant] {
            load [:id]
            event "an_event"
        }
        publish_all :destroy, "topic"
    }
}

resource! {
    pub Broken51, name: "Broken51", domain: WorldDomain, data_layer: ::ash::data_layer::ets::Ets;
    resource {
        trace_name "-"
        short_name :one
    }
    attributes {
        uuid_primary_key :id {
            writable? true
        }
        attribute :score, :integer {
            public? true
            default 0
            sensitive? true
        }
        attribute :meta, :map {
            public? true
            sensitive? true
            always_select? false
        }
        attribute :price, :decimal {
            public? true
            constraints [greater_than: "0.5"]
        }
        attribute :body, :string {
            public? true
            constraints [length_count: :bytes]
            description "A text"
        }
        attribute :count, :integer {
            public? true
            default 0
            constraints [min: -10, max: 100]
        }
        attribute :email, WorldEmail {
            default "wrong"
        }
    }
    relationships {
        has_one :first_comment, WorldComment {
            destination_attribute :a_id
        }
        has_many :links, WorldLink {
            destination_attribute :a_id
        }
    }
    calculations {
        calculate :calc_c?, :string, expr((first_comment <> ^arg(:suffix))) {
            argument :suffix, :string {
                default ""
            }
            sensitive? false
            allow_nil? true
        }
        calculate :calc_b, :integer, (support::stub("calculate", "World.Calculation", support::keyword(Value::list([Value::tuple([Value::atom("a"), Value::from(1)]), Value::tuple([Value::atom("b"), Value::str("c")])] as [Value; 2])), &["calculate"])) {
            sortable? false
        }
    }
    aggregates {
        exists :agg_c, :links
        avg :agg_a, WorldComment, :likes {
            filter [id: "x"]
        }
        exists :agg_c, :links
    }
    actions {
        defaults [:destroy]
    }
    changes {
        change ensure_selected([:id])
    }
    multitenancy {
        tenant_from_attribute |value| value.clone()
    }
}

resource! {
    pub Broken52, name: "Broken52", domain: WorldDomain, data_layer: ::ash::data_layer::ets::Ets, authorizers: [::ash::policy::PolicyAuthorizer], primary_read_warning?: false;
    attributes {
        uuid_primary_key :id
        attribute :seen, :utc_datetime_usec {
            public? true
        }
        attribute :money, WorldMoney {
            public? true
            always_select? true
            writable? true
        }
    }
    relationships {
        has_many :comments, WorldComment {
            destination_attribute :a_id
            limit 32
            description "A text"
            read_action_arguments %{min: 5}
        }
        has_many :links, WorldAuthor, through: [:comments, :author]
        belongs_to :author, WorldAuthor {
            attribute_writable? false
            attribute_always_select? true
            relationship_context %{"a" => [1, 2]}
        }
    }
    calculations {
        calculate :calc_b, :auto, expr((2 + 2)) {
            allow_nil? false
        }
    }
    aggregates {
        max :agg_a, :comments, :a_id
        sum :agg_b, :comments, :a_id {
            sortable? false
        }
    }
    actions {
        defaults [:read, :update]
        action :action1, :map {
            run (support::stub("run", "World.Action", support::keyword(Value::list([] as [Value; 0])), &[]))
            argument :reason, :string {
                sensitive? false
            }
            argument :limit, :integer {
                default 0
                public? true
            }
            skip_unknown_inputs [:seen, :id, :money]
            public? true
        }
        read :read2 {
            filter expr((id == "x"))
            pagination {
                keyset? true
                max_page_size 23
                required? true
            }
        }
        create :create3 {
            accept []
            description "with \"quotes\""
        }
        action :run4, :string {
            run (support::stub("run", "World.Action", support::keyword(Value::list([Value::tuple([Value::atom("a"), Value::from(1)])] as [Value; 1])), &[]))
            argument :notes, {:array, :string}
        }
    }
    policies {
        bypass always() {
            authorize_if action(:run4)
            authorize_if always()
            forbid_if relates_to_actor_via(:read2)
            forbid_if always()
        }
        bypass (support::stub("check", "World.Check", support::keyword(Value::list([Value::tuple([Value::atom("a"), Value::from(1)])] as [Value; 1])), &[]).check()) {
            authorize_if actor_attribute_equals(:admin, true)
            forbid_unless (support::stub("check", "World.Check", support::keyword(Value::list([Value::tuple([Value::atom("a"), Value::from(1)])] as [Value; 1])), &[]).check())
            forbid_if always()
        }
        policy {
            authorize_if accessing_from(WorldAuthor, :comments)
        }
    }
}

resource! {
    pub Broken53, name: "Broken53", domain: WorldDomain, data_layer: ::ash::data_layer::simple::Simple, notifiers: [::ash::notifier::pub_sub::PubSub];
    resource {
        inspect_private_fields? false
    }
    attributes {
        uuid_primary_key :id, public?: false
        attribute :born, :date {
            public? true
            sensitive? true
            match_other_defaults? true
        }
    }
    aggregates {
        sum :agg_b, WorldComment, :body
        avg :agg_c, WorldComment, :a_id {
            read_action :read
            filterable? false
        }
    }
    actions {
        default_accept [:born]
        defaults [update: [], :create]
        create :create1 {
            manual (support::stub("manual", "World.ManualCreate", support::keyword(Value::list([] as [Value; 0])), &[]))
            argument :notes, {:array, :string} {
                sensitive? false
            }
            change filter(expr((not is_nil(nothing))))
            delay_global_validations? false
        }
        create :create4 {
            validate attribute_does_not_equal(:code, "x") {
                description "with \"quotes\""
            }
            validate match(:born, r"^a")
        }
    }
    changes {
        change relate_actor(:nothing, allow_nil?: true) {
            where [attribute_does_not_equal(:code, "x")]
        }
    }
    preparations {
        prepare before_action(|query, _| query)
        prepare before_action(|query, _| query)
    }
    pub_sub {
        module (support::Broker)
        filter |notification| true
        publish :create1, ["a", :id] {
            public? false
        }
    }
}

resource! {
    pub Broken54, name: "Broken54", domain: WorldDomain, data_layer: ::ash::data_layer::ets::Ets;
    resource {
    }
    ets {
        private? false
        transaction_group :a_group
    }
    attributes {
        uuid_primary_key :id {
            writable? true
        }
        attribute :seen, :utc_datetime_usec {
            public? true
            sortable? false
        }
        attribute :money, WorldMoney {
            public? true
        }
        attribute :code, :ci_string {
            public? true
        }
        attribute :born, :date {
            public? true
        }
    }
    relationships {
        belongs_to :author, WorldAuthor {
            filter expr(((name == "x") or is_nil(age)))
        }
        has_one :nothing, WorldComment {
            destination_attribute :a_id
            sort :likes
            from_many? true
            description "ünïcödé"
        }
    }
    identities {
        identity :unique1, [:limit, :code] {
            pre_check_with WorldDomain
            where [id: "x"]
            eager_check_with WorldDomain
            all_tenants? false
        }
    }
    actions {
        default_accept []
        defaults [:destroy, update: :*, :create]
        create :create1 {
            change (support::stub("change", "World.AtomicChange", support::keyword(Value::list([] as [Value; 0])), &["change", "atomic"]))
            upsert? false
            public? false
        }
        update :update2 {
            argument :nothing, :integer
        }
    }
    preparations {
        prepare build(load: [:id])
    }
}

resource! {
    pub Broken55, name: "Broken55", domain: WorldDomain, data_layer: ::ash::data_layer::ets::Ets, authorizers: [::ash::policy::PolicyAuthorizer];
    resource {
        plural_name :one
    }
    attributes {
        integer_primary_key :id
        attribute :address, WorldAddress {
            description "with \"quotes\""
            sensitive? true
        }
        attribute :code, :ci_string {
            default "Abc"
            always_select? false
        }
        timestamps()
        create_timestamp :made_at, public?: true
    }
    calculations {
        calculate :calc_b, :string, expr(id)
        calculate :calc_c?, :auto, expr((2 + 2))
    }
    aggregates {
        min :agg_a, WorldComment, :likes {
            public? true
            authorize? true
        }
        max :agg_b, :comments, :a_id {
            authorize? false
        }
    }
    identities {
    }
    actions {
        default_accept []
        defaults [:create, :destroy, update: []]
        create :create1 {
            accept []
            argument :min, :integer {
                default 0
                constraints [min: 0]
            }
            argument :reason, :string {
                allow_nil? true
                public? false
                sensitive? true
            }
            change ensure_selected([:id]) {
                only_when_valid? true
            }
            change prevent_change(:code)
            action_select [:id, :code, :address]
        }
        update :read {
            manual (support::stub("manual", "World.ManualUpdate", support::keyword(Value::list([] as [Value; 0])), &[]))
            argument :limit, :integer {
                constraints [min: 0]
            }
            validate negate(attribute_equals(:code, 1)) {
                always_atomic? true
            }
        }
        read :read {
            pagination {
                offset? true
                keyset? true
                paginate_by_default? true
            }
            timeout 5000
        }
        destroy :destroy5 {
            change cascade_destroy(:nothing, after_action?: false)
            delay_global_validations? false
            notifiers [(support::NamedNotifier("World.Notifier"))]
        }
    }
    policies {
        policy always() {
            access_type :strict
            forbid_unless actor_attribute_equals(:admin, true)
            authorize_if (support::stub("check", "World.Check", support::keyword(Value::list([Value::tuple([Value::atom("a"), Value::from(1)])] as [Value; 1])), &[]).check())
        }
        policy [context_equals(:a, 1), (support::stub("check", "World.Check", support::keyword(Value::list([] as [Value; 0])), &[]).check())] {
            forbid_unless relates_to_actor_via(:nothing)
            forbid_unless actor_present()
        }
        policy changing_attributes([:code]) {
            forbid_unless action_type([:read, :create])
            authorize_unless always()
        }
    }
    field_policies {
        private_fields :hide
        field_policy :* {
            authorize_if always()
        }
    }
}

resource! {
    pub Broken56, name: "Broken56", domain: WorldDomain, data_layer: ::ash::data_layer::mnesia::Mnesia;
    attributes {
        uuid_primary_key :id
        attribute :tags, {:array, :string} {
            public? true
        }
        attribute :score, :integer {
            public? true
            default -0
            description "with \"quotes\""
            sortable? false
        }
    }
    relationships {
        has_many :links, WorldLink {
            destination_attribute :a_id
        }
    }
    calculations {
        calculate :calc_b, :integer, expr((1 + 2)) {
            argument :suffix, :string {
                default "a text"
            }
            description "ünïcödé"
            field? false
        }
        calculate :calc_c?, :string, |records, _| Ok(::std::vec![::ash::Value::Nil; records.len()])
    }
    aggregates {
        first :agg_c, :links, :id {
            sort :id
            sortable? false
        }
    }
    identities {
        identity :unique1, [:id, :tags] {
            pre_check_with WorldDomain
            nils_distinct? false
            message "ünïcödé"
            all_tenants? true
        }
        identity :unique2, [:tags, :id, :score] {
            pre_check_with WorldDomain
        }
    }
    actions {
        default_accept [:tags]
        defaults [update: []]
        destroy :calc_c? {
            accept []
            argument :reason, :string
            metadata :token, :string {
                default ""
            }
        }
        read :read {
            metadata :token, :string {
                constraints [allow_empty?: true]
                allow_nil? true
            }
            modify_query |_, query| Ok(query)
            touches_resources [WorldAuthor]
        }
    }
}

resource! {
    pub Broken57, name: "Broken57", domain: WorldDomain, data_layer: ::ash::data_layer::ets::Ets;
    ets {
        transaction_group :a_group
        table :a_table
    }
    attributes {
        uuid_primary_key :id
        attribute :score, :integer {
            public? true
            default -5
            constraints [min: 0]
        }
        attribute :code, :ci_string {
            public? true
            allow_nil? false
        }
        attribute :email, WorldEmail {
            default "a@b"
            select_by_default? false
            public? false
            sortable? false
        }
    }
    relationships {
        belongs_to :author, WorldAuthor {
            primary_key? true
            public? true
            read_action_arguments %{min: 5}
            filterable? true
        }
        has_one :first_comment, WorldComment {
            destination_attribute :a_id
        }
        has_many :links, WorldLink {
            destination_attribute :a_id
        }
    }
    calculations {
        calculate :calc_a, :string, expr(if(is_nil(id), do: "a", else: "b")) {
            load [:id]
            multitenancy :bypass
        }
    }
    aggregates {
        sum :agg_c, :links, :id {
            default nil
        }
    }
    actions {
        default_accept [:code, :score, :email]
        defaults [:update]
        destroy :destroy2 {
            accept [:score, :code]
            argument :min, :integer {
                default -5
            }
            argument :notes, {:array, :string} {
                public? true
            }
            emit WorldSignals, :created
            change (support::stub("change", "World.AtomicChange", support::keyword(Value::list([] as [Value; 0])), &["change", "atomic"]))
            transaction? true
            action_select [:code, :id]
        }
        action :action5, WorldStatus {
            run |_, _| Ok(::ash::Value::Nil)
            argument :min, :map {
                description "with \"quotes\""
                allow_nil? true
            }
        }
    }
}

resource! {
    pub Broken58, name: "Broken58", domain: WorldDomain, data_layer: ::ash::data_layer::ets::Ets, primary_read_warning?: false;
    attributes {
        uuid_primary_key :id
        attribute :title, :string {
            public? true
            constraints [max_length: 10]
        }
        attribute :seen, :utc_datetime_usec {
            public? true
            description "with \"quotes\""
            sortable? true
        }
        attribute :address, WorldAddress {
            public? true
            always_select? false
            sortable? false
        }
        attribute :flag, :boolean {
            public? true
            sensitive? false
        }
        attribute :code, :ci_string {
            public? true
            constraints [casing: :upper]
            filterable? :simple_equality
        }
        attribute :score, :integer {
            public? true
        }
    }
    calculations {
        calculate :calc_a, :integer, (support::stub("calculate", "World.Calculation", support::keyword(Value::list([Value::tuple([Value::atom("a"), Value::from(1)]), Value::tuple([Value::atom("b"), Value::str("c")])] as [Value; 2])), &["calculate"])) {
            description "with \"quotes\""
            allow_nil? false
        }
    }
    actions {
        action :action1, {:array, :string} {
            run |_, _| Ok(::ash::Value::Nil)
            argument :limit, :integer
            prepare set_context(%{a: 1})
        }
        action :action2 {
            run |_, _| Ok(::ash::Value::Nil)
            allow_nil? true
            argument :limit, :integer
            argument :min, :integer {
                public? true
            }
            prepare before_action(|query, _| query)
            prepare after_action(|_, records, _| Ok(records))
        }
        destroy :destroy3 {
            accept [:address]
            argument :min, :string {
                constraints [min: 0]
            }
            argument :reason, :string {
                allow_nil? false
            }
            change select([:id])
        }
        action :action4, :string {
            run (support::stub("run", "World.Action", support::keyword(Value::list([] as [Value; 0])), &[]))
            argument :notes, {:array, :string}
            emit WorldSignals, :created
            emit WorldSignals, :changed, phase: :after_transaction, values: [id: "x"]
        }
    }
}

resource! {
    pub Broken59, name: "Broken59", domain: WorldDomain, data_layer: ::ash::data_layer::ets::Ets, authorizers: [::ash::policy::PolicyAuthorizer], primary_read_warning?: false;
    attributes {
        integer_primary_key :id
        attribute :body, :string {
            always_select? false
            sortable? true
        }
        attribute :count, :integer {
            public? true
            sortable? true
        }
        attribute :address, WorldAddress
        attribute :price, :decimal
        attribute :seen, :utc_datetime_usec {
            public? true
        }
        attribute :money, WorldMoney
        attribute :score, :integer {
            public? true
            constraints [min: 0]
            sortable? false
        }
        timestamps()
    }
    relationships {
        has_one :first_comment, WorldComment {
            destination_attribute :a_id
        }
        many_to_many :authors, WorldAuthor {
            through WorldLink
            source_attribute_on_join_resource :a_id
            destination_attribute_on_join_resource :author_id
        }
    }
    actions {
        defaults [:destroy, :read, update: []]
        read :price {
            metadata :token, :string {
                default "a text"
                description "A text"
            }
        }
        read :read5 {
            pagination {
                offset? true
                via_data_layer? :data_layer_default
            }
            argument :limit, :integer {
                description "A text"
            }
            pipe_through [:guard]
            prepare (support::stub("prepare", "World.Preparation", support::keyword(Value::list([] as [Value; 0])), &[])) {
                only_when_valid? false
            }
            touches_resources [WorldAuthor, WorldComment]
        }
    }
    preparations {
        prepare before_action(|query, _| query) {
            only_when_valid? false
        }
    }
    pipelines {
        pipeline :guard {
            change set_context(%{a: 1})
            validate attribute_in(:price, [0, 2])
            prepare (support::stub("prepare", "World.Preparation", support::keyword(Value::list([Value::tuple([Value::atom("a"), Value::from(1)])] as [Value; 1])), &[]))
        }
    }
    policies {
        policy expr((id == ^actor(:id))) {
            authorize_if relates_to_actor_via(:read5)
        }
        policy always() {
            description "with \"quotes\""
            access_type :runtime
            error_message "no"
            authorize_if actor_present()
        }
        policy [accessing_from(WorldAuthor, :comments), never()] {
            description "two\nlines"
            forbid_unless action(:read4)
        }
    }
}

resource! {
    pub Broken60, name: "Broken60", data_layer: :embedded, authorizers: [::ash::policy::PolicyAuthorizer];
    resource {
    }
    attributes {
        attribute :code, :ci_string {
            public? true
            constraints [casing: :upper]
            description "ünïcödé"
        }
        attribute :meta, :map {
            public? true
        }
        attribute :body, :string {
            public? true
            default ""
        }
        attribute :email, WorldEmail {
            public? true
        }
    }
    relationships {
        has_many :reason, WorldComment {
            destination_attribute :a_id
            could_be_related_at_creation? true
        }
        has_one :first_comment, WorldComment {
            destination_attribute :a_id
            relationship_context %{a: 1}
        }
        has_many :links, WorldLink {
            destination_attribute :a_id
        }
    }
    calculations {
        calculate :calc_c?, :integer, (support::stub("calculate", "World.Calculation", support::keyword(Value::list([Value::tuple([Value::atom("a"), Value::from(1)]), Value::tuple([Value::atom("b"), Value::str("c")])] as [Value; 2])), &["calculate"])) {
            argument :suffix, :string
        }
    }
    actions {
        defaults [update: [], :create]
        read :read2 {
            argument :reason, :string {
                description "A text"
            }
            argument :notes, {:array, :string} {
                description "ünïcödé"
                public? true
            }
            validate attribute_equals(:body, 1) {
                message "with \"quotes\""
            }
            get? false
        }
        create :links {
            accept [:body]
            argument :min, :integer
            argument :limit, :integer {
                constraints [min: -10, max: 100]
            }
            change optimistic_lock(:email)
            upsert_condition expr((id == "x"))
        }
        create :create5
    }
    policies {
        bypass [(support::stub("check", "World.Check", support::keyword(Value::list([] as [Value; 0])), &[]).check()), always()] {
            authorize_if relates_to_actor_via(:links)
            authorize_unless actor_attribute_equals(:admin, true)
            authorize_if action(:create4)
        }
        policy [always(), context_equals(:a, 1)] {
            access_type :strict
            forbid_if selecting(:code)
            authorize_unless never()
        }
        bypass always() {
            authorize_if actor_present()
            authorize_if always()
            authorize_if action(:create4)
        }
    }
}

