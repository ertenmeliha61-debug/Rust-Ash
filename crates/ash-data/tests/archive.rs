//! What `docs/data.md` promises about the archive.

use ash::prelude::*;
use ash::resource::Extension;
use ash_data::Archive;
use ash_data::archive::is_archived;

resource! {
    pub Post, domain: Blog, data_layer: Ets, extensions: [Archive];

    archive {
        purge? true
        keep_days 30
        cascade [:comments]
        except [:audit]
    }
    attributes {
        uuid_primary_key :id, writable?: true
        attribute :title, :string, public?: true
        attribute :views, :integer, public?: true, default: 0
    }
    relationships { has_many :comments, Comment, public?: true }
    identities { identity :unique_title, [:title], pre_check_with: Blog }
    aggregates { count :comment_count, :comments, public?: true }
    actions {
        defaults [:read, :destroy, create: :*, update: :*]
        read :audit
        create :put {
            accept [:id, :title, :views]
            upsert? true
            upsert_identity :unique_title
        }
        create :put_by_id { accept [:id, :title, :views]  upsert? true  upsert_fields :replace_all }
    }
}
resource! {
    pub Comment, domain: Blog, data_layer: Ets, extensions: [Archive];
    attributes { uuid_primary_key :id  attribute :text, :string, public?: true }
    relationships { belongs_to :post, Post, public?: true, attribute_writable?: true }
    actions { defaults [:read, :destroy, create: :*] }
}
domain! { pub Blog; resources { resource Post  resource Comment } }

fn read(resource: impl Into<Resource>, action: &str) -> Vec<Record> {
    let query = Query::new(resource.into()).for_read(action, map! {}, ());
    ash::read(query, ()).unwrap().into_iter().collect()
}
fn create(resource: impl Into<Resource>, action: &str, input: Map) -> Result<Record> {
    ash::create_input(resource.into(), input, opts! { action: action })
}

#[test]
fn destroyed_records_can_come_back() {
    Blog::domain().verify().unwrap();
    let post = create(Post, "create", map! { title: "Rust" }).unwrap();
    let id = post.value("id");
    let first = create(Comment, "create", map! { text: "early", post_id: id.clone() }).unwrap();
    create(Comment, "create", map! { text: "late", post_id: id.clone() }).unwrap();
    ash::destroy(&first, ()).unwrap();
    let count = ash::load(post.clone(), "comment_count", ()).unwrap();
    assert_eq!(count["comment_count"], 1.into());

    ash::destroy(&post, ()).unwrap();
    assert_eq!((read(Post, "read").len(), read(Comment, "read").len()), (0, 0));
    assert_eq!((read(Post, "audit").len(), read(Comment, "read_archived").len()), (1, 2));
    assert!(is_archived(&read(Post, "read_archived")[0]));
    // It is not there any more, so it can not be destroyed twice.
    assert!(ash::destroy(&post, ()).unwrap_err().has_kind(ErrorKind::StaleRecord));

    let late = ash::update_input(&post, map! { views: 1 }, ()).unwrap_err();
    assert!(late.has_kind(ErrorKind::StaleRecord), "{late}");

    // Only what was archived with it comes back.
    let archived = &read(Post, "read_archived")[0];
    ash::update_input(archived, map! {}, opts! { action: "restore" }).unwrap();
    assert_eq!(read(Post, "read").len(), 1);
    let comments = read(Comment, "read");
    assert_eq!(comments.len(), 1);
    assert_eq!(comments[0]["text"], "late".into());

    // Upserts and identities only know living records.
    ash::destroy(&read(Post, "read")[0], ()).unwrap();
    let again = create(Post, "put", map! { title: "Rust", views: 5 }).unwrap();
    assert_ne!(again["id"], id);
    let error = create(Post, "put_by_id", map! { id: id.clone(), title: "Zig" }).unwrap_err();
    assert!(error.has_kind(ErrorKind::StaleRecord), "{error}");
    assert!(create(Post, "create", map! { title: "Rust" }).is_err());

    // For good.
    let purge = |record: &Record| ash::destroy(record, opts! { action: "purge" });
    assert!(purge(&again).is_err());
    let expired =
        || ash::run_action(ActionInput::for_action(Post, "purge_expired", map! {}, ()), ());
    assert_eq!(expired().unwrap(), Value::from(0));
    purge(&read(Post, "read_archived")[0]).unwrap();
    assert_eq!(read(Post, "audit").len(), 1);
}

#[test]
fn it_says_what_it_does() {
    let post = Post::resource();
    let title = |action: &str| {
        let features = Archive.describe_action(post, post.action(action).unwrap()).features;
        features.first().map(|feature| feature.title.text("en"))
    };
    assert_eq!(title("destroy").unwrap(), "Goes to the archive instead of being deleted");
    assert_eq!(title("purge").unwrap(), "Deleted for good");
    assert_eq!(title("audit"), None);
    assert_eq!(Archive.describe_resource(post).notes.len(), 2);
}

#[cfg(feature = "postgres")]
mod database {
    use super::*;
    use ash_postgres::{CreateTable, Postgres, Repo};

    resource! {
        pub Member, domain: Club, data_layer: Postgres, extensions: [Archive];
        postgres { table "data_test_members" }
        attributes {
            uuid_primary_key :id
            attribute :mail, :string, public?: true
            attribute :name, :string, public?: true
        }
        identities { identity :unique_mail, [:mail] }
        actions {
            defaults [:read, :destroy]
            create :join { accept [:mail, :name]  upsert? true  upsert_identity :unique_mail }
        }
    }
    domain! { pub Club; resources { resource Member } }

    /// The index of the identity is partial, so that an address is free again.
    #[test]
    fn archived_records_do_not_block_others() {
        let Ok(url) = std::env::var("ASH_POSTGRES_URL") else {
            return eprintln!("skipped, because ASH_POSTGRES_URL is not set");
        };
        Repo::connect(&url).unwrap().start();
        Postgres::drop_table(Member).unwrap();
        CreateTable::new(Member).run().unwrap();
        let join = |name: &str| {
            create(Member, "join", map! { mail: "ada@example.com", name: name }).unwrap()
        };
        let first = join("Ada");
        assert_eq!(join("Ada L.")["id"], first["id"]);
        ash::destroy(&first, ()).unwrap();
        assert_ne!(join("Another Ada")["id"], first["id"]);
        assert_eq!(read(Member, "read").len(), 1);
        // The address belongs to somebody else now.
        let archived = &read(Member, "read_archived")[0];
        let error = ash::update_input(archived, map! {}, opts! { action: "restore" }).unwrap_err();
        assert!(error.to_string().contains("has already been taken"), "{error}");
    }
}
