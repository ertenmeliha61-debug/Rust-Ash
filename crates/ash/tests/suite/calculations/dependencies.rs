//! Calculations that refer to other calculations, of the same resource and of related ones.

use super::Each;
use crate::support::id;
use ash::CalculationContext;
use ash::prelude::*;
use ash::resource::calculation::Calculation;
use std::collections::HashMap;

domain! { pub CalcDepDomain; resources { allow_unregistered? true } }

mod related_accounts {
    use super::*;

    resource! {
        pub CalcDepAccount, domain: CalcDepDomain, data_layer: Ets;
        ets { private? true }
        actions { defaults [:read, create: :*] }
        attributes { uuid_primary_key :id  attribute :type, :string, public?: true  timestamps() }
        calculations {
            calculate :balance, :integer, expr(related_account.balance)
            calculate :related_account_account_count, :integer, (Each {
                load: || load![related_account: [account]],
                run: |account, _| {
                    let nested = account["related_account"].field("account");
                    assert!(!nested.is_not_loaded());
                    i64::from(!nested.is_nil()).into()
                },
            })
            calculate :double_related_account_account_count, :integer, (Each {
                load: || "related_account_account_count".into(),
                run: |account, _| (account["related_account_account_count"].as_int().unwrap() * 2).into(),
            })
        }
        relationships {
            has_one :related_account, CalcDepAccount2 { public? true  destination_attribute :account_id }
        }
    }
    resource! {
        pub CalcDepAccount2, domain: CalcDepDomain, data_layer: Ets;
        ets { private? true }
        actions { defaults [:read, create: :*] }
        attributes {
            uuid_primary_key :id
            attribute :type, :string, public?: true
            attribute :balance_attr, :integer, public?: true
        }
        calculations {
            calculate :balance, :integer, (Each {
                load: || "balance_attr".into(),
                run: |account, context| {
                    assert_eq!(context.base.actor(), map! { a: "b" }.into());
                    assert_ne!(context.base.to_opts().authorize, Some(true));
                    account.value("balance_attr")
                },
            })
        }
        relationships { belongs_to :account, CalcDepAccount { public? true  allow_nil? false } }
    }

    fn account() -> Record {
        let input = map! { type: "test", balance_attr: 10 };
        let related = ash::seed::seed(CalcDepAccount2::resource(), input, ()).unwrap();
        ash::seed::seed(CalcDepAccount::resource(), map! { related_account: related }, ()).unwrap()
    }

    #[test]
    fn expressions_can_use_runtime_calculations_of_related_records() {
        let opts = opts! { authorize: true, actor: map! { a: "b" } };
        let account = ash::load(account(), "balance", opts).unwrap();
        assert_eq!(account["balance"], 10.into());
    }

    #[test]
    fn functions_can_use_functions() {
        let field = "double_related_account_account_count";
        let account = ash::load(account(), field, ()).unwrap();
        assert_eq!(account[field], 2.into());
    }
}

mod the_same_name_on_a_related_resource {
    use super::*;

    resource! {
        pub CalcDepArticle, domain: CalcDepDomain, data_layer: Ets;
        ets { private? true }
        actions { default_accept :*  defaults [:read, create: :*] }
        attributes { uuid_primary_key :id  attribute :title, :string, public?: true }
        calculations {
            calculate :quoted, :string, (Each {
                load: || "title".into(),
                run: |article, _| format!("'{}'", article["title"].as_str().unwrap()).into(),
            })
            calculate :label, :string, expr("article " <> quoted)
            calculate :summary, :string, (Each {
                load: || load![author: [:label], label: []],
                run: |article, _| {
                    let author = article["author"].field("label");
                    let label = article["label"].as_str().unwrap();
                    format!("{label} by {}", author.as_str().unwrap()).into()
                },
            })
        }
        relationships { belongs_to :author, CalcDepAuthor, public?: true }
    }
    resource! {
        pub CalcDepAuthor, domain: CalcDepDomain, data_layer: Ets;
        ets { private? true }
        actions { default_accept :*  defaults [:read, create: :*] }
        attributes { uuid_primary_key :id  attribute :name, :string, public?: true }
        calculations { calculate :label, :string, expr("author " <> name) }
    }

    #[test]
    fn runs_where_each_of_them_can() {
        let author = ash::create_input(CalcDepAuthor, map! { name: "zoe" }, ()).unwrap();
        let input = map! { title: "ash", author_id: id(&author) };
        ash::create_input(CalcDepArticle, input, ()).unwrap();
        for load in
            [load![:author, :summary], load![:summary], load![author: [:label], summary: []]]
        {
            let query = CalcDepArticle::query().load(load);
            let articles = ash::read(query, opts! { authorize: false }).unwrap();
            assert_eq!(articles[0]["summary"], "article 'ash' by author zoe".into());
        }
    }
}

mod references_with_different_arguments {
    use super::*;

    resource! {
        pub CalcDepItem, domain: CalcDepDomain, data_layer: Ets;
        ets { private? true }
        actions { default_accept :*  defaults [:read, create: :*] }
        attributes { uuid_primary_key :id  attribute :base, :integer, public?: true }
        calculations {
            calculate :plus, :integer, expr(base + ^arg(:amount)) {
                public? true
                argument :amount, :integer, allow_nil?: false
            }
            calculate :combined, :integer, expr(plus(amount: 1) * 1000 + plus(amount: 2)), public?: true
            calculate :nested_combined, :integer, expr(combined * 10 + plus(amount: 3)), public?: true
        }
    }
    fn item() -> Record {
        ash::create_input(CalcDepItem::resource(), map! { base: 5 }, ()).unwrap()
    }
    fn plus_nine() -> LoadStatement {
        LoadStatement::from([("plus", map! { amount: 9 })])
    }

    #[test]
    fn in_loads() {
        let item = item();
        let loaded = ash::load(item.clone(), ["combined", "nested_combined"], ()).unwrap();
        assert_eq!(loaded["combined"], 6007.into());
        assert_eq!(loaded["nested_combined"], 60_078.into());
        let read = ash::read(CalcDepItem::query().load("combined"), ()).unwrap();
        assert_eq!(read[0]["combined"], 6007.into());
        let args = opts! { record: item.clone() };
        let result = ash::calculate(CalcDepItem::resource(), "combined", args);
        assert_eq!(result.unwrap(), 6007.into());

        let both = LoadStatement::from("combined").merge(plus_nine());
        let loaded = ash::load(item.clone(), both, ()).unwrap();
        assert_eq!(loaded["combined"], 6007.into());
        assert_eq!(loaded["plus"], 14.into());
        let loaded = ash::load(item, plus_nine(), ()).unwrap();
        for opts in [opts! {}, opts! { reuse_values: true }] {
            let loaded = ash::load(loaded.clone(), "combined", opts).unwrap();
            assert_eq!(loaded["combined"], 6007.into());
        }
    }

    #[test]
    fn in_filters() {
        let item = item();
        let count = |filter| ash::read(CalcDepItem::query().filter(filter), ()).unwrap().len();
        assert_eq!(count(expr!(combined == 6007)), 1);
        assert_eq!(count(expr!(combined in [6006, 7007])), 0);
        assert_eq!(count(expr!(plus(amount: 1) < plus(amount: 2))), 1);

        let loaded = ash::load(item, plus_nine(), ()).unwrap();
        let filter = ash::Filter::parse(CalcDepItem::resource(), expr!(combined == 6007)).unwrap();
        let opts = Default::default();
        let matches =
            ash::filter::runtime::filter_matches(vec![loaded], filter.expression.as_ref(), &opts);
        assert_eq!(matches.unwrap().len(), 1);
    }
}

mod shared_references {
    use super::*;

    resource! {
        pub CalcDepComment, domain: CalcDepDomain, data_layer: Ets, authorizers: [PolicyAuthorizer];
        ets { private? true }
        actions { default_accept :*  defaults [:read, :create] }
        attributes {
            uuid_primary_key :id
            attribute :likes, :integer, public?: true
            attribute :visible, :boolean, public?: true, default: true
        }
        relationships { belongs_to :post, CalcDepPost, public?: true }
        calculations {
            calculate :base, :integer, expr(likes * 2)
            calculate :base_plus_post_base, :integer, expr(base + (post.base || 0) * 1000)
        }
        policies {
            policy action_type(:read) { authorize_if expr(visible == true) }
            policy action_type(:create) { authorize_if always() }
        }
    }
    resource! {
        pub CalcDepPost, domain: CalcDepDomain, data_layer: Ets, authorizers: [PolicyAuthorizer];
        ets { private? true }
        actions { default_accept :*  defaults [:read, :create] }
        attributes {
            uuid_primary_key :id
            attribute :title, :string, public?: true
            attribute :score, :integer, public?: true
        }
        relationships {
            belongs_to :parent_post, CalcDepPost, public?: true
            has_many :comments, CalcDepComment { public? true  destination_attribute :post_id }
        }
        aggregates { count :count_of_comments, :comments }
        calculations {
            calculate :base, :integer, expr((score || 0) + count_of_comments)
            calculate :mid, :integer, expr(base * 2 + base)
            calculate :top, :integer, expr(if(mid > 10, do: mid - base + mid, else: mid + base))
            calculate :with_parent_post, :integer,
                expr(top + (parent_post.top || 0) * 100000 + top)
            calculate :comment_base_above_base, :boolean,
                expr(exists(comments, base > parent(base)) and base > 0)
            calculate :base_above_parent_post, :boolean,
                expr(exists(parent_post, base < parent(base)))
            calculate :authorized_has_comments, :boolean, expr(exists(comments, true)), authorize?: true
            calculate :authorized_has_comments_chain, :string, expr(
                if(authorized_has_comments, do: "a", else: "b")
                    <> if(authorized_has_comments and base >= 0, do: "c", else: "d")
            )
        }
        policies { policy always() { authorize_if always() } }
    }

    const CALCULATIONS: [&str; 6] = [
        "base",
        "mid",
        "top",
        "with_parent_post",
        "comment_base_above_base",
        "base_above_parent_post",
    ];

    struct Setup {
        posts: Vec<Record>,
        /// Likes and visibility of the comments of each post.
        comments: HashMap<Value, Vec<(i128, bool)>>,
    }
    impl Setup {
        fn new() -> Self {
            let resource = CalcDepPost::resource();
            let create = |resource, input| ash::create_input(resource, input, ()).unwrap();
            let p1 = create(resource, map! { title: "p1", score: 5 });
            let p2 = create(resource, map! { title: "p2", score: 3 });
            let p3 = create(resource, map! { title: "p3", parent_post_id: id(&p2) });
            let p4 = create(resource, map! { title: "p4", score: 50, parent_post_id: id(&p1) });
            let mut comments = HashMap::<Value, Vec<(i128, bool)>>::new();
            for (post, likes, visible) in
                [(&p2, 2, true), (&p2, 10, false), (&p3, 0, false), (&p4, 100, true)]
            {
                let input = map! { post_id: id(post), likes: likes, visible: visible };
                create(CalcDepComment::resource(), input);
                comments.entry(id(post)).or_default().push((likes, visible));
            }
            Setup { posts: vec![p1, p2, p3, p4], comments }
        }
        fn comments(&self, id: &Value) -> &[(i128, bool)] {
            self.comments.get(id).map_or(&[], Vec::as_slice)
        }
        fn base(&self, id: &Value) -> i128 {
            let post = self.posts.iter().find(|post| post["id"] == *id).unwrap();
            post["score"].as_int().unwrap_or(0) + self.comments(id).len() as i128
        }
        fn top(&self, id: &Value) -> i128 {
            let base = self.base(id);
            let mid = base * 3;
            if mid > 10 { mid - base + mid } else { mid + base }
        }
        fn expected(&self, post: &Record, calculation: &str) -> Value {
            let (id, parent) = (&post["id"], &post["parent_post_id"]);
            let (base, top) = (self.base(id), self.top(id));
            match calculation {
                "base" => base.into(),
                "mid" => (base * 3).into(),
                "top" => top.into(),
                "with_parent_post" => {
                    let parent = if parent.is_nil() { 0 } else { self.top(parent) };
                    (top + parent * 100_000 + top).into()
                }
                "comment_base_above_base" => {
                    let above = self.comments(id).iter().any(|(likes, _)| likes * 2 > base);
                    (above && base > 0).into()
                }
                "base_above_parent_post" => (!parent.is_nil() && self.base(parent) < base).into(),
                _ => unreachable!(),
            }
        }
    }
    fn posts(query: Query, authorize: bool) -> Vec<Record> {
        ash::read(query, opts! { authorize: authorize }).unwrap().into_records()
    }

    #[test]
    fn values_do_not_depend_on_what_else_is_loaded() {
        let setup = Setup::new();
        for post in posts(CalcDepPost::query().load(CALCULATIONS), false) {
            for name in CALCULATIONS {
                assert_eq!(post[name], setup.expected(&post, name), "{name} of {}", post["title"]);
            }
        }
        for name in CALCULATIONS {
            for post in posts(CalcDepPost::query().load(name), false) {
                assert_eq!(post[name], setup.expected(&post, name), "{name} of {}", post["title"]);
            }
        }
    }

    #[test]
    fn the_same_name_on_different_resources() {
        let setup = Setup::new();
        let comments = posts(CalcDepComment::query().load("base_plus_post_base"), false);
        assert_eq!(comments.len(), 4);
        for comment in comments {
            let post_base = setup.base(&comment["post_id"]);
            let expected = comment["likes"].as_int().unwrap() * 2 + post_base * 1000;
            assert_eq!(comment["base_plus_post_base"], expected.into());
        }
    }

    #[test]
    fn filters_and_sorts() {
        use ash::sort::SortOrder::{Asc, Desc};
        let setup = Setup::new();
        let mut expected: Vec<&Record> =
            setup.posts.iter().filter(|post| setup.top(&post["id"]) > 20).collect();
        expected.sort_by_key(|post| (-setup.top(&post["id"]), id(post)));
        let query = CalcDepPost::query()
            .filter(expr!(top > 20 and with_parent_post > 0))
            .sort([("top", Desc), ("id", Asc)]);
        let found = posts(query, false);
        assert!(!found.is_empty());
        assert!(found.iter().map(id).eq(expected.into_iter().map(id)));
    }

    #[test]
    fn every_reference_is_authorized() {
        let setup = Setup::new();
        let field = "authorized_has_comments_chain";
        for authorize in [true, false] {
            for post in posts(CalcDepPost::query().load(field), authorize) {
                let comments = setup.comments(&post["id"]);
                let seen = comments.iter().any(|(_, visible)| *visible || !authorize);
                assert_eq!(post[field], if seen { "ac" } else { "bd" }.into());
            }
        }
    }
}

/// Calculations that load the record they belong to, without and with tenants in the context.
mod of_the_parent {
    use super::*;

    struct NameOfThePost;
    impl Calculation for NameOfThePost {
        fn load(&self, _: &Query, _: &CalculationContext) -> LoadStatement {
            "post".into()
        }
        /// Loads all fields of the post, not only the ones that `load` mentions.
        fn strict_loads(&self) -> bool {
            false
        }
        fn calculate(
            &self,
            comments: &[Record],
            _: &CalculationContext,
        ) -> Result<Option<Vec<Value>>> {
            let name = |comment: &Record| comment.related("post").unwrap().value("name");
            Ok(Some(comments.iter().map(name).collect()))
        }
    }
    macro_rules! resources {
        ($post:ident, $comment:ident { $($tenancy:tt)* }) => {
            resource! {
                pub $post, domain: CalcDepDomain, data_layer: Ets;
                ets { private? true }
                $($tenancy)*
                attributes { uuid_primary_key :id  attribute :name, :string, public?: true }
                actions { defaults [:read, create: :*] }
            }
            resource! {
                pub $comment, domain: CalcDepDomain, data_layer: Ets;
                ets { private? true }
                $($tenancy)*
                attributes { uuid_primary_key :id }
                relationships { belongs_to :post, $post, public?: true }
                calculations { calculate :post_name, :string, NameOfThePost }
                actions { defaults [:read, create: :*] }
            }
        };
    }
    resources!(CalcRelPost, CalcRelComment {});
    resources!(CalcRelTenantPost, CalcRelTenantComment { multitenancy { strategy :context } });

    fn check(post: Resource, comment: Resource, opts: Opts) {
        let post = ash::create_input(post, map! { name: "Post 1" }, opts.clone()).unwrap();
        let input = map! { post_id: post.value("id") };
        let comment = ash::create_input(comment, input, opts.clone()).unwrap();
        let comment = ash::load(comment, "post_name", opts).unwrap();
        assert_eq!(comment["post_name"], "Post 1".into());
    }
    #[test]
    fn use_its_attributes() {
        check(CalcRelPost::resource(), CalcRelComment::resource(), opts! {});
        let opts = opts! { tenant: "tenant1" };
        check(CalcRelTenantPost::resource(), CalcRelTenantComment::resource(), opts);
    }
}
