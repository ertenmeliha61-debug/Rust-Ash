//! Errors: classes, messages, breadcrumbs.

use ash::Keyword;
use ash::error::to_error_class;
use ash::prelude::*;

domain! {
    pub ErrorsDomain;
    resources { allow_unregistered? true }
}
resource! {
    pub Named, domain: ErrorsDomain, data_layer: Ets;
    ets { private? true }
    attributes { attribute :id, :integer, primary_key?: true, allow_nil?: false, public?: true }
    actions {
        default_accept :*
        defaults [:read, create: :*]
        create :create_with_error { validate attribute_equals(:id, 0) }
    }
}

fn invalid() -> AshError {
    AshError::new(ErrorKind::Custom("InvalidError", ErrorClass::Invalid)).message("WHAT")
}
fn texts(error: &AshError) -> Vec<String> {
    error.errors().iter().map(|e| e.message_text()).collect()
}
fn crumbs(error: &AshError) -> Vec<&str> {
    error.data().bread_crumbs.iter().map(String::as_str).collect()
}

#[test]
fn a_list_of_values_becomes_unknown_errors() {
    let error = to_error_class(vec!["foo", "bar"]);
    assert_eq!(error.class(), ErrorClass::Unknown);
    assert_eq!(texts(&error), ["foo", "bar"]);
    assert!(error.errors().iter().all(|e| e.kind() == ErrorKind::UnknownError));
}

#[test]
fn the_most_severe_class_wins() {
    let error = to_error_class(vec![AshError::unknown("an_error"), invalid()]);
    assert_eq!(error.class(), ErrorClass::Invalid);
    assert_eq!(error.errors().len(), 2);

    let forbidden = AshError::new(ErrorKind::MustPassStrictCheck);
    let error = to_error_class(vec![AshError::framework("oops"), invalid(), forbidden]);
    assert_eq!(error.class(), ErrorClass::Forbidden);
}

#[test]
fn special_errors_are_not_grouped() {
    let special = || {
        AshError::new(ErrorKind::Custom("SpecialError", ErrorClass::Special)).message("stop here")
    };
    assert_eq!(to_error_class(special()), special());
    assert_eq!(to_error_class(vec![special()]), special());
    let mut class = to_error_class(vec![AshError::unknown("x")]);
    class.data_mut().errors = vec![special()];
    assert_eq!(to_error_class(class), special());
    // With others, it is one of the errors.
    let error = to_error_class(vec![special(), invalid()]);
    assert_eq!((error.class(), error.errors().len()), (ErrorClass::Invalid, 2));
    assert!(error.to_string().contains("stop here"), "{error}");

    let changeset = Changeset::for_create(Named, "create", map! { id: 1 }, ())
        .before_action(move |changeset| changeset.add_error(special()));
    assert_eq!(ash::create(changeset, ()).unwrap_err(), special());
}

#[test]
fn a_single_class_error_stays_as_it_is_and_nested_ones_are_flattened() {
    let class = to_error_class(vec!["foo", "bar"]);
    assert_eq!(to_error_class(class.clone()), class);
    let outer = to_error_class(vec![class, invalid()]);
    assert_eq!(outer.errors().len(), 3);
    assert_eq!(outer.class(), ErrorClass::Invalid);
}

#[test]
fn bread_crumbs_accumulate_in_the_grouped_errors() {
    let first = AshError::unknown("whoops!").bread_crumb("some context");
    let second = AshError::unknown("whoops, again!!");
    let class = to_error_class(vec![first, second]);
    assert_eq!(crumbs(&class), [""; 0]);
    assert_eq!(crumbs(&class.errors()[0]), ["some context"]);
    let class = class.bread_crumb("some higher context");
    assert_eq!(crumbs(&class), ["some higher context"]);
    assert_eq!(crumbs(&class.errors()[0]), ["some higher context", "some context"]);
    assert_eq!(crumbs(&class.errors()[1]), ["some higher context"]);

    let text = class.to_string();
    assert!(
        text.starts_with("Bread Crumbs:\n  > some higher context\n\nUnknown Error\n"),
        "{text}"
    );
    assert_eq!(text.matches("some higher context").count(), 1);
    assert!(text.contains("  > some context"));
}

#[test]
fn errors_know_what_they_are_about() {
    let first = AshError::unknown("whoops!").bread_crumb("some context");
    let second = AshError::unknown("whoops, again!!").bread_crumb("some other context");
    let mut changeset = Changeset::for_create(Named, "create", map! { id: 1 }, ());
    changeset.errors = vec![first.clone(), second.clone()];
    let class = changeset.to_error().unwrap();
    assert_eq!(class, to_error_class(vec![first, second]));

    let class = class.bread_crumb("some higher context");
    let changeset = class.subject().unwrap().into_changeset().unwrap();
    assert_eq!(changeset.action.unwrap().name, "create");
    let all: Vec<_> = changeset.errors.iter().map(crumbs).collect();
    let expected =
        [["some higher context", "some context"], ["some higher context", "some other context"]];
    assert_eq!(all, expected);

    let query = Query::new(Named).load("nope");
    let class = query.to_error().unwrap();
    assert_eq!(class.subject().unwrap().into_query().unwrap().errors, class.errors());
    let changeset = Changeset::for_create(Named, "create_with_error", map! { id: 1 }, ());
    let error = ash::create(changeset, ()).unwrap_err();
    assert_eq!(error.subject().unwrap().as_ref().errors(), error.errors());
    assert!(!error.errors().is_empty() && AshError::unknown("x").subject().is_none());
}

#[test]
fn class_messages_list_errors_with_their_paths() {
    let error = to_error_class(vec![AshError::unknown("whoops!"), "whoops, again!!".into()]);
    assert_eq!(error.to_string(), "Unknown Error\n\n* whoops!\n* whoops, again!!");

    let nested =
        AshError::required("name", "attribute").at_path(&[Value::atom("author"), 1.into()]);
    let error = to_error_class(vec![AshError::unknown("other"), nested]);
    assert_eq!(
        error.to_string(),
        "Invalid Error\n\n* attribute name is required\n    at author, 1\n\n\
         Unknown Error\n\n* other"
    );
    assert_eq!(
        error.descriptions(),
        "Input Invalid\n\n* attribute name is required\n\nUnknown Error\n\n* other"
    );
}

#[test]
fn one_required_error_per_field_is_kept() {
    let required = |field: &str| AshError::required(field, "attribute");
    let errors = vec![
        required("a"),
        required("b"),
        required("a").bread_crumb("dup"),
        required("b").bread_crumb("dup"),
        AshError::invalid_attribute("c", "must have length of exactly %{exact}").var("exact", 5),
    ];
    let class = to_error_class(errors);
    let fields: Vec<Atom> = class.errors().iter().filter_map(|e| e.get_field()).collect();
    assert_eq!(fields.len(), 3);
    for field in ["a", "b", "c"] {
        assert!(fields.contains(&Atom::new(field)));
    }
    assert!(class.errors().iter().all(|e| e.get_field().unwrap() == "c" || crumbs(e) == ["dup"]));
}

#[test]
fn required_errors_give_way_to_other_errors_for_the_field() {
    let class = to_error_class(vec![
        AshError::required("name", "attribute"),
        AshError::invalid_changes(&[Atom::new("name"), Atom::new("title")], "at least 1"),
    ]);
    assert_eq!(texts(&class), ["name, title: at least 1"]);

    let class = to_error_class(vec![
        AshError::required("name", "attribute"),
        AshError::invalid_attribute("name", "is odd").at_path(&["nested".into()]),
    ]);
    assert_eq!(class.errors().len(), 2);
}

#[test]
fn messages_are_the_ones_of_ash() {
    let check = |error: AshError, expected: &str| assert_eq!(error.message_text(), expected);
    check(
        AshError::invalid_attribute("name", "must be at least %{min}").var("min", 3),
        "Invalid value provided for name: must be at least 3.",
    );
    check(
        AshError::invalid_attribute("name", "is invalid").value("x"),
        "Invalid value provided for name: is invalid.\n\nValue: \"x\"",
    );
    check(
        AshError::invalid_argument("name", "is invalid").value(list![1]),
        "Invalid value provided for name: is invalid.\n\n[1]",
    );
    check(AshError::new(ErrorKind::InvalidChanges), "something went wrong");
    check(
        AshError::new(ErrorKind::InvalidChanges).with("fields", list![Value::atom("a")]),
        "a: invalid",
    );
    check(
        AshError::new(ErrorKind::NotFound).with("primary_key", map! { id: 1 }),
        "record with id: 1 not found",
    );
    check(AshError::new(ErrorKind::NotFound), "record not found");
    check(
        AshError::new(ErrorKind::InvalidFilterReference)
            .field("name")
            .with("simple_equality?", true),
        "name cannot be referenced in filters, except by simple equality",
    );
    check(
        AshError::new(ErrorKind::MultipleResults).with("count", 2).with("at_least?", true),
        "expected at most one result but got at least 2.\n\n    Please ensure your action is \
         configured with an appropriate filter to ensure a single result is returned.",
    );
    check(
        AshError::new(ErrorKind::InvalidFilterValue).value(1).message("nope"),
        "Invalid filter value `1`: nope",
    );
    check(
        AshError::new(ErrorKind::InvalidKeyset).value("abc").with("key", Value::atom("after")),
        "Invalid value provided as a keyset for after: \"abc\"",
    );
    check(
        AshError::new(ErrorKind::NoSuchFunction)
            .with("function", Value::atom("foo"))
            .with("arity", 2),
        "No such function foo/2",
    );
    check(AshError::new(ErrorKind::Policy), "forbidden");
}

#[test]
fn definition_errors_name_the_module_and_the_path() {
    let error = AshError::dsl("My.Post", &["attributes", "title"], "is wrong");
    assert_eq!(error.message_text(), "[My.Post]\nattributes -> title:\n  is wrong");
    assert_eq!(error.class(), ErrorClass::Framework);
}

#[test]
fn debug_output_shows_the_fields() {
    let error = AshError::required("name", "attribute");
    assert_eq!(format!("{error:?}"), "%Ash.Error.Changes.Required{field: :name, type: :attribute}");
    assert_eq!(
        format!("{:?}", to_error_class(error)),
        "%Ash.Error.Invalid{errors: [%Ash.Error.Changes.Required{field: :name, type: :attribute}]}"
    );
}

#[test]
fn vars_are_interpolated_and_merged() {
    let vars: Keyword = kw! { min: 1, max: 2 };
    let error = AshError::invalid_changes(&[], "between %{min} and %{max}").vars(&vars);
    assert_eq!(error.message_text(), "between 1 and 2");
}
