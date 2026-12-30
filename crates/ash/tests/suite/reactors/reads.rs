//! Steps that read and load.

use super::*;

reactor! {
    ReadPosts;
    read :read_posts, ReactorsPost
}
#[test]
fn reads_records() {
    assert_eq!(run!(ReadPosts {}).unwrap(), list![]);
    let mut created: Vec<Value> =
        ["Marty", "Doc", "Einstein"].iter().map(|title| create_post(title)["id"].clone()).collect();
    let posts = run!(ReadPosts {}).unwrap();
    let mut ids: Vec<Value> = posts.as_list().unwrap().iter().map(|p| p.field("id")).collect();
    created.sort();
    ids.sort();
    assert_eq!(ids, created);
}

reactor! {
    ReadOnePost;
    read_one :read_one_post, ReactorsPost, :read
}
reactor! {
    RequireOnePost;
    read_one :read_one_post, ReactorsPost, :read { fail_on_not_found? true }
}
reactor! {
    ReadOneWithComments;
    read_one :read_one_post, ReactorsPost, :read { load value([comments: [:comment]]) }
}
#[test]
fn reads_one_record() {
    assert_eq!(run!(ReadOnePost {}).unwrap(), Value::Nil);
    let error = run!(RequireOnePost {}).unwrap_err();
    assert!(error.has_kind(ErrorKind::NotFound), "{error}");

    let post = create_post("Marty");
    assert_eq!(run!(ReadOnePost {}).unwrap().field("id"), post["id"]);
    let comments = ["This is heavy", "You made a time machine... out of a Delorean?"];
    for comment in comments {
        ReactorsComment::create(map! { post_id: post["id"].clone(), comment: comment }, ())
            .unwrap();
    }
    let loaded = run!(ReadOneWithComments {}).unwrap();
    let mut texts: Vec<String> = loaded
        .field("comments")
        .as_list()
        .unwrap()
        .iter()
        .map(|c| c.field("comment").to_string())
        .collect();
    texts.sort();
    assert_eq!(texts, comments);

    create_post("Doc");
    assert_error(run!(ReadOnePost {}), "expected at most one result");
}

reactor! {
    GetPost;
    input :post_id
    get :post, ReactorsPost, :read { by %{id: input(:post_id)} }
    return :post
}
reactor! {
    GetByTitle;
    input :title
    get :post, ReactorsPost { by title: input(:title) }
}
reactor! {
    GetWithActionInput;
    input :lookup_title
    input :action_title
    get :post, ReactorsPost, :with_title {
        by %{title: input(:lookup_title)}
        inputs %{title: input(:action_title)}
    }
}
reactor! {
    RequirePost;
    input :post_id
    get :post, ReactorsPost { by %{id: input(:post_id)}  fail_on_not_found? true }
}
reactor! {
    GetByTwoFields;
    input :post_id
    input :title
    get :post, ReactorsPost { by %{id: input(:post_id), title: input(:title)} }
}
#[test]
fn gets_records_by_fields() {
    let post = create_post("Marty");
    ["Doc", "Einstein"].iter().for_each(|title| drop(create_post(title)));
    assert_eq!(run!(GetPost { post_id: post["id"].clone() }).unwrap().field("id"), post["id"]);
    assert_eq!(run!(GetByTitle { title: "Marty" }).unwrap().field("id"), post["id"]);

    let both = |lookup: &str, action: &str| {
        run!(GetWithActionInput { lookup_title: lookup, action_title: action }).unwrap()
    };
    assert_eq!(both("Marty", "Marty").field("id"), post["id"]);
    assert_eq!(both("Marty", "Doc"), Value::Nil);
    assert_eq!(both("Doc", "Marty"), Value::Nil);

    let composite =
        |title: &str| run!(GetByTwoFields { post_id: post["id"].clone(), title: title }).unwrap();
    assert_eq!(composite("Marty").field("id"), post["id"]);
    assert_eq!(composite("Doc"), Value::Nil);

    let missing = ash::uuid::generate();
    assert_eq!(run!(GetPost { post_id: missing.clone() }).unwrap(), Value::Nil);
    let error = run!(RequirePost { post_id: missing }).unwrap_err();
    assert!(error.has_kind(ErrorKind::NotFound), "{error}");
    create_post("Marty");
    assert_error(run!(GetByTitle { title: "Marty" }), "expected at most one result");
}

reactor! {
    GetWithComments;
    input :post_id
    get :post, ReactorsPost {
        by %{id: input(:post_id)}
        load [comments: [:comment]]
    }
}
reactor! {
    GetCreatedPost;
    create :create_post, ReactorsPost { inputs %{title: value("Marty")} }
    get :post, ReactorsPost { by %{id: result(:create_post, [:id]), title: value("Marty")} }
}
reactor! {
    GetByNumber;
    input :number
    get :post, ReactorsPost { by %{number: input(:number)} }
}
reactor! {
    GetByPrivateField;
    get :post, ReactorsPost { by %{private_title: value("secret")} }
}
reactor! {
    GetByMap;
    input :metadata
    get :post, ReactorsPost { by %{metadata: input(:metadata)} }
}
#[test]
fn lookups_are_cast_and_not_filters() {
    let metadata = map! { ("eq"): "Marty" };
    let input = map! { title: "Marty", number: 42, metadata: &metadata };
    let post = ReactorsPost::create(input, opts! { private_arguments: map! {} }).unwrap();
    ReactorsComment::create(map! { post_id: post["id"].clone(), comment: "Heavy" }, ()).unwrap();
    let loaded = run!(GetWithComments { post_id: post["id"].clone() }).unwrap();
    assert_eq!(loaded.field("comments").as_list().unwrap()[0].field("comment"), "Heavy".into());

    assert_eq!(run!(GetByNumber { number: "42" }).unwrap().field("id"), post["id"]);
    for number in [Value::from("invalid"), Value::Nil] {
        let error = run!(GetByNumber { number: number }).unwrap_err();
        assert_eq!(error.class(), ErrorClass::Invalid, "{error}");
    }
    assert_eq!(run!(GetByMap { metadata: metadata }).unwrap().field("id"), post["id"]);

    let private = Changeset::for_create(ReactorsPost, "create", map! { title: "Private" }, ())
        .force_change_attribute("private_title", "secret");
    let private = ash::create(private, ()).unwrap();
    assert_eq!(run!(GetByPrivateField {}).unwrap().field("id"), private["id"]);
    ash::destroy(&post, ()).unwrap();
    assert_eq!(run!(GetCreatedPost {}).unwrap().field("title"), "Marty".into());
}

reactor! {
    LoadComments;
    input :post
    load :post_with_comments, input(:post), value(comments: :comment)
}
reactor! {
    LoadNames;
    input :post
    input :names
    load :loaded, input(:post), input(:names) {
        transform |names| LoadStatement::from(names.to_string().as_str())
        strict? true
        lazy? false
    }
}
reactor! {
    LoadStatically;
    input :post
    load :loaded, input(:post), [:author, comments: [:post]] { authorize? false }
}
resource! {
    Homeless, data_layer: Ets;
    ets { private? true }
    attributes { uuid_primary_key :id  attribute :name, :string, public?: true }
    calculations { calculate :shout, :string, expr(name <> "!") }
    actions { defaults [:read, create: :*] }
}
reactor! {
    DefaultDomain;
    ash { default_domain ReactorsDomain }
    create :one, Homeless { inputs name: value("Doc") }
    load :loaded, result(:one), [:shout]
}
reactor! {
    NoDomain;
    create :one, Homeless { inputs name: value("Doc") }
}
#[test]
fn a_default_domain_is_for_resources_without_one() {
    assert_eq!(run!(DefaultDomain {}).unwrap().field("shout"), "Doc!".into());
    assert_error(run!(NoDomain {}), "The step `:one` has no domain");
}

#[test]
fn loads_data() {
    let post = create_post("Marty");
    let comments = ["This is heavy", "You made a time machine... out of a Delorean?"];
    for comment in comments {
        ReactorsComment::create(map! { post_id: post["id"].clone(), comment: comment }, ())
            .unwrap();
    }
    let loaded = run!(LoadComments { post: &post }).unwrap();
    let mut texts: Vec<String> = loaded
        .field("comments")
        .as_list()
        .unwrap()
        .iter()
        .map(|c| c.field("comment").to_string())
        .collect();
    texts.sort();
    assert_eq!(texts, comments);
    let loaded = run!(LoadNames { post: &post, names: "comments" }).unwrap();
    assert_eq!(loaded.field("comments").as_list().unwrap().len(), 2);
    let loaded = run!(LoadStatically { post: &post }).unwrap();
    assert_eq!(loaded.field("author"), Value::Nil);
    assert_eq!(
        loaded.field("comments").as_list().unwrap()[0].field("post").field("id"),
        post["id"]
    );
}
