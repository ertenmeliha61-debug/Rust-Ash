//! Verifiers: checks of finished definitions that may look at other resources.

use crate::stub_data_layer::{CAPABLE, StubDataLayer};
use ash::data_layer::Feature;
use ash::policy::{FieldPolicy, FieldSelection, Policy, PolicyAuthorizer};
use ash::resource::calculation::builtins::Expression;
use ash::resource::change::change_fn;
use ash::resource::validation::Validation;
use ash::resource::*;
use ash::{Atom, Domain, DomainRef, Expr, Resource, expr, kw};
use std::sync::Arc;

fn atoms(names: &[&str]) -> Vec<Atom> {
    names.iter().map(|name| Atom::new(name)).collect()
}
fn resource(name: &str) -> ResourceDsl {
    ResourceDsl::new(format!("VerifiersTest.{name}").as_str())
        .tap(|dsl| dsl.data_layer = Some(&CAPABLE))
        .add(Attribute::uuid_primary_key("id"))
}
fn public(name: &str, type_: &str) -> Attribute {
    Attribute { public: true, ..Attribute::new(name, type_) }
}
fn read() -> DefaultAction {
    DefaultAction { type_: ActionType::Read, accept: None }
}
/// Builds the resource, and checks what the verifiers say about it.
#[track_caller]
fn assert_error(dsl: ResourceDsl, expected: &[&str]) {
    let resource = dsl.build().unwrap();
    let error = resource.verify().expect_err("the definition is invalid").to_string();
    for expected in expected {
        assert!(error.contains(expected), "expected {expected:?} in: {error}");
    }
}
#[track_caller]
fn assert_warning(dsl: ResourceDsl, expected: &str) {
    let warnings = &dsl.build().unwrap().verification().warnings;
    assert!(warnings.iter().any(|w| w.contains(expected)), "{warnings:?}");
}
#[track_caller]
fn assert_valid(dsl: ResourceDsl) -> Resource {
    let resource = dsl.build().unwrap();
    resource.verify().unwrap();
    assert!(resource.verification().warnings.is_empty(), "{:?}", resource.verification());
    resource
}

mod fields {
    use super::*;

    #[test]
    fn reserved_names() {
        for name in ash::resource::info::RESERVED_NAMES {
            assert_error(
                resource(&format!("Reserved.{name}")).add(Attribute::new(name, "string")),
                &[&format!("Field {name} is using a reserved name")],
            );
        }
    }

    #[test]
    fn identity_keys_exist() {
        let keyed = |name: &str, keys: &[&str]| {
            resource(name)
                .add(public("name", "string"))
                .add(CalculationDef::new("upper", "string", Expression { expr: expr!(name) }))
                .add(Identity::new("unique", keys))
        };
        assert_valid(keyed("Identity", &["name", "upper"]));
        assert_error(
            keyed("WrongIdentity", &["naem"]),
            &[
                "identities -> unique",
                "All identity keys must be attributes or calculations. Got: :naem",
            ],
        );
    }

    #[test]
    fn checked_identities_need_a_primary_read() {
        let domain = Some(DomainRef::from("VerifiersTest.Domain"));
        let checked = |name: &str| {
            resource(name)
                .add(public("name", "string"))
                .add(Identity { eager_check_with: domain, ..Identity::new("foobar", &["name"]) })
        };
        assert_error(
            checked("NoRead"),
            &["Identity foobar is declared with `eager_check_with` or `pre_check_with` but the \
               resource has no primary read action"],
        );
        assert_valid(checked("WithRead").add(read()));
        assert_error(
            checked("Calculated")
                .add(read())
                .add(CalculationDef::new("upper", "string", Expression { expr: expr!(name) }))
                .add(Identity { pre_check_with: domain, ..Identity::new("calc", &["upper"]) }),
            &["Identity calc is declared with", "but not all of the `keys` are attributes"],
        );
    }

    #[test]
    fn a_primary_key_is_required() {
        let without = |name: &str| {
            ResourceDsl::new(format!("VerifiersTest.{name}").as_str())
                .tap(|dsl| dsl.data_layer = Some(&CAPABLE))
        };
        let title = || Attribute::new("title", "string");
        assert_error(
            without("NoKey").add(title()),
            &["Resources that have at least one non-generic action must have a primary key."],
        );
        assert_valid(without("KeyNotRequired").add(title()).tap(|d| d.require_primary_key = false));
        assert_valid(without("OnlyGeneric").add(Action::generic("ping")));
        assert_valid(without("Embedded").add(title()).tap(|dsl| {
            dsl.embedded = true;
            dsl.primary_read_warning = false;
        }));
    }

    static LIMITED: StubDataLayer = StubDataLayer {
        name: "Limited",
        lacks: |feature| {
            matches!(
                feature,
                Feature::CompositePrimaryKey
                    | Feature::Select
                    | Feature::Update
                    | Feature::Multitenancy
                    | Feature::Temporal
                    | Feature::ThroughRelationship
                    | Feature::AggregateUnrelated
            )
        },
    };

    #[test]
    fn features_of_the_data_layer() {
        let limited = |name: &str| resource(name).tap(|dsl| dsl.data_layer = Some(&LIMITED));
        assert_error(
            limited("CompositeKey").add(Attribute::uuid_primary_key("other")),
            &["attributes -> other", "Data layer does not support composite primary keys"],
        );
        assert_error(
            limited("Select")
                .add(Attribute { select_by_default: false, ..public("body", "string") }),
            &["does not support selecting attributes"],
        );
        assert_error(
            limited("Update").add(Action::update("update")),
            &["actions -> update -> update", "`Limited` does not support `update` actions"],
        );
        assert_error(
            limited("Multitenancy").tap(|dsl| dsl.multitenancy = Some(Multitenancy::default())),
            &["multitenancy -> strategy:\n  Data layer does not support multitenancy"],
        );
        let other = resource("AggregateTarget").build().unwrap();
        let count = AggregateDef::new(
            "count",
            AggregateKind::Count,
            AggregateTarget::Resource(other.into()),
        );
        assert_valid(resource("UnrelatedAggregate").add(count.clone()));
        assert_error(
            limited("NoUnrelatedAggregate").add(count),
            &["data layer does not support unrelated aggregates"],
        );
    }

    #[test]
    fn aggregates_refer_to_fields() {
        let target = resource("AggregateField.Comment")
            .add(public("body", "string"))
            .add(public("post_id", "uuid"))
            .add(Relationship::belongs_to("author", "VerifiersTest.AggregateField.Author"))
            .build()
            .unwrap();
        let first = |path: &str, field: &str| AggregateDef {
            field: Some(Atom::new(field)),
            ..AggregateDef::new(
                "first",
                AggregateKind::First,
                AggregateTarget::Relationship(atoms(&[path])),
            )
        };
        let post = |name: &str| {
            resource(&format!("AggregateField.{name}")).add(Relationship {
                destination_attribute: Some(Atom::new("post_id")),
                ..Relationship::has_many("comments", target)
            })
        };
        assert_valid(post("Valid").add(first("comments", "body")));
        assert_error(
            post("WrongField").add(first("comments", "nope")),
            &["Aggregate field must be an attribute, calculation, or aggregate. Got: :nope"],
        );
        assert_error(
            post("RelationshipAsField").add(first("comments", "author")),
            &["Aggregate field must be an attribute, calculation, or aggregate. Got: :author"],
        );
        assert_error(
            post("WrongPath").add(first("nope", "body")),
            &[
                "relationship referenced in aggregate `VerifiersTest.AggregateField.WrongPath.nope` \
               does not exist",
            ],
        );
    }

    #[test]
    fn calculations() {
        let calculation = || CalculationDef::new("same", "string", Expression { expr: expr!(id) });
        assert_error(
            resource("ReservedArgument").add(CalculationDef {
                arguments: vec![Argument::new("as", "string")],
                ..calculation()
            }),
            &["Argument as is reserved and cannot be used in a calculation argument."],
        );
        assert_warning(
            resource("LoadOnExpression").add(CalculationDef { load: "id".into(), ..calculation() }),
            "The `load` option is used on expression calculation `same`",
        );
    }

    #[test]
    fn the_target_of_atomic_validations_exists() {
        assert_error(
            resource("AtomicTarget")
                .tap(|d| d.atomic_validation_default_target_attribute = Some(Atom::new("nope"))),
            &[
                "Attribute :nope used for `atomic_validation_default_target_attribute` does not exist.",
            ],
        );
    }
}

mod relationships {
    use super::*;

    #[test]
    fn attributes_exist() {
        assert_error(
            resource("SourceAttribute").add(Relationship {
                define_attribute: false,
                ..Relationship::belongs_to("post", "VerifiersTest.SourceAttribute")
            }),
            &["Relationship `post` expects source attribute `post_id` to be defined"],
        );
        let comment = resource("DestinationAttribute.Comment").build().unwrap();
        let comments = Relationship::has_many("comments", comment);
        assert_error(
            resource("DestinationAttribute").add(comments.clone()),
            &[
                "Relationship `comments` expects destination field `destination_attribute_id` to be \
               defined on VerifiersTest.DestinationAttribute.Comment",
            ],
        );
        assert_valid(
            resource("NoAttributes").add(Relationship { no_attributes: true, ..comments }),
        );
    }

    #[test]
    fn join_resources_have_the_attributes() {
        let tag = resource("Join.Tag").build().unwrap();
        let join = |name: &str, attributes: &[&str]| {
            let attributes = attributes.iter().map(|a| public(a, "uuid"));
            attributes.fold(resource(name), ResourceDsl::add).build().unwrap()
        };
        let post = |name: &str, through: Resource| {
            resource(&format!("{name}.Post")).add(Relationship {
                through: Some(through.into()),
                ..Relationship::many_to_many("tags", tag)
            })
        };
        assert_valid(post("Join", join("Join.PostTag", &["post_id", "tag_id"])));
        assert_error(
            post("NoTagId", join("NoTagId.PostTag", &["post_id"])),
            &["expects destination attribute on join resource `tag_id` to be defined on"],
        );
        assert_error(
            post("NoPostId", join("NoPostId.PostTag", &["tag_id"])),
            &["expects source attribute on resource `post_id` to be defined on"],
        );
    }

    #[test]
    fn types_of_attributes_match() {
        let author = resource("Match.Author").build().unwrap();
        assert_valid(resource("Match.Post").add(Relationship::belongs_to("author", author)));
        assert_warning(
            resource("Match.Wrong").add(Relationship {
                attribute_type: "integer".into(),
                ..Relationship::belongs_to("author", author)
            }),
            "Source attribute may not be compatible with destination attribute for \
             VerifiersTest.Match.Wrong.author",
        );
    }

    #[test]
    fn through_paths_exist() {
        let target = resource("Through.Target").build().unwrap();
        let other = resource("Through.Other").build().unwrap();
        let intermediate = resource("Through.Intermediate")
            .add(Relationship::belongs_to("target", target))
            .build()
            .unwrap();
        let source = |name: &str, destination: Resource, path: &[&str]| {
            resource(&format!("Through.{name}"))
                .add(Relationship {
                    destination_attribute: Some(Atom::new("target_id")),
                    ..Relationship::has_many("intermediates", intermediate)
                })
                .add(Relationship {
                    through_path: Some(atoms(path)),
                    ..Relationship::has_many("far", destination)
                })
        };
        let valid = assert_valid(source("Valid", target, &["intermediates", "target"]));
        assert_eq!(valid.relationship("far").unwrap().destination(), target);
        assert_valid(source("ValidOne", target, &["intermediates"]).tap(|dsl| {
            dsl.relationships.pop();
            dsl.relationships.push(Relationship {
                through_path: Some(atoms(&["intermediates", "target"])),
                ..Relationship::has_one("first_far", target)
            });
        }));
        assert_error(
            source("BadPath", target, &["nonexistent", "target"]),
            &["relationship `nonexistent` does not exist"],
        );
        assert_error(
            source("BadIntermediate", target, &["intermediates", "missing"]),
            &["relationship `missing` does not exist on VerifiersTest.Through.Intermediate"],
        );
        assert_error(
            source("Mismatch", other, &["intermediates", "target"]),
            &["but the declared destination is VerifiersTest.Through.Other"],
        );
    }
}

mod actions {
    use super::*;

    #[test]
    fn filters_use_arguments_that_exist() {
        let action = |filter: Expr| {
            Action::read("example").tap(|a| {
                a.arguments.push(Argument::new("valid_arg", "string"));
                a.filter = Some(filter);
            })
        };
        assert_error(
            resource("UndefinedArgument").add(action(expr!(id == ^arg(:undefined_arg)))),
            &["Filter expression references undefined argument `undefined_arg`. Available \
               arguments: [:valid_arg]"],
        );
        assert_valid(resource("DefinedArgument").add(action(expr!(id == ^arg(:valid_arg)))));
        assert_valid(resource("TextArgument").add(action(expr!(id == ^arg("valid_arg")))));
    }

    #[test]
    fn accepted_attributes_are_writable() {
        assert_error(
            resource("NotWritable")
                .add(Attribute { writable: false, ..public("title", "string") })
                .add(Action::create("create").tap(|a| a.accept = Some(["title"].into()))),
            &["Cannot accept `[:title]` because they are not writable"],
        );
    }

    #[test]
    fn primary_reads_are_plain() {
        let primary = |name: &str| {
            resource(name).add(Action::read("read").tap(|a| {
                a.primary = true;
                a.arguments.push(Argument::new("text", "string"));
            }))
        };
        assert_warning(
            primary("PrimaryArguments"),
            "Primary read action `VerifiersTest.PrimaryArguments.read` has arguments.",
        );
        assert_valid(primary("NoWarning").tap(|dsl| dsl.primary_read_warning = false));
    }

    #[test]
    fn managed_relationships_exist() {
        use ash::resource::change::builtins::manage_relationship;
        let target = resource("Managed.Comment")
            .add(public("post_id", "uuid"))
            .add(DefaultAction::new(ActionType::Create))
            .build()
            .unwrap();
        let post = |name: &str, relationship: &str, argument: &str| {
            let change = manage_relationship(
                "comments",
                Some(Atom::new(relationship)),
                kw! { type: Atom::new("create") },
            );
            resource(&format!("Managed.{name}"))
                .add(Relationship {
                    destination_attribute: Some(Atom::new("post_id")),
                    ..Relationship::has_many("comments", target)
                })
                .add(Action::create("create").tap(|a| {
                    a.arguments.push(Argument::new(argument, "{:array, map}"));
                    a.steps.push(ActionStep::Change(ChangeDef::new(change)));
                }))
        };
        assert_valid(post("Valid", "comments", "comments"));
        assert_error(
            post("NoArgument", "comments", "other"),
            &[
                "actions -> create -> create -> change -> manage_relationship -> comments",
                "Action create has no argument `:comments`.",
            ],
        );
        assert_error(
            post("NoRelationship", "nope", "comments"),
            &["No such relationship nope exists."],
        );
        let same_comments = Relationship {
            through_path: Some(vec![Atom::new("comments")]),
            ..Relationship::has_many("same_comments", target)
        };
        assert_error(
            post("Through", "same_comments", "comments").add(same_comments),
            &[
                "Cannot use manage_relationship on same_comments, because it has a through path.",
                "Relationships with through paths are read-only.",
            ],
        );
    }

    #[test]
    fn managed_relationships_find_their_actions() {
        use ash::resource::change::builtins::manage_relationship;
        let readable = resource("ManagedActions.Comment")
            .add(public("post_id", "uuid"))
            .add(read())
            .build()
            .unwrap();
        for (type_, missing) in [("create", ":create"), ("append", ":update")] {
            let change = manage_relationship("comments", None, kw! { type: Atom::new(type_) });
            let post = resource(&format!("ManagedActions.{type_}"))
                .add(Relationship {
                    destination_attribute: Some(Atom::new("post_id")),
                    ..Relationship::has_many("comments", readable)
                })
                .add(Action::create("create").tap(|a| {
                    a.arguments.push(Argument::new("comments", "{:array, map}"));
                    a.steps.push(ActionStep::Change(ChangeDef::new(change)));
                }));
            assert_error(
                post,
                &[
                    "The following error was raised when validating options provided to \
                     manage_relationship.",
                    &format!("No primary action of type {missing} for resource"),
                ],
            );
        }
    }

    #[test]
    fn atomic_actions_can_be_atomic() {
        let update = |name: &str, require_atomic: bool| {
            resource(name).add(Action::update("update").tap(|a| {
                a.require_atomic = require_atomic;
                a.steps.push(ActionStep::Change(ChangeDef::new(change_fn(|c, _| c))));
            }))
        };
        assert_warning(
            update("NotAtomic", true),
            "`VerifiersTest.NotAtomic.update` cannot be done atomically, because the changes \
             `[Ash.Resource.Change.Function]` cannot be done atomically",
        );
        assert_valid(update("AtomicNotRequired", false));
    }
}

mod validations {
    use super::*;
    use ash::resource::validation::builtins::*;

    fn create(argument: Option<&str>, validations: Vec<Arc<dyn Validation>>) -> Action {
        Action::create("create").tap(|a| {
            a.arguments.extend(argument.map(|name| Argument::new(name, "integer")));
            let validations = validations.into_iter().map(ValidationDef::new);
            a.steps.extend(validations.map(ActionStep::Validation));
        })
    }

    #[test]
    fn attributes_exist() {
        assert_error(
            resource("MissingAttribute").add(ValidationDef::new(attribute_equals("number", 0))),
            &["validations:\n  `attribute_equals` refers to `:number`, but `:number` is not an \
               attribute on `VerifiersTest.MissingAttribute`."],
        );
    }

    #[test]
    fn the_other_kind_is_suggested() {
        for (name, validation, expected) in [
            ("Equals", attribute_equals("arg", 0), "Did you mean `argument_equals`?"),
            (
                "DoesNotEqual",
                attribute_does_not_equal("arg", 0),
                "Did you mean `argument_does_not_equal`?",
            ),
            (
                "DataOneOf",
                data_one_of("arg", vec![1]),
                "`:arg` is an argument, and `data_one_of` only validates attributes.",
            ),
        ] {
            assert_error(
                resource(&format!("SuggestArgument.{name}"))
                    .add(create(Some("arg"), vec![]))
                    .add(ValidationDef::new(validation)),
                &["refers to `:arg`", "`:arg` is an argument", expected],
            );
        }
        for (name, validation, suggestion) in [
            ("Equals", argument_equals("attr", 0), "attribute_equals"),
            ("DoesNotEqual", argument_does_not_equal("attr", 0), "attribute_does_not_equal"),
            ("In", argument_in("attr", vec![1]), "one_of"),
        ] {
            assert_error(
                resource(&format!("SuggestAttribute.{name}"))
                    .add(public("attr", "integer"))
                    .add(ValidationDef::new(validation)),
                &[
                    "is not an argument on this resource.",
                    &format!("`:attr` is an attribute. Did you mean `{suggestion}`?"),
                ],
            );
        }
    }

    #[test]
    fn validations_of_actions_are_checked() {
        assert_error(
            resource("SuggestInAction")
                .add(public("title", "string"))
                .add(create(None, vec![argument_equals("title", "hello")])),
            &[
                "actions -> create",
                "is not an argument on the `:create` action.",
                "Did you mean `attribute_equals`?",
            ],
        );
        assert_error(
            resource("SuggestForAction")
                .add(create(Some("number"), vec![attribute_equals("number", 0)])),
            &["actions -> create", "Did you mean `argument_equals`?"],
        );
        let other = Action::create("other").tap(|a| {
            let validation = ValidationDef::new(argument_equals("number", 1));
            a.steps.push(ActionStep::Validation(validation));
        });
        assert_error(
            resource("OtherAction").add(create(Some("number"), vec![])).add(other),
            &["`:number` is an argument on the `:create` action."],
        );
    }

    #[test]
    fn nested_validations_are_checked() {
        assert_error(
            resource("NestedWhere").add(public("title", "string")).add(ValidationDef {
                where_: vec![argument_equals("title", "hello")],
                ..ValidationDef::new(present(atoms(&["title"]), kw! {}))
            }),
            &["Did you mean `attribute_equals`?"],
        );
        for (name, validation) in [
            ("All", all(vec![negate(attribute_equals("missing", true))])),
            ("Any", any(vec![attribute_equals("missing", true)])),
        ] {
            assert_error(
                resource(&format!("Nested.{name}")).add(ValidationDef::new(validation)),
                &["`attribute_equals` refers to `:missing`"],
            );
        }
        let validation = ValidationDef::new(argument_equals("title", "hello"));
        assert_error(
            resource("InPipeline").add(public("title", "string")).add(Pipeline {
                name: Atom::new("check_title"),
                description: None,
                steps: vec![ActionStep::Validation(validation)],
            }),
            &["pipelines -> check_title", "Did you mean `attribute_equals`?"],
        );
    }

    #[test]
    fn valid_references_pass() {
        assert_valid(
            resource("ValidReferences")
                .add(public("title", "string"))
                .add(create(
                    Some("number"),
                    vec![argument_does_not_equal("number", 0), attribute_equals("title", "hello")],
                ))
                .add(ValidationDef::new(attribute_equals("title", "hello")))
                .add(ValidationDef::new(argument_equals("number", 1))),
        );
        // Others work on attributes and arguments.
        assert_valid(resource("EitherKind").add(create(
            Some("number"),
            vec![
                one_of("number", vec![1, 2]),
                matches("number", "[0-9]"),
                string_length("number", kw! { min: 1 }),
                present(atoms(&["number"]), kw! {}),
                compare("number", kw! { greater_than: 0 }),
            ],
        )));
    }

    #[test]
    fn options_are_checked_when_the_resource_is_built() {
        let error = resource("InvalidOptions")
            .add(public("title", "string"))
            .add(ValidationDef::new(string_length("title", kw! { nope: 1 })))
            .build()
            .unwrap_err()
            .to_string();
        assert!(error.contains("[VerifiersTest.InvalidOptions]\nvalidations"), "{error}");
        assert!(error.contains("nope"), "{error}");
    }
}

mod code_interfaces {
    use super::*;

    fn with_args(name: &str, args: &[&str]) -> Interface {
        let args = args.iter().map(|arg| InterfaceArg::Required(Atom::new(arg))).collect();
        Interface { args, ..Interface::new(name) }
    }
    fn post(name: &str) -> ResourceDsl {
        let update = Action::update("update").tap(|a| {
            a.arguments.push(Argument::new("bar", "string"));
            a.accept = Some(["accepted"].into());
        });
        resource(name)
            .add(Attribute::new("foo", "string"))
            .add(Attribute::new("accepted", "string"))
            .add(Action::read("read").tap(|a| a.arguments.push(Argument::new("bar", "string"))))
            .add(update)
    }

    #[test]
    fn args_are_inputs_of_the_action() {
        assert_error(
            post("InterfaceArgs").add(with_args("read", &["oops", "bar"])),
            &["Cannot accept the args `[:oops]`"],
        );
        assert_error(
            post("InterfaceAccept").add(with_args("update", &["foo", "bar"])),
            &["Cannot accept the attributes `[:foo]`"],
        );
        assert_valid(
            post("InterfaceValid")
                .add(with_args("read", &["bar"]))
                .add(with_args("update", &["accepted", "bar"])),
        );
        assert_error(
            post("InterfaceAction").add(Interface::new("nope")),
            &[
                "The interface of VerifiersTest.InterfaceAction refers to a non-existent action nope",
            ],
        );
    }

    #[test]
    fn args_of_calculations() {
        use CalculationInterfaceArg::{Arg, Name, Optional, OptionalWithDefault, Record, Ref};
        let atom = Atom::new;
        let with = |name: &str, args: Vec<CalculationInterfaceArg>| {
            let interface = CalculationInterface { args, ..CalculationInterface::new("display") };
            let expr = expr!(foo <> ^arg(:bar));
            post(name).add(interface).add(CalculationDef {
                arguments: vec![Argument::new("bar", "string")],
                ..CalculationDef::new("display", "string", Expression { expr })
            })
        };
        assert_error(
            with("CalculationArgs", vec![Record, Name(atom("oops"))]),
            &["Cannot accept the args `[:oops]` because they are not arguments of the `:display` \
               calculation or fields on the resource"],
        );
        assert_error(with("CalculationArg", vec![Arg(atom("foo"))]), &["`[arg: :foo]`"]);
        assert_error(with("CalculationRef", vec![Ref(atom("bar"))]), &["`[ref: :bar]`"]);
        let bar = || Box::new(Name(atom("bar")));
        for (name, args) in [
            ("Record", vec![Record, *bar()]),
            ("Bare", vec![Name(atom("foo")), *bar()]),
            ("Tagged", vec![Ref(atom("foo")), Arg(atom("bar"))]),
            ("Optional", vec![Name(atom("foo")), Optional(bar())]),
            ("Default", vec![Name(atom("foo")), OptionalWithDefault(bar(), "!".into())]),
            ("Mixed", vec![Ref(atom("foo")), Optional(bar()), Record]),
        ] {
            assert_valid(with(&format!("CalculationValid.{name}"), args));
        }
    }
}

mod tenancy {
    use super::*;

    #[test]
    fn the_attribute_strategy_needs_an_attribute() {
        let with = |name: &str, attribute: Option<&str>| {
            resource(name).add(public("org_id", "uuid")).tap(|dsl| {
                dsl.multitenancy = Some(Multitenancy {
                    strategy: MultitenancyStrategy::Attribute,
                    attribute: attribute.map(Atom::new),
                    ..Default::default()
                });
            })
        };
        assert_error(
            with("NoTenantAttribute", None),
            &["multitenancy -> attribute", "no `attribute` is configured"],
        );
        assert_error(with("WrongTenantAttribute", Some("nope")), &["does not exist"]);
        let valid = assert_valid(with("TenantAttribute", Some("org_id")));
        assert_eq!(valid.multitenancy_attribute(), Some(Atom::new("org_id")));
    }
}

mod policies {
    use super::*;
    use ash::policy::checks::always;

    fn policy_field(fields: FieldSelection) -> FieldPolicy {
        FieldPolicy {
            fields,
            condition: vec![],
            checks: Policy::new(vec![]).authorize_if(always()).checks,
            bypass: false,
            description: None,
        }
    }

    #[test]
    fn need_the_authorizer() {
        let with = |name: &str| {
            resource(name).tap(|dsl| {
                dsl.policies.entries.push(Policy::new(vec![]).authorize_if(always()).into())
            })
        };
        assert_error(with("NoAuthorizer"), &["`PolicyAuthorizer` was not found in `authorizers`"]);
        assert_valid(with("Authorizer").tap(|dsl| dsl.authorizers.push(&PolicyAuthorizer)));
    }

    #[test]
    fn field_policies_cover_every_public_field() {
        let with = |name: &str, fields: Vec<FieldSelection>| {
            resource(name)
                .add(public("title", "string"))
                .add(public("body", "string"))
                .add(Attribute::new("secret", "string"))
                .add(read())
                .tap(|dsl| {
                    dsl.authorizers.push(&PolicyAuthorizer);
                    dsl.policies.field_policies = fields.into_iter().map(policy_field).collect();
                })
        };
        let title = || FieldSelection::Fields(atoms(&["title"]));
        let post = assert_valid(with("FieldPolicies", vec![title(), FieldSelection::All]));
        let fields: Vec<_> = post.dsl.policies.field_policies.iter().map(|p| &p.fields).collect();
        assert_eq!(fields, [&title(), &FieldSelection::Fields(atoms(&["title", "body"]))]);
        let error = with("MissingFields", vec![title()]).build().unwrap_err().to_string();
        assert!(error.contains("Missing field reference(s) in field policies: [:body]"), "{error}");
        let secret = FieldSelection::Fields(atoms(&["secret"]));
        let error = with("PrivateFields", vec![secret, FieldSelection::All]).build().unwrap_err();
        assert!(
            error.to_string().contains("Invalid field reference(s) in field policy: [:secret]"),
            "{error}"
        );
    }

    #[test]
    fn field_policies_need_a_primary_read() {
        assert_error(
            resource("FieldPoliciesNoRead").tap(|dsl| {
                dsl.authorizers.push(&PolicyAuthorizer);
                dsl.policies.field_policies.push(policy_field(FieldSelection::All));
            }),
            &["resource has no primary read action"],
        );
    }
}

#[test]
fn problems_are_listed_together() {
    let resource = resource("Several")
        .add(Identity::new("one", &["a"]))
        .add(Identity::new("two", &["b"]))
        .build()
        .unwrap();
    let error = resource.verify().unwrap_err();
    assert_eq!(error.errors().len(), 2);
    let text = error.to_string();
    assert!(text.contains("identities -> one") && text.contains("identities -> two"), "{text}");
}

#[test]
fn missing_resources_are_reported() {
    assert_error(
        resource("Unresolved").add(Relationship::has_many("a", "VerifiersTest.Nowhere")),
        &["refers to resources or domains that do not exist: [VerifiersTest.Nowhere]"],
    );
}

#[test]
fn a_domain_has_to_accept_its_resources() {
    let domain = ash::domain::DomainDsl::new("VerifiersTest.EmptyDomain").build().unwrap();
    assert_error(
        resource("NotAccepted").tap(|dsl| dsl.domain = Some(domain.into())),
        &["domain does not accept this resource."],
    );
    assert_eq!(Domain::lookup("VerifiersTest.EmptyDomain"), Some(domain));
}

mod signals {
    use ash::data_layer::ets::Ets;
    use ash::prelude::*;
    use ash::resource::SignalListener;
    use ash::signals::{Delivery, DeliveryContext, Signal};
    use ash::value::StructValue;
    use std::sync::Arc;

    signals! {
        ArticleSignals {
            signal :article_published {
                argument :article_id, :uuid, allow_nil?: false
                argument :previous_title, :string
            }
            signal :article_drafting { phase :before_action }
            signal :digest_requested { argument :topic, :string, allow_nil?: false }
        }
    }

    struct PickyDelivery;
    impl Delivery for PickyDelivery {
        fn key(&self) -> Value {
            Value::atom("PickyDelivery")
        }
        fn deliver(
            &self,
            _: &[StructValue],
            _: &[Arc<SignalListener>],
            _: &DeliveryContext,
        ) -> ash::Result<()> {
            Ok(())
        }
        fn verify_listener(
            &self,
            _: &SignalListener,
            _: &Signal,
            _: Resource,
        ) -> Result<(), String> {
            Err("the delivery rejects this listener".into())
        }
    }

    /// Defines a resource with some actions and listeners, and checks its verification.
    macro_rules! verify {
        ($name:ident, signals_in { $($signals:tt)* }, actions { $($actions:tt)* }, $expected:expr) => {{
            resource! {
                $name, data_layer: Ets;
                attributes {
                    uuid_primary_key :id
                    attribute :title, :string, public?: true
                    attribute :article_id, :uuid, public?: true
                }
                signals_in { $($signals)* }
                actions {
                    defaults [:read]
                    $($actions)*
                }
            }
            let expected: Option<&str> = $expected;
            match ($name::resource().verify(), expected) {
                (Ok(()), None) => {}
                (Err(error), Some(expected)) => {
                    let error = error.to_string();
                    assert!(error.contains(expected), "expected {expected:?} in: {error}");
                }
                (result, expected) => panic!("expected {expected:?}, got: {result:?}"),
            }
        }};
    }

    #[test]
    fn emits() {
        verify!(Valid, signals_in {}, actions {
            create :publish { emit ArticleSignals, :article_published }
            update :retitle {
                require_atomic? false
                emit ArticleSignals, :article_published,
                    fields: [article_id: :id], values: [previous_title: previous(:title)]
            }
        }, None);
        verify!(NoSignal, signals_in {}, actions {
            create :publish { emit ArticleSignals, :nope }
        }, Some("has no signal named `:nope`"));
        verify!(WrongPhase, signals_in {}, actions {
            create :publish { emit ArticleSignals, :article_drafting }
        }, Some("so `emit` must be given `phase: :before_action`, got: :after_action"));
        verify!(OtherWrongPhase, signals_in {}, actions {
            create :publish {
                emit ArticleSignals, :article_published {
                    phase :before_action
                    fields [article_id: :id]
                }
            }
        }, Some("so `emit` must be given `phase: :after_action`, got: :before_action"));
        verify!(UnknownSignalField, signals_in {}, actions {
            create :publish { emit ArticleSignals, :article_published, fields: [nope: :title] }
        }, Some("`fields` sets `:nope`, but signal `:article_published` has no field"));
        verify!(UnknownAttribute, signals_in {}, actions {
            create :publish { emit ArticleSignals, :article_published, fields: [article_id: :nope] }
        }, Some("`:nope` is not an attribute of the resource"));
        verify!(Dynamic, signals_in {}, actions {
            create :publish { emit ArticleSignals, :digest_requested, dynamic?: true }
        }, None);
        verify!(DynamicFields, signals_in {}, actions {
            create :publish {
                emit ArticleSignals, :article_published, dynamic?: true, fields: [article_id: :id]
            }
        }, Some("`fields` can't be used with `dynamic?: true`"));
        verify!(MissingAttribute, signals_in {}, actions {
            create :publish { emit ArticleSignals, :digest_requested }
        }, Some("requires `:topic`, which is not an attribute of the resource"));
        verify!(MissingArgument, signals_in {}, actions {
            action :request { emit ArticleSignals, :digest_requested  run |_, _| Ok(Value::Nil) }
        }, Some("requires `:topic`, which is not an argument of the action"));
        verify!(PreviousOnCreate, signals_in {}, actions {
            create :publish {
                emit ArticleSignals, :article_published, values: [previous_title: previous(:title)]
            }
        }, Some("`previous/1` is only for update and destroy actions"));
    }

    #[test]
    fn listeners() {
        verify!(
            ValidListener,
            signals_in { from ArticleSignals { on :article_published, :record } },
            actions { create :record { accept [:article_id] } },
            None
        );
        verify!(
            BatchOnCreate,
            signals_in { from ArticleSignals { on :article_published, :record, batch?: true } },
            actions { create :record { accept [:article_id] } },
            Some("`batch?` is only for generic actions. Create actions always handle signals in bulk.")
        );
        verify!(
            BatchArgument,
            signals_in { from ArticleSignals { on :article_published, :log, batch?: true } },
            actions { action :log { argument :signals, :map  run |_, _| Ok(Value::Nil) } },
            Some("must be an array")
        );
        verify!(
            NoSignalArgument,
            signals_in { from ArticleSignals { on :article_published, :log } },
            actions { action :log { run |_, _| Ok(Value::Nil) } },
            Some("Action `:log` must accept an argument named `:signal` for the signal")
        );
        verify!(
            UnknownInput,
            signals_in {
                from ArticleSignals {
                    on :article_published, :record, inputs: [nope: :article_id]
                }
            },
            actions { create :record { accept [:article_id] } },
            Some("`:nope` is not an input of `:record`")
        );
        verify!(
            UnknownInputField,
            signals_in {
                from ArticleSignals {
                    on :article_published, :record, inputs: [article_id: :nope]
                }
            },
            actions { create :record { accept [:article_id] } },
            Some("`inputs` uses `:nope`, but signal `:article_published` has no field with that name")
        );
        verify!(
            UnknownGetBy,
            signals_in {
                from ArticleSignals { on :article_published, :touch, get_by: [nope: :article_id] }
            },
            actions { update :touch {} },
            Some("`get_by` field `:nope` is not an attribute")
        );
        verify!(
            NotARead,
            signals_in { from ArticleSignals { on :article_published, :touch, read_action: :touch } },
            actions { update :touch {} },
            Some("`:touch` is not a read action")
        );
        verify!(
            UnknownArg,
            signals_in { from ArticleSignals { on :article_published, :touch, args: [:nope] } },
            actions { update :touch {} },
            Some("`:nope` is not an argument of the `:read` read action")
        );
        verify!(
            Rejected,
            signals_in {
                from ArticleSignals { on :article_published, :record, delivery: PickyDelivery }
            },
            actions { create :record { accept [:article_id] } },
            Some("the delivery rejects this listener")
        );
        verify!(
            SameName,
            signals_in {
                from ArticleSignals {
                    on :article_published, :record
                    on :digest_requested, :record
                }
            },
            actions { create :record { accept [:article_id] } },
            Some("There is already a listener named `:record`")
        );
        verify!(
            NoAction,
            signals_in { from ArticleSignals { on :article_published, :nope } },
            actions {},
            Some(
                "No action named `:nope`. The action defaults to the listener's name: set `action` \
                 to run a different one."
            )
        );
        verify!(
            GetByOnCreate,
            signals_in { from ArticleSignals { on :article_published, :record, get_by: [:article_id] } },
            actions { create :record { accept [:article_id] } },
            Some("`get_by` is only for update and destroy actions")
        );
        verify!(
            InputsOnGeneric,
            signals_in { from ArticleSignals { on :article_published, :log, inputs: [:article_id] } },
            actions { action :log { argument :signal, :map  run |_, _| Ok(Value::Nil) } },
            Some("`inputs` is only for create, update and destroy actions")
        );
    }
}
