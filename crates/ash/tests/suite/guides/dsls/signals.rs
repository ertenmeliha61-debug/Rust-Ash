//! `documentation/dsls/DSL-Ash.Signals.md`

use super::*;
use ash::resource::SignalPhase;
use ash::signals::testing::assert_emits;

signals! {
    pub BlogSignals {
        signal :post_created {
            argument :post_id, :uuid, allow_nil?: false
            argument :title, :string {
                constraints [max_length: 5]
                description "What it is called"
            }
            argument :source, :atom, default: :web
        }
        /// Sent once it can not be undone any more.
        signal :post_published {
            phase :after_transaction
            argument :post_id, :uuid, allow_nil?: false
        }
    }
}
resource! {
    pub Post, domain: Guides, data_layer: Ets;
    ets { private? true }
    actions {
        default_accept :*
        defaults [:read]
        create :create { primary? true }
        update :publish { accept []  require_atomic? false }
    }
    attributes { uuid_primary_key :id  attribute :title, :string, public?: true }
    signals_out {
        emit :create, BlogSignals, :post_created, fields: [post_id: :id, title: :title]
        emit :publish, BlogSignals, :post_published {
            fields [post_id: :id]
            phase :after_transaction
        }
    }
}

#[test]
fn definitions() {
    let signals = BlogSignals::signals();
    let created = signals.signal("post_created").unwrap();
    assert_eq!(created.phase, SignalPhase::AfterAction);
    let names: Vec<_> = created.arguments.iter().map(|argument| argument.name).collect();
    assert_eq!(names, ["post_id", "title", "source"]);
    assert_eq!(created.arguments[1].description.as_deref(), Some("What it is called"));
    let published = signals.signal("post_published").unwrap();
    assert_eq!(published.phase, SignalPhase::AfterTransaction);
    assert_eq!(published.description.as_deref(), Some("Sent once it can not be undone any more."));
}

#[test]
fn arguments_are_cast() {
    let pattern = map! { title: "Hello", source: atom!("web") };
    let (post, signal) = assert_emits(BlogSignals, "post_created", pattern, || {
        ash::create_input(Post, map! { title: "Hello" }, ()).unwrap()
    });
    assert_eq!(signal["post_id"], post["id"]);
    let error = ash::create_input(Post, map! { title: "too long" }, ()).unwrap_err();
    assert!(error.to_string().contains("length must be less than or equal to 5"), "{error}");
    assert_emits(BlogSignals, "post_published", map! { post_id: post["id"].clone() }, || {
        ash::update_input(&post, (), opts! { action: "publish" }).unwrap()
    });
}
