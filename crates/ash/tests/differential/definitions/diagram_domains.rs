// Generated from the definitions in Elixir by tools/differential/definitions.
use ash::prelude::*;
use super::support::{self, Definition};
use super::random::*;
use super::shown_definitions::*;

pub fn definitions() -> Vec<Definition> {
    vec![
        Definition::Domain("Diagram.Domain1", DiagramDomain1::try_domain),
        Definition::Domain("Diagram.Domain2", DiagramDomain2::try_domain),
        Definition::Domain("Diagram.Domain3", DiagramDomain3::try_domain),
        Definition::Domain("Diagram.Domain4", DiagramDomain4::try_domain),
        Definition::Domain("Diagram.Domain5", DiagramDomain5::try_domain),
        Definition::Domain("Diagram.Domain6", DiagramDomain6::try_domain),
        Definition::Domain("Diagram.Domain7", DiagramDomain7::try_domain),
        Definition::Domain("Diagram.Domain8", DiagramDomain8::try_domain),
        Definition::Resource("Diagram.Chart1", DiagramChart1::try_resource),
        Definition::Resource("Diagram.Chart2", DiagramChart2::try_resource),
        Definition::Resource("Diagram.Chart3", DiagramChart3::try_resource),
        Definition::Resource("Diagram.Chart4", DiagramChart4::try_resource),
        Definition::Resource("Diagram.Chart5", DiagramChart5::try_resource),
        Definition::Resource("Diagram.Chart6", DiagramChart6::try_resource),
        Definition::Resource("Diagram.Chart7", DiagramChart7::try_resource),
        Definition::Resource("Diagram.Chart8", DiagramChart8::try_resource),
        Definition::Resource("Diagram.Chart9", DiagramChart9::try_resource),
        Definition::Resource("Diagram.Chart10", DiagramChart10::try_resource),
        Definition::Resource("Diagram.Chart11", DiagramChart11::try_resource),
        Definition::Resource("Diagram.Chart12", DiagramChart12::try_resource),
        Definition::Resource("Diagram.Chart13", DiagramChart13::try_resource),
        Definition::Resource("Diagram.Chart14", DiagramChart14::try_resource),
        Definition::Resource("Diagram.Chart15", DiagramChart15::try_resource),
        Definition::Resource("Diagram.Chart16", DiagramChart16::try_resource),
        Definition::Resource("Diagram.Chart17", DiagramChart17::try_resource),
        Definition::Resource("Diagram.Chart18", DiagramChart18::try_resource),
        Definition::Resource("Diagram.Chart19", DiagramChart19::try_resource),
        Definition::Resource("Diagram.Chart20", DiagramChart20::try_resource),
        Definition::Resource("Diagram.Chart21", DiagramChart21::try_resource),
        Definition::Resource("Diagram.Chart22", DiagramChart22::try_resource),
        Definition::Resource("Diagram.Chart23", DiagramChart23::try_resource),
        Definition::Resource("Diagram.Chart24", DiagramChart24::try_resource),
        Definition::Resource("Diagram.Chart25", DiagramChart25::try_resource),
        Definition::Resource("Diagram.Chart26", DiagramChart26::try_resource),
        Definition::Resource("Diagram.Chart27", DiagramChart27::try_resource),
        Definition::Resource("Diagram.Chart28", DiagramChart28::try_resource),
        Definition::Resource("Diagram.Chart29", DiagramChart29::try_resource),
        Definition::Resource("Diagram.Chart30", DiagramChart30::try_resource),
        Definition::Resource("Diagram.Chart31", DiagramChart31::try_resource),
        Definition::Resource("Diagram.Chart32", DiagramChart32::try_resource),
        Definition::Resource("Diagram.Chart33", DiagramChart33::try_resource),
        Definition::Resource("Diagram.Chart34", DiagramChart34::try_resource),
        Definition::Resource("Diagram.Chart35", DiagramChart35::try_resource),
        Definition::Resource("Diagram.Chart36", DiagramChart36::try_resource),
        Definition::Resource("Diagram.Chart37", DiagramChart37::try_resource),
        Definition::Resource("Diagram.Chart38", DiagramChart38::try_resource),
        Definition::Resource("Diagram.Chart39", DiagramChart39::try_resource),
        Definition::Resource("Diagram.Chart40", DiagramChart40::try_resource),
    ]
}

domain! {
    pub DiagramDomain1, name: "Diagram.Domain1", validate_config_inclusion?: false;
    resources {
        resource WorldAddress
        resource WorldAuthor
        resource WorldComment
        resource WorldLink
        resource Random1
    }
}

domain! {
    pub DiagramDomain2, name: "Diagram.Domain2", validate_config_inclusion?: false;
    resources {
        resource Random2
        resource Random3
        resource Random4
        resource Random5
        resource Random6
    }
}

domain! {
    pub DiagramDomain3, name: "Diagram.Domain3", validate_config_inclusion?: false;
    resources {
        resource Random7
        resource Random8
        resource Random9
        resource Random10
        resource Random12
    }
}

domain! {
    pub DiagramDomain4, name: "Diagram.Domain4", validate_config_inclusion?: false;
    resources {
        resource Random13
        resource Random14
        resource Random16
        resource Random17
        resource Random18
    }
}

domain! {
    pub DiagramDomain5, name: "Diagram.Domain5", validate_config_inclusion?: false;
    resources {
        resource Random19
        resource Random21
        resource Random22
        resource Random23
        resource Random24
    }
}

domain! {
    pub DiagramDomain6, name: "Diagram.Domain6", validate_config_inclusion?: false;
    resources {
        resource Random27
        resource Random28
        resource Random33
        resource Random34
        resource Random35
    }
}

domain! {
    pub DiagramDomain7, name: "Diagram.Domain7", validate_config_inclusion?: false;
    resources {
        resource Random36
        resource Random38
        resource Random39
        resource Random40
        resource ShownAddress
    }
}

domain! {
    pub DiagramDomain8, name: "Diagram.Domain8", validate_config_inclusion?: false;
    resources {
        resource ShownAuthor
        resource ShownPost
        resource ShownFew
    }
}

resource! {
    pub DiagramChart1, name: "Diagram.Chart1", domain: WorldDomain, authorizers: [::ash::policy::PolicyAuthorizer];
    attributes {
        uuid_primary_key :id
        attribute :name, :string, public?: true
    }
    actions {
        defaults [:read, :destroy, create: :*, update: :*]
    }
    policies {
        policy always() {
            forbid_if always()
            authorize_if always()
        }
        policy expr((name == "x")) {
            forbid_unless expr((name == "x"))
            authorize_if expr((name == "x"))
            authorize_if changing_attributes([:name])
        }
    }
}

resource! {
    pub DiagramChart2, name: "Diagram.Chart2", domain: WorldDomain, authorizers: [::ash::policy::PolicyAuthorizer];
    attributes {
        uuid_primary_key :id
        attribute :name, :string, public?: true
    }
    actions {
        defaults [:read, :destroy, create: :*, update: :*]
    }
    policies {
        policy action(:read) {
            authorize_if actor_present()
            authorize_if changing_attributes([:name])
        }
        bypass action(:read) {
            authorize_if changing_attributes([:name])
        }
        policy action_type([:create, :read]) {
            forbid_if always()
            authorize_if expr((name == "x"))
        }
    }
}

resource! {
    pub DiagramChart3, name: "Diagram.Chart3", domain: WorldDomain, authorizers: [::ash::policy::PolicyAuthorizer];
    attributes {
        uuid_primary_key :id
        attribute :name, :string, public?: true
    }
    actions {
        defaults [:read, :destroy, create: :*, update: :*]
    }
    policies {
        policy actor_present() {
            authorize_if action_type([:create, :read])
            authorize_if expr((name == "x"))
        }
        policy [actor_present(), action(:update)] {
            description "About it"
            forbid_if action(:read)
            forbid_if never()
            forbid_unless never()
            authorize_if changing_attributes([:name])
        }
        policy changing_attributes([:name]) {
            forbid_if action_type([:create, :read])
            forbid_unless actor_present()
            forbid_unless actor_attribute_equals(:admin, true)
            authorize_if changing_attributes([:name])
        }
    }
}

resource! {
    pub DiagramChart4, name: "Diagram.Chart4", domain: WorldDomain, authorizers: [::ash::policy::PolicyAuthorizer];
    attributes {
        uuid_primary_key :id
        attribute :name, :string, public?: true
    }
    actions {
        defaults [:read, :destroy, create: :*, update: :*]
    }
    policies {
        bypass actor_attribute_equals(:admin, true) {
            authorize_if actor_attribute_equals(:admin, true)
        }
        policy changing_attributes([:name]) {
            description "About it"
            authorize_if never()
        }
    }
}

resource! {
    pub DiagramChart5, name: "Diagram.Chart5", domain: WorldDomain, authorizers: [::ash::policy::PolicyAuthorizer];
    attributes {
        uuid_primary_key :id
        attribute :name, :string, public?: true
    }
    actions {
        defaults [:read, :destroy, create: :*, update: :*]
    }
    policies {
        bypass always() {
            description "About it"
            authorize_if never()
        }
        bypass action_type([:create, :read]) {
            description "About it"
            authorize_if action(:read)
        }
        bypass changing_attributes([:name]) {
            description "About it"
            authorize_if expr((name == "x"))
        }
    }
}

resource! {
    pub DiagramChart6, name: "Diagram.Chart6", domain: WorldDomain, authorizers: [::ash::policy::PolicyAuthorizer];
    attributes {
        uuid_primary_key :id
        attribute :name, :string, public?: true
    }
    actions {
        defaults [:read, :destroy, create: :*, update: :*]
    }
    policies {
        policy [actor_present(), action(:update)] {
            description "About it"
            authorize_if action_type([:create, :read])
            forbid_unless expr((name == "x"))
            authorize_if action_type([:create, :read])
        }
        policy actor_present() {
            authorize_if never()
            authorize_if always()
        }
    }
}

resource! {
    pub DiagramChart7, name: "Diagram.Chart7", domain: WorldDomain, authorizers: [::ash::policy::PolicyAuthorizer];
    attributes {
        uuid_primary_key :id
        attribute :name, :string, public?: true
    }
    actions {
        defaults [:read, :destroy, create: :*, update: :*]
    }
    policies {
        policy actor_attribute_equals(:admin, true) {
            description "About it"
            forbid_unless never()
            authorize_if changing_attributes([:name])
        }
    }
}

resource! {
    pub DiagramChart8, name: "Diagram.Chart8", domain: WorldDomain, authorizers: [::ash::policy::PolicyAuthorizer];
    attributes {
        uuid_primary_key :id
        attribute :name, :string, public?: true
    }
    actions {
        defaults [:read, :destroy, create: :*, update: :*]
    }
    policies {
        bypass changing_attributes([:name]) {
            authorize_if action_type([:create, :read])
        }
    }
}

resource! {
    pub DiagramChart9, name: "Diagram.Chart9", domain: WorldDomain, authorizers: [::ash::policy::PolicyAuthorizer];
    attributes {
        uuid_primary_key :id
        attribute :name, :string, public?: true
    }
    actions {
        defaults [:read, :destroy, create: :*, update: :*]
    }
    policies {
        policy action_type([:create, :read]) {
            description "About it"
            authorize_if never()
        }
        policy changing_attributes([:name]) {
            forbid_if action(:read)
            authorize_if actor_present()
        }
    }
}

resource! {
    pub DiagramChart10, name: "Diagram.Chart10", domain: WorldDomain, authorizers: [::ash::policy::PolicyAuthorizer];
    attributes {
        uuid_primary_key :id
        attribute :name, :string, public?: true
    }
    actions {
        defaults [:read, :destroy, create: :*, update: :*]
    }
    policies {
        policy always() {
            description "About it"
            forbid_if action(:read)
            forbid_unless expr((name == "x"))
            forbid_if expr((name == "x"))
            authorize_if never()
        }
        policy expr((name == "x")) {
            authorize_if action_type([:create, :read])
            authorize_if actor_attribute_equals(:admin, true)
        }
        policy actor_attribute_equals(:admin, true) {
            description "About it"
            authorize_if expr((name == "x"))
            authorize_if expr((name == "x"))
            authorize_if expr((name == "x"))
        }
    }
}

resource! {
    pub DiagramChart11, name: "Diagram.Chart11", domain: WorldDomain, authorizers: [::ash::policy::PolicyAuthorizer];
    attributes {
        uuid_primary_key :id
        attribute :name, :string, public?: true
    }
    actions {
        defaults [:read, :destroy, create: :*, update: :*]
    }
    policies {
        policy action_type([:create, :read]) {
            authorize_if actor_present()
        }
        policy action_type([:create, :read]) {
            authorize_if changing_attributes([:name])
            authorize_if actor_present()
        }
        policy always() {
            forbid_if actor_attribute_equals(:admin, true)
            authorize_if never()
        }
    }
}

resource! {
    pub DiagramChart12, name: "Diagram.Chart12", domain: WorldDomain, authorizers: [::ash::policy::PolicyAuthorizer];
    attributes {
        uuid_primary_key :id
        attribute :name, :string, public?: true
    }
    actions {
        defaults [:read, :destroy, create: :*, update: :*]
    }
    policies {
        policy changing_attributes([:name]) {
            description "About it"
            authorize_if actor_attribute_equals(:admin, true)
        }
        policy changing_attributes([:name]) {
            forbid_if always()
            authorize_if actor_attribute_equals(:admin, true)
            authorize_if never()
        }
        policy action_type([:create, :read]) {
            authorize_if action_type([:create, :read])
            forbid_if never()
            authorize_if actor_attribute_equals(:admin, true)
            authorize_if never()
        }
        bypass changing_attributes([:name]) {
            description "About it"
            authorize_if changing_attributes([:name])
        }
    }
}

resource! {
    pub DiagramChart13, name: "Diagram.Chart13", domain: WorldDomain, authorizers: [::ash::policy::PolicyAuthorizer];
    attributes {
        uuid_primary_key :id
        attribute :name, :string, public?: true
    }
    actions {
        defaults [:read, :destroy, create: :*, update: :*]
    }
    policies {
        policy actor_attribute_equals(:admin, true) {
            forbid_unless expr((name == "x"))
            forbid_if expr((name == "x"))
            authorize_if expr((name == "x"))
        }
        policy actor_present() {
            description "About it"
            forbid_unless action(:read)
            authorize_if expr((name == "x"))
        }
    }
}

resource! {
    pub DiagramChart14, name: "Diagram.Chart14", domain: WorldDomain, authorizers: [::ash::policy::PolicyAuthorizer];
    attributes {
        uuid_primary_key :id
        attribute :name, :string, public?: true
    }
    actions {
        defaults [:read, :destroy, create: :*, update: :*]
    }
    policies {
        policy changing_attributes([:name]) {
            description "About it"
            forbid_unless actor_present()
            authorize_if always()
            authorize_if action_type([:create, :read])
        }
        policy [actor_present(), action(:update)] {
            description "About it"
            forbid_if actor_attribute_equals(:admin, true)
            authorize_if expr((name == "x"))
        }
        policy actor_attribute_equals(:admin, true) {
            authorize_if always()
            authorize_if action_type([:create, :read])
            forbid_unless expr((name == "x"))
            authorize_if action(:read)
        }
    }
}

resource! {
    pub DiagramChart15, name: "Diagram.Chart15", domain: WorldDomain, authorizers: [::ash::policy::PolicyAuthorizer];
    attributes {
        uuid_primary_key :id
        attribute :name, :string, public?: true
    }
    actions {
        defaults [:read, :destroy, create: :*, update: :*]
    }
    policies {
        bypass changing_attributes([:name]) {
            authorize_if actor_attribute_equals(:admin, true)
        }
        bypass always() {
            authorize_if actor_present()
        }
        bypass [actor_present(), action(:update)] {
            authorize_if actor_present()
        }
    }
}

resource! {
    pub DiagramChart16, name: "Diagram.Chart16", domain: WorldDomain, authorizers: [::ash::policy::PolicyAuthorizer];
    attributes {
        uuid_primary_key :id
        attribute :name, :string, public?: true
    }
    actions {
        defaults [:read, :destroy, create: :*, update: :*]
    }
    policies {
        bypass action(:read) {
            authorize_if changing_attributes([:name])
        }
    }
}

resource! {
    pub DiagramChart17, name: "Diagram.Chart17", domain: WorldDomain, authorizers: [::ash::policy::PolicyAuthorizer];
    attributes {
        uuid_primary_key :id
        attribute :name, :string, public?: true
    }
    actions {
        defaults [:read, :destroy, create: :*, update: :*]
    }
    policies {
        bypass [actor_present(), action(:update)] {
            authorize_if never()
        }
    }
}

resource! {
    pub DiagramChart18, name: "Diagram.Chart18", domain: WorldDomain, authorizers: [::ash::policy::PolicyAuthorizer];
    attributes {
        uuid_primary_key :id
        attribute :name, :string, public?: true
    }
    actions {
        defaults [:read, :destroy, create: :*, update: :*]
    }
    policies {
        policy actor_present() {
            description "About it"
            authorize_if actor_attribute_equals(:admin, true)
            authorize_if expr((name == "x"))
            authorize_if action_type([:create, :read])
        }
        policy expr((name == "x")) {
            forbid_unless actor_attribute_equals(:admin, true)
            authorize_if always()
        }
        bypass action_type([:create, :read]) {
            description "About it"
            authorize_if never()
        }
        policy [actor_present(), action(:update)] {
            authorize_if never()
            forbid_if action_type([:create, :read])
            forbid_unless changing_attributes([:name])
            authorize_if action_type([:create, :read])
        }
    }
}

resource! {
    pub DiagramChart19, name: "Diagram.Chart19", domain: WorldDomain, authorizers: [::ash::policy::PolicyAuthorizer];
    attributes {
        uuid_primary_key :id
        attribute :name, :string, public?: true
    }
    actions {
        defaults [:read, :destroy, create: :*, update: :*]
    }
    policies {
        policy actor_attribute_equals(:admin, true) {
            description "About it"
            forbid_if changing_attributes([:name])
            authorize_if always()
        }
    }
}

resource! {
    pub DiagramChart20, name: "Diagram.Chart20", domain: WorldDomain, authorizers: [::ash::policy::PolicyAuthorizer];
    attributes {
        uuid_primary_key :id
        attribute :name, :string, public?: true
    }
    actions {
        defaults [:read, :destroy, create: :*, update: :*]
    }
    policies {
        bypass always() {
            description "About it"
            authorize_if actor_present()
        }
        bypass action_type([:create, :read]) {
            description "About it"
            authorize_if actor_attribute_equals(:admin, true)
        }
        bypass action_type([:create, :read]) {
            authorize_if actor_present()
        }
        policy expr((name == "x")) {
            forbid_if actor_present()
            authorize_if expr((name == "x"))
        }
    }
}

resource! {
    pub DiagramChart21, name: "Diagram.Chart21", domain: WorldDomain, authorizers: [::ash::policy::PolicyAuthorizer];
    attributes {
        uuid_primary_key :id
        attribute :name, :string, public?: true
    }
    actions {
        defaults [:read, :destroy, create: :*, update: :*]
    }
    policies {
        policy actor_present() {
            description "About it"
            authorize_if expr((name == "x"))
            authorize_if never()
        }
        policy expr((name == "x")) {
            authorize_if always()
            forbid_unless actor_attribute_equals(:admin, true)
            authorize_if expr((name == "x"))
            authorize_if action(:read)
        }
        policy [actor_present(), action(:update)] {
            forbid_if expr((name == "x"))
            authorize_if action_type([:create, :read])
            authorize_if never()
        }
        bypass action_type([:create, :read]) {
            description "About it"
            authorize_if always()
        }
    }
}

resource! {
    pub DiagramChart22, name: "Diagram.Chart22", domain: WorldDomain, authorizers: [::ash::policy::PolicyAuthorizer];
    attributes {
        uuid_primary_key :id
        attribute :name, :string, public?: true
    }
    actions {
        defaults [:read, :destroy, create: :*, update: :*]
    }
    policies {
        policy actor_present() {
            description "About it"
            forbid_unless actor_attribute_equals(:admin, true)
            forbid_if actor_present()
            forbid_unless action_type([:create, :read])
            authorize_if actor_attribute_equals(:admin, true)
        }
    }
}

resource! {
    pub DiagramChart23, name: "Diagram.Chart23", domain: WorldDomain, authorizers: [::ash::policy::PolicyAuthorizer];
    attributes {
        uuid_primary_key :id
        attribute :name, :string, public?: true
    }
    actions {
        defaults [:read, :destroy, create: :*, update: :*]
    }
    policies {
        policy action_type([:create, :read]) {
            authorize_if expr((name == "x"))
            authorize_if always()
            authorize_if action(:read)
        }
    }
}

resource! {
    pub DiagramChart24, name: "Diagram.Chart24", domain: WorldDomain, authorizers: [::ash::policy::PolicyAuthorizer];
    attributes {
        uuid_primary_key :id
        attribute :name, :string, public?: true
    }
    actions {
        defaults [:read, :destroy, create: :*, update: :*]
    }
    policies {
        policy action_type([:create, :read]) {
            forbid_if always()
            forbid_if never()
            forbid_if never()
            authorize_if actor_attribute_equals(:admin, true)
        }
        policy action(:read) {
            description "About it"
            authorize_if changing_attributes([:name])
            authorize_if expr((name == "x"))
        }
    }
}

resource! {
    pub DiagramChart25, name: "Diagram.Chart25", domain: WorldDomain, authorizers: [::ash::policy::PolicyAuthorizer];
    attributes {
        uuid_primary_key :id
        attribute :name, :string, public?: true
    }
    actions {
        defaults [:read, :destroy, create: :*, update: :*]
    }
    policies {
        bypass always() {
            authorize_if action_type([:create, :read])
        }
    }
}

resource! {
    pub DiagramChart26, name: "Diagram.Chart26", domain: WorldDomain, authorizers: [::ash::policy::PolicyAuthorizer];
    attributes {
        uuid_primary_key :id
        attribute :name, :string, public?: true
    }
    actions {
        defaults [:read, :destroy, create: :*, update: :*]
    }
    policies {
        bypass changing_attributes([:name]) {
            description "About it"
            authorize_if always()
        }
        policy action_type([:create, :read]) {
            authorize_if changing_attributes([:name])
            authorize_if never()
            authorize_if actor_present()
        }
        policy action(:read) {
            forbid_if actor_present()
            forbid_unless actor_attribute_equals(:admin, true)
            authorize_if expr((name == "x"))
            authorize_if actor_attribute_equals(:admin, true)
        }
        bypass always() {
            authorize_if actor_attribute_equals(:admin, true)
        }
    }
}

resource! {
    pub DiagramChart27, name: "Diagram.Chart27", domain: WorldDomain, authorizers: [::ash::policy::PolicyAuthorizer];
    attributes {
        uuid_primary_key :id
        attribute :name, :string, public?: true
    }
    actions {
        defaults [:read, :destroy, create: :*, update: :*]
    }
    policies {
        bypass always() {
            authorize_if never()
        }
        policy always() {
            description "About it"
            authorize_if action(:read)
            forbid_if action(:read)
            authorize_if action(:read)
        }
        policy [actor_present(), action(:update)] {
            description "About it"
            forbid_unless actor_present()
            forbid_if never()
            authorize_if action(:read)
            authorize_if action_type([:create, :read])
        }
    }
}

resource! {
    pub DiagramChart28, name: "Diagram.Chart28", domain: WorldDomain, authorizers: [::ash::policy::PolicyAuthorizer];
    attributes {
        uuid_primary_key :id
        attribute :name, :string, public?: true
    }
    actions {
        defaults [:read, :destroy, create: :*, update: :*]
    }
    policies {
        policy actor_attribute_equals(:admin, true) {
            forbid_if changing_attributes([:name])
            forbid_unless actor_attribute_equals(:admin, true)
            forbid_if always()
            authorize_if never()
        }
        policy [actor_present(), action(:update)] {
            forbid_unless actor_attribute_equals(:admin, true)
            forbid_unless changing_attributes([:name])
            authorize_if changing_attributes([:name])
        }
    }
}

resource! {
    pub DiagramChart29, name: "Diagram.Chart29", domain: WorldDomain, authorizers: [::ash::policy::PolicyAuthorizer];
    attributes {
        uuid_primary_key :id
        attribute :name, :string, public?: true
    }
    actions {
        defaults [:read, :destroy, create: :*, update: :*]
    }
    policies {
        policy always() {
            authorize_if actor_present()
            authorize_if action(:read)
            authorize_if never()
        }
    }
}

resource! {
    pub DiagramChart30, name: "Diagram.Chart30", domain: WorldDomain, authorizers: [::ash::policy::PolicyAuthorizer];
    attributes {
        uuid_primary_key :id
        attribute :name, :string, public?: true
    }
    actions {
        defaults [:read, :destroy, create: :*, update: :*]
    }
    policies {
        bypass [actor_present(), action(:update)] {
            authorize_if changing_attributes([:name])
        }
        policy [actor_present(), action(:update)] {
            forbid_if changing_attributes([:name])
            authorize_if actor_attribute_equals(:admin, true)
        }
    }
}

resource! {
    pub DiagramChart31, name: "Diagram.Chart31", domain: WorldDomain, authorizers: [::ash::policy::PolicyAuthorizer];
    attributes {
        uuid_primary_key :id
        attribute :name, :string, public?: true
    }
    actions {
        defaults [:read, :destroy, create: :*, update: :*]
    }
    policies {
        policy actor_attribute_equals(:admin, true) {
            forbid_if changing_attributes([:name])
            forbid_unless never()
            authorize_if action_type([:create, :read])
            authorize_if expr((name == "x"))
        }
        bypass action_type([:create, :read]) {
            authorize_if action_type([:create, :read])
        }
        policy actor_present() {
            authorize_if changing_attributes([:name])
            authorize_if always()
        }
    }
}

resource! {
    pub DiagramChart32, name: "Diagram.Chart32", domain: WorldDomain, authorizers: [::ash::policy::PolicyAuthorizer];
    attributes {
        uuid_primary_key :id
        attribute :name, :string, public?: true
    }
    actions {
        defaults [:read, :destroy, create: :*, update: :*]
    }
    policies {
        bypass always() {
            authorize_if always()
        }
        bypass action(:read) {
            description "About it"
            authorize_if actor_attribute_equals(:admin, true)
        }
        bypass action(:read) {
            authorize_if actor_present()
        }
        policy changing_attributes([:name]) {
            authorize_if action_type([:create, :read])
            authorize_if action_type([:create, :read])
        }
    }
}

resource! {
    pub DiagramChart33, name: "Diagram.Chart33", domain: WorldDomain, authorizers: [::ash::policy::PolicyAuthorizer];
    attributes {
        uuid_primary_key :id
        attribute :name, :string, public?: true
    }
    actions {
        defaults [:read, :destroy, create: :*, update: :*]
    }
    policies {
        policy actor_attribute_equals(:admin, true) {
            description "About it"
            authorize_if action_type([:create, :read])
        }
        policy action_type([:create, :read]) {
            description "About it"
            forbid_unless changing_attributes([:name])
            forbid_if always()
            authorize_if always()
        }
        policy expr((name == "x")) {
            forbid_if action_type([:create, :read])
            authorize_if changing_attributes([:name])
            authorize_if always()
        }
        policy [actor_present(), action(:update)] {
            description "About it"
            forbid_if action(:read)
            forbid_if never()
            authorize_if never()
        }
    }
}

resource! {
    pub DiagramChart34, name: "Diagram.Chart34", domain: WorldDomain, authorizers: [::ash::policy::PolicyAuthorizer];
    attributes {
        uuid_primary_key :id
        attribute :name, :string, public?: true
    }
    actions {
        defaults [:read, :destroy, create: :*, update: :*]
    }
    policies {
        policy actor_present() {
            description "About it"
            forbid_if never()
            authorize_if changing_attributes([:name])
        }
    }
}

resource! {
    pub DiagramChart35, name: "Diagram.Chart35", domain: WorldDomain, authorizers: [::ash::policy::PolicyAuthorizer];
    attributes {
        uuid_primary_key :id
        attribute :name, :string, public?: true
    }
    actions {
        defaults [:read, :destroy, create: :*, update: :*]
    }
    policies {
        policy [actor_present(), action(:update)] {
            description "About it"
            forbid_if expr((name == "x"))
            forbid_unless actor_present()
            authorize_if never()
        }
        bypass always() {
            authorize_if action(:read)
        }
        policy actor_present() {
            authorize_if changing_attributes([:name])
        }
    }
}

resource! {
    pub DiagramChart36, name: "Diagram.Chart36", domain: WorldDomain, authorizers: [::ash::policy::PolicyAuthorizer];
    attributes {
        uuid_primary_key :id
        attribute :name, :string, public?: true
    }
    actions {
        defaults [:read, :destroy, create: :*, update: :*]
    }
    policies {
        policy action_type([:create, :read]) {
            authorize_if action(:read)
            forbid_unless expr((name == "x"))
            authorize_if expr((name == "x"))
        }
    }
}

resource! {
    pub DiagramChart37, name: "Diagram.Chart37", domain: WorldDomain, authorizers: [::ash::policy::PolicyAuthorizer];
    attributes {
        uuid_primary_key :id
        attribute :name, :string, public?: true
    }
    actions {
        defaults [:read, :destroy, create: :*, update: :*]
    }
    policies {
        policy expr((name == "x")) {
            authorize_if changing_attributes([:name])
            authorize_if action_type([:create, :read])
        }
        policy changing_attributes([:name]) {
            authorize_if action_type([:create, :read])
            authorize_if changing_attributes([:name])
        }
        bypass changing_attributes([:name]) {
            authorize_if action_type([:create, :read])
        }
    }
}

resource! {
    pub DiagramChart38, name: "Diagram.Chart38", domain: WorldDomain, authorizers: [::ash::policy::PolicyAuthorizer];
    attributes {
        uuid_primary_key :id
        attribute :name, :string, public?: true
    }
    actions {
        defaults [:read, :destroy, create: :*, update: :*]
    }
    policies {
        policy always() {
            forbid_unless actor_present()
            authorize_if expr((name == "x"))
        }
    }
}

resource! {
    pub DiagramChart39, name: "Diagram.Chart39", domain: WorldDomain, authorizers: [::ash::policy::PolicyAuthorizer];
    attributes {
        uuid_primary_key :id
        attribute :name, :string, public?: true
    }
    actions {
        defaults [:read, :destroy, create: :*, update: :*]
    }
    policies {
        policy action_type([:create, :read]) {
            forbid_unless never()
            authorize_if action_type([:create, :read])
        }
        policy expr((name == "x")) {
            description "About it"
            forbid_if always()
            forbid_if never()
            authorize_if actor_present()
        }
    }
}

resource! {
    pub DiagramChart40, name: "Diagram.Chart40", domain: WorldDomain, authorizers: [::ash::policy::PolicyAuthorizer];
    attributes {
        uuid_primary_key :id
        attribute :name, :string, public?: true
    }
    actions {
        defaults [:read, :destroy, create: :*, update: :*]
    }
    policies {
        bypass always() {
            description "About it"
            authorize_if changing_attributes([:name])
        }
        bypass always() {
            authorize_if action_type([:create, :read])
        }
        policy action(:read) {
            description "About it"
            forbid_if actor_attribute_equals(:admin, true)
            forbid_if actor_attribute_equals(:admin, true)
            authorize_if changing_attributes([:name])
        }
    }
}

