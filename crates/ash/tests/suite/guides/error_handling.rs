//! `documentation/topics/development/error-handling.md`

use super::*;
use ash::error::to_error_class;
use ash::resource::change::{IntoChange, change_fn};

resource! {
    pub Representative, domain: Guides, data_layer: Ets;
    ets { private? true }
    attributes {
        uuid_primary_key :id
        attribute :employee_id, :string, public?: true
        attribute :first_name, :string, public?: true
        attribute :last_name, :string, public?: true
    }
    actions {
        defaults [:read]
        create :create {
            accept :*
            validate absent(:employee_id)
            validate present([:first_name, :last_name], at_least: 1)
        }
    }
}
resource! {
    pub Article, domain: Guides, data_layer: Ets;
    ets { private? true }
    attributes {
        uuid_primary_key :id
        attribute :slug, :string, public?: true, allow_nil?: false
        attribute :title, :string, public?: true
        attribute :user_id, :uuid, public?: true
    }
    identities { identity :unique_slug, [:slug], pre_check_with: Guides }
    actions {
        default_accept :*
        defaults [:read, create: :*]
        create :upsert_article_by_slug {
            upsert? true
            accept [:slug, :title, :user_id]
            upsert_identity :unique_slug
            upsert_condition expr(user_id == ^actor(:id))
            error_handler |_changeset, error| match error.kind() {
                ErrorKind::StaleRecord => AshError::invalid_attribute("slug", "has already been taken"),
                // leave other errors untouched
                _ => error,
            }
        }
    }
}

/// Used when a user who is too young is attempted to be created.
#[derive(Debug, PartialEq)]
struct TooYoung {
    age: i64,
}
impl std::fmt::Display for TooYoung {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Must be 21 or older, got: {}.", self.age)
    }
}
impl std::error::Error for TooYoung {}
impl From<TooYoung> for AshError {
    fn from(error: TooYoung) -> Self {
        AshError::from_std(error).with_class(ErrorClass::Invalid)
    }
}

/// Adds an error when somebody is under 21.
fn unless_old_enough<E: Into<AshError>>(
    error: impl Fn(&Changeset) -> E + Send + Sync + 'static,
) -> impl IntoChange {
    change_fn(move |changeset: Changeset, _: &Context| {
        if changeset.get_attribute("age") >= 21.into() {
            return changeset;
        }
        let error = error(&changeset);
        changeset.add_error(error)
    })
}
resource! {
    pub Person, domain: Guides, data_layer: Ets;
    ets { private? true }
    attributes {
        uuid_primary_key :id
        attribute :age, :integer, public?: true
    }
    actions {
        default_accept [:age]
        create :with_keywords {
            change unless_old_enough(|_| kw! { field: "age", message: "must be 21 or older" })
        }
        create :with_text { change unless_old_enough(|_| "must be 21 or older") }
        create :with_builtin_error {
            change unless_old_enough(|changeset| {
                AshError::required("foo", "attribute").resource(changeset.resource)
            })
        }
        create :with_custom_error {
            change unless_old_enough(|changeset| TooYoung {
                age: changeset.get_attribute("age").as_int().unwrap() as i64,
            })
        }
        create :with_returned_error {
            validate |subject, _| match subject.get_attribute("age") {
                age if age < 21.into() => Err(TooYoung { age: 0 }.into()),
                _ => Ok(()),
            }
        }
        create :with_std_error {
            validate |_, _| Err("x".parse::<i32>().unwrap_err().into())
        }
    }
}

#[test]
fn errors_are_grouped() {
    let error = {
        let input = map! { employee_id: "the best" };
        ash::create(Changeset::for_create(Representative, "create", input, ()), ()).unwrap_err()
    };
    assert_eq!(error.class(), ErrorClass::Invalid);
    assert_eq!(error.errors().len(), 2, "{error}");
    let text = error.to_string();
    let expected =
        "\nInvalid Error\n\n* employee_id: must be absent\n* first_name, last_name: at least 1 of";
    assert!(text.contains(expected), "{text}");
}

#[test]
fn the_most_severe_class_wins() {
    let error = |class| AshError::unknown(format!("{class:?}")).with_class(class);
    use ErrorClass::*;
    for (classes, expected) in [
        (vec![Unknown, Framework, Invalid, Forbidden], Forbidden),
        (vec![Unknown, Framework, Invalid], Invalid),
        (vec![Unknown, Framework], Framework),
        (vec![Unknown], Unknown),
    ] {
        let grouped = to_error_class(classes.iter().copied().map(error).collect::<Vec<_>>());
        assert_eq!((grouped.class(), grouped.errors().len()), (expected, classes.len()));
    }
}

#[test]
fn error_handlers() {
    let owner = map! { id: ash::uuid::generate() };
    let input = |slug: Value, title: &str| {
        let user_id = owner.get_atom(atom!("id")).cloned();
        map! { slug: slug, title: title, user_id: user_id }
    };
    let upsert = |input: Map, actor: Map| {
        let opts = opts! { action: "upsert_article_by_slug", actor: actor };
        ash::create_input(Article, input, opts)
    };
    upsert(input("a".into(), "first"), owner.clone()).unwrap();
    let updated = upsert(input("a".into(), "second"), owner.clone()).unwrap();
    assert_eq!(updated["title"], "second".into());

    let other = || map! { id: ash::uuid::generate() };
    let error = upsert(input("a".into(), "third"), other()).unwrap_err();
    assert!(error.to_string().contains("slug: has already been taken"), "{error}");
    assert!(!error.has_kind(ErrorKind::StaleRecord));
    let error = upsert(input(Value::Nil, "x"), other()).unwrap_err();
    assert!(error.has_kind(ErrorKind::Required), "{error}");
}

#[test]
fn formats_of_errors() {
    let create = |action: &str| {
        ash::create_input(Person, map! { age: 21 }, opts! { action: action }).unwrap();
        ash::create_input(Person, map! { age: 20 }, opts! { action: action }).unwrap_err()
    };
    let error = create("with_keywords");
    assert_eq!(error.class(), ErrorClass::Invalid);
    assert_eq!(error.errors()[0].get_field(), Some(atom!("age")));
    assert!(error.to_string().contains("age: must be 21 or older"), "{error}");

    let error = create("with_builtin_error");
    assert!(error.to_string().contains("attribute foo is required"), "{error}");

    for action in ["with_custom_error", "with_returned_error"] {
        let error = create(action);
        assert_eq!(error.class(), ErrorClass::Invalid, "{action}: {error}");
        let own: &TooYoung = error.find_source().unwrap();
        let text = own.to_string();
        assert!(error.to_string().contains(&text), "{error}");
        assert_eq!(error.errors()[0].message_text(), text);
    }

    let error = create("with_text");
    assert!(error.to_string().contains("must be 21 or older"), "{error}");
    let changeset = Changeset::new(Person).add_error("a text");
    assert_eq!(changeset.errors[0].kind(), ErrorKind::InvalidChanges);

    let error = ash::create_input(Person, (), opts! { action: "with_std_error" }).unwrap_err();
    assert!(error.find_source::<std::num::ParseIntError>().is_some(), "{error}");
}
