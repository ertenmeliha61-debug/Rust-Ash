//! Errors for unknown input, which suggest valid input, but do not give private arguments away.

use ash::Subject;
use ash::prelude::*;

domain! {
    pub TestDomain, name: "NoSuchInputTest.Domain", validate_config_inclusion?: false;
    resources { allow_unregistered? true }
}
resource! {
    pub Note, name: "NoSuchInputTest.Note", domain: TestDomain, data_layer: Ets;
    ets { private? true }
    actions {
        defaults [:read]
        create :create_with_details { accept [:details] }
        create :create {
            primary? true
            accept [:title]
            argument :tag, :string
            argument :skip_review_token, :string, public?: false
        }
        update :update {
            accept [:title]
            argument :skip_review_token, :string, public?: false
        }
        destroy :destroy { argument :skip_review_token, :string, public?: false }
        read :search {
            argument :q, :string
            argument :skip_review_token, :string, public?: false
        }
        action :ping, :string {
            argument :skip_review_token, :string, public?: false
            run |_input, _context| Ok("pong")
        }
    }
    attributes {
        uuid_primary_key :id
        attribute :title, :string, public?: true
        attribute :details, Details, public?: true
    }
}
resource! {
    pub Details, name: "NoSuchInputTest.Details", embedded: true;
    actions {
        create :create {
            primary? true
            accept [:color]
            argument :skip_review_token, :string, public?: false
        }
    }
    attributes { attribute :color, :string, public?: true }
}

#[track_caller]
fn no_such_input(subject: impl Into<Subject>) -> AshError {
    let subject = subject.into();
    let errors = subject.as_ref().errors();
    let mut unknown = errors.iter().filter(|error| error.kind() == ErrorKind::NoSuchInput);
    let error = unknown.next().expect("an error for unknown input").clone();
    assert!(unknown.next().is_none(), "{errors:?}");
    error
}
fn names(error: &AshError, field: &str) -> Vec<String> {
    let names = error.get(field).and_then(|names| names.as_list().map(<[Value]>::to_vec));
    let mut names: Vec<String> = names.unwrap().iter().map(Value::to_string).collect();
    names.sort();
    names
}
fn input(name: &str) -> Map {
    map! { (name): "x" }
}

#[test]
fn private_arguments_are_not_named() {
    let note = ash::create_input(Note, map! { title: "a" }, ()).unwrap();
    let near_miss = || input("skip_review_tokn");
    let cases: [(Subject, &[&str]); 5] = [
        (Changeset::for_create(Note, "create", near_miss(), ()).into(), &["tag", "title"]),
        (Changeset::for_update(&note, "update", near_miss(), ()).into(), &["title"]),
        (Changeset::for_destroy(&note, "destroy", near_miss(), ()).into(), &[]),
        (Query::new(Note).for_read("search", near_miss(), ()).into(), &["q"]),
        (ActionInput::for_action(Note, "ping", near_miss(), ()).into(), &[]),
    ];
    for (subject, valid) in cases {
        let error = no_such_input(subject);
        assert_eq!(names(&error, "inputs"), valid, "{error}");
        assert!(names(&error, "did_you_mean").is_empty(), "{error}");
        let text = error.to_string();
        assert!(!text.contains("skip_review_token"), "{text}");
        assert_eq!(text.contains("No valid inputs exist"), valid.is_empty(), "{text}");
    }
}

#[test]
fn public_input_is_suggested() {
    for (given, meant) in [("tagg", "tag"), ("titel", "title")] {
        let error = no_such_input(Changeset::for_create(Note, "create", input(given), ()));
        assert_eq!(names(&error, "did_you_mean"), [meant]);
        assert!(error.to_string().contains(&format!("* {meant}")), "{error}");
    }
}

#[test]
fn private_arguments_of_embedded_resources_are_not_named() {
    let create = |details: Map| {
        let input = map! { details: details };
        let changeset = Changeset::for_create(Note, "create_with_details", input, ());
        let error = changeset.errors[0].clone();
        error.find(ErrorKind::NoSuchInput).expect("an error for unknown input").clone()
    };
    let error = create(input("skip_review_tokn"));
    assert_eq!(names(&error, "inputs"), ["color"]);
    assert!(names(&error, "did_you_mean").is_empty(), "{error}");
    assert!(!error.to_string().contains("skip_review_token"), "{error}");
    assert_eq!(names(&create(input("colour")), "did_you_mean"), ["color"]);
}

#[test]
fn errors_that_are_built_by_hand_say_what_they_are_given() {
    let error = |inputs: Vec<Atom>| {
        AshError::new(ErrorKind::NoSuchInput)
            .with("input", "skip_review_tokn")
            .with("inputs", inputs)
    };
    let token = || error(vec!["skip_review_token".into()]);
    for error in [token(), token().resource(Note::resource()).with("action", atom!("missing"))] {
        assert_eq!(names(&error, "inputs"), ["skip_review_token"]);
        assert!(error.to_string().contains("Did you mean"), "{error}");
        assert!(error.to_string().contains("* skip_review_token"), "{error}");
    }
    let inputs = Note::resource().action_inputs("create").to_vec();
    let error = error(inputs).resource(Note::resource()).with("action", atom!("create"));
    let text = error.to_string();
    assert!(text.contains("* tag") && text.contains("* title"), "{text}");
    assert!(!text.contains("skip_review_token"), "{text}");
}
