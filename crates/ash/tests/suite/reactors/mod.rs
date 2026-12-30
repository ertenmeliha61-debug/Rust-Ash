//! Reactors defined with `reactor!`.

mod bulk;
mod changes;
mod engine;
mod generic_actions;
mod reads;
mod transactions;
mod writes;

use crate::support::assert_error;
use ash::notifier::{Notification, Notifier};
use ash::prelude::*;
use ash::reactor::Options;
use std::cell::RefCell;

/// Remembers the notifications that were sent in the thread of the test.
struct Recorder;
thread_local! {
    static RECEIVED: RefCell<Vec<Notification>> = const { RefCell::new(vec![]) };
}
impl Notifier for Recorder {
    fn notify(&self, notification: &Notification) {
        RECEIVED.with_borrow_mut(|all| all.push(notification.clone()));
    }
}
fn received() -> Vec<Notification> {
    RECEIVED.take()
}

domain! {
    ReactorsDomain;
    resources { allow_unregistered? true }
}
resource! {
    ReactorsPost, domain: ReactorsDomain, data_layer: Ets, notifiers: [Recorder],
        authorizers: [PolicyAuthorizer];
    ets { private? true }
    attributes {
        uuid_primary_key :id
        attribute :title, :string, allow_nil?: false, public?: true
        attribute :sub_title, :string, public?: true
        attribute :number, :integer, public?: true
        attribute :metadata, :map, public?: true
        attribute :published_at, :datetime, public?: true
        attribute :private_title, :string
        attribute :deleted, :boolean, default: false, public?: true
    }
    relationships {
        belongs_to :author, ReactorsAuthor, public?: true
        has_many :comments, ReactorsComment { destination_attribute :post_id  public? true }
    }
    calculations { calculate :published?, :boolean, expr(published_at <= now()) }
    policies {
        policy action([:forbidden_publish, :forbidden_archive]) { forbid_if always() }
        policy always() { authorize_if always() }
    }
    actions {
        default_accept :*
        defaults [:read, :destroy, create: :*, update: :*]
        create :with_actor_as_author { change relate_actor(:author) }
        create :undo_destroy {
            accept []
            argument :record, :struct, allow_nil?: false, constraints: [instance_of: ReactorsPost]
            change |changeset, _context| {
                let record = changeset.get_argument("record");
                ["id", "title", "sub_title"].iter().fold(changeset, |changeset, name| {
                    changeset.force_change_attribute(*name, record.field(*name))
                })
            }
        }
        read :with_title {
            argument :title, :string, allow_nil?: false
            filter expr(title == ^arg(:title))
        }
        read :published {
            filter expr(not is_nil(published_at))
            pagination keyset?: true, required?: false
        }
        update :publish { accept []  change set_attribute(:published_at, Value::now) }
        update :forbidden_publish { accept []  change set_attribute(:published_at, Value::now) }
        update :undo_update {
            accept []
            require_atomic? false
            argument :changeset, :struct, constraints: [instance_of: "Ash.Changeset"]
            change |changeset, _context| {
                let Value::Opaque(original) = changeset.get_argument("changeset") else {
                    return changeset;
                };
                let original = original.downcast_ref::<Changeset>().unwrap();
                ["title", "sub_title"].iter().fold(changeset, |changeset, name| {
                    changeset.force_change_attribute(*name, original.get_data(*name))
                })
            }
        }
        update :soft_delete {
            accept []
            argument :changeset, :struct, constraints: [instance_of: "Ash.Changeset"]
            change set_attribute(:deleted, true)
        }
        destroy :forbidden_archive { soft? true  change set_attribute(:published_at, nil) }
        action :destroy_all {
            argument :bulk_result, :struct, constraints: [instance_of: "Ash.BulkResult"]
            run |input, _context| {
                let Value::Opaque(result) = input.get_argument("bulk_result") else {
                    return Err("there is no result".into());
                };
                let records = result.downcast_ref::<BulkResult>().unwrap().records.clone();
                ash::bulk_destroy(records.unwrap(), "destroy", (), ());
                Ok(())
            }
        }
    }
    code_interface {
        define :create
        define :list, action: :read
        define :get, action: :read, get_by: [:id]
    }
}
resource! {
    ReactorsAuthor, domain: ReactorsDomain, data_layer: Ets;
    ets { private? true }
    multitenancy { strategy :attribute  attribute :organisation  global? true }
    attributes {
        uuid_primary_key :id
        attribute :name, :string, allow_nil?: false, public?: true
        attribute :organisation, :string, public?: true
    }
    actions {
        default_accept :*
        defaults [:read, :destroy, create: :*, update: :*]
        destroy :undo_create {
            argument :changeset, :struct, constraints: [instance_of: "Ash.Changeset"]
        }
    }
    code_interface { define :create  define :list, action: :read }
}
resource! {
    ReactorsComment, domain: ReactorsDomain, data_layer: Ets;
    ets { private? true }
    attributes {
        uuid_primary_key :id
        attribute :comment, :string, allow_nil?: false, public?: true
    }
    relationships { belongs_to :post, ReactorsPost, public?: true }
    actions { default_accept :*  defaults [:read, create: :*] }
    code_interface { define :create }
}

fn create_post(title: &str) -> Record {
    ReactorsPost::create(map! { title: title }, ()).unwrap()
}
fn titles() -> Vec<String> {
    let posts = ReactorsPost::list((), ()).unwrap();
    let mut titles: Vec<String> = posts.iter().map(|post| post["title"].to_string()).collect();
    titles.sort();
    titles
}
/// Runs one step after the other.
macro_rules! run {
    ($reactor:ident $($inputs:tt)*) => {
        $reactor::run_with(ash::map! $($inputs)*, (), &$crate::reactors::Options::sync())
    };
}
use run;
