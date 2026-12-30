//! Reactors with a configured tracer and logger, which belong to the whole process.

use ash::data_layer::mnesia::Mnesia;
use ash::notifier::{Notification, Notifier};
use ash::prelude::*;
use ash::reactor::Options;
use ash::tracer::TracerRef;
use ash::tracer::simple::{Simple, gather_spans};
use std::sync::{Arc, Mutex};

static LOGGED: Mutex<Vec<String>> = Mutex::new(vec![]);
static SENT: Mutex<usize> = Mutex::new(0);

struct Count;
impl Notifier for Count {
    fn notify(&self, _: &Notification) {
        *SENT.lock().unwrap() += 1;
    }
}
domain! { Blog;  resources { resource Post { define :list_posts, action: :read } } }
resource! {
    Post, domain: Blog, data_layer: Mnesia, notifiers: [Count];
    attributes {
        uuid_primary_key :id
        attribute :title, :string, allow_nil?: false, public?: true
    }
    actions { defaults [:read, :destroy, create: :*, update: :*] }
}
reactor! {
    CreateAndUpdate;
    create :created, Post { inputs %{title: value("A post")} }
    update :updated, Post { initial result(:created)  inputs %{title: value("Another post")} }
}

#[test]
fn a_configured_tracer_and_logger_are_used() {
    ash::config::update(|config| {
        config.tracer = vec![TracerRef::new(Simple)];
        config.logger = Arc::new(|_, message| LOGGED.lock().unwrap().push(message.to_owned()));
    });
    Mnesia::create_table(Post::resource()).unwrap();

    for options in [Options::sync(), Options::new()] {
        CreateAndUpdate::run_with((), (), &options).unwrap();
        let spans = gather_spans();
        let actions: Vec<&str> = spans
            .iter()
            .map(|s| s.name.as_str())
            .filter(|name| name.starts_with("blog:"))
            .collect();
        assert!(actions.starts_with(&["blog:post.create"]), "{actions:?}");
        assert!(actions.contains(&"blog:post.update"), "{actions:?}");
    }
    assert_eq!(std::mem::take(&mut *SENT.lock().unwrap()), 4);
    assert!(LOGGED.lock().unwrap().is_empty());

    // The transaction was not started by Ash, so that nobody would send the notifications later.
    let transaction = || CreateAndUpdate::run((), ());
    ash::data_layer::transaction(
        &[Post::resource()],
        None,
        &ash::data_layer::TransactionReason::custom(),
        transaction,
    )
    .unwrap();
    assert_eq!(*SENT.lock().unwrap(), 0);
    let logged = LOGGED.lock().unwrap().join("\n");
    assert!(logged.contains("Missed 2 notifications in Reactor complete hook."), "{logged}");
}
