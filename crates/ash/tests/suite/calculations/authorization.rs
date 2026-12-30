//! What calculations see of other records and of forbidden fields.

use super::calculated;
use crate::support::{assert_error, id};
use ash::CalculationContext;
use ash::prelude::*;
use ash::query::CalculateOpts;
use ash::resource::calculation::Calculation;
use ash::sort::SortOrder;

domain! { pub CalcAuthDomain; resources { allow_unregistered? true } }

/// Loads something, and returns what is at a path. Lists are sorted.
#[derive(Clone, Copy)]
struct Loaded {
    load: fn() -> LoadStatement,
    path: &'static [&'static str],
}
impl Calculation for Loaded {
    fn load(&self, _: &Query, _: &CalculationContext) -> LoadStatement {
        (self.load)()
    }
    fn calculate(&self, records: &[Record], _: &CalculationContext) -> Result<Option<Vec<Value>>> {
        fn dig(value: &Value, path: &[&str]) -> Value {
            match (value, path) {
                (value, []) => value.clone(),
                (Value::List(values), path) => {
                    let mut values: Vec<Value> = values.iter().map(|v| dig(v, path)).collect();
                    values.sort();
                    values.into()
                }
                (value, [name, rest @ ..]) => dig(&value.field(*name), rest),
            }
        }
        Ok(Some(records.iter().map(|record| dig(&record.clone().into(), self.path)).collect()))
    }
}
fn create(resource: Resource, input: Map) -> Record {
    ash::create_input(resource, input, opts! { authorize: false }).unwrap()
}
fn read(query: Query, authorize: bool) -> Vec<Record> {
    ash::read(query, opts! { authorize: authorize }).unwrap().into_records()
}

mod forbidden_fields {
    use super::*;

    resource! {
        pub CalcAuthEmbedded, embedded: true, authorizers: [PolicyAuthorizer];
        resource { require_primary_key? false }
        attributes {
            attribute :allowed, :string, public?: true
            attribute :not_allowed, :string, public?: true
        }
        policies { policy always() { authorize_if always() } }
        field_policies {
            field_policy :allowed { authorize_if always() }
            field_policy :not_allowed { forbid_if always() }
        }
    }
    /// The name, as far as it may be shown.
    struct Name(&'static [&'static str]);
    impl Calculation for Name {
        fn load(&self, _: &Query, _: &CalculationContext) -> LoadStatement {
            let fields = LoadStatement::from(["first_name", "last_name", "show_last_name"]);
            let path: Vec<Atom> = self.0.iter().map(|name| Atom::new(name)).collect();
            if path.is_empty() { fields } else { LoadStatement::at_path(&path, fields) }
        }
        fn calculate(
            &self,
            records: &[Record],
            _: &CalculationContext,
        ) -> Result<Option<Vec<Value>>> {
            let name = |record: &Record| {
                let record = self
                    .0
                    .iter()
                    .fold(Value::from(record.clone()), |record, name| record.field(*name));
                match record.field("show_last_name") {
                    Value::Bool(true) => {
                        format!("{} {}", record.field("first_name"), record.field("last_name"))
                            .into()
                    }
                    Value::Bool(false) => record.field("first_name"),
                    value => panic!("unexpected {value:?}"),
                }
            };
            Ok(Some(records.iter().map(name).collect()))
        }
    }
    resource! {
        pub CalcAuthPerson, domain: CalcAuthDomain, data_layer: Ets, authorizers: [PolicyAuthorizer];
        ets { private? true }
        attributes {
            uuid_primary_key :id
            attribute :first_name, :string
            attribute :last_name, :string
            attribute :show_last_name, :boolean, public?: true
            attribute :embedded, CalcAuthEmbedded
        }
        calculations {
            calculate :name, :string, (Name(&[])), public?: true
            calculate :self_name, :string, (Name(&["self"])), public?: true
            calculate :self_self_name, :string, (Name(&["self", "self"])), public?: true
            calculate :embedded_not_allowed, :string, (Loaded {
                load: || load![embedded: [not_allowed]],
                path: &["embedded", "not_allowed"],
            }), public?: true
        }
        policies { policy always() { authorize_if always() } }
        field_policies {
            field_policy :show_last_name { forbid_if always() }
            field_policy [:name, :self_name, :self_self_name, :embedded_not_allowed] {
                authorize_if always()
            }
        }
        actions { defaults [:read, create: [:first_name, :last_name, :show_last_name, :embedded]] }
        relationships {
            has_one :self, CalcAuthPerson { source_attribute :id  destination_attribute :id }
        }
    }

    fn person(load: impl Into<LoadStatement>) -> Record {
        let embedded = map! { allowed: "shown", not_allowed: "hidden" };
        let input = map! {
            first_name: "Homer", last_name: "Simpson", show_last_name: false, embedded: embedded,
        };
        create(CalcAuthPerson::resource(), input);
        read(CalcAuthPerson::query().load(load), true).remove(0)
    }

    #[test]
    fn are_visible_for_calculations_only() {
        let person = person(["name", "show_last_name"]);
        assert_eq!(person["name"], "Homer".into());
        assert!(person["show_last_name"].is_forbidden_field());
    }

    #[test]
    fn of_related_records() {
        let person = person(load![self_name, "self": [show_last_name]]);
        assert_eq!(person["self_name"], "Homer".into());
        assert!(person["self"].field("show_last_name").is_forbidden_field());
    }

    #[test]
    fn of_records_related_to_related_records() {
        let person = person(load![self_self_name, "self": ["self": [show_last_name]]]);
        assert_eq!(person["self_self_name"], "Homer".into());
        assert!(person["self"].field("self").field("show_last_name").is_forbidden_field());
    }

    #[test]
    fn of_embedded_values() {
        let person = person("embedded_not_allowed");
        assert_eq!(person["embedded_not_allowed"], "hidden".into());
        assert!(person["embedded"].field("not_allowed").is_forbidden_field());
    }
}

mod posts {
    use super::*;

    resource! {
        pub CalcAuthOrg, domain: CalcAuthDomain, data_layer: Ets;
        ets { private? true }
        attributes { uuid_primary_key :id  attribute :public, :boolean, public?: true }
        actions { default_accept :*  defaults [:read, :create] }
    }
    resource! {
        pub CalcAuthGatedAuthor, domain: CalcAuthDomain, data_layer: Ets,
            authorizers: [PolicyAuthorizer];
        ets { private? true }
        attributes { uuid_primary_key :id  attribute :name, :string, public?: true }
        relationships { belongs_to :org, CalcAuthOrg, public?: true }
        policies {
            policy action_type(:read) { authorize_if expr(org.public == true) }
            policy action_type(:create) { authorize_if always() }
        }
        actions { default_accept :*  defaults [:read, :create] }
    }
    resource! {
        pub CalcAuthAuthor, domain: CalcAuthDomain, data_layer: Ets, authorizers: [PolicyAuthorizer];
        ets { private? true }
        attributes {
            uuid_primary_key :id
            attribute :name, :string, public?: true
            attribute :visible, :boolean, public?: true, default: true
        }
        relationships {
            has_many :edited_posts, CalcAuthPost, destination_attribute: :editor_id, public?: true
            has_many :edited_posts_with_named_author, CalcAuthPost {
                destination_attribute :editor_id
                filter expr(not is_nil(author_name))
                public? true
            }
            has_many :edited_posts_with_named_author_through_calculation, CalcAuthPost {
                destination_attribute :editor_id
                filter expr(author_name_or_none != "none")
                public? true
            }
            has_one :first_edited_post_sorted_by_author_name, CalcAuthPost {
                destination_attribute :editor_id
                from_many? true
                sort author_name: :asc_nils_last
                public? true
            }
        }
        aggregates {
            list :edited_post_author_names, :edited_posts, :author_name {
                sort title: :asc
                include_nil? true
                public? true
            }
            count :count_of_edited_posts_with_named_author, :edited_posts_with_named_author,
                public?: true
            count :count_of_edited_posts_with_gated_author, :edited_posts {
                filter expr(not is_nil(gated_author_name))
                public? true
            }
            list :edited_post_trusted_author_names, :edited_posts, :trusted_author_name {
                sort title: :asc
                include_nil? true
                public? true
            }
        }
        calculations {
            calculate :edited_a_post_by_g2, :boolean,
                expr(exists(edited_posts, gated_author_name == "g2")), public?: true
        }
        policies {
            policy action_type(:read) { authorize_if expr(visible == true) }
            policy action_type(:create) { authorize_if always() }
        }
        actions { default_accept :*  defaults [:read, :create] }
    }
    resource! {
        pub CalcAuthComment, domain: CalcAuthDomain, data_layer: Ets, authorizers: [PolicyAuthorizer];
        ets { private? true }
        attributes {
            uuid_primary_key :id
            attribute :body, :string, public?: true
            attribute :visible, :boolean, public?: true, default: true
        }
        relationships { belongs_to :post, CalcAuthPost, public?: true }
        policies {
            policy action_type(:read) { authorize_if expr(visible == true) }
            policy action_type(:create) { authorize_if always() }
        }
        actions { default_accept :*  defaults [:read, :create] }
    }
    resource! {
        pub CalcAuthSecretAuthor, domain: CalcAuthDomain, data_layer: Ets,
            authorizers: [PolicyAuthorizer];
        ets { private? true }
        attributes {
            uuid_primary_key :id
            attribute :secret, :string, public?: true
            attribute :show_secret, :boolean, public?: true, default: false
        }
        policies { policy always() { authorize_if always() } }
        field_policies {
            field_policy :secret { authorize_if expr(show_secret == true) }
            field_policy :* { authorize_if always() }
        }
        actions { default_accept :*  defaults [:read, :create] }
    }
    resource! {
        pub CalcAuthByline, embedded: true;
        relationships {
            belongs_to :author, CalcAuthAuthor, public?: true, attribute_writable?: true,
                domain: CalcAuthDomain
        }
    }
    const AUTHOR_NAME: Loaded =
        Loaded { load: || load![author: [name]], path: &["author", "name"] };
    const BYLINE_AUTHOR_NAME: Loaded =
        Loaded { load: || load![byline: [author: [name]]], path: &["byline", "author", "name"] };
    const CURRENT_BYLINE_AUTHOR_NAME: Loaded = Loaded {
        load: || ("current_byline", (map! {}, load![author: [name]])).into(),
        path: &["current_byline", "author", "name"],
    };
    resource! {
        pub CalcAuthPost, domain: CalcAuthDomain, data_layer: Ets, authorizers: [PolicyAuthorizer];
        ets { private? true }
        attributes {
            uuid_primary_key :id
            attribute :title, :string, public?: true
            attribute :byline, CalcAuthByline, public?: true
        }
        relationships {
            belongs_to :author, CalcAuthAuthor, public?: true
            belongs_to :editor, CalcAuthAuthor, public?: true
            belongs_to :secret_author, CalcAuthSecretAuthor, public?: true
            belongs_to :gated_author, CalcAuthGatedAuthor, public?: true
            has_many :comments, CalcAuthComment { public? true  destination_attribute :post_id }
        }
        calculations {
            calculate :author_name, :string, expr(author.name), public?: true, authorize?: true
            calculate :trusted_author_name, :string, expr(author.name), public?: true
            calculate :gated_author_name, :string, expr(gated_author.name), public?: true,
                authorize?: true
            calculate :author_name_or_none, :string,
                expr(if(is_nil(author_name), "none", author_name)), public?: true
            calculate :has_comments, :boolean, expr(exists(comments, true)), public?: true,
                authorize?: true
            calculate :trusted_has_comments, :boolean, expr(exists(comments, true)), public?: true
            calculate :loaded_author_name, :string, (AUTHOR_NAME), public?: true, authorize?: true
            calculate :has_unrelated_comments, :boolean,
                expr(exists(CalcAuthComment, post_id == parent(id))), public?: true, authorize?: true
            calculate :has_comment_posts, :boolean, expr(exists(comments.post, true)),
                public?: true, authorize?: true
            calculate :trusted_has_comment_posts, :boolean, expr(exists(comments.post, true)),
                public?: true
            calculate :has_comment_on_self, :boolean, expr(exists(comments.post, id == parent(id))),
                public?: true, authorize?: true
            calculate :secret, :string, expr(secret_author.secret), public?: true, authorize?: true
            calculate :trusted_loaded_author_name, :string, (AUTHOR_NAME), public?: true
            calculate :byline_author_name, :string, (BYLINE_AUTHOR_NAME), public?: true,
                authorize?: true
            calculate :other_byline_author_name, :string, (BYLINE_AUTHOR_NAME), public?: true,
                authorize?: true
            calculate :current_byline, CalcAuthByline, expr(byline), public?: true
            calculate :current_byline_author_name, :string, (CURRENT_BYLINE_AUTHOR_NAME),
                public?: true, authorize?: true
            calculate :other_current_byline_author_name, :string, (CURRENT_BYLINE_AUTHOR_NAME),
                public?: true, authorize?: true
        }
        policies { policy always() { authorize_if always() } }
        field_policies { field_policy :* { authorize_if always() } }
        actions { default_accept :*  defaults [:read, :create] }
    }

    /// Three posts, edited by the visible author b, and written by c, b and a. The authors a and c
    /// can not be read, and only the comment of the second post can.
    fn setup() {
        let author = |name: &str, visible: bool| {
            id(&create(CalcAuthAuthor::resource(), map! { name: name, visible: visible }))
        };
        let (a, b, c) = (author("a", false), author("b", true), author("c", false));
        let secret = |secret: &str, show: bool| {
            let input = map! { secret: secret, show_secret: show };
            id(&create(CalcAuthSecretAuthor::resource(), input))
        };
        let (secret_a, secret_b, secret_c) =
            (secret("a", false), secret("b", true), secret("c", false));
        let gated = |name: &str, public: bool| {
            let org = create(CalcAuthOrg::resource(), map! { public: public });
            id(&create(CalcAuthGatedAuthor::resource(), map! { name: name, org_id: id(&org) }))
        };
        let (g1, g2) = (gated("g1", true), gated("g2", false));
        let post = |title: &str, author: Value, secret: Value, gated: Value| {
            let byline = map! { author_id: author.clone() };
            let input = map! {
                title: title, byline: byline, author_id: author, editor_id: b.clone(),
                secret_author_id: secret, gated_author_id: gated,
            };
            id(&create(CalcAuthPost::resource(), input))
        };
        let post_1 = post("1", c, secret_c, g1);
        let post_2 = post("2", b.clone(), secret_b, g2);
        post("3", a, secret_a, Value::Nil);
        for (post_id, visible) in [(post_1, false), (post_2, true)] {
            let input = map! { post_id: post_id, visible: visible };
            create(CalcAuthComment::resource(), input);
        }
    }
    fn posts(load: impl Into<LoadStatement>, authorize: bool) -> Vec<Record> {
        read(CalcAuthPost::query().sort("title").load(load), authorize)
    }
    fn values(records: &[Record], field: &str) -> Value {
        records.iter().map(|record| record.value(field)).collect()
    }
    fn loaded(field: &str, authorize: bool) -> Value {
        values(&posts(field, authorize), field)
    }
    fn titles(query: Query, authorize: bool) -> Value {
        values(&read(query, authorize), "title")
    }
    fn authors(load: &str) -> Value {
        let authors = read(CalcAuthAuthor::query().load(load), true);
        assert_eq!(authors.len(), 1);
        authors[0].value(load)
    }
    /// How many things are left that were only loaded for calculations.
    fn dependencies(value: &Value) -> usize {
        match value {
            Value::Record(record) => {
                let is_dependency = |key: &&Value| format!("{key:?}").contains("__calc_dep__");
                let maps = [&record.calculations, &record.aggregates];
                let keys = maps.iter().flat_map(|map| map.keys()).filter(is_dependency).count();
                let nested = maps.iter().flat_map(|map| map.values()).map(dependencies);
                keys + record.fields.values().map(dependencies).sum::<usize>()
                    + nested.sum::<usize>()
            }
            Value::List(items) => items.iter().map(dependencies).sum(),
            Value::Map(map) => map.values().map(dependencies).sum(),
            _ => 0,
        }
    }
    fn assert_clean(records: &[Record]) {
        assert_eq!(dependencies(&records.to_vec().into()), 0, "{records:?}");
    }
    const NIL: Value = Value::Nil;

    #[test]
    fn sort_input_does_not_reveal_hidden_records_and_fields() {
        setup();
        let query = || CalcAuthPost::query();
        assert_eq!(titles(query().sort_input("author.name,title"), true), list!["2", "1", "3"]);
        assert_eq!(titles(query().sort_input("-author.name,title"), true), list!["1", "3", "2"]);
        let secret = query().sort_input("secret_author.secret,title");
        assert_eq!(titles(secret, true), list!["2", "1", "3"]);
        assert_eq!(titles(query().sort_input("author.name"), false), list!["3", "2", "1"]);
        let gated = query().sort_input("-gated_author.name,title");
        assert_eq!(titles(gated, true), list!["2", "3", "1"]);
        for query in [query().sort_input("comments.body"), query().sort("comments.body")] {
            assert_eq!(query.errors.len(), 1);
            assert_eq!(query.errors[0].kind(), ErrorKind::UnsortableField);
            assert_eq!(query.errors[0].get("field"), Some(&atom!("comments").into()));
        }
    }

    #[test]
    fn related_references() {
        setup();
        assert_eq!(loaded("author_name", true), list![NIL, "b", NIL]);
        assert_eq!(loaded("trusted_author_name", true), list!["c", "b", "a"]);
        assert_eq!(loaded("author_name", false), list!["c", "b", "a"]);
        assert_eq!(loaded("secret", true), list![NIL, "b", NIL]);
        assert_eq!(loaded("gated_author_name", true), list!["g1", NIL, NIL]);

        let query = || CalcAuthPost::query();
        let order = [("author_name", SortOrder::Asc), ("title", SortOrder::Asc)];
        assert_eq!(titles(query().sort(order), true), list!["2", "1", "3"]);
        assert_eq!(titles(query().filter(expr!(author_name == "a")), true), list![]);
        let nil = query().filter(expr!(is_nil(author_name))).sort("title");
        assert_eq!(titles(nil, true), list!["1", "3"]);
        let gated = query().filter(expr!(not is_nil(gated_author_name)));
        assert_eq!(titles(gated, true), list!["1"]);
    }

    #[test]
    fn related_records_that_exist() {
        setup();
        for (field, expected) in [
            ("has_comments", [false, true, false]),
            ("trusted_has_comments", [true, true, false]),
            ("has_unrelated_comments", [false, true, false]),
            ("has_comment_posts", [false, true, false]),
            ("trusted_has_comment_posts", [true, true, false]),
            ("has_comment_on_self", [false, true, false]),
        ] {
            assert_eq!(loaded(field, true), expected.into(), "{field}");
        }
        let query = CalcAuthPost::query().filter(expr!(has_comments));
        assert_eq!(titles(query, true), list!["2"]);
    }

    #[test]
    fn aggregates_of_calculations() {
        setup();
        assert_eq!(authors("edited_post_author_names"), list![NIL, "b", NIL]);
        assert_eq!(authors("edited_post_trusted_author_names"), list!["c", "b", "a"]);
        assert_eq!(authors("count_of_edited_posts_with_gated_author"), 1.into());
        assert_eq!(authors("edited_a_post_by_g2"), false.into());
    }

    #[test]
    fn definitions_of_relationships_are_trusted() {
        setup();
        for field in
            ["edited_posts_with_named_author", "edited_posts_with_named_author_through_calculation"]
        {
            let mut titles: Vec<Value> =
                authors(field).as_list().unwrap().iter().map(|post| post.field("title")).collect();
            titles.sort();
            assert_eq!(Value::from(titles), list!["1", "2", "3"]);
        }
        assert_eq!(authors("count_of_edited_posts_with_named_author"), 3.into());
        assert_eq!(authors("first_edited_post_sorted_by_author_name").field("title"), "3".into());
    }

    #[test]
    fn relationships_loaded_by_calculations() {
        setup();
        assert_eq!(loaded("loaded_author_name", true), list![NIL, "b", NIL]);
        assert_eq!(loaded("loaded_author_name", false), list!["c", "b", "a"]);

        let both = posts(["loaded_author_name", "trusted_loaded_author_name"], true);
        assert_eq!(values(&both, "loaded_author_name"), list![NIL, "b", NIL]);
        assert_eq!(values(&both, "trusted_loaded_author_name"), list!["c", "b", "a"]);

        let with_author = posts(["loaded_author_name", "author"], true);
        assert_eq!(values(&with_author, "loaded_author_name"), list![NIL, "b", NIL]);
        let names: Value = with_author.iter().map(|post| post["author"].field("name")).collect();
        assert_eq!(names, list![NIL, "b", NIL]);

        for (load, reuse) in [(LoadStatement::from("author"), true), (LoadStatement::new(), false)]
        {
            let opts = opts! { authorize: true, reuse_values: reuse };
            let loaded = ash::load(posts(load, false), "loaded_author_name", opts).unwrap();
            assert_eq!(values(&loaded, "loaded_author_name"), list![NIL, "b", NIL]);
        }
    }

    #[test]
    fn relationships_loaded_through_embedded_values() {
        setup();
        assert_eq!(loaded("byline_author_name", true), list![NIL, "b", NIL]);

        let both = posts(["byline_author_name", "other_byline_author_name"], true);
        assert_eq!(values(&both, "byline_author_name"), list![NIL, "b", NIL]);
        assert_eq!(values(&both, "other_byline_author_name"), list![NIL, "b", NIL]);
        assert_clean(&both);

        let with_author = posts(load![byline_author_name, byline: [author]], true);
        assert_eq!(values(&with_author, "byline_author_name"), list![NIL, "b", NIL]);
        let names: Value =
            with_author.iter().map(|post| post["byline"].field("author").field("name")).collect();
        assert_eq!(names, list![NIL, "b", NIL]);

        let fields =
            ["current_byline_author_name", "other_current_byline_author_name", "current_byline"];
        let through_calculation = posts(fields, true);
        assert_eq!(values(&through_calculation, fields[0]), list![NIL, "b", NIL]);
        assert_eq!(values(&through_calculation, fields[1]), list![NIL, "b", NIL]);
        assert_clean(&through_calculation);
    }

    #[test]
    fn dependencies_are_removed() {
        setup();
        let posts = posts("trusted_loaded_author_name", true);
        assert_eq!(values(&posts, "trusted_loaded_author_name"), list!["c", "b", "a"]);
        assert_clean(&posts);
        let query = CalcAuthAuthor::query().load(("edited_posts", "trusted_loaded_author_name"));
        let authors = read(query, true);
        let posts = authors[0].related_list("edited_posts");
        assert_eq!(super::super::sorted(posts, "trusted_loaded_author_name"), list!["a", "b", "c"]);
        assert_clean(&authors);
    }

    #[test]
    fn calculations_of_queries() {
        setup();
        for authorize in [true, false] {
            let expected = if authorize { list![NIL, "b", NIL] } else { list!["c", "b", "a"] };
            let opts = || CalculateOpts { authorize, ..Default::default() };
            let query = CalcAuthPost::query().sort("title");
            let query = query
                .calculate_with(atom!("expression"), "string", expr!(author.name), (), opts())
                .calculate_with(atom!("function"), "string", AUTHOR_NAME, (), opts());
            let posts = read(query, true);
            for name in ["expression", "function"] {
                let names: Value = posts.iter().map(|post| calculated(post, name)).collect();
                assert_eq!(names, expected, "{name}, authorize: {authorize}");
            }
        }
    }
}

/// Calculations with `authorize?: true` that load through resources without an authorizer.
mod libraries {
    use super::forbidden_fields::CalcAuthEmbedded;
    use super::*;

    resource! {
        pub CalcAuthNote, domain: CalcAuthDomain, data_layer: Ets, authorizers: [PolicyAuthorizer];
        ets { private? true }
        attributes {
            uuid_primary_key :id
            attribute :body, :string, public?: true
            attribute :visible, :boolean, public?: true, default: true
            attribute :shelf_id, :uuid, public?: true
        }
        policies {
            policy action_type(:read) { authorize_if expr(visible == true) }
            policy action_type(:create) { authorize_if always() }
        }
        actions { default_accept :*  defaults [:read, :create] }
    }
    resource! {
        pub CalcAuthPin, embedded: true;
        relationships {
            belongs_to :note, CalcAuthNote, public?: true, attribute_writable?: true,
                domain: CalcAuthDomain
        }
    }
    resource! {
        pub CalcAuthShelf, domain: CalcAuthDomain, data_layer: Ets;
        ets { private? true }
        attributes {
            uuid_primary_key :id
            attribute :library_id, :uuid, public?: true
            attribute :outer_shelf_id, :uuid, public?: true
            attribute :pin, CalcAuthPin, public?: true
            attribute :secret_embed, CalcAuthEmbedded, public?: true
        }
        relationships {
            has_many :notes, CalcAuthNote, destination_attribute: :shelf_id, public?: true
            has_one :first_note, CalcAuthNote {
                destination_attribute :shelf_id
                from_many? true
                sort body: :asc
                public? true
            }
            has_one :inner_shelf, CalcAuthShelf, destination_attribute: :outer_shelf_id, public?: true
        }
        aggregates { count :note_count, :notes, public?: true }
        calculations {
            calculate :note_count_in_expression, :integer, expr(count(notes)), public?: true
            calculate :has_hidden_note, :boolean, expr(exists(notes, body == "hidden")),
                public?: true, authorize?: true
            calculate :first_note_body, :string, expr(first_note.body), public?: true,
                authorize?: true
            calculate :note_bodies, {:array, :string}, (Loaded {
                load: || load![notes: [body]],
                path: &["notes", "body"],
            }), public?: true, authorize?: true
        }
        actions {
            default_accept :*
            defaults [:read, :create]
            read :with_note_count { prepare build(load: [:note_count]) }
        }
    }
    resource! {
        pub CalcAuthGuardedShelf, domain: CalcAuthDomain, data_layer: Ets,
            authorizers: [PolicyAuthorizer];
        ets { private? true }
        attributes { uuid_primary_key :id  attribute :library_id, :uuid, public?: true }
        relationships {
            has_many :notes, CalcAuthNote, destination_attribute: :shelf_id, public?: true
        }
        aggregates { count :note_count, :notes, public?: true }
        policies { policy always() { authorize_if always() } }
        actions { default_accept :*  defaults [:read, :create] }
    }
    resource! {
        pub CalcAuthTag, domain: CalcAuthDomain, data_layer: Ets;
        ets { private? true }
        attributes { uuid_primary_key :id  attribute :name, :string, public?: true }
        actions { default_accept :*  defaults [:read, :create] }
    }
    resource! {
        pub CalcAuthTagging, domain: CalcAuthDomain, data_layer: Ets, authorizers: [PolicyAuthorizer];
        ets { private? true }
        attributes {
            uuid_primary_key :id
            attribute :library_id, :uuid, public?: true
            attribute :tag_id, :uuid, public?: true
            attribute :visible, :boolean, public?: true, default: true
        }
        relationships {
            belongs_to :tag, CalcAuthTag {
                define_attribute? false
                source_attribute :tag_id
                public? true
            }
        }
        policies {
            policy action_type(:read) { authorize_if expr(visible == true) }
            policy action_type(:create) { authorize_if always() }
        }
        actions { default_accept :*  defaults [:read, :create] }
    }
    /// Whether there is a shelf of which two notes can be seen.
    struct HasShelfWithTwoNotes;
    impl Calculation for HasShelfWithTwoNotes {
        fn load(&self, _: &Query, _: &CalculationContext) -> LoadStatement {
            ("shelf", CalcAuthShelf::query().filter(expr!(note_count == 2))).into()
        }
        fn calculate(
            &self,
            records: &[Record],
            _: &CalculationContext,
        ) -> Result<Option<Vec<Value>>> {
            Ok(Some(records.iter().map(|r| r.related("shelf").is_some().into()).collect()))
        }
    }
    resource! {
        pub CalcAuthLibrary, domain: CalcAuthDomain, data_layer: Ets, authorizers: [PolicyAuthorizer];
        ets { private? true }
        attributes { uuid_primary_key :id }
        relationships {
            has_one :shelf, CalcAuthShelf, destination_attribute: :library_id, public?: true
            has_one :shelf_with_two_notes, CalcAuthShelf {
                destination_attribute :library_id
                filter expr(note_count == 2)
                public? true
            }
            has_many :shelf_list, CalcAuthShelf, destination_attribute: :library_id, public?: true
            has_many :inner_shelves_counted, CalcAuthShelf {
                through [:shelf_list, :inner_shelf]
                read_action :with_note_count
                public? true
            }
            has_one :guarded_shelf, CalcAuthGuardedShelf, destination_attribute: :library_id,
                public?: true
            has_one :shelf_with_note_count, CalcAuthShelf {
                destination_attribute :library_id
                read_action :with_note_count
                public? true
            }
            many_to_many :tags, CalcAuthTag {
                through CalcAuthTagging
                source_attribute_on_join_resource :library_id
                destination_attribute_on_join_resource :tag_id
                public? true
            }
            has_many :taggings, CalcAuthTagging, destination_attribute: :library_id, public?: true
            has_many :tags_through_taggings, CalcAuthTag { through [:taggings, :tag]  public? true }
        }
        calculations {
            calculate :shelf_note_count, :integer, (Loaded {
                load: || load![shelf: [note_count]],
                path: &["shelf", "note_count"],
            }), authorize?: true
            calculate :guarded_shelf_note_count, :integer, (Loaded {
                load: || load![guarded_shelf: [note_count]],
                path: &["guarded_shelf", "note_count"],
            }), authorize?: true
            calculate :trusted_shelf_note_count, :integer, (Loaded {
                load: || load![shelf: [note_count]],
                path: &["shelf", "note_count"],
            })
            calculate :inner_shelf_note_count, :integer, (Loaded {
                load: || load![shelf: [inner_shelf: [note_count]]],
                path: &["shelf", "inner_shelf", "note_count"],
            }), authorize?: true
            calculate :shelf_note_count_in_expression, :integer, (Loaded {
                load: || load![shelf: [note_count_in_expression]],
                path: &["shelf", "note_count_in_expression"],
            }), authorize?: true
            calculate :shelf_has_hidden_note, :boolean, (Loaded {
                load: || load![shelf: [has_hidden_note]],
                path: &["shelf", "has_hidden_note"],
            }), authorize?: true
            calculate :shelf_first_note_body, :string, (Loaded {
                load: || load![shelf: [first_note_body]],
                path: &["shelf", "first_note_body"],
            }), authorize?: true
            calculate :shelf_note_bodies, {:array, :string}, (Loaded {
                load: || load![shelf: [note_bodies]],
                path: &["shelf", "note_bodies"],
            }), authorize?: true
            calculate :shelf_pin_body, :string, (Loaded {
                load: || load![shelf: [pin: [note: [body]]]],
                path: &["shelf", "pin", "note", "body"],
            }), authorize?: true
            calculate :prepared_shelf_note_count, :integer, (Loaded {
                load: || "shelf_with_note_count".into(),
                path: &["shelf_with_note_count", "note_count"],
            }), authorize?: true
            calculate :tag_names, {:array, :string}, (Loaded {
                load: || load![tags: [name]],
                path: &["tags", "name"],
            }), authorize?: true
            calculate :tag_names_through_taggings, {:array, :string}, (Loaded {
                load: || load![tags_through_taggings: [name]],
                path: &["tags_through_taggings", "name"],
            }), authorize?: true
            calculate :filtered_shelf_id, :uuid, (Loaded {
                load: || load![shelf_with_two_notes: [id]],
                path: &["shelf_with_two_notes", "id"],
            }), authorize?: true
            calculate :shelf_secret_embed, :term, (Loaded {
                load: || load![shelf: [secret_embed]],
                path: &["shelf", "secret_embed"],
            }), authorize?: true
            calculate :inner_shelf_note_counts_through, {:array, :integer}, (Loaded {
                load: || "inner_shelves_counted".into(),
                path: &["inner_shelves_counted", "note_count"],
            }), authorize?: true
            calculate :has_shelf_with_two_notes, :boolean, HasShelfWithTwoNotes, authorize?: true
        }
        policies { policy always() { authorize_if always() } }
        actions { default_accept :*  defaults [:read, :create] }
    }

    /// A library with a shelf, a shelf in it and a guarded shelf. Each of them has a hidden and a
    /// visible note, and so have the tags. The pinned note is hidden.
    fn setup() {
        let library = id(&create(CalcAuthLibrary::resource(), map! {}));
        let pinned = create(CalcAuthNote::resource(), map! { body: "pinned", visible: false });
        let pin = map! { note_id: id(&pinned) };
        let embed = map! { allowed: "shown", not_allowed: "hidden" };
        let input = map! { library_id: library.clone(), pin: pin, secret_embed: embed };
        let shelf = id(&create(CalcAuthShelf::resource(), input));
        let inner = create(CalcAuthShelf::resource(), map! { outer_shelf_id: shelf.clone() });
        let input = map! { library_id: library.clone() };
        let guarded = create(CalcAuthGuardedShelf::resource(), input);
        for (name, visible) in [("hidden", false), ("shown", true)] {
            for shelf in [shelf.clone(), id(&inner), id(&guarded)] {
                let input = map! { shelf_id: shelf, body: name, visible: visible };
                create(CalcAuthNote::resource(), input);
            }
            let tag = create(CalcAuthTag::resource(), map! { name: name });
            let input = map! { library_id: library.clone(), tag_id: id(&tag), visible: visible };
            create(CalcAuthTagging::resource(), input);
        }
    }
    fn library(load: impl Into<LoadStatement>, authorize: bool) -> Record {
        let mut libraries = read(CalcAuthLibrary::query().load(load), authorize);
        assert_eq!(libraries.len(), 1);
        libraries.remove(0)
    }

    #[test]
    fn everything_on_the_way_is_authorized() {
        setup();
        for (name, authorized, everything) in [
            ("shelf_note_count", Value::from(1), Value::from(2)),
            ("shelf_note_count_in_expression", 1.into(), 2.into()),
            ("shelf_has_hidden_note", false.into(), true.into()),
            ("shelf_first_note_body", Value::Nil, "hidden".into()),
            ("shelf_note_bodies", list!["shown"], list!["hidden", "shown"]),
            ("inner_shelf_note_count", 1.into(), 2.into()),
            ("shelf_pin_body", Value::Nil, "pinned".into()),
            ("has_shelf_with_two_notes", false.into(), true.into()),
            ("prepared_shelf_note_count", 1.into(), 2.into()),
            ("tag_names", list!["shown"], list!["hidden", "shown"]),
            ("tag_names_through_taggings", list!["shown"], list!["hidden", "shown"]),
            ("inner_shelf_note_counts_through", list![1], list![2]),
            ("guarded_shelf_note_count", 1.into(), 2.into()),
        ] {
            assert_eq!(library(name, true)[name], authorized, "{name}");
            assert_eq!(library(name, false)[name], everything, "{name}, not authorized");
        }
        assert!(library("filtered_shelf_id", true)["filtered_shelf_id"].is_nil());
        assert!(!library("filtered_shelf_id", false)["filtered_shelf_id"].is_nil());
    }

    #[test]
    fn field_policies_of_embedded_values_apply() {
        setup();
        let embed = library("shelf_secret_embed", true).value("shelf_secret_embed");
        assert_eq!(embed.field("allowed"), "shown".into());
        assert!(embed.field("not_allowed").is_forbidden_field());
        let embed = library("shelf_secret_embed", false).value("shelf_secret_embed");
        assert_eq!(embed.field("not_allowed"), "hidden".into());
    }

    #[test]
    fn authorized_and_trusted_loads_are_kept_apart() {
        setup();
        let mut names = ["shelf_note_count", "trusted_shelf_note_count"];
        for _ in 0..2 {
            let library = library(names, true);
            assert_eq!(library["shelf_note_count"], 1.into());
            assert_eq!(library["trusted_shelf_note_count"], 2.into());
            names.reverse();
        }
        let library = library(("shelf", "note_count"), false);
        assert_eq!(library["shelf"].field("note_count"), 2.into());
        let opts = opts! { authorize: true, reuse_values: true };
        let library = ash::load(library, "shelf_note_count", opts).unwrap();
        assert_eq!(library["shelf_note_count"], 1.into());
    }
}

mod without_a_primary_read_action {
    use super::*;

    resource! {
        pub CalcAuthNote, domain: CalcAuthDomain, data_layer: Ets, authorizers: [PolicyAuthorizer];
        ets { private? true }
        actions { default_accept :*  defaults [create: :*]  read :list }
        attributes { uuid_primary_key :id  attribute :secret, :string, public?: true }
        calculations {
            calculate :shout, :string, expr(secret <> "!"), authorize?: true
            calculate :trusted_shout, :string, expr(secret <> "!")
        }
        policies { policy always() { authorize_if always() } }
        field_policies {
            field_policy :secret { forbid_if always() }
            field_policy :* { authorize_if always() }
        }
    }

    #[test]
    fn hidden_fields_are_not_shown() {
        create(CalcAuthNote::resource(), map! { secret: "hidden" });
        let list = |field: &str, authorize| {
            let query = CalcAuthNote::query().load(field).for_read("list", (), ());
            ash::read(query, opts! { authorize: authorize })
        };
        assert_eq!(list("shout", false).unwrap()[0]["shout"], "hidden!".into());
        assert_eq!(list("trusted_shout", true).unwrap()[0]["trusted_shout"], "hidden!".into());
        let error = assert_error(list("shout", true), "primary action");
        assert_eq!(error.errors()[0].kind(), ErrorKind::NoPrimaryAction);
    }
}
