//! Domains: definition, introspection and verifiers.

use crate::stub_data_layer::CAPABLE;
use ash::domain::info::{related_domain, relationship_domain};
use ash::domain::{DomainDsl, ResourceReference};
use ash::resource::calculation::builtins::Expression;
use ash::resource::*;
use ash::{Atom, Domain, ErrorKind, Resource, expr};
use std::sync::Arc;

fn atoms(names: &[&str]) -> Vec<Atom> {
    names.iter().map(|name| Atom::new(name)).collect()
}
fn resource(name: &str) -> ResourceDsl {
    ResourceDsl::new(format!("DomainTest.{name}").as_str())
        .tap(|dsl| dsl.data_layer = Some(&CAPABLE))
        .add(Attribute::uuid_primary_key("id"))
}
fn domain(name: &str) -> DomainDsl {
    DomainDsl::new(format!("DomainTest.{name}").as_str())
}
#[track_caller]
fn assert_error(domain: Domain, expected: &str) {
    let error = domain.verify().expect_err("the domain is invalid").to_string();
    assert!(error.contains(expected), "{error}");
}

#[test]
fn introspection() {
    let post = resource("Post").build().unwrap();
    let domain = domain("MyBlog")
        .add(post)
        .tap(|dsl| {
            dsl.description = Some("A blog".into());
            dsl.timeout = Some(100);
        })
        .build()
        .unwrap();
    assert_eq!(domain.resources(), [post]);
    assert_eq!(domain.short_name(), "my_blog");
    assert_eq!(domain.trace_name(), "my_blog");
    assert_eq!(domain.span_name(post, Atom::new("read")), "my_blog:post.read");
    assert_eq!(domain.telemetry_event_name(&["create"]), atoms(&["ash", "my_blog", "create"]));
    assert_eq!((domain.description(), domain.timeout()), (Some("A blog"), Some(100)));
    assert_eq!(Domain::lookup("DomainTest.MyBlog"), Some(domain));
    domain.verify().unwrap();
}

#[test]
fn resources_are_accepted() {
    let listed = resource("Listed").build().unwrap();
    let other = resource("Other").build().unwrap();
    let embedded = resource("EmbeddedValue").tap(|dsl| dsl.embedded = true).build().unwrap();
    let strict = domain("Strict").add(listed).build().unwrap();
    assert!(strict.accepts(listed) && strict.accepts(embedded) && !strict.accepts(other));
    let error = strict.resource(other).unwrap_err();
    assert_eq!(error.kind(), ErrorKind::ResourceNotAllowed);
    assert_eq!(
        error.to_string(),
        "Resource `DomainTest.Other` is not accepted by DomainTest.Strict"
    );

    let open = domain("Open").tap(|dsl| dsl.allow_unregistered = true).build().unwrap();
    assert!(open.accepts(other));
    let allowing = domain("Allowing")
        .tap(|dsl| dsl.allow = Some(Arc::new(|r: Resource| r.name() == "DomainTest.Other")))
        .build()
        .unwrap();
    assert!(allowing.accepts(other) && !allowing.accepts(listed));
}

#[test]
fn entries_for_the_same_resource_are_merged() {
    let post = resource("Merged")
        .add(Action::generic("first_action"))
        .add(Action::generic("second_action"))
        .build()
        .unwrap();
    let with = |interface: &str| {
        let mut reference = ResourceReference::new(post);
        reference.interfaces.push(Interface::new(interface));
        reference
    };
    let domain = domain("Merging")
        .tap(|dsl| dsl.resources.extend([with("first_action"), with("second_action")]))
        .build()
        .unwrap();
    assert_eq!(domain.resources(), [post]);
    let [reference] = domain.resource_references() else { panic!("one reference") };
    let names: Vec<Atom> = reference.interfaces.iter().map(|i| i.name).collect();
    assert_eq!(names, atoms(&["first_action", "second_action"]));
    domain.verify().unwrap();
}

#[test]
fn code_interfaces_are_checked() {
    let hello = Action::generic("hello").tap(|a| {
        a.arguments.push(Argument::new("name", "string"));
    });
    let post = resource("Interface").add(hello).build().unwrap();
    let with = |name: &str, interface: Interface| {
        let mut reference = ResourceReference::new(post);
        reference.interfaces.push(interface);
        domain(name).tap(|dsl| dsl.resources.push(reference)).build().unwrap()
    };
    let args = |names: &[&str]| {
        names.iter().map(|name| InterfaceArg::Required(Atom::new(name))).collect::<Vec<_>>()
    };
    assert_error(
        with("WrongArgs", Interface { args: args(&["name", "bar"]), ..Interface::new("hello") }),
        "Cannot accept the args `[:bar]`",
    );
    assert_error(
        with("WrongAction", Interface::new("nope")),
        "refers to a non-existent action nope",
    );
    let mut reference = ResourceReference::new(
        resource("CalculationInterface")
            .add(CalculationDef::new("display", "string", Expression { expr: expr!(id) }))
            .build()
            .unwrap(),
    );
    reference.calculation_interfaces.push(CalculationInterface {
        args: vec![CalculationInterfaceArg::Name(Atom::new("oops"))],
        ..CalculationInterface::new("display")
    });
    assert_error(
        domain("WrongCalculationArgs").tap(|dsl| dsl.resources.push(reference)).build().unwrap(),
        "Cannot accept the args `[:oops]`",
    );
    // `get_by` implies `get?`, and a reference is not needed.
    let domain = with("GetBy", Interface { get_by: atoms(&["id"]), ..Interface::new("hello") });
    let interface = &domain.resource_references()[0].interfaces[0];
    assert!(interface.get && !interface.require_reference);
}

#[test]
fn custom_inputs_replace_the_inputs_they_set() {
    let post = resource("CustomInput").add(Action::generic("hello")).build().unwrap();
    let mut reference = ResourceReference::new(post);
    reference.interfaces.push(Interface {
        args: vec![InterfaceArg::Required(Atom::new("artist"))],
        custom_inputs: vec![CustomInput {
            argument: Argument::new("artist", "string"),
            transform_to: Some(Atom::new("artist_id")),
            transform_using: None,
        }],
        exclude_inputs: atoms(&["other"]),
        ..Interface::new("hello")
    });
    let domain = domain("CustomInputs").tap(|dsl| dsl.resources.push(reference)).build().unwrap();
    let interface = &domain.resource_references()[0].interfaces[0];
    assert_eq!(interface.exclude_inputs, atoms(&["artist_id", "other"]));
}

#[test]
fn related_resources_belong_to_a_domain() {
    let author = resource("Related.Author").build().unwrap();
    let post =
        resource("Related.Post").add(Relationship::belongs_to("author", author)).build().unwrap();
    assert_error(
        domain("WithoutAuthor").add(post).build().unwrap(),
        "Resource `DomainTest.Related.Author` in relationship `:author` is not accepted by domain \
         `DomainTest.WithoutAuthor`",
    );
    domain("WithAuthor").add(post).add(author).build().unwrap().verify().unwrap();

    let through = resource("Related.PostAuthor")
        .add(Attribute::new("article_id", "uuid"))
        .add(Attribute::new("author_id", "uuid"))
        .build()
        .unwrap();
    let article = resource("Related.Article")
        .add(Relationship {
            through: Some(through.into()),
            ..Relationship::many_to_many("authors", author)
        })
        .build()
        .unwrap();
    assert_error(
        domain("WithoutJoin").add(article).add(author).build().unwrap(),
        "for autogenerated join relationship: `:authors_join_assoc`",
    );
}

#[test]
fn embedded_resources_are_not_listed() {
    let embedded = resource("ListedEmbedded").tap(|dsl| dsl.embedded = true).build().unwrap();
    assert_error(
        domain("ListsEmbedded").add(embedded).build().unwrap(),
        "Embedded resources should not be listed in the domain. Please remove \
         [DomainTest.ListedEmbedded].",
    );
}

#[test]
fn the_domain_of_related_resources() {
    let users = domain("Users").tap(|dsl| dsl.allow_unregistered = true).build().unwrap();
    let blog = domain("Blog").tap(|dsl| dsl.allow_unregistered = true).build().unwrap();
    let user = resource("Domains.User").tap(|dsl| dsl.domain = Some(users.into())).build().unwrap();
    let tag = resource("Domains.Tag").build().unwrap();
    let post = resource("Domains.Post")
        .add(Relationship::belongs_to("user", user))
        .add(Relationship::belongs_to("tag", tag))
        .add(Relationship {
            domain: Some(users.into()),
            source_attribute: Some(Atom::new("tag_id")),
            ..Relationship::belongs_to("other_tag", tag)
        })
        .build()
        .unwrap();
    let domain_of = |path: &[&str]| related_domain(post, Some(blog), &atoms(path), None);
    assert_eq!(domain_of(&["user"]), Some(users));
    assert_eq!(domain_of(&["tag"]), Some(blog));
    assert_eq!(domain_of(&["other_tag"]), Some(users));
    assert_eq!(relationship_domain(post.relationship("tag").unwrap(), None), None);
}

#[test]
fn unknown_sections_are_an_error() {
    let error = domain("Sections")
        .tap(|dsl| _ = dsl.sections.insert(Atom::new("graphql"), DslSection::default()))
        .build()
        .unwrap_err();
    assert!(error.to_string().contains("no extension has a section named `graphql`"), "{error}");
}

mod with_macros {
    use ash::prelude::*;
    use ash::resource::Extension;
    use ash::{domain_fragment, resource_fragment};

    struct Archival;
    impl Extension for Archival {
        fn name(&self) -> Atom {
            Atom::new("DomainTest.Archival")
        }
    }
    struct Auditing;
    impl Extension for Auditing {
        fn name(&self) -> Atom {
            Atom::new("DomainTest.Auditing")
        }
    }
    resource! {
        Greeter, domain: Greetings, data_layer: Ets, extensions: [Archival];
        actions {
            action :first_action, :string { run |_, _| Ok("first") }
            action :second_action, :string { run |_, _| Ok("second") }
        }
        attributes { uuid_primary_key :id }
    }
    domain_fragment! {
        MoreGreetings, of: Greetings;
        resources { resource Greeter { define :second_action, type: :action } }
    }
    domain! {
        Greetings, extensions: [Auditing], fragments: [MoreGreetings];
        resources { resource Greeter { define :first_action, type: :action } }
    }

    #[test]
    fn fragments_extend_the_same_resource() {
        let domain = Greetings::domain();
        assert_eq!(domain.resources(), [Greeter::resource()]);
        let [reference] = domain.resource_references() else { panic!("one reference") };
        assert_eq!(reference.interfaces.len(), 2);
        assert_eq!(Greetings::first_action((), ()).unwrap(), "first".into());
        assert_eq!(Greetings::second_action((), ()).unwrap(), "second".into());
        domain.verify().unwrap();
    }

    #[test]
    fn extensions_of_the_domain_and_its_resources() {
        let names = |include_resources: bool| -> Vec<Atom> {
            Greetings::domain().extensions(include_resources).iter().map(|e| e.name()).collect()
        };
        assert!(names(false).contains(&Atom::new("DomainTest.Auditing")));
        assert!(!names(false).contains(&Atom::new("DomainTest.Archival")));
        assert!(names(true).contains(&Atom::new("DomainTest.Auditing")));
        assert!(names(true).contains(&Atom::new("DomainTest.Archival")));
    }

    domain! { Nothing }
    #[test]
    fn a_domain_can_be_empty() {
        assert!(Nothing::domain().resources().is_empty());
        Nothing::domain().verify().unwrap();
    }

    domain! { Unlisted; resources { } }
    resource! {
        NotListed, domain: Unlisted;
        attributes { uuid_primary_key :id }
    }
    #[test]
    fn a_resource_has_to_be_listed() {
        let error = NotListed::resource().verify().unwrap_err().to_string();
        assert!(error.contains("domain does not accept this resource"), "{error}");
    }

    domain! {
        Clothing;
        resources { allow_unregistered? true }
        authorization { authorize :when_requested }
    }
    resource! {
        Leg, data_layer: Ets, authorizers: [PolicyAuthorizer], validate_domain_inclusion?: false;
        ets { private? true }
        attributes {
            uuid_primary_key :id
            attribute :side, :string, allow_nil?: false, public?: true
            attribute :torn, :boolean, public?: true
        }
        relationships {
            belongs_to :pants, Pants, public?: true
            many_to_many :patches, Patch {
                through LegPatch
                source_attribute_on_join_resource :leg_id
                destination_attribute_on_join_resource :patch_id
                public? true
            }
        }
        actions {
            default_accept :*
            defaults [:create, :read, :destroy, :update]
            update :add_patches {
                require_atomic? false
                argument :patches, {:array, :map}
                change manage_relationship(:patches, type: :create)
            }
        }
        policies {
            policy action_type(:create) { authorize_if always() }
            policy action_type([:read, :update, :destroy]) {
                authorize_if expr(not is_nil(side))
            }
        }
    }
    resource! {
        Patch, data_layer: Ets, validate_domain_inclusion?: false;
        ets { private? true }
        attributes { uuid_primary_key :id  attribute :color, :string, public?: true }
        actions { default_accept :*  defaults [:create, :read, :destroy] }
    }
    resource! {
        LegPatch, data_layer: Ets, validate_domain_inclusion?: false;
        ets { private? true }
        attributes {
            attribute :leg_id, :uuid, primary_key?: true, allow_nil?: false, public?: true
            attribute :patch_id, :uuid, primary_key?: true, allow_nil?: false, public?: true
        }
        actions { default_accept :*  defaults [:create, :read, :destroy] }
    }
    resource! {
        Pants, data_layer: Ets, validate_domain_inclusion?: false;
        ets { private? true }
        attributes { uuid_primary_key :id  attribute :size, :integer, public?: true }
        relationships {
            has_many :legs, Leg, public?: true
            has_many :patches, Patch, through: [:legs, :patches]
        }
        aggregates { count :leg_count, :legs }
        calculations {
            calculate :sides, {:array, :string}, |pants: &[Record], _context| {
                let sides = |pants: &Record| {
                    pants.related_list("legs").iter().map(|leg| leg.value("side")).collect::<Value>()
                };
                Ok(pants.iter().map(sides).collect::<Vec<_>>())
            } { load [:legs] }
        }
        actions {
            default_accept :*
            defaults [:create, :read]
            create :with_legs {
                argument :legs, {:array, :map}
                change manage_relationship(:legs, type: :create)
            }
            update :tear {
                require_atomic? false
                change cascade_update(:legs, copy_inputs: [])
            }
            destroy :destroy { primary? true  change cascade_destroy(:legs, after_action?: false) }
        }
    }

    #[test]
    fn resources_without_a_domain_use_the_one_of_the_request() {
        for authorize in [false, true] {
            let opts = || opts! { domain: Clothing::domain(), authorize: authorize };
            let legs = || list![map! { side: "left" }, map! { side: "right" }];
            let changeset =
                Changeset::for_create(Pants, "with_legs", map! { legs: legs() }, opts());
            let pants = ash::create(changeset, ()).unwrap();
            let load = ash::load![leg_count, sides, legs: [pants: [legs]]];
            let pants = ash::load(pants, load, opts()).unwrap();
            assert_eq!(pants["leg_count"], 2.into());
            assert_eq!(pants["sides"].as_list().unwrap().len(), 2);
            let leg = pants.related_list("legs").remove(0);
            assert_eq!(leg.related("pants").unwrap().related_list("legs").len(), 2);

            let patches = list![map! { color: "red" }];
            let changeset =
                Changeset::for_update(&leg, "add_patches", map! { patches: patches }, opts());
            ash::update(changeset, ()).unwrap();
            let pants = ash::load(pants, ["patches"], opts()).unwrap();
            assert_eq!(pants.related_list("patches").len(), 1);

            let query =
                Pants::query().filter(expr!(exists(legs, side == "left") and leg_count == 2));
            assert_eq!(ash::count(query.clone(), opts()).unwrap(), 1);
            let query = query.filter_input(expr!(legs.patches.color == "red")).sort("leg_count");
            assert_eq!(ash::read(query.clone(), opts()).unwrap().len(), 1);
            assert_eq!(ash::stream(query, opts()).unwrap().count(), 1);

            let input = map! { size: 1 };
            let bulk = || opts().return_errors(true).return_records(true).load("leg_count");
            let result = ash::bulk_create([input], Pants::resource(), "create", bulk());
            assert_eq!(result.records.unwrap()[0]["leg_count"], 0.into(), "{:?}", result.errors);
            let stream = [ash::resource::BulkStrategy::Stream];
            let opts = || opts().return_errors(true).strategy(&stream);
            let result = ash::bulk_update(Pants::query(), "tear", (), opts().return_records(true));
            assert_eq!(result.records.unwrap().len(), 2, "{:?}", result.errors);
            let result = ash::bulk_destroy(Pants::query(), "destroy", (), opts());
            assert!(result.is_success(), "{:?}", result.errors);
            assert!(crate::support::stored(Leg::resource()).is_empty());
        }
    }

    resource_fragment! {
        TaggedFields;
        attributes { attribute :tag, :string, default: "none" }
    }
    resource! {
        Tagged, fragments: [TaggedFields], data_layer: Ets;
        attributes { uuid_primary_key :id }
        actions { defaults [:read] }
    }
    #[test]
    fn fragments_have_fields_and_new_records_their_defaults() {
        let record = Record::new(Tagged::resource());
        assert_eq!(record["tag"], "none".into());
    }
}

mod documentation {
    use super::*;
    use ash::domain::diagram::{DiagramOpts, mermaid_class_diagram, mermaid_er_diagram};
    use ash::domain::livebook;

    fn public(name: &str) -> Attribute {
        Attribute { public: true, ..Attribute::new(name, "string") }
    }
    /// The resources of upstream's `Ash.Test.Flow.Domain`.
    fn flow(name: &str) -> Domain {
        let prefix = |resource: &str| format!("DomainTest.{name}.{resource}");
        let describe = |attribute: Attribute, description: &str| Attribute {
            description: Some(description.into()),
            ..attribute
        };
        let by_name =
            || Action::read("by_name").tap(|a| a.arguments.push(Argument::new("name", "string")));
        let default = |type_| DefaultAction { type_, accept: None };
        let org = ResourceDsl::new(prefix("Org").as_str())
            .tap(|dsl| {
                dsl.data_layer = Some(&CAPABLE);
                dsl.description = Some("Org model".into());
                dsl.default_accept = Some(Accept::All);
            })
            .add(Attribute::uuid_primary_key("id"))
            .add(public("name"))
            .add(Relationship {
                public: true,
                ..Relationship::has_many("users", prefix("User").as_str())
            })
            .add(default(ActionType::Read))
            .add(default(ActionType::Destroy))
            .add(DefaultAction { type_: ActionType::Create, accept: Some(Accept::All) })
            .add(DefaultAction { type_: ActionType::Update, accept: Some(Accept::All) })
            .add(by_name());
        let org = org.build().unwrap();
        let user = ResourceDsl::new(prefix("User").as_str())
            .tap(|dsl| {
                dsl.data_layer = Some(&CAPABLE);
                dsl.description = Some("User model".into());
                dsl.default_accept = Some(["first_name", "last_name", "email"].into());
            })
            .add(describe(Attribute::uuid_primary_key("id"), "PK"))
            .add(describe(public("first_name"), "User's first name"))
            .add(describe(public("last_name"), "User's last name"))
            .add(describe(
                public("email"),
                "User's email address.\nThis doesn't have any validation on it.\n",
            ))
            .add(describe(Attribute::new("approved", "boolean"), "Is the user approved?"))
            .add(Relationship {
                public: true,
                attribute_public: Some(false),
                ..Relationship::belongs_to("org", org)
            })
            .add(default(ActionType::Read))
            .add(default(ActionType::Destroy))
            .add(Action::read("for_org").tap(|a| a.arguments.push(Argument::new("org", "uuid"))))
            .add(by_name())
            .add(Action::create("create").tap(|a| {
                a.arguments.push(Argument::new("org", "uuid"));
                a.description = Some("Creating is serious business.\nFor serious people.".into());
            }))
            .add(Action::update("update"))
            .add(Action::update("approve").tap(|a| a.accept = Some(Accept::Names(vec![]))))
            .add(Action::update("unapprove").tap(|a| a.accept = Some(Accept::Names(vec![]))))
            .build()
            .unwrap();
        domain(&format!("{name}.Domain")).add(user).add(org).build().unwrap()
    }

    #[test]
    fn entity_relationship_diagram() {
        let domain = flow("Er");
        assert_eq!(mermaid_er_diagram(&[domain], &DiagramOpts::default()), ER_DIAGRAM);

        let private = DiagramOpts { show_private: true, ..Default::default() };
        assert_eq!(mermaid_er_diagram(&[domain], &private), with_private_fields(ER_DIAGRAM));
        let full = DiagramOpts { full_names: true, ..Default::default() };
        let expected = ER_DIAGRAM
            .replace("\"User\"", "\"DomainTest.Er.User\"")
            .replace("\"Org\"", "\"DomainTest.Er.Org\"");
        assert_eq!(mermaid_er_diagram(&[domain], &full), expected);
    }

    const ER_DIAGRAM: &str = r#"erDiagram
    "User" {
        UUID id
        String first_name
        String last_name
        String email
    }
    "Org" {
        UUID id
        String name
    }

    "Org" ||--|| "User" : ""
"#;
    fn with_private_fields(diagram: &str) -> String {
        let email = "        String email\n";
        diagram.replace(email, &format!("{email}        Boolean approved\n        UUID org_id\n"))
    }

    const CLASS_DIAGRAM: &str = "classDiagram
    class User {
        UUID id
        String first_name
        String last_name
        String email
        Org org
        destroy()
        read()
        for_org(UUID org)
        by_name(String name)
        create(UUID org, String first_name, String last_name, String email)
        update(String first_name, String last_name, String email)
        approve()
        unapprove()
    }
    class Org {
        UUID id
        String name
        User[] users
        update(String name)
        create(String name)
        destroy()
        read()
        by_name(String name)
    }

    Org -- User
";

    #[test]
    fn class_diagram() {
        let domain = flow("Class");
        assert_eq!(mermaid_class_diagram(domain, &DiagramOpts::default()), CLASS_DIAGRAM);
        let private = DiagramOpts { show_private: true, ..Default::default() };
        assert_eq!(mermaid_class_diagram(domain, &private), with_private_fields(CLASS_DIAGRAM));
    }

    #[test]
    fn livebook_section() {
        let section = livebook::domain_section(flow("Livebook"));
        let diagrams = format!(
            "## Domain DomainTest.Livebook.Domain\n\n### Class Diagram\n\n```mermaid\n{CLASS_DIAGRAM}```\n\n\
             ### ER Diagram\n\n```mermaid\n{ER_DIAGRAM}```\n\n"
        );
        let expected = "\
### Resources

- [User](#user)
- [Org](#org)

### User

User model

#### Attributes

| Name | Type | Description |
| ---- | ---- | ----------- |
| **id** | UUID | PK |
| **first_name** | String | User's first name |
| **last_name** | String | User's last name |
| **email** | String | User's email address.<br />This doesn't have any validation on it. |
| **approved** | Boolean | Is the user approved? |
| **org_id** | UUID |  |

#### Actions

| Name | Type | Input | Description |
| ---- | ---- | ----- | ----------- |
| **destroy** | _destroy_ | <ul></ul> |  |
| **read** | _read_ | <ul></ul> |  |
| **for_org** | _read_ | <ul><li><b>org</b> <i>UUID</i> </li></ul> |  |
| **by_name** | _read_ | <ul><li><b>name</b> <i>String</i> </li></ul> |  |
| **create** | _create_ | <ul><li><b>org</b> <i>UUID</i> </li><li><b>first_name</b> \
<i>String</i> attribute</li><li><b>last_name</b> <i>String</i> attribute</li><li><b>email</b> \
<i>String</i> attribute</li></ul> | Creating is serious business.<br />For serious people. |
| **update** | _update_ | <ul><li><b>first_name</b> <i>String</i> attribute</li><li>\
<b>last_name</b> <i>String</i> attribute</li><li><b>email</b> <i>String</i> attribute</li></ul> |  |
| **approve** | _update_ | <ul></ul> |  |
| **unapprove** | _update_ | <ul></ul> |  |

### Org

Org model

#### Attributes

| Name | Type | Description |
| ---- | ---- | ----------- |
| **id** | UUID |  |
| **name** | String |  |

#### Actions

| Name | Type | Input | Description |
| ---- | ---- | ----- | ----------- |
| **update** | _update_ | <ul><li><b>name</b> <i>String</i> attribute</li></ul> |  |
| **create** | _create_ | <ul><li><b>name</b> <i>String</i> attribute</li></ul> |  |
| **destroy** | _destroy_ | <ul></ul> |  |
| **read** | _read_ | <ul></ul> |  |
| **by_name** | _read_ | <ul><li><b>name</b> <i>String</i> </li></ul> |  |

";
        assert_eq!(section, diagrams + expected);
    }
}
