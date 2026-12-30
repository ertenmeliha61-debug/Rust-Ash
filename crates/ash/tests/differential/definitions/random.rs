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
        Definition::Resource("Random1", Random1::try_resource),
        Definition::Resource("Random2", Random2::try_resource),
        Definition::Resource("Random3", Random3::try_resource),
        Definition::Resource("Random4", Random4::try_resource),
        Definition::Resource("Random5", Random5::try_resource),
        Definition::Resource("Random6", Random6::try_resource),
        Definition::Resource("Random7", Random7::try_resource),
        Definition::Resource("Random8", Random8::try_resource),
        Definition::Resource("Random9", Random9::try_resource),
        Definition::Resource("Random10", Random10::try_resource),
        Definition::Resource("Random11", Random11::try_resource),
        Definition::Resource("Random12", Random12::try_resource),
        Definition::Resource("Random13", Random13::try_resource),
        Definition::Resource("Random14", Random14::try_resource),
        Definition::Resource("Random15", Random15::try_resource),
        Definition::Resource("Random16", Random16::try_resource),
        Definition::Resource("Random17", Random17::try_resource),
        Definition::Resource("Random18", Random18::try_resource),
        Definition::Resource("Random19", Random19::try_resource),
        Definition::Resource("Random20", Random20::try_resource),
        Definition::Resource("Random21", Random21::try_resource),
        Definition::Resource("Random22", Random22::try_resource),
        Definition::Resource("Random23", Random23::try_resource),
        Definition::Resource("Random24", Random24::try_resource),
        Definition::Resource("Random25", Random25::try_resource),
        Definition::Resource("Random26", Random26::try_resource),
        Definition::Resource("Random27", Random27::try_resource),
        Definition::Resource("Random28", Random28::try_resource),
        Definition::Resource("Random29", Random29::try_resource),
        Definition::Resource("Random30", Random30::try_resource),
        Definition::Resource("Random31", Random31::try_resource),
        Definition::Resource("Random32", Random32::try_resource),
        Definition::Resource("Random33", Random33::try_resource),
        Definition::Resource("Random34", Random34::try_resource),
        Definition::Resource("Random35", Random35::try_resource),
        Definition::Resource("Random36", Random36::try_resource),
        Definition::Resource("Random37", Random37::try_resource),
        Definition::Resource("Random38", Random38::try_resource),
        Definition::Resource("Random39", Random39::try_resource),
        Definition::Resource("Random40", Random40::try_resource),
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
    pub Random1, name: "Random1", domain: WorldDomain, data_layer: ::ash::data_layer::ets::Ets, authorizers: [::ash::policy::PolicyAuthorizer];
    attributes {
        uuid_primary_key :id
        attribute :flag, :boolean {
            public? true
            default false
            writable? false
            filterable? false
        }
        attribute :score, :integer {
            public? true
            writable? true
        }
        attribute :address, WorldAddress {
            sortable? false
        }
        attribute :tags, {:array, :string} {
            default []
        }
        attribute :count, :integer {
            public? true
            constraints [min: -10, max: 100]
        }
    }
    relationships {
        has_many :links, WorldLink {
            destination_attribute :a_id
        }
        belongs_to :author, WorldAuthor {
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
    code_interface {
        namespace :admin
        define :do_read2 {
            action :read2
            get_by [:id]
        }
        define :read4 {
            action :read4
        }
        define_calculation :calc_a, calculation: :calc_a, args: [arg: :suffix]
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
    pub Random2, name: "Random2", domain: WorldDomain, data_layer: ::ash::data_layer::ets::Ets;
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
    pub Random3, name: "Random3", domain: WorldDomain, data_layer: ::ash::data_layer::mnesia::Mnesia;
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
        attribute :born, :date {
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
            argument :min, :integer {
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
    pub Random4, name: "Random4", domain: WorldDomain, data_layer: ::ash::data_layer::mnesia::Mnesia, primary_read_warning?: false;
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
        belongs_to :author, WorldAuthor {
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
            validate string_length(:status, min: 1, max: 5) {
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
    pub Random5, name: "Random5", domain: WorldDomain, data_layer: ::ash::data_layer::ets::Ets;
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
        attribute :born, :date {
            public? true
            sensitive? false
            always_select? true
        }
        attribute :email, WorldEmail
        attribute :money, WorldMoney
        update_timestamp :touched_at, type: :utc_datetime
    }
    calculations {
        calculate :calc_a, :auto, expr(id) {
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
        create :create3 {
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
    pub Random6, name: "Random6", domain: WorldDomain, data_layer: ::ash::data_layer::ets::Ets, authorizers: [::ash::policy::PolicyAuthorizer], simple_notifiers: [(support::NamedNotifier("World.Notifier"))];
    resource {
        atomic_validation_default_target_attribute :price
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
    code_interface {
        define :read3 {
            action :read3
        }
        define :update2 {
            action :update2
            args [:notes, :min]
            exclude_inputs [:status]
        }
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
    pub Random7, name: "Random7", domain: WorldDomain, data_layer: ::ash::data_layer::ets::Ets, authorizers: [::ash::policy::PolicyAuthorizer];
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
            change get_and_lock_for_update()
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
    pub Random8, name: "Random8", domain: WorldDomain, data_layer: ::ash::data_layer::ets::Ets, notifiers: [::ash::notifier::pub_sub::PubSub];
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
        attribute :body, :string {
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
            run (support::stub("run", "World.Action", support::keyword(Value::list([Value::tuple([Value::atom("a"), Value::from(1)])] as [Value; 1])), &[]))
            transaction? true
            touches_resources [WorldAuthor, WorldComment]
        }
        read :read2 {
            filter expr((id == "x"))
            prepare set_context(%{a: 1}) {
                only_when_valid? true
            }
        }
        destroy :destroy3 {
            accept [:score, :born]
            allow_nil_input [:born]
            metadata :token, :string
            change filter(expr((not is_nil(id))))
            soft? true
            atomic_upgrade_with nil
            transaction? true
        }
    }
    code_interface {
        define :do_action1 {
            action :action1
        }
        define :do_read2 {
            action :read2
            get_by [:id]
            not_found_error? false
        }
        define_calculation :calculate_calc_a, calculation: :calc_a, args: []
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
    pub Random9, name: "Random9", domain: WorldDomain, data_layer: ::ash::data_layer::ets::Ets, primary_read_warning?: false;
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
            constraints [min_length: 1, trim?: false]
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
                offset? true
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
    pub Random10, name: "Random10", domain: WorldDomain, data_layer: ::ash::data_layer::ets::Ets, notifiers: [::ash::notifier::pub_sub::PubSub];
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
        calculate :calc_a, :integer, expr((1 + 2)) {
            argument :suffix, :string
        }
        calculate :calc_c?, :string, expr(if(is_nil(id), do: "a", else: "b")) {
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
    pub Random11, name: "Random11", domain: WorldDomain, data_layer: ::ash::data_layer::ets::Ets, primary_read_warning?: false;
    attributes {
        uuid_primary_key :id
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
        calculate :calc_c?, :string, |records, _| Ok(::std::vec![::ash::Value::Nil; records.len()]) {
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
    pub Random12, name: "Random12", domain: WorldDomain, data_layer: ::ash::data_layer::ets::Ets;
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
            change (support::stub("change", "World.Change", support::keyword(Value::list([Value::tuple([Value::atom("a"), Value::from(1)]), Value::tuple([Value::atom("b"), Value::list([Value::tuple([Value::atom("c"), Value::atom("d")])] as [Value; 1])])] as [Value; 2])), &["change"]))
        }
        update :update4 {
            accept [:code, :flag, :status, :born]
            require_attributes [:status]
            argument :min, :integer
            change after_transaction(|_, result, _| result, prepend?: true) {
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
    code_interface {
        define :update3 {
            action :update3
            args [optional: :min]
        }
        define :update4 {
            action :update4
            exclude_inputs [:flag]
        }
        define_calculation :calculate_calc_a, calculation: :calc_a, args: []
    }
}

resource! {
    pub Random13, name: "Random13", domain: WorldDomain, data_layer: ::ash::data_layer::ets::Ets, simple_notifiers: [(support::NamedNotifier("World.Notifier"))];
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
        calculate :calc_a, :string, expr(if(is_nil(id), do: "a", else: "b")) {
            allow_nil? false
        }
        calculate :calc_b, :auto, expr(id) {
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
    code_interface {
        define :do_create1 {
            action :create1
            args [optional: :reason, :notes]
        }
        define_calculation :calculate_calc_a, calculation: :calc_a, args: [ref: :id]
    }
}

resource! {
    pub Random14, name: "Random14", domain: WorldDomain, data_layer: ::ash::data_layer::simple::Simple;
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
        read :read {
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
        create :create {
            accept [:seen, :address]
            change after_transaction(|_, result, _| result, prepend?: true) {
                where [attribute_does_not_equal(:seen, "x")]
            }
            change after_action(|_, record, _| Ok(record)) {
                description "ünïcödé"
                always_atomic? true
            }
        }
    }
    preparations {
    }
    pipelines {
        pipeline :audit {
            change prevent_change(:born)
        }
        pipeline :guard {
            change (support::stub("change", "World.Change", support::keyword(Value::list([] as [Value; 0])), &["change"]))
            validate present(:address)
            prepare (support::stub("prepare", "World.Preparation", support::keyword(Value::list([] as [Value; 0])), &[]))
        }
    }
}

resource! {
    pub Random15, name: "Random15", data_layer: :embedded, authorizers: [::ash::policy::PolicyAuthorizer];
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
        attribute :meta, :map {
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
        policy [context_equals(:a, 1), (support::stub("check", "World.Check", support::keyword(Value::list([] as [Value; 0])), &[]).check())] {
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
    pub Random16, name: "Random16", domain: WorldDomain, data_layer: ::ash::data_layer::ets::Ets;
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
                constraints [min: -10, max: 100]
                public? true
            }
            change set_new_attribute(:body, nil)
            change cascade_destroy(:comments, after_action?: false)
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
            change set_new_attribute(:flag, nil)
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
    code_interface {
        namespace :admin
        define :do_create3 {
            action :create3
        }
        define :destroy4 {
            action :destroy4
        }
        define :destroy5 {
            action :destroy5
        }
    }
}

resource! {
    pub Random17, name: "Random17", domain: WorldDomain, data_layer: ::ash::data_layer::ets::Ets;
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
            public? true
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
    code_interface {
        define :do_destroy4 {
            action :destroy4
        }
    }
}

resource! {
    pub Random18, name: "Random18", domain: WorldDomain, data_layer: ::ash::data_layer::ets::Ets;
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
            argument :suffix, :string {
                constraints [length_count: :bytes]
                allow_expr? true
            }
            load [:id]
        }
    }
    actions {
        default_accept :*
        defaults [:update]
        action :action3, :string {
            run |_, _| Ok(::ash::Value::Nil)
            argument :reason, :string
            validate (support::stub("validate", "World.Validation", support::keyword(Value::list([Value::tuple([Value::atom("a"), Value::atom("b")])] as [Value; 1])), &["validate"])) {
                message "with \"quotes\""
                before_action? false
            }
            allow_nil? false
            touches_resources [WorldAuthor]
        }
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
            upsert_condition expr((is_nil(id) or (id != "a")))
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
    pub Random19, name: "Random19", domain: WorldDomain, data_layer: ::ash::data_layer::ets::Ets;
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
            argument :suffix, :string {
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
        identity :unique2, [:body, :id] {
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
            change before_action(|changeset, _| changeset, prepend?: true)
            validate (support::stub("validate", "World.Validation", support::keyword(Value::list([] as [Value; 0])), &["validate"]))
            prepare build(load: [:id])
        }
    }
}

resource! {
    pub Random20, name: "Random20", domain: WorldDomain, data_layer: ::ash::data_layer::ets::Ets, simple_notifiers: [(support::NamedNotifier("World.Notifier"))];
    attributes {
        uuid_primary_key :id
        attribute :meta, :map {
            public? true
            constraints [fields: [a: [type: :integer, allow_nil?: false], b: [type: {:array, :string}, constraints: [min_length: 1]]]]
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
            argument :suffix, :string {
                default "a text"
                allow_nil? false
            }
            filterable? true
        }
    }
    identities {
        identity :unique1, [:count] {
            pre_check_with WorldDomain
            message "with \"quotes\""
            all_tenants? true
        }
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
    pub Random21, name: "Random21", domain: WorldDomain, data_layer: ::ash::data_layer::ets::Ets, notifiers: [::ash::notifier::pub_sub::PubSub];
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
        identity :unique2, [:id, :price]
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
            argument :min, :integer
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
    pub Random22, name: "Random22", domain: WorldDomain, data_layer: ::ash::data_layer::ets::Ets, authorizers: [::ash::policy::PolicyAuthorizer];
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
        calculate :calc_a, :string, expr(id)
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
            authorize_if context_equals(:a, 1)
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
    pub Random23, name: "Random23", domain: WorldDomain, data_layer: ::ash::data_layer::simple::Simple, notifiers: [::ash::notifier::pub_sub::PubSub, (support::NamedNotifier("World.Notifier"))];
    attributes {
        uuid_primary_key :id
        attribute :code, :ci_string {
            select_by_default? true
        }
        attribute :born, :date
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
            filterable? false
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
    }
    preparations {
        prepare build(sort: [id: :desc], limit: 3)
    }
    multitenancy {
        attribute :born
    }
    code_interface {
        define :do_destroy5 {
            action :destroy5
        }
        define :do_read4 {
            action :read4
        }
        define_calculation :calculate_calc_c?, calculation: :calc_c?, args: [:nothing]
        define_calculation :calc_a, calculation: :calc_a, args: [:nothing]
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
    pub Random24, name: "Random24", domain: WorldDomain, data_layer: ::ash::data_layer::ets::Ets, notifiers: [::ash::notifier::pub_sub::PubSub];
    attributes {
        uuid_primary_key :id
        attribute :flag, :boolean {
            public? true
            writable? false
        }
        attribute :email, WorldEmail
        attribute :meta, :map {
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
    pub Random25, name: "Random25", domain: WorldDomain, data_layer: ::ash::data_layer::ets::Ets, authorizers: [::ash::policy::PolicyAuthorizer];
    attributes {
        uuid_primary_key :id
        attribute :status, WorldStatus {
            match_other_defaults? true
        }
        attribute :body, :string {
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
            always_select? false
        }
        timestamps()
    }
    calculations {
        calculate :calc_c?, :auto, expr((1 + 2))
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
            argument :limit, :integer {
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
    code_interface {
        define :read3 {
            action :read3
            args [:reason]
            get_by [:id]
            not_found_error? false
        }
        define :update5 {
            action :update5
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
    pub Random26, name: "Random26", domain: WorldDomain, data_layer: ::ash::data_layer::ets::Ets, authorizers: [::ash::policy::PolicyAuthorizer], primary_read_warning?: false;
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
            accept [:status, :address]
            argument :limit, :integer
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
    pub Random27, name: "Random27", domain: WorldDomain, data_layer: ::ash::data_layer::ets::Ets;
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
            sensitive? true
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
        destroy :destroy {
            argument :min, :integer
            change set_attribute(:code, nil)
            description "two\nlines"
            skip_global_validations? true
        }
    }
}

resource! {
    pub Random28, name: "Random28", domain: WorldDomain, data_layer: ::ash::data_layer::ets::Ets;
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
    }
    calculations {
        calculate :calc_a, :boolean, expr((is_nil(id) and (not is_nil(id)))) {
            sensitive? true
        }
        calculate :calc_c?, :string, expr(id)
    }
    identities {
        identity :unique1, [:id, :status]
        identity :unique2, [:id, :count] {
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
    pub Random29, name: "Random29", domain: WorldDomain, data_layer: ::ash::data_layer::ets::Ets;
    ets {
    }
    attributes {
        integer_primary_key :id
        attribute :email, WorldEmail {
            sensitive? true
        }
        attribute :code, :ci_string {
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
            prepare (support::stub("prepare", "World.Preparation", support::keyword(Value::list([Value::tuple([Value::atom("a"), Value::from(1)])] as [Value; 1])), &[]))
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
    code_interface {
        define :do_action4 {
            action :action4
            args [:reason]
        }
        define :do_read5 {
            action :read5
            args [:reason, :notes]
            custom_input :extra, :string {
                allow_nil? true
                transform {
                    to :reason
                    using |value| Ok(value)
                }
            }
        }
        define_calculation :calc_c?, calculation: :calc_c?, args: []
    }
}

resource! {
    pub Random30, name: "Random30", domain: WorldDomain, data_layer: ::ash::data_layer::ets::Ets;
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
        attribute :price, :decimal {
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
    pub Random31, name: "Random31", domain: WorldDomain, data_layer: ::ash::data_layer::ets::Ets;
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
            filterable? true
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
            where expr((not is_nil(id)))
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
            accept [:tags, :title]
            argument :min, :integer
            argument :notes, {:array, :string}
            description "A text"
        }
    }
}

resource! {
    pub Random32, name: "Random32", domain: WorldDomain, data_layer: ::ash::data_layer::simple::Simple, notifiers: [::ash::notifier::pub_sub::PubSub, (support::NamedNotifier("World.Notifier"))];
    resource {
    }
    attributes {
        attribute :id, :string, primary_key?: true, allow_nil?: false, public?: true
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
        }
    }
    actions {
        defaults [:destroy, :read]
        update :update {
            accept [:email, :seen]
            validate (support::stub("validate", "World.Validation", support::keyword(Value::list([] as [Value; 0])), &["validate"])) {
                before_action? false
            }
            atomic_upgrade? true
        }
    }
    code_interface {
        namespace :admin
        define_calculation :calc_a, calculation: :calc_a, args: [ref: :id]
    }
    pub_sub {
        module (support::Broker)
        name :a_server
        publish_all :destroy, ["a", :id]
    }
}

resource! {
    pub Random33, name: "Random33", domain: WorldDomain, data_layer: ::ash::data_layer::ets::Ets, notifiers: [::ash::notifier::pub_sub::PubSub];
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
        calculate :calc_a, :string, expr((id <> ^arg(:suffix))) {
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
    pub Random34, name: "Random34", domain: WorldDomain, data_layer: ::ash::data_layer::ets::Ets;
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
            filter expr((id == ^arg(:notes)))
            pagination {
                offset? true
                keyset? true
                required? true
            }
            manual (support::stub("manual", "World.ManualRead", support::keyword(Value::list([] as [Value; 0])), &[]))
            argument :notes, {:array, :string} {
                default ["a", "b"]
            }
            prepare after_action(|_, records, _| Ok(records))
        }
        destroy :destroy5 {
            argument :limit, :integer
            argument :reason, :string {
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
    pub Random35, name: "Random35", domain: WorldDomain, data_layer: ::ash::data_layer::ets::Ets, authorizers: [::ash::policy::PolicyAuthorizer], notifiers: [::ash::notifier::pub_sub::PubSub, (support::NamedNotifier("World.Notifier"))], primary_read_warning?: false;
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
            change cascade_destroy(:nothing, after_action?: false)
        }
        pipeline :guard {
            change set_context(%{a: 1})
            validate one_of(:email, [:a, :b])
        }
    }
    code_interface {
        namespace :admin
        define :do_destroy4 {
            action :destroy4
            require_reference? false
        }
        define :read {
            action :read
            args [:notes, :min]
            custom_input :extra, :string {
                allow_nil? true
                transform {
                    to :reason
                    using |value| Ok(value)
                }
            }
        }
        define :do_read1 {
            action :read1
            get? true
            exclude_inputs [:reason]
        }
        define :update3 {
            action :update3
        }
        define_calculation :calc_a, calculation: :calc_a, args: []
        define_calculation :calculate_calc_c?, calculation: :calc_c?, args: [arg: :suffix]
    }
    policies {
        default_access_type :strict
        policy [context_equals(:a, 1), action_type([:read, :create])] {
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
    pub Random36, name: "Random36", data_layer: :embedded;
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
        attribute :meta, :map {
            public? true
            select_by_default? false
            allow_nil? false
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
    pub Random37, name: "Random37", domain: WorldDomain, data_layer: ::ash::data_layer::ets::Ets, authorizers: [::ash::policy::PolicyAuthorizer], primary_read_warning?: false;
    attributes {
        uuid_primary_key :id
        attribute :body, :string {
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
            argument :notes, {:array, :string} {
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
    code_interface {
        define :do_read2 {
            action :read2
            args [:notes]
        }
        define :update1 {
            action :update1
            args [optional: :notes]
        }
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
    pub Random38, name: "Random38", domain: WorldDomain, data_layer: ::ash::data_layer::ets::Ets;
    attributes {
        uuid_primary_key :id
        attribute :title, :string {
            public? true
        }
        attribute :status, WorldStatus {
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
        identity :unique1, [:email] {
            pre_check_with WorldDomain
        }
        identity :unique2, [:title, :price, :count] {
            pre_check_with WorldDomain
        }
    }
    actions {
        defaults [:update]
        create :create3 {
            accept [:status, :title, :count, :price]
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
    pub Random39, name: "Random39", domain: WorldDomain, data_layer: ::ash::data_layer::simple::Simple;
    attributes {
        uuid_primary_key :id
        attribute :meta, :map {
            public? true
            default %{"a" => 1}
            allow_nil? false
            writable? true
        }
        attribute :address, WorldAddress {
            allow_nil? true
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
        }
        create :create {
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
    code_interface {
        define :destroy {
            action :destroy
        }
        define :do_read4 {
            action :read4
            get? true
        }
    }
}

resource! {
    pub Random40, name: "Random40", domain: WorldDomain, data_layer: ::ash::data_layer::ets::Ets, authorizers: [::ash::policy::PolicyAuthorizer], simple_notifiers: [(support::NamedNotifier("World.Notifier"))];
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
        }
        destroy :destroy5 {
            argument :reason, :string {
                description "with \"quotes\""
            }
            argument :notes, {:array, :string}
            metadata :token, :string {
                allow_nil? true
            }
            change debug_log(:here)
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
    code_interface {
        define :create {
            action :create
            args [:min]
        }
        define :read4 {
            action :read4
        }
    }
    policies {
        bypass always() {
            authorize_if always()
            authorize_if always()
            forbid_unless changing_attributes([:score])
        }
        policy_group expr((id == ^actor(:id))) {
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

