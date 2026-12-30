//! Steps that work on many records.

use super::*;
use ash::BulkStatus;

/// The result of a bulk step.
fn bulk(value: Value) -> BulkResult {
    let Value::Opaque(result) = value else { panic!("expected a bulk result") };
    result.downcast_ref::<BulkResult>().unwrap().clone()
}
fn inputs(count: usize) -> Value {
    (1..=count).map(|n| Value::from(map! { title: format!("Post {n}") })).collect::<Vec<_>>().into()
}
fn create_posts(count: usize, published: bool) -> Vec<Record> {
    let create = |n| {
        let at = if published { Value::now() } else { Value::Nil };
        ReactorsPost::create(map! { title: format!("Post {n}"), published_at: at }, ()).unwrap()
    };
    (0..count).map(create).collect()
}
#[track_caller]
fn assert_metadata(types: usize, metadata: Map) {
    let received = received();
    assert_eq!(received.len(), types);
    assert!(received.iter().all(|notification| notification.metadata == metadata));
}

reactor! {
    BulkCreatePosts;
    input :post_attrs
    bulk_create :create_posts, ReactorsPost, :create { initial input(:post_attrs) }
}
reactor! {
    BulkCreateWithMetadata;
    input :post_attrs
    bulk_create :create_posts, ReactorsPost, :create {
        initial input(:post_attrs)
        notify? true
        return_records? true
        sorted? true
        select [:id, :title]
        batch_size 2
        transaction :all
        notification_metadata %{source: "reactor", operation: "bulk_create"}
    }
}
reactor! {
    BulkCreateWithMetadataInput;
    input :post_attrs
    input :metadata
    bulk_create :create_posts, ReactorsPost {
        initial input(:post_attrs)
        notify? true
        return_records? true
        notification_metadata input(:metadata)
    }
}
#[test]
fn creates_many_records() {
    let result = bulk(run!(BulkCreatePosts { post_attrs: inputs(120) }).unwrap());
    assert_eq!(result.status, BulkStatus::Success);
    assert_eq!((result.records, result.errors), (None, None));
    assert_eq!(titles().len(), 120);
    assert!(received().is_empty());

    let result = bulk(run!(BulkCreateWithMetadata { post_attrs: inputs(3) }).unwrap());
    let titles: Vec<Value> = result.records.unwrap().iter().map(|r| r["title"].clone()).collect();
    assert_eq!(titles, ["Post 1".into(), "Post 2".into(), "Post 3".into()]);
    assert_metadata(3, map! { source: "reactor", operation: "bulk_create" });

    let metadata = map! { batch_id: "batch_123", user_id: "user_456" };
    let given = map! { post_attrs: inputs(2), metadata: &metadata };
    let result = bulk(BulkCreateWithMetadataInput::run_with(given, (), &Options::sync()).unwrap());
    assert_eq!(result.records.unwrap().len(), 2);
    assert_metadata(2, metadata);
}

reactor! {
    BulkPublish;
    input :posts
    bulk_update :publish_posts, ReactorsPost, :publish {
        initial input(:posts)
        return_errors? true
        authorize? false
    }
}
reactor! {
    BulkPublishForbidden;
    input :posts
    bulk_update :publish_posts, ReactorsPost, :forbidden_publish {
        initial input(:posts)
        return_errors? true
        authorize? true
    }
}
reactor! {
    BulkPublishWithMetadata;
    input :posts
    input :metadata
    bulk_update :publish_posts, ReactorsPost, :publish {
        initial input(:posts)
        notify? true
        return_records? true
        authorize? false
        strategy [:atomic, :stream]
        notification_metadata input(:metadata)
    }
}
reactor! {
    BulkPublishWithStaticMetadata;
    input :posts
    bulk_update :publish_posts, ReactorsPost, :publish {
        initial input(:posts)
        notify? true
        return_records? true
        authorize? false
        notification_metadata %{source: "reactor", operation: "bulk_update"}
    }
}
#[test]
fn updates_many_records() {
    let published = || {
        let posts = ReactorsPost::list((), opts! { load: "published?" }).unwrap();
        posts.iter().filter(|post| post["published?"] == true.into()).count()
    };
    let posts = create_posts(110, false);
    run!(BulkPublish { posts: posts }).unwrap();
    assert_eq!(published(), 110);

    let unpublished = create_posts(5, false);
    let query =
        Query::new(ReactorsPost).for_read("read", (), ()).filter(expr!(is_nil(published_at)));
    run!(BulkPublish { posts: query }).unwrap();
    assert_eq!(published(), 115);

    let error = run!(BulkPublishForbidden { posts: unpublished.clone() }).unwrap_err();
    assert!(error.has_kind(ErrorKind::Policy), "{error}");

    received();
    let metadata = map! { batch_id: "batch_789" };
    let given = map! { posts: unpublished.clone(), metadata: &metadata };
    let result = bulk(BulkPublishWithMetadata::run_with(given, (), &Options::sync()).unwrap());
    assert_eq!(result.records.unwrap().len(), 5);
    assert_metadata(5, metadata);
    let result = bulk(run!(BulkPublishWithStaticMetadata { posts: unpublished }).unwrap());
    assert_eq!(result.records.unwrap().len(), 5);
    assert_metadata(5, map! { source: "reactor", operation: "bulk_update" });
}

reactor! {
    BulkAtomics;
    input :posts
    bulk_update :count, ReactorsPost, :update {
        initial input(:posts)
        filter expr(number > 1)
        atomic_update %{number: expr(number + 10)}
        inputs %{sub_title: value("counted")}
        authorize_query? false
        page [limit: 2]
        timeout :infinity
    }
}
#[test]
fn updates_can_be_atomic_and_filtered() {
    for number in [1, 2, 3] {
        ReactorsPost::create(map! { title: "Post", number: number }, ()).unwrap();
    }
    run!(BulkAtomics { posts: ReactorsPost::query() }).unwrap();
    let mut numbers: Vec<(Value, Value)> = ReactorsPost::list((), ())
        .unwrap()
        .iter()
        .map(|post| (post["number"].clone(), post["sub_title"].clone()))
        .collect();
    numbers.sort();
    let counted = |n: i64| (n.into(), "counted".into());
    assert_eq!(numbers, [(1.into(), Value::Nil), counted(12), counted(13)]);
}

reactor! {
    BulkDestroyPosts;
    input :posts
    bulk_destroy :destroy_posts, ReactorsPost, :destroy {
        initial input(:posts)
        return_errors? true
        authorize? false
    }
}
reactor! {
    BulkArchiveForbidden;
    input :posts
    bulk_destroy :archive_posts, ReactorsPost, :forbidden_archive {
        initial input(:posts)
        return_errors? true
        authorize? true
    }
}
#[test]
fn destroys_many_records() {
    run!(BulkDestroyPosts { posts: create_posts(110, false) }).unwrap();
    assert!(titles().is_empty());

    create_posts(110, true);
    let query = Query::new(ReactorsPost)
        .for_read("published", (), ())
        .filter(expr!(not is_nil(published_at)));
    run!(BulkDestroyPosts { posts: query }).unwrap();
    assert!(titles().is_empty());

    let error = run!(BulkArchiveForbidden { posts: create_posts(3, true) }).unwrap_err();
    assert!(error.has_kind(ErrorKind::Policy), "{error}");
    assert_eq!(titles().len(), 3);
}

reactor! {
    BulkPartially;
    input :post_attrs
    bulk_create :create_posts, ReactorsPost {
        initial input(:post_attrs)
        success_state :partial_success
        return_errors? true
        return_records? true
        undo :outside_transaction
        undo_action :destroy_all
    }
    flunk :fail, "hell" { wait_for :create_posts }
}
reactor! {
    BulkNotSorted;
    bulk_create :create_posts, ReactorsPost { initial value([])  sorted? true }
}
#[test]
fn bulk_steps_can_be_undone() {
    let error = run!(BulkPartially { post_attrs: list![map! { title: "Good" }, map! {}] });
    assert_error(error, "hell");
    assert!(titles().is_empty());
    assert_error(run!(BulkNotSorted {}), "Setting `sorted?` has no effect");
}
