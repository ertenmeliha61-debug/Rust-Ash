//! Steps that change a changeset.

use super::*;
use ash::reactor::ReactorModule;
use ash::resource::change::Change;
use ash::resource::validation::Validation;

reactor! {
    SetTitleAndCreate;
    input :title
    change :set_title, set_attribute(:title, arg(:title)) {
        initial ReactorsPost
        argument :title, input(:title)
    }
    create :create_post, ReactorsPost, :create { initial result(:set_title) }
}
#[test]
fn changesets_are_changed_before_an_action() {
    let post = run!(SetTitleAndCreate { title: "Title" }).unwrap();
    assert_eq!(post.field("title"), "Title".into());
    assert_eq!(post.as_record().unwrap().fields["id"].as_str().unwrap().len(), 36);
}

/// The changeset that is the result of a reactor.
#[track_caller]
fn changeset(result: Result<Value>) -> Changeset {
    let Value::Opaque(changeset) = result.unwrap() else { panic!("expected a changeset") };
    changeset.downcast_ref::<Changeset>().unwrap().clone()
}

reactor! {
    FailIfInvalid;
    input :title
    step :changeset { run || Ok(Changeset::for_create(ReactorsPost, "create", (), ())) }
    change :set_title, set_attribute(:title, arg(:title)) {
        initial result(:changeset)
        argument :title, input(:title)
        fail_if_invalid? true
    }
}
reactor! {
    OnlyWhenValid;
    input :changeset
    change :set_title, set_attribute(:title, "Title") {
        initial input(:changeset)
        only_when_valid? true
    }
}
#[test]
fn the_validity_of_the_changeset_matters() {
    let error = run!(FailIfInvalid { title: Value::Nil }).unwrap_err();
    assert_eq!(error.class(), ErrorClass::Invalid);

    let valid = Changeset::new(ReactorsPost::resource());
    let mut invalid = valid.clone();
    invalid.valid = false;
    assert!(changeset(run!(OnlyWhenValid { changeset: valid })).changing_attribute("title"));
    assert!(!changeset(run!(OnlyWhenValid { changeset: invalid })).changing_attribute("title"));
}

struct Failing;
impl Validation for Failing {
    fn validate(&self, _: SubjectRef<'_>, _: &Context) -> Result<()> {
        panic!("boom in where guard")
    }
}
reactor! {
    SetDefaultTitle;
    input :changeset
    change :set_title, set_attribute(:title, "Default title") {
        initial input(:changeset)
        where [absent(:title)]
    }
}
reactor! {
    BrokenCondition;
    input :changeset
    change :set_title, set_attribute(:title, "Default title") {
        initial input(:changeset)
        where Failing
    }
}
#[test]
fn conditions_decide_whether_the_change_applies() {
    let title = |input: Map| {
        let given = Changeset::for_create(ReactorsPost, "create", input, ());
        changeset(run!(SetDefaultTitle { changeset: given })).get_attribute("title")
    };
    assert_eq!(title(map! {}), "Default title".into());
    assert_eq!(title(map! { title: "Explicit title" }), "Explicit title".into());

    let given = Changeset::for_create(ReactorsPost, "create", (), ());
    assert_error(run!(BrokenCondition { changeset: given }), "boom in where guard");
}

struct ReadsArgument;
impl Change for ReadsArgument {
    fn change(&self, changeset: Changeset, _: &Context) -> Changeset {
        let title = changeset.get_argument("title");
        changeset.change_attribute("title", title)
    }
}
reactor! {
    ScopedArguments;
    input :title
    change :set_title, ReadsArgument { initial ReactorsPost  argument :title, input(:title) }
}
resource! {
    ArgumentPost, domain: ReactorsDomain, data_layer: Ets;
    ets { private? true }
    attributes {
        uuid_primary_key :id
        attribute :title, :string, allow_nil?: false, public?: true
    }
    actions {
        create :create {
            argument :title, :string, allow_nil?: false
            change set_attribute(:title, arg(:title))
        }
    }
}
reactor! {
    ChangeTitle;
    input :changeset
    input :title
    change :set_title, set_attribute(:title, arg(:title)) {
        initial input(:changeset)
        argument :title, input(:title)
    }
}
#[test]
fn arguments_belong_to_the_step_only() {
    let changed = changeset(run!(ScopedArguments { title: "Title" }));
    assert_eq!(changed.get_attribute("title"), "Title".into());
    assert_eq!(changed.fetch_argument("title"), None);
    // The changeset can still be used for an action.
    let changed = Changeset::for_create(changed, "create", (), ());
    assert!(changed.valid && changed.errors.is_empty(), "{:?}", changed.errors);

    let input = map! { title: "From action" };
    let given = Changeset::for_create(ArgumentPost, "create", input, ());
    let changed = changeset(run!(ChangeTitle { changeset: given, title: "From step" }));
    assert_eq!(changed.get_attribute("title"), "From step".into());
    assert_eq!(changed.get_argument("title"), "From action".into());

    let given = Changeset::for_create(ReactorsPost, "create", map! { title: "Original" }, ());
    let changed = changeset(run!(ChangeTitle { changeset: given, title: "Title" }));
    assert!(changed.valid && changed.errors.is_empty(), "{:?}", changed.errors);
    assert_eq!(changed.get_attribute("title"), "Title".into());
    assert_eq!(changed.fetch_argument("title"), None);
    assert!(ChangeTitle::try_reactor().is_ok());
}
