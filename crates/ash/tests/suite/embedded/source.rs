use super::*;
use ash::resource::ChangeDef;
use ash::resource::change::change_fn;
use ash::types::embedded::source;
use ash::{Subject, atom, list, map, opts};

/// Copies information about the source into its attributes.
static SPY: LazyLock<Resource> = LazyLock::new(|| {
    let change = |changeset: Changeset, context: &ash::Context| {
        let parent = match source(&changeset.context) {
            Some(Subject::Changeset(parent)) => parent.get_attribute("name"),
            _ => Value::Nil,
        };
        let shared = changeset.context.get_atom("shared").cloned().unwrap_or_default();
        changeset
            .force_change_attribute("parent", parent)
            .force_change_attribute("actor", context.actor())
            .force_change_attribute("tenant", context.tenant())
            .force_change_attribute("shared", shared.field("key"))
    };
    ["parent", "actor", "tenant", "shared"]
        .into_iter()
        .fold(embedded("Spy"), |dsl, name| dsl.add(public(name, "string")))
        .add(ChangeDef::new(change_fn(change)))
        .build()
        .unwrap()
});
fn holder(name: &str, constraints: Keyword) -> Resource {
    parent(
        name,
        vec![
            public("name", "string"),
            Attribute { constraints: constraints.clone(), ..public("spy", *SPY) },
            Attribute {
                constraints: kw! { items: constraints },
                ..public("spies", TypeRef::array(*SPY))
            },
        ],
    )
}
fn build(resource: Resource, input: Map) -> Record {
    let opts = opts! {
        actor: "me", tenant: "org", context: map!{ shared: map!{ key: "value" } }, authorize: false,
    };
    let changeset = Changeset::for_create(resource, "create", input, opts);
    ash::create(changeset, ()).unwrap()
}
fn assert_knows_source(spy: &Value, parent: &str) {
    assert_eq!(spy.field("parent"), parent.into());
    assert_eq!(spy.field("actor"), "me".into());
    assert_eq!(spy.field("tenant"), "org".into());
    assert_eq!(spy.field("shared"), "value".into());
}

#[test]
fn actions_know_the_source() {
    let record = build(holder("Holder", kw! {}), map! { name: "parent", spy: map!{} });
    assert_knows_source(&record["spy"], "parent");
    let input = map! { name: "parent", spies: list![map! {}, map! {}] };
    let record = build(holder("Holder", kw! {}), input);
    for spy in record["spies"].as_list().unwrap() {
        assert_knows_source(spy, "parent");
    }
}

#[test]
fn updates_know_the_source() {
    let record = build(holder("UpdatedHolder", kw! {}), map! { name: "old", spy: map!{} });
    let input = map! { name: "new", spy: map!{ parent: "x" } };
    let opts = opts! {
        actor: "me", tenant: "org", context: map!{ shared: map!{ key: "value" } }, authorize: false,
    };
    let changeset = Changeset::for_update(&record, "update", input, opts);
    let record = ash::update(changeset, ()).unwrap();
    assert_knows_source(&record["spy"], "new");
}

#[test]
fn the_source_can_be_left_out() {
    let holder = holder("SourcelessHolder", kw! { "include_source?": false });
    let record = build(holder, map! { name: "parent", spy: map!{} });
    assert_eq!(record["spy"].field("parent"), Value::Nil);
    assert_eq!(record["spy"].field("actor"), Value::Nil);
}

#[test]
fn members_of_unions_know_the_source() {
    let types = kw! { spy: kw!{ type: *SPY, tag: atom!("type"), tag_value: "spy" } };
    let union = Attribute { constraints: kw! { types: types }, ..public("payload", "union") };
    let resource = parent("UnionHolder", vec![public("name", "string"), union]);
    let input = map! { name: "parent", payload: map!{ type: "spy" } };
    let record = build(resource, input);
    assert_knows_source(&record["payload"].field("value"), "parent");
}

mod nested {
    use ash::prelude::*;
    use ash::types::embedded::source;

    /// Every level is validated and changed as the actor who started, and knows what it belongs to.
    fn check(subject: SubjectRef<'_>, context: &Context) -> Result<()> {
        assert_eq!(context.actor, Some(map! { name: "me" }.into()));
        assert_eq!((context.authorize, context.tenant()), (Some(true), "one".into()));
        assert!(source(subject.context()).is_some());
        crate::support::see(format!("{:?}", subject.resource()));
        Ok(())
    }
    macro_rules! nested {
        ($name:ident, $($attributes:tt)*) => {
            resource! {
                $name, name: stringify!($name), data_layer: :embedded;
                attributes {
                    uuid_primary_key :id
                    attribute :name, :string, public?: true
                    $($attributes)*
                }
                validations { validate check }
                changes {
                    change |changeset: Changeset, context: &Context| {
                        check((&changeset).into(), context).unwrap();
                        changeset
                    }
                }
            }
        };
    }
    nested!(NestedInner,);
    nested!(NestedMiddle, attribute :inner, NestedInner, public?: true);
    nested!(NestedOuter, attribute :middles, {:array, NestedMiddle}, public?: true);

    domain! { NestedDomain; resources { allow_unregistered? true } }
    resource! {
        NestedHolder, domain: NestedDomain, data_layer: Ets;
        ets { private? true }
        attributes {
            uuid_primary_key :id
            attribute :outer, NestedOuter, public?: true
        }
        actions {
            defaults [:read, create: [:outer]]
            update :update {
                require_atomic? false
                argument :outer_argument, NestedOuter, allow_nil?: false
            }
        }
        validations {
            validate |_, context: &Context| {
                assert!(context.actor.is_some() && context.authorize == Some(true));
                Ok(())
            }
        }
    }

    #[test]
    fn every_level_knows_the_source_and_the_actor() {
        let input = || {
            let middle = map! { name: "foo", inner: map! { name: "bar" } };
            map! { name: "anything", middles: list![middle] }
        };
        let opts = || opts! { actor: map! { name: "me" }, authorize: true, tenant: "one" };
        let holder = ash::create_input(NestedHolder, map! { outer: input() }, opts()).unwrap();
        let mut seen = crate::support::seen();
        seen.sort();
        let twice = ["NestedInner", "NestedInner", "NestedMiddle", "NestedMiddle"];
        assert_eq!(seen, [&twice[..], &["NestedOuter", "NestedOuter"]].concat());

        let opts = opts().action("update");
        ash::update_input(&holder, map! { outer_argument: input() }, opts).unwrap();
        assert_eq!(crate::support::seen().len(), 6);
    }
}
