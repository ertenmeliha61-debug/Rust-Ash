//! Steps that create, update and destroy a record.

use super::*;
use ash::reactor::Guard;
use ash::value::RecordState;

reactor! {
    CreatePost;
    ash { default_domain ReactorsDomain }
    input :title
    input :sub_title
    create :create_post, ReactorsPost, :create {
        inputs %{title: input(:title), sub_title: input(:sub_title)}
    }
}
reactor! {
    /// The action is the primary one, and the inputs are given one by one.
    CreatePostInParts;
    input :title
    input :sub_title
    create :create_post, ReactorsPost {
        inputs [title: input(:title)]
        inputs sub_title: input(:sub_title)
    }
}
#[test]
fn creates_a_post() {
    let inputs = || map! { title: "Title", sub_title: "Sub-title" };
    for post in [CreatePost::run(inputs(), ()), CreatePostInParts::run(inputs(), ())] {
        let post = post.unwrap();
        assert_eq!(post.field("title"), "Title".into());
        assert_eq!(post.field("sub_title"), "Sub-title".into());
        assert_eq!(post.as_record().unwrap().state, RecordState::Loaded);
    }
    let reactor = <CreatePostInParts as ash::reactor::ReactorModule>::reactor();
    let docs = "The action is the primary one, and the inputs are given one by one.";
    assert_eq!(reactor.description(), Some(docs));
    assert!(CreatePost::NAME.ends_with("::reactors::writes::CreatePost"));
    assert_eq!(reactor.name().as_str(), CreatePostInParts::NAME);
}

reactor! {
    TransformInputs;
    input :title
    create :create_post, ReactorsPost, :create {
        inputs %{title: input(:title)} {
            transform |inputs| map! { title: inputs["title"].to_string().to_uppercase() }
        }
        inputs %{whatever: input(:title)} {
            transform |inputs| {
                let title = inputs["whatever"].as_str().ok_or("expected a text")?;
                Ok(map! { sub_title: title.to_lowercase() })
            }
        }
    }
}
reactor! {
    /// The names of inputs that are transformed are not checked.
    CombineInputs;
    input :title
    input :sub_title
    create :create_post, ReactorsPost, :create {
        inputs %{title: input(:title), subtitle: input(:sub_title)} {
            transform |inputs| map! { title: format!("{}: {}", inputs["title"], inputs["subtitle"]) }
        }
    }
}
#[test]
fn inputs_can_be_transformed() {
    let post = run!(TransformInputs { title: "Title" }).unwrap();
    assert_eq!(post.field("title"), "TITLE".into());
    assert_eq!(post.field("sub_title"), "title".into());
    assert_error(run!(TransformInputs { title: 5 }), "expected a text");

    let post = run!(CombineInputs { title: "Dr StrangeDesign", sub_title: "Or how" }).unwrap();
    assert_eq!(post.field("title"), "Dr StrangeDesign: Or how".into());
}

reactor! {
    UnknownInput;
    input :sub_title
    create :create_post, ReactorsAuthor, :create { inputs %{sub_title: input(:sub_title)} }
}
#[test]
fn unknown_inputs_are_an_error_of_the_definition() {
    let error = assert_error(run!(UnknownInput { sub_title: "x" }), "sub_title");
    assert!(error.to_string().contains("doesn't exist"), "{error}");
}

reactor! {
    CreateWithActor;
    input :author_name
    input :title
    input :organisation
    create :create_author, ReactorsAuthor, :create {
        inputs %{name: input(:author_name)}
        tenant input(:organisation) { transform |name| name.to_string().to_uppercase() }
    }
    create :create_post, ReactorsPost, :with_actor_as_author {
        inputs %{title: input(:title)}
        actor result(:create_author)
        load [:author]
    }
}
#[test]
fn steps_have_an_actor_and_a_tenant() {
    let inputs = map! { author_name: "Marty", title: "Title", organisation: "Hill Valley" };
    let post = CreateWithActor::run(inputs, ()).unwrap();
    assert_eq!(post.field("author").field("name"), "Marty".into());
    assert_eq!(post.field("author").field("organisation"), "HILL VALLEY".into());
}

reactor! {
    UndoCreateAuthor;
    create :create_author, ReactorsAuthor, :create {
        inputs %{name: value("Marty")}
        undo :always
        undo_action :undo_create
    }
    step :fail {
        argument :author, result(:create_author)
        run || {
            assert_eq!(ReactorsAuthor::list((), ())?.len(), 1);
            Err::<(), _>("hell".into())
        }
    }
}
reactor! {
    UndoCreatePost;
    create :create_post, ReactorsPost, :create {
        inputs %{title: value("Test Post")}
        undo :always
        undo_action :soft_delete
    }
    step :fail {
        argument :post, result(:create_post)
        run |arguments| -> ash::Result<()> {
            assert_eq!(arguments["post"].field("deleted"), false.into());
            panic!("hell")
        }
    }
}
#[test]
fn creates_are_undone_after_an_error() {
    assert_error(run!(UndoCreateAuthor {}), "hell");
    assert!(ReactorsAuthor::list((), ()).unwrap().is_empty());

    assert_error(run!(UndoCreatePost {}), "hell");
    let posts = ReactorsPost::list((), ()).unwrap();
    assert_eq!(posts.len(), 1);
    assert_eq!(posts[0]["deleted"], true.into());
    // Nobody hears of changes that were undone.
    assert!(received().is_empty());
}

reactor! {
    CreateFromChangeset;
    step :create_changeset {
        run || {
            let input = map! { title: "Foo", sub_title: "Bar" };
            Ok(Changeset::for_create(ReactorsPost, "create", input, ()))
        }
    }
    create :create_post, ReactorsPost { initial result(:create_changeset) }
    return :create_post
}
#[test]
fn a_changeset_can_be_the_start() {
    let post = run!(CreateFromChangeset {}).unwrap();
    assert_eq!(post.field("title"), "Foo".into());
    assert_eq!(post.field("sub_title"), "Bar".into());
}

reactor! {
    GuardedCreate;
    input :title
    create :create_post, ReactorsPost {
        inputs title: input(:title)
        where |arguments| arguments["input"].field("title") != "skip".into()
        guard |arguments, _context| match arguments["input"].field("title").as_str() {
            Some("other") => Guard::Skip(Ok("replaced".into())),
            _ => Guard::Continue,
        }
    }
}
#[test]
fn guards_see_the_input_of_the_action() {
    assert_eq!(run!(GuardedCreate { title: "Title" }).unwrap().field("title"), "Title".into());
    assert_eq!(run!(GuardedCreate { title: "skip" }).unwrap(), Value::Nil);
    assert_eq!(run!(GuardedCreate { title: "other" }).unwrap(), "replaced".into());
    assert_eq!(titles(), ["Title"]);
}

// ----------------------------------------------------------------------------------- Updating

reactor! {
    UpdatePost;
    input :post
    input :new_title
    update :update_post, ReactorsPost {
        inputs %{title: input(:new_title)}
        inputs %{sub_title: value("New sub-title")}
        initial input(:post)
    }
}
reactor! {
    UndoUpdate;
    input :post
    update :update_post, ReactorsPost, :update {
        initial input(:post)
        inputs %{title: value("New")}
        undo :always
        undo_action :undo_update
    }
    flunk :fail, "hell" { wait_for :update_post }
}
#[test]
fn updates_a_post() {
    let post = ReactorsPost::create(map! { title: "Title", sub_title: "Sub-title" }, ()).unwrap();
    assert_error(run!(UndoUpdate { post: &post }), "hell");
    assert_eq!(titles(), ["Title"]);

    let updated = run!(UpdatePost { post: &post, new_title: "New Title" }).unwrap();
    assert_eq!(updated.field("id"), post["id"]);
    assert_eq!(updated.field("title"), "New Title".into());
    assert_eq!(updated.field("sub_title"), "New sub-title".into());
}

// --------------------------------------------------------------------------------- Destroying

reactor! {
    DestroyPost;
    input :post
    destroy :delete_post, ReactorsPost, :destroy { initial input(:post) }
}
reactor! {
    DestroyAndReturnPost;
    input :post
    destroy :delete_post, ReactorsPost, :destroy {
        initial input(:post)
        return_destroyed? true
    }
}
reactor! {
    UndoDestroy;
    input :post
    destroy :delete_post, ReactorsPost, :destroy {
        initial input(:post)
        undo :always
        undo_action :undo_destroy
    }
    flunk :fail, "hell", wait_for: :delete_post
}
#[test]
fn destroys_a_post() {
    let post = create_post("Title");
    assert_error(run!(UndoDestroy { post: &post }), "hell");
    assert_eq!(ReactorsPost::get(post["id"].clone(), (), ()).unwrap()["title"], "Title".into());

    let destroyed = run!(DestroyAndReturnPost { post: &post }).unwrap();
    assert_eq!(destroyed.field("id"), post["id"]);
    assert_eq!(destroyed.as_record().unwrap().state, RecordState::Deleted);
    let post = create_post("Another");
    assert_eq!(run!(DestroyPost { post: &post }).unwrap(), Value::atom("ok"));
    assert!(titles().is_empty());
}
