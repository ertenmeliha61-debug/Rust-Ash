//! Posts with comments, likes and tags, for relationships that are loaded with a limit, and for
//! aggregates. Both data layers have the same records, some of which nobody may see.

use super::generate::Kind;
use super::*;
use crate::support::{client, create_table};
use ash::expr::Ref;
use ash::sort::{SortInputItem, SortOrder};
use std::sync::Once;

domain! {
    pub Press;
    authorization { authorize :when_requested }
    resources { allow_unregistered? true }
}

macro_rules! blog {
    ($module:ident, $data_layer:ident, [$($post:tt)*], [$($comment:tt)*], [$($like:tt)*], [$($tag:tt)*],
     [$($link:tt)*], [$($more:tt)*]) => {
        pub mod $module {
            use super::*;

            resource! {
                pub Post, domain: Press, data_layer: $data_layer;
                $($post)*
                $($more)*
                attributes {
                    uuid_primary_key :id, writable?: true
                    attribute :org, :string, public?: true
                    attribute :title, :string, public?: true
                    attribute :rank, :integer, public?: true
                    attribute :hidden, :boolean, public?: true
                }
                relationships {
                    belongs_to :series, Post, public?: true, attribute_public?: true
                    has_many :comments, Comment, public?: true
                    has_many :sorted_comments, Comment { public? true  sort [score: :desc, id: :asc] }
                    has_many :last_comments, Comment { public? true  sort [at: :desc, id: :asc]  limit 3 }
                    has_many :middle_comments, Comment {
                        public? true  sort [score: :asc_nils_first, id: :desc]  offset 1  limit 2
                        filter expr(is_nil(flag) or flag)
                    }
                    has_many :better_comments, Comment {
                        public? true  filter expr(score > parent(rank))
                    }
                    has_many :series_comments, Comment {
                        public? true
                        filter expr(score == parent(series.rank) or is_nil(parent(series.id)))
                    }
                    has_many :near_comments, Comment {
                        public? true  sort [{calc(rem(score + parent(rank), 3)), :desc}, {:id, :asc}]  limit 3
                    }
                    has_one :newest, Comment { public? true  from_many? true  sort [at: :desc, id: :asc] }
                    has_many :ranked, Comment {
                        public? true  no_attributes? true  filter expr(score == parent(rank))
                    }
                    has_many :links, Link, public?: true
                    many_to_many :tags, Tag {
                        public? true  through Link  join_relationship :links
                        source_attribute_on_join_resource :post_id
                        destination_attribute_on_join_resource :tag_id
                    }
                    many_to_many :strong_tags, Tag {
                        public? true  through Link  join_relationship :links
                        source_attribute_on_join_resource :post_id
                        destination_attribute_on_join_resource :tag_id
                        filter expr(weight < parent(links.weight) or parent(rank) == 1)
                    }
                    has_many :likes, Like, through: [:comments, :likes], public?: true
                    has_many :last_likes, Like, through: [:last_comments, :likes], public?: true
                    has_many :tagged_posts, Post, through: [:tags, :posts], public?: true
                    has_many :parts, Post, public?: true, destination_attribute: :series_id
                }
                calculations { calculate :double, :integer, expr(rank * 2) { public? true } }
                aggregates {
                    count :comment_count, :comments, public?: true
                    max :best_score, :comments, :score, public?: true
                    first :newest_text, :last_comments, :text, public?: true
                }
                actions {
                    default_accept :*
                    defaults [create: :*]
                    read :read {
                        primary? true  pagination offset?: true, keyset?: true, countable: true, required?: false
                    }
                }
            }
            resource! {
                pub Comment, domain: Press, data_layer: $data_layer, authorizers: [PolicyAuthorizer];
                $($comment)*
                $($more)*
                attributes {
                    uuid_primary_key :id, writable?: true
                    attribute :org, :string, public?: true
                    attribute :text, :string, public?: true, constraints: [allow_empty?: true], source: :"the text"
                    attribute :ci, :ci_string, public?: true
                    attribute :score, :integer, public?: true
                    attribute :price, :decimal, public?: true
                    attribute :weight, :float, public?: true
                    attribute :flag, :boolean, public?: true
                    attribute :at, :utc_datetime_usec, public?: true
                    attribute :day, :date, public?: true
                    attribute :kind, :atom, public?: true, constraints: [one_of: [:a, :b, :c]]
                    attribute :reference, :uuid, public?: true
                    attribute :duration, :duration, public?: true
                    attribute :bytes, :binary, public?: true
                    attribute :names, {:array, :string}, public?: true
                    attribute :meta, :map, public?: true
                    attribute :hidden, :boolean, public?: true
                    attribute :owner, :string, public?: true
                }
                relationships {
                    belongs_to :post, Post, public?: true, attribute_public?: true
                    has_many :likes, Like, public?: true
                }
                calculations {
                    calculate :double, :integer, expr(score * 2) { public? true }
                    calculate :loud, :string, expr(text <> "!") { public? true }
                    calculate :costs, :decimal, expr(price * 2) { public? true }
                }
                aggregates { count :like_count, :likes, public?: true }
                actions {
                    default_accept :*
                    defaults [create: :*]
                    read :read {
                        primary? true  pagination offset?: true, keyset?: true, countable: true, required?: false
                    }
                    read :flagged { filter expr(flag) }
                }
                policies {
                    policy action_type(:create) { authorize_if always() }
                    policy action_type(:read) {
                        authorize_if expr(owner == ^actor(:name))
                        authorize_if expr(is_nil(owner) and score > 2)
                    }
                }
            }
            resource! {
                pub Like, domain: Press, data_layer: $data_layer, authorizers: [PolicyAuthorizer];
                $($like)*
                $($more)*
                attributes {
                    uuid_primary_key :id, writable?: true
                    attribute :org, :string, public?: true
                    attribute :size, :integer, public?: true
                    attribute :hidden, :boolean, public?: true
                }
                relationships { belongs_to :comment, Comment, public?: true, attribute_public?: true }
                actions { default_accept :*  defaults [create: :*]
                    read :read { primary? true  pagination offset?: true, keyset?: true, countable: true, required?: false }
                }
                policies {
                    policy action_type(:create) { authorize_if always() }
                    policy action_type(:read) {
                        authorize_if expr(size < 3 or comment.owner == ^actor(:name))
                    }
                }
            }
            resource! {
                pub Tag, domain: Press, data_layer: $data_layer, authorizers: [PolicyAuthorizer];
                $($tag)*
                $($more)*
                attributes {
                    uuid_primary_key :id, writable?: true
                    attribute :org, :string, public?: true
                    attribute :name, :string, public?: true
                    attribute :weight, :integer, public?: true
                    attribute :hidden, :boolean, public?: true
                }
                relationships {
                    many_to_many :posts, Post {
                        public? true  through Link
                        source_attribute_on_join_resource :tag_id
                        destination_attribute_on_join_resource :post_id
                    }
                }
                actions { default_accept :*  defaults [create: :*]
                    read :read { primary? true  pagination offset?: true, keyset?: true, countable: true, required?: false }
                }
                policies {
                    policy action_type(:create) { authorize_if always() }
                    policy action_type(:read) { forbid_if expr(name == "secret")  authorize_if always() }
                }
            }
            resource! {
                pub Link, domain: Press, data_layer: $data_layer, authorizers: [PolicyAuthorizer];
                $($link)*
                $($more)*
                attributes {
                    uuid_primary_key :id, writable?: true
                    attribute :org, :string, public?: true
                    attribute :post_id, :uuid, public?: true
                    attribute :tag_id, :uuid, public?: true
                    attribute :weight, :integer, public?: true
                    attribute :hidden, :boolean, public?: true
                }
                identities { identity :unique_link, [:post_id, :tag_id] }
                actions { default_accept :*  defaults [:read, create: :*] }
                policies {
                    policy action_type(:create) { authorize_if always() }
                    policy action_type(:read) { authorize_if expr(is_nil(weight) or weight < ^actor(:level)) }
                }
            }
            pub fn blog() -> Blog {
                Blog {
                    post: Post.into(), comment: Comment.into(), like: Like.into(), tag: Tag.into(),
                    link: Link.into(),
                }
            }
        }
    };
}
blog!(
    ets_blog,
    Ets,
    [ets { transaction_group: blog }],
    [ets { transaction_group: blog }],
    [ets { transaction_group: blog }],
    [ets { transaction_group: blog }],
    [ets { transaction_group: blog }],
    []
);
blog!(postgres_blog, Postgres, [postgres { table "blog_posts" }],
    [postgres { table "blog comments" }], [postgres { table "blog_likes" }],
    [postgres { table "blog_tags" }], [postgres { table "blog_links" }], []);
blog!(ets_tenants, Ets, [ets { transaction_group :blog }], [ets { transaction_group :blog }],
    [ets { transaction_group :blog }], [ets { transaction_group :blog }],
    [ets { transaction_group :blog }], [
    resource { base_filter expr(is_nil(hidden) or not hidden) }
    multitenancy { strategy :attribute  attribute :org }
]);
blog!(postgres_tenants, Postgres, [postgres { table "blog_tenant_posts" }],
    [postgres { table "blog_tenant_comments" }], [postgres { table "blog_tenant_likes" }],
    [postgres { table "blog_tenant_tags" }], [postgres { table "blog_tenant_links" }], [
    resource { base_filter expr(is_nil(hidden) or not hidden) }
    multitenancy { strategy :attribute  attribute :org }
]);

/// The resources on one data layer.
#[derive(Clone, Copy)]
pub struct Blog {
    pub post: Resource,
    pub comment: Resource,
    pub like: Resource,
    pub tag: Resource,
    pub link: Resource,
}
/// The same on both data layers.
#[derive(Clone, Copy)]
pub struct Blogs {
    ets: Blog,
    postgres: Blog,
    pub tenants: &'static [Option<&'static str>],
}
impl Blogs {
    pub fn on_both<T>(&self, mut f: impl FnMut(Blog) -> T) -> (T, T) {
        (f(self.ets), f(self.postgres))
    }
}
const POSTS: usize = 25;

/// The blogs without tenants, and with two of them. They are filled once, and nobody changes them.
pub fn blogs() -> [Blogs; 2] {
    let blogs = Blogs { ets: ets_blog::blog(), postgres: postgres_blog::blog(), tenants: &[None] };
    let of_tenants = Blogs {
        ets: ets_tenants::blog(),
        postgres: postgres_tenants::blog(),
        tenants: &[Some("one"), Some("two")],
    };
    static FILLED: Once = Once::new();
    FILLED.call_once(|| {
        let mut generator = Generator::new(seed());
        for blogs in [blogs, of_tenants] {
            let Blog { post, comment, like, tag, link } = blogs.postgres;
            [post, comment, like, tag, link].into_iter().for_each(create_table);
            generator.fill_blogs(&blogs);
            // Without statistics, PostgreSQL takes its time to compile the statements.
            client().batch_execute("ANALYZE").unwrap();
        }
    });
    [blogs, of_tenants]
}
/// Who reads: nobody in particular, or somebody who may not see everything.
pub fn reader(generator: &mut Generator, blogs: &Blogs) -> Opts {
    let actor = match generator.below(3) {
        0 => map! { name: "ada", level: 3 },
        1 => map! { name: "bob", level: 2 },
        _ => {
            let mut opts = opts! { authorize: false, actor: map! { name: "ada", level: 1 } };
            opts.tenant = generator.pick(blogs.tenants).map(Value::from);
            return opts;
        }
    };
    let mut opts = opts! { authorize: true, actor: actor };
    opts.tenant = generator.pick(blogs.tenants).map(Value::from);
    opts
}

impl Generator {
    fn blog_id(kind: usize, index: usize) -> Value {
        format!("6b2f5a0e-93c3-4a6f-8a52-0000000{kind}{index:04}").into()
    }
    fn fill_blogs(&mut self, blogs: &Blogs) {
        let ids = |kind: usize, count: usize| -> Vec<Value> {
            (0..count).map(|index| Self::blog_id(kind, index)).collect()
        };
        let (posts, comments, tags) = (ids(1, POSTS), ids(2, POSTS * 5), ids(3, 8));
        let create = |resource: fn(Blog) -> Resource, input: Map| {
            let mut opts = opts! { authorize: false };
            if blogs.tenants[0].is_some() {
                opts.tenant = input.get_atom("org").cloned();
            }
            blogs.on_both(|blog| {
                ash::create_input(resource(blog), input.clone(), opts.clone()).unwrap()
            });
        };
        let hidden = [Value::Nil, false.into(), false.into(), true.into()];
        for id in &posts {
            let input = map! {
                id: id.clone(), org: self.org(), title: self.pick(&["a", "b", "c"]),
                rank: self.small(), hidden: self.pick(&hidden),
                series_id: if self.chance(50) { self.pick(&posts) } else { Value::Nil },
            };
            create(|blog| blog.post, input);
        }
        for id in &comments {
            // Some posts have no comments, and some comments a post that does not exist.
            let post = self.pick(&posts[POSTS / 5..]);
            let mut input = map! {
                id: id.clone(), org: self.org(), post_id: post, hidden: self.pick(&hidden),
                score: self.small(), text: self.pick(&["", "a", "b", "B", "é"]),
                owner: self.pick(&["ada".into(), "bob".into(), Value::Nil]),
                weight: self.pick(&[Value::Nil, 0.5.into(), 1.0.into(), (-2.25).into()]),
                names: self.pick(&[Value::Nil, list![], list!["a", "b"]]),
                meta: self.pick(&[Value::Nil, map! { ("a"): 1 }.into(), map! { ("b"): 2 }.into()]),
            };
            for (name, kind) in [
                ("ci", Kind::Ci),
                ("price", Kind::Decimal),
                ("flag", Kind::Bool),
                ("at", Kind::AtUsec),
                ("day", Kind::Date),
                ("kind", Kind::Symbol),
                ("reference", Kind::Uuid),
                ("duration", Kind::Duration),
                ("bytes", Kind::Binary),
            ] {
                input.put(name, self.value_or_nil(kind));
            }
            create(|blog| blog.comment, input);
        }
        for index in 0..POSTS * 6 {
            let input = map! {
                id: Self::blog_id(4, index), org: self.org(), comment_id: self.pick(&comments),
                size: self.small(), hidden: self.pick(&hidden),
            };
            create(|blog| blog.like, input);
        }
        for id in &tags {
            let input = map! {
                id: id.clone(), org: self.org(), name: self.pick(&["x", "y", "secret"]),
                weight: self.small(), hidden: self.pick(&hidden),
            };
            create(|blog| blog.tag, input);
        }
        for (index, (post, tag)) in
            posts.iter().flat_map(|post| tags.iter().map(move |tag| (post, tag))).enumerate()
        {
            if self.chance(40) {
                let input = map! {
                    id: Self::blog_id(5, index), org: self.org(), post_id: post.clone(),
                    tag_id: tag.clone(), weight: self.small(), hidden: self.pick(&hidden),
                };
                create(|blog| blog.link, input);
            }
        }
    }
    fn org(&mut self) -> &'static str {
        self.pick(&["one", "one", "two"])
    }
    fn small(&mut self) -> Value {
        self.pick(&[Value::Nil, 0.into(), 1.into(), 2.into(), 3.into(), 4.into(), 5.into()])
    }

    /// A condition on the records of a relationship. It can refer to a post with `parent(..)` that has
    /// them, whose number has a name.
    pub fn blog_condition(&mut self, target: Target, parent: Option<&str>, depth: usize) -> Expr {
        if depth > 0 {
            let mut one = || self.blog_condition(target, parent, depth - 1);
            let (left, right) = (one(), one());
            return match self.below(3) {
                0 => left.and(right),
                1 => left.or(right),
                _ => left.not(),
            };
        }
        let operator = self.pick(&["==", "!=", "<", ">="]);
        let number = Expr::field(target.number());
        let of_parent = |path: &[&str]| {
            let path = path.iter().map(|name| Atom::new(name)).collect();
            let name = Atom::new(parent.unwrap_or_default());
            Expr::parent(Expr::reference(Ref::new(name.into(), path)))
        };
        match self.below(if parent.is_some() { 9 } else { 5 }) {
            0 => Expr::op(operator, number, self.pick(&[1, 2, 3])),
            1 => Expr::op("is_nil", number, self.chance(50)),
            2 => match target {
                Target::Comments => Expr::op(operator, Expr::field("text"), "b"),
                Target::Posts => Expr::op(operator, Expr::field("title"), "b"),
                Target::Tags => Expr::op(operator, Expr::field("name"), "y"),
                Target::Likes => expr!(comment.score > 1),
            },
            3 => match target {
                Target::Comments => expr!(likes.size > 2),
                Target::Posts => expr!(exists(comments, score > 2)),
                Target::Tags => expr!(exists(posts, rank > 1)),
                Target::Likes => expr!(exists(comment, flag == true)),
            },
            4 => match target {
                Target::Comments => expr!(like_count > 1),
                Target::Posts => expr!(comment_count >= 3 or best_score == 5),
                _ => Expr::op(operator, number, 2),
            },
            5..=6 => Expr::op(operator, number, of_parent(&[])),
            7 => Expr::op("is_nil", of_parent(&["series"]), self.chance(50)),
            _ => Expr::op(operator, number, of_parent(&["series"])),
        }
    }
    /// An order without ties.
    pub fn blog_sort(&mut self, target: Target) -> Vec<SortInputItem> {
        let orders =
            [SortOrder::Asc, SortOrder::Desc, SortOrder::AscNilsFirst, SortOrder::DescNilsLast];
        let fields: &[&str] = match target {
            Target::Comments => &["score", "text", "at", "price", "flag", "double", "like_count"],
            Target::Posts => &["rank", "title", "double", "comment_count", "best_score"],
            Target::Tags => &["name", "weight"],
            Target::Likes => &["size"],
        };
        let mut sort: Vec<SortInputItem> = vec![];
        for _ in 0..self.below(3) {
            sort.push((self.pick(fields), self.pick(&orders)).into());
        }
        sort.push("id".into());
        sort
    }
    /// Fields to be distinct by, and sometimes the order that decides which record is kept.
    pub fn blog_distinct(&mut self, target: Target) -> (Vec<&'static str>, Vec<SortInputItem>) {
        let fields: &[&str] = match target {
            Target::Comments => {
                &["score", "text", "ci", "weight", "price", "flag", "kind", "double"]
            }
            Target::Posts => &["rank", "title", "comment_count"],
            Target::Tags => &["name", "weight"],
            Target::Likes => &["size"],
        };
        let mut distinct = vec![self.pick(fields)];
        if self.chance(30) {
            distinct.push(self.pick(fields));
        }
        let first = if self.chance(50) { self.blog_sort(target) } else { vec![] };
        (distinct, first)
    }
}

/// What a relationship leads to.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Target {
    Posts,
    Comments,
    Likes,
    Tags,
}
impl Target {
    pub fn resource(self, blog: Blog) -> Resource {
        match self {
            Target::Posts => blog.post,
            Target::Comments => blog.comment,
            Target::Likes => blog.like,
            Target::Tags => blog.tag,
        }
    }
    pub fn number(self) -> &'static str {
        match self {
            Target::Posts => "rank",
            Target::Comments => "score",
            Target::Likes => "size",
            Target::Tags => "weight",
        }
    }
}
/// The relationships of posts.
pub const RELATIONSHIPS: &[(&str, Target)] = &[
    ("comments", Target::Comments),
    ("comments", Target::Comments),
    ("sorted_comments", Target::Comments),
    ("last_comments", Target::Comments),
    ("middle_comments", Target::Comments),
    ("better_comments", Target::Comments),
    ("series_comments", Target::Comments),
    ("near_comments", Target::Comments),
    ("newest", Target::Comments),
    ("ranked", Target::Comments),
    ("tags", Target::Tags),
    ("tags", Target::Tags),
    ("strong_tags", Target::Tags),
    ("likes", Target::Likes),
    ("last_likes", Target::Likes),
    ("tagged_posts", Target::Posts),
    ("series", Target::Posts),
    ("parts", Target::Posts),
];
