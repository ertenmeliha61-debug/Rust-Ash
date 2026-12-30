//! `documentation/topics/actions/read-actions.md` and `documentation/topics/advanced/timeouts.md`

use super::*;
use crate::support::{see, seen};
use ash::page::PageOpts;
use ash::sort::SortOrder::*;

domain! {
    pub Blog;
    resources {
        resource Post {
            define :list_posts, action: :read
            define :recent_posts, type: :read
        }
        resource Author
        resource Comment
    }
}
resource! {
    pub Post, domain: Blog, data_layer: Ets;
    ets { private? true }
    attributes {
        uuid_primary_key :id
        attribute :title, :string, public?: true
        attribute :status, :atom, default: :published, public?: true
        attribute :published_at, :utc_datetime_usec, public?: true
        attribute :archived, :boolean, default: false
    }
    relationships {
        belongs_to :author, Author { public? true }
        has_many :comments, Comment { public? true }
    }
    aggregates { count :comments_count, :comments { public? true } }
    actions {
        defaults [:read, create: :*]
        read :recent_posts {
            // Default sort - overridden if user provides any sort
            prepare build(default_sort: [published_at: :desc])

            // Always applied filter - cannot be overridden
            filter expr(status == :published)

            // Default pagination
            pagination offset?: true, default_limit: 20, required?: false
        }
        read :search {
            argument :query, :string, allow_nil?: false

            // Prepare modifies the query before execution
            prepare |query, _context| {
                let text = query.arguments["query"].clone();
                query.filter(expr!(contains(title, ^text)))
            }
        }
        read :published_posts { filter expr(status == :published) }
        read :required { pagination offset?: true, default_limit: 1 }
        read :user_posts {
            argument :email, :string, allow_nil?: false
            argument :status, :string, default: "published"

            // Validate arguments before processing
            validate match(:email, r"^[^\s]+@[^\s]+\.[^\s]+$") {
                message "must be a valid email address"
            }

            validate one_of(:status, ["published", "draft", "archived"])

            // Conditional validation - only validate if email is provided
            validate present(:email) {
                where present(:email)
            }
        }
    }
}
resource! {
    pub Author, domain: Blog, data_layer: Ets;
    ets { private? true }
    attributes {
        uuid_primary_key :id
        attribute :verified, :boolean
        attribute :admin, :boolean, default: false
    }
    actions { defaults [:read] }
}
resource! {
    pub Comment, domain: Blog, data_layer: Ets;
    ets { private? true }
    attributes {
        uuid_primary_key :id
        attribute :approved, :boolean, default: true
        attribute :created_at, :integer
    }
    relationships { belongs_to :post, Post }
    actions { defaults [:read] }
}

fn day(day: u32) -> Value {
    format!("2024-01-{day:02}T00:00:00Z").parse::<chrono::DateTime<chrono::Utc>>().unwrap().into()
}
/// The posts "1" to "5" of a verified author, of which "4" is a draft and "5" is archived.
fn seed() -> Record {
    let author = create(Author, map! { verified: true });
    for i in 1..=5_u32 {
        create(
            Post,
            map! {
                title: i.to_string(),
                status: atom!("published"),
                published_at: day(i),
                author_id: author["id"].clone(),
                archived: i == 5,
            },
        );
    }
    let draft = Query::new(Post).filter(expr!(title == "4"));
    let draft = ash::read_one(draft, ()).unwrap().unwrap();
    ash::seed::update(&draft, map! { status: atom!("draft") }, ()).unwrap();
    author
}
fn titles(posts: &[Record]) -> Vec<Value> {
    posts.iter().map(|post| post["title"].clone()).collect()
}
fn list(options: Keyword) -> Vec<Value> {
    let query = Query::build(Post, &options);
    titles(&Blog::list_posts((), opts! { query: query }).unwrap())
}

mod ticket_queue {
    use super::*;

    resource! {
        pub Ticket, domain: Guides, data_layer: Ets;
        ets { private? true }
        attributes {
            attribute :id, :integer, primary_key?: true, allow_nil?: false
            attribute :status, :atom, default: :open
            attribute :priority, :atom
        }
        actions {
            // Giving your actions informative names is always a good idea
            read :ticket_queue {
                // Use arguments to take in values you need to run your read action.
                argument :priorities, {:array, :atom} {
                    constraints items: [one_of: [:low, :medium, :high]]
                }

                // This action may be paginated,
                // and returns a total count of records by default
                pagination offset?: true, countable: :by_default

                // Arguments can be used in preparations and filters
                filter expr(status == :open and priority in ^arg(:priorities))
            }
            read :read { primary? true }
        }
    }

    #[test]
    fn arguments_filters_and_pages() {
        for (id, priority) in ["low", "medium", "high", "high"].into_iter().enumerate() {
            create(Ticket, map! { id: id, priority: Atom::new(priority) });
        }
        let queue = |priorities: Value| {
            Query::new(Ticket).for_read("ticket_queue", map! { priorities: priorities }, ())
        };
        let query = queue(list!["medium", "high"]).page(PageOpts::new().limit(2));
        let page = ash::read(query, ()).unwrap().into_page().unwrap();
        assert_eq!((page.results.len(), page.count, page.more), (2, Some(3), true));
        assert!(!queue(list!["urgent"]).valid);
        // Pagination is required
        assert!(ash::read(queue(list!["high"]), ()).is_err());
        assert_eq!(ash::unpaginated_read(queue(list!["high"]), ()).unwrap().len(), 2);
    }
    #[test]
    fn single_records() {
        for id in 1..=2 {
            create(Ticket, map! { id: id });
        }
        assert_eq!(ash::get(Ticket, 1, opts! { action: "read" }).unwrap()["id"], 1.into());
        assert!(ash::get(Ticket, 3, ()).unwrap_err().has_kind(ErrorKind::NotFound));
        let with_id = |id: i64| Query::new(Ticket).filter(expr!(id == ^id));
        assert_eq!(ash::read_one(with_id(3), ()).unwrap(), None);
        assert_eq!(ash::read_one(with_id(2), ()).unwrap().unwrap()["id"], 2.into());
        let error = ash::read_one(Ticket, ()).unwrap_err();
        assert!(error.has_kind(ErrorKind::MultipleResults), "{error}");
    }
}

#[test]
fn options_of_code_interfaces() {
    let author = seed();
    let published = atom!("published");
    // Filtering results
    let filtered = list(kw! { filter: kw! { status: published } });
    assert_eq!(filtered.len(), 4);
    // Sorting results
    let newest_first = || kw! { published_at: atom!("desc") };
    assert_eq!(list(kw! { sort: newest_first() }), texts(["5", "4", "3", "2", "1"]));
    // Limiting results
    assert_eq!(list(kw! { limit: 2 }).len(), 2);
    // Combining multiple query options
    let combined = kw! {
        filter: kw! { status: published, author_id: author["id"].clone() },
        sort: newest_first(),
        limit: 2,
        offset: 1,
    };
    assert_eq!(list(combined), texts(["3", "2"]));
    // The same with the functions of queries
    let query = Query::new(Post)
        .filter(expr!(status == :published and author_id == ^author["id"].clone()))
        .sort([("published_at", Desc)])
        .limit(2)
        .offset(1);
    let posts = Blog::list_posts((), opts! { query: query }).unwrap();
    assert_eq!(titles(&posts), texts(["3", "2"]));

    // Loading related data with query constraints
    let first = &posts[0];
    for i in 0..10 {
        let post_id = first["id"].clone();
        create(Comment, map! { post_id: post_id, approved: i % 2 == 0, created_at: i });
    }
    let comments = kw! {
        filter: kw! { approved: true },
        sort: kw! { created_at: atom!("desc") },
        limit: 3,
    };
    let comments = Query::build(Comment, &comments);
    let query = Query::new(Post).filter(expr!(title == "3")).load([("comments", comments)]);
    let posts = Blog::list_posts((), opts! { query: query }).unwrap();
    let created: Vec<_> =
        posts[0].related_list("comments").iter().map(|c| c["created_at"].clone()).collect();
    assert_eq!(created, [8.into(), 6.into(), 4.into()]);

    // Filtering with relationships
    let related = kw! { author: kw! { verified: true }, comments_count: kw! { greater_than: 5 } };
    assert_eq!(list(kw! { filter: related }), texts(["3"]));
    let query = Query::new(Post)
        .filter(expr!(status == :published and (author.verified == true or author.admin == true)));
    assert_eq!(ash::read(query, ()).unwrap().len(), 4);
}
#[test]
fn user_input() {
    seed();
    let list = |sort: Option<&str>, filter: Option<Map>| {
        let options = kw! {
            // User-controlled sorting
            sort_input: sort.unwrap_or("+published_at"),
            // User-controlled filtering
            filter_input: filter.unwrap_or_default(),
            // Application-enforced constraints
            filter: kw! { archived: false },
            // Prevent excessive data fetching
            limit: 100,
        };
        Blog::list_posts((), opts! { query: Query::build(Post, &options) })
            .map(|posts| titles(&posts))
    };
    assert_eq!(list(None, None).unwrap(), texts(["1", "2", "3", "4"]));
    assert_eq!(list(Some("-title"), None).unwrap(), texts(["4", "3", "2", "1"]));
    let filter = map! { status: map! { eq: "published" }, title: map! { greater_than: "1" } };
    assert_eq!(list(None, Some(filter)).unwrap(), texts(["2", "3"]));
    // Only public fields can be used
    assert!(list(Some("archived"), None).is_err());
    assert!(list(None, Some(map! { archived: true })).is_err());
}
#[test]
fn defaults_of_actions() {
    seed();
    assert_eq!(titles(&Blog::recent_posts((), ()).unwrap()), texts(["5", "3", "2", "1"]));
    let by_title = opts! { query: Query::new(Post).sort("title") };
    let posts = Blog::recent_posts((), by_title).unwrap();
    assert_eq!(titles(&posts), texts(["1", "2", "3", "5"]));

    let query = Query::new(Post).for_read("search", map! { query: "2" }, ());
    assert_eq!(read(query, "title"), texts(["2"]));
    let user_posts = |input: Map| Query::new(Post).for_read("user_posts", input, ());
    assert!(user_posts(map! { email: "a@b.c" }).valid);
    let error = user_posts(map! { email: "a@b" }).to_error().unwrap();
    assert!(error.to_string().contains("must be a valid email address"), "{error}");
    assert!(!user_posts(map! { email: "a@b.c", status: "none" }).valid);
}
#[test]
fn building_queries_manually() {
    seed();
    let query = || Query::new(Post).sort([("published_at", Desc)]).limit(3);
    assert_eq!(read(query(), "title"), texts(["5", "4", "3"]));
    let posts = ash::read(query(), opts! { action: "published_posts" }).unwrap();
    assert_eq!(titles(&posts), texts(["5", "3", "2"]));
}
#[test]
fn pages() {
    seed();
    let page = || PageOpts::new().limit(2).offset(4);
    // With page options
    assert_eq!(Blog::list_posts((), opts! { page: page() }).unwrap().len(), 1);
    // with a query
    assert_eq!(ash::read(Query::new(Post).page(page()), ()).unwrap().len(), 1);
    // when calling an action
    let query = Query::new(Post).for_read("read", (), ());
    assert_eq!(ash::read(query, opts! { page: page() }).unwrap().len(), 1);

    // Without pagination, even if it is required
    let query = || Query::new(Post).for_read("required", (), ());
    assert!(ash::read(query(), ()).unwrap().page().is_some());
    assert_eq!(ash::unpaginated_read(query(), ()).unwrap().len(), 5);
}

mod validations {
    use super::*;

    fn expensive_validation(_: SubjectRef<'_>, _: &Context) -> Result<()> {
        see("expensive");
        Ok(())
    }
    resource! {
        pub User, domain: Guides, data_layer: Ets;
        ets { private? true }
        attributes { uuid_primary_key :id }
        actions {
            read :user_search {
                argument :email, :string
                argument :role, :string
                argument :min_age, :integer
                argument :max_age, :integer

                // Validate email format
                validate match(:email, r"^[^\s]+@[^\s]+\.[^\s]+$") {
                    message "must be a valid email address"
                }
                // Validate role is one of allowed values
                validate one_of(:role, ["admin", "user", "moderator"])
                // Validate age range makes sense
                validate compare(:min_age, less_than: :max_age) {
                    message "minimum age must be less than maximum age"
                }
                // Skip expensive validation if query is already invalid
                validate expensive_validation {
                    only_when_valid? true
                }
            }
            read :conditional_search {
                argument :include_archived, :boolean, default: false
                argument :archive_reason, :string

                // Only validate archive_reason if including archived items
                validate present(:archive_reason) {
                    where argument_equals(:include_archived, true)
                }
            }
            read :every_validation {
                argument :a, :string
                argument :b, :string
                validate action_is(:every_validation)
                validate argument_does_not_equal(:a, "x")
                validate argument_equals(:b, "b")
                validate argument_in(:b, ["a", "b"])
                validate confirm(:a, :b)
                validate negate(argument_equals(:a, "y"))
                validate present([:a, :b])
                validate required([:a, :b])
                validate byte_size(:a, max: 3)
                validate string_length(:a, min: 1)
            }
        }
    }
    fn errors(action: &str, input: Map) -> Vec<String> {
        let query = Query::new(User).for_read(action, input, ());
        query.errors.iter().map(|error| error.message_text()).collect()
    }

    #[test]
    fn on_reads() {
        assert_eq!(errors("user_search", map! { email: "a@b.c", role: "user" }), [""; 0]);
        assert_eq!(seen(), ["expensive"]);
        let found = errors("user_search", map! { role: "none", min_age: 4, max_age: 3 });
        assert_eq!(found.len(), 2);
        assert!(found[0].contains("minimum age must be less than maximum age"), "{found:?}");
        assert_eq!(seen(), [""; 0]);
        assert_eq!(errors("user_search", map! { email: "a" }).len(), 1);

        assert_eq!(errors("conditional_search", map! {}).len(), 0);
        assert_eq!(errors("conditional_search", map! { include_archived: true }).len(), 1);
        let input = map! { include_archived: true, archive_reason: "old" };
        assert_eq!(errors("conditional_search", input).len(), 0);

        assert_eq!(errors("every_validation", map! { a: "b", b: "b" }), [""; 0]);
        assert_eq!(errors("every_validation", map! { a: "x", b: "b" }).len(), 2);
        // `present` says once what `required` says for each argument
        assert_eq!(errors("every_validation", map! {}).len(), 5);
    }
}

/// The steps in the order of the guide.
mod steps {
    use super::*;

    resource! {
        pub Item, domain: Guides, data_layer: Ets;
        ets { private? true }
        attributes {
            uuid_primary_key :id
            attribute :kind, :atom, default: :a
        }
        actions {
            read :read {
                primary? true
                argument :limit, :integer, default: 1
                argument :kind, :atom, allow_nil?: false
                prepare |query, _| {
                    // Defaults of arguments are set, and the filter of the action is not
                    see(format!("{} {}", query.arguments["limit"], query.filter.is_none()));
                    let limit = query.arguments["limit"].as_int().unwrap();
                    query.limit(limit as usize)
                }
                validate |subject, _| {
                    see(format!("limit {:?}", subject.as_query().unwrap().limit));
                    Ok(())
                }
                prepare before_action(|query, _| {
                    see(format!("before {}", query.filter.is_some()));
                    query
                })
                prepare after_action(|_, records, _| { see(format!("after {}", records.len())); Ok(records) })
                filter expr(kind == ^arg(:kind))
            }
        }
    }

    #[test]
    fn of_reading() {
        for kind in ["a", "a", "b"] {
            create(Item, map! { kind: Atom::new(kind) });
        }
        let query = Query::new(Item).for_read("read", map! { kind: "a" }, ());
        assert_eq!(seen(), ["1 true", "limit Some(1)"]);
        ash::read(query, ()).unwrap();
        assert_eq!(seen(), ["before true", "after 1"]);
        let missing = Query::new(Item).for_read("read", (), ());
        assert!(missing.to_error().unwrap().has_kind(ErrorKind::QueryRequired));
    }
}

mod timeouts {
    use super::*;
    use ash::resource::preparation::Preparation;
    use std::time::{Duration, Instant};

    struct SetReportTimeout;
    impl Preparation for SetReportTimeout {
        fn prepare(&self, query: Query, _: &Context) -> Query {
            let full = query.get_argument("full_report").is_truthy();
            query.timeout(Some(if full { 180_000 } else { 60_000 }))
        }
    }
    domain! {
        pub Reports;
        execution { timeout 30 }
        resources { allow_unregistered? true }
    }
    const SECONDS: u64 = 1_000;
    resource! {
        pub Report, domain: Reports, data_layer: Ets, primary_read_warning?: false;
        attributes { uuid_primary_key :id }
        actions {
            read :report_items {
                argument :full_report, :boolean, default: false

                prepare SetReportTimeout
            }
            read :read { primary? true  prepare after_action(slow) }
            read :own_timeout { timeout 60 * SECONDS  prepare after_action(slow) }
            create :create {
                primary? true
                change after_action(|_, record, _| { wait(); Ok(record) })
            }
        }
    }
    resource! {
        pub Private, domain: Reports, data_layer: Ets, primary_read_warning?: false;
        ets { private? true }
        attributes { uuid_primary_key :id }
        actions { read :read { primary? true  prepare after_action(slow) } }
    }
    fn wait() {
        std::thread::sleep(Duration::from_millis(60));
    }
    fn slow(_: &Query, records: Vec<Record>, _: &Context) -> Result<Vec<Record>> {
        wait();
        Ok(records)
    }

    #[test]
    fn of_queries() {
        let items = |input: Map| Query::new(Report).for_read("report_items", input, ());
        assert_eq!(items(map! { full_report: true }).timeout, Some(180_000));
        assert_eq!(items(map! {}).timeout, Some(60_000));

        // The default of the domain
        let error = ash::read(Report, ()).unwrap_err();
        assert!(error.has_kind(ErrorKind::Timeout), "{error}");
        // What is given to the action has the highest precedence
        let start = Instant::now();
        assert!(ash::read(Report, opts! { timeout: 1_000 }).is_ok());
        let query = || Query::new(Report).timeout(Some(1_000));
        assert!(ash::read(query(), ()).is_ok());
        assert!(ash::read(query(), opts! { timeout: 10 }).is_err());
        assert!(ash::read(Query::new(Report).for_read("own_timeout", (), ()), ()).is_ok());
        assert!(start.elapsed() < Duration::from_millis(900));
        let error = ash::create_input(Report, (), opts! { timeout: 10 }).unwrap_err();
        assert!(error.has_kind(ErrorKind::Timeout), "{error}");
        let changeset = Changeset::for_create(Report, "create", (), ()).timeout(Some(10));
        assert!(ash::create(changeset.clone(), ()).is_err());
        assert!(ash::create(changeset, opts! { timeout: 1_000 }).is_ok());

        // Ignored where it is not supported
        let query = Query::new(Private).timeout(Some(1));
        assert!(ash::read(query, ()).is_ok());
    }
}
