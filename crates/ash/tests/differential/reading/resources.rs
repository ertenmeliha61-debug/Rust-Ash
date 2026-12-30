// The resources of the original, `tools/differential/reading/resources.ex`. Included once for each
// data layer, which is called `Layer`.

use ash::load;
use ash::prelude::*;
use ash::data_layer::DlQuery;
use ash::resource::calculation::Calculation;
use ash::resource::manual::{
    ManualRead, ManualReadResult, ManualRelationship, ManualRelationshipContext, RelatedRecords,
};
use ash::CalculationContext;

struct Upper;
#[callbacks]
impl Calculation for Upper {
    fn load(&self, _: &Query, _: &CalculationContext) -> LoadStatement {
        load![name]
    }
    fn calculate(&self, records: &[Record], context: &CalculationContext) -> Result<Option<Vec<Value>>> {
        let suffix = context.arg("suffix");
        let suffix = suffix.as_str().unwrap_or_default();
        let upper = |record: &Record| {
            format!("{}{suffix}", record["name"].as_str().unwrap().to_uppercase()).into()
        };
        Ok(Some(records.iter().map(upper).collect()))
    }
}

struct Summary;
#[callbacks]
impl Calculation for Summary {
    fn load(&self, _: &Query, context: &CalculationContext) -> LoadStatement {
        let salute = context.arg("salute");
        load![post_count, greeting: { salute: salute }, mentor: [name, post_count]]
    }
    fn calculate(&self, records: &[Record], _: &CalculationContext) -> Result<Option<Vec<Value>>> {
        let summary = |author: &Record| {
            let mentor = match author.related("mentor") {
                Some(mentor) => format!("{}/{}", mentor["name"], mentor["post_count"]),
                None => "-".to_owned(),
            };
            format!("{}: {} ({mentor})", author["greeting"], author["post_count"]).into()
        };
        Ok(Some(records.iter().map(summary).collect()))
    }
}

struct BestPost;
#[callbacks]
impl Calculation for BestPost {
    fn load(&self, _: &Query, _: &CalculationContext) -> LoadStatement {
        load![posts: [score, id]]
    }
    fn calculate(&self, records: &[Record], _: &CalculationContext) -> Result<Option<Vec<Value>>> {
        let best = |author: &Record| {
            let key = |post: &Record| (post["score"].as_int().unwrap_or(-1000), post["id"].as_int());
            author.related_list("posts").into_iter().max_by_key(key).into()
        };
        Ok(Some(records.iter().map(best).collect()))
    }
}

struct BestTitle;
#[callbacks]
impl Calculation for BestTitle {
    fn load(&self, _: &Query, _: &CalculationContext) -> LoadStatement {
        ("best", (Map::new(), load![comment_count])).into()
    }
    fn calculate(&self, records: &[Record], _: &CalculationContext) -> Result<Option<Vec<Value>>> {
        let title = |author: &Record| match author.related("best") {
            Some(best) => format!("{}/{}", best["id"], best["comment_count"]).into(),
            None => Value::Nil,
        };
        Ok(Some(records.iter().map(title).collect()))
    }
}

struct PostsAbove;
#[callbacks]
impl Calculation for PostsAbove {
    fn load(&self, _: &Query, _: &CalculationContext) -> LoadStatement {
        load![posts: [score, id]]
    }
    fn calculate(&self, records: &[Record], context: &CalculationContext) -> Result<Option<Vec<Value>>> {
        let min = context.arg("min");
        let above = |author: &Record| {
            let mut posts = author.related_list("posts");
            posts.retain(|post| !post["score"].is_nil() && post["score"] >= min);
            posts.sort_by_key(|post| post["id"].as_int());
            Value::list(posts)
        };
        Ok(Some(records.iter().map(above).collect()))
    }
}

struct ManualPosts;
impl ManualRelationship for ManualPosts {
    fn load(&self, records: &[Record], context: &ManualRelationshipContext) -> Result<RelatedRecords> {
        let ids: Vec<Value> = records.iter().map(|record| record["id"].clone()).collect();
        let query = (context.query.clone())
            .ensure_selected(&["author_id"])
            .filter(expr!(author_id in ^ids and views > 10));
        let posts = ash::read(query, context.to_opts())?;
        let of = |id: &Value| posts.iter().filter(|post| post["author_id"] == *id).cloned().collect();
        Ok(ids.iter().map(of).collect::<Vec<Vec<Record>>>().into())
    }
}

struct ByHand;
impl ManualRead for ByHand {
    fn read(&self, query: &Query, data_layer_query: DlQuery, _: &Context) -> Result<ManualReadResult> {
        let mut records = ash::data_layer::run_query(data_layer_query, query.resource).map_err(|e| e.error)?;
        records.retain(|record| record["id"] != 1.into());
        Ok(ManualReadResult { records, full_count: Some(99) })
    }
}

resource! {
    pub Profile, embedded: true;

    attributes {
        attribute :city, :string, public?: true
        attribute :level, :integer, public?: true
        attribute :note, :string
    }

    calculations {
        calculate :label, :string, expr(city <> "#" <> type(level, :string)), public?: true
    }
}

resource! {
    pub Author, domain: Domain, data_layer: Layer;

    attributes {
        attribute :id, :integer, primary_key?: true, allow_nil?: false, public?: true
        attribute :name, :string, public?: true, allow_nil?: false
        attribute :nick, :ci_string, public?: true
        attribute :age, :integer, public?: true
        attribute :rating, :decimal, public?: true
        attribute :speed, :float, public?: true
        attribute :born, :date, public?: true
        attribute :active, :boolean, public?: true, default: true
        attribute :role, :atom, public?: true, constraints: [one_of: [:admin, :editor, :writer]]
        attribute :langs, {:array, :string}, public?: true
        attribute :profile, Profile, public?: true
        attribute :homes, {:array, Profile}, public?: true
        attribute :contact, :union, public?: true, constraints: [types: [email: [type: :string], phone: [type: :integer]]]
        attribute :secret, :string
        attribute :big, :string, public?: true, select_by_default?: false
    }

    identities {
        identity :unique_name, [:name], pre_check_with: Domain
        identity :nick_and_age, [:nick, :age], pre_check_with: Domain
    }

    relationships {
        belongs_to :mentor, Author, public?: true, attribute_type: :integer, attribute_public?: true

        has_many :mentees, Author, public?: true, destination_attribute: :mentor_id
        has_many :posts, Post, public?: true
        has_many :comments, Comment, public?: true

        has_one :latest_post, Post {
            public? true
            from_many? true
            sort posted_at: :desc_nils_last, id: :asc
        }

        has_one :best_post, Post {
            public? true
            from_many? true
            filter expr(published == true)
            sort score: :desc_nils_last, id: :desc
        }

        has_many :published_posts, Post {
            public? true
            filter expr(published == true)
            sort title: :asc, id: :asc
        }

        has_many :top_posts, Post {
            public? true
            sort score: :desc, id: :asc
            limit 2
        }

        has_many :read_posts, Post {
            public? true
            read_action :published
        }

        has_many :popular_posts, Post {
            public? true
            filter expr(views > parent(age))
            sort :id
        }

        has_many :younger, Author {
            public? true
            no_attributes? true
            filter expr(age < parent(age))
            sort :id
        }

        has_many :private_posts, Post

        has_many :later_posts, Post {
            public? true
            sort :id
            offset 1
        }

        has_many :good_posts, Post {
            public? true
            read_action :by_score
            read_action_arguments %{min: 5}
        }

        has_many :ordered_posts, Post {
            public? true
            default_sort score: :desc, id: :asc
        }

        has_many :mentions, Comment {
            public? true
            source_attribute :nick
            destination_attribute :mention
        }

        has_many :manual_posts, Post {
            public? true
            manual ManualPosts
        }

        has_many :post_comments, Comment {
            public? true
            through [:posts, :comments]
        }

        has_many :post_tags, Tag {
            public? true
            through [:posts, :tags]
            sort :id
        }

        has_one :first_post_comment, Comment {
            public? true
            through [:latest_post, :first_comment]
        }

        many_to_many :following, Author {
            public? true
            through Follow
            source_attribute_on_join_resource :follower_id
            destination_attribute_on_join_resource :followed_id
        }

        many_to_many :followers, Author {
            public? true
            through Follow
            source_attribute_on_join_resource :followed_id
            destination_attribute_on_join_resource :follower_id
            sort name: :desc
        }

        many_to_many :older_following, Author {
            public? true
            through Follow
            source_attribute_on_join_resource :follower_id
            destination_attribute_on_join_resource :followed_id
            filter expr(age > parent(age))
        }
    }

    calculations {
        calculate :shout, :string, expr(name <> "!"), public?: true

        calculate :greeting, :string, expr(^arg(:salute) <> " " <> name) {
            public? true
            argument :salute, :string, default: "Hi", allow_nil?: false
        }

        calculate :age_plus, :integer, expr(age + ^arg(:n)) {
            public? true
            argument :n, :integer, allow_nil?: false
        }

        calculate :post_total, :integer, expr(count(posts)), public?: true

        calculate :published_total,
                            :integer,
                            expr(count(posts, query: [filter: expr(published == true)])),
                            public?: true

        calculate :read_total, :integer, expr(read_count + count(read_posts)), public?: true
        calculate :score_ratio, :float, expr(total_score / post_count), public?: true
        calculate :is_senior, :boolean, expr(age >= 40), public?: true
        calculate :mentor_name, :string, expr(mentor.name), public?: true
        calculate :mentor_shout, :string, expr(mentor.shout <> "?"), public?: true

        calculate :kind,
                            :string,
                            expr(cond {
                                    is_nil(age) => "unknown",
                                    age < 30 => "young",
                                    is_senior => "senior",
                                    true => "adult",
                            }),
                            public?: true

        calculate :upper, :string, Upper {
            public? true
            argument :suffix, :string
        }

        calculate :summary, :string, Summary {
            public? true
            argument :salute, :string, default: "Yo", allow_nil?: false
        }

        calculate :best, :struct, BestPost {
            public? true
            constraints instance_of: Post
        }

        calculate :best_title, :string, BestTitle, public?: true

        calculate :above, {:array, :struct}, PostsAbove {
            public? true
            constraints items: [instance_of: Post]
            argument :min, :integer, default: 0
        }

        calculate :mine, :boolean, expr(id == ^actor(:id)), public?: true
        calculate :scoped, :string, expr(name <> ^context(:suffix)), public?: true
        calculate :older_than_mentor, :boolean, expr(age > mentor.age), public?: true
        calculate :has_liked, :boolean, expr(exists(posts.comments, likes > 4)), public?: true

        calculate :stats, :map, expr(%{posts: post_count, score: total_score}) {
            public? true
            constraints fields: [posts: [type: :integer], score: [type: :integer]]
        }

        calculate :no_field, :integer, expr(age + 1), public?: true, field?: false
        calculate :unsortable, :integer, expr(age * 2), public?: true, sortable?: false
        calculate :unfilterable, :integer, expr(age * 2), public?: true, filterable?: false
        calculate :hidden_calc, :string, expr(secret <> "?")
    }

    aggregates {
        count :post_count, :posts, public?: true

        count :published_count, :posts {
            public? true
            filter expr(published == true)
        }

        count :scored_count, :posts, public?: true, field: :score
        count :uniq_title_count, :posts, public?: true, field: :title, uniq?: true
        sum :total_score, :posts, :score, public?: true
        sum :total_views, :posts, :views, public?: true, default: 0
        avg :avg_score, :posts, :score, public?: true
        avg :avg_price, :posts, :price, public?: true
        max :max_score, :posts, :score, public?: true
        min :min_day, :posts, :day, public?: true

        first :first_title, :posts, :title {
            public? true
            sort id: :asc
        }

        first :newest_score, :posts, :score {
            public? true
            include_nil? true
            sort posted_at: :desc_nils_last, id: :asc
        }

        first :newest_known_score, :posts, :score {
            public? true
            sort posted_at: :desc_nils_last, id: :asc
        }

        list :titles, :posts, :title {
            public? true
            sort title: :desc, id: :asc
        }

        list :scores, :posts, :score {
            public? true
            include_nil? true
            sort score: :asc, id: :asc
        }

        list :uniq_scores, :posts, :score {
            public? true
            uniq? true
            sort score: :asc
        }

        exists :has_published, :posts {
            public? true
            filter expr(published == true)
        }

        count :comment_count, [:posts, :comments], public?: true
        sum :like_total, [:posts, :comments], :likes, public?: true

        count :shown_comment_count, [:posts, :comments] {
            public? true
            filter expr(hidden == false)
            join_filter :posts, expr(published == true)
        }

        count :own_comment_count, [:posts, :comments] {
            public? true
            join_filter [:posts, :comments], expr(author_id == parent(author_id))
        }

        max :max_comment_count, :posts, :comment_count, public?: true
        sum :double_total, :posts, :double_score, public?: true
        count :tag_count, [:posts, :tags], public?: true
        count :following_count, :following, public?: true
        count :top_count, :top_posts, public?: true
        list :mentee_names, :mentees, :name, public?: true, sort: [name: :desc]
        count :post_comment_count, :post_comments, public?: true

        count :read_count, :read_posts, public?: true
        count :good_count, :good_posts, public?: true
        count :later_count, :later_posts, public?: true
        count :mention_count, :mentions, public?: true
        max :last_posted_at, :posts, :posted_at, public?: true
        list :mentee_langs, :mentees, :langs, public?: true, sort: [id: :asc]
        count :published_read_count, :posts, public?: true, read_action: :published
        max :max_read_count, :mentees, :read_count, public?: true

        count :same_age_count, Author {
            public? true
            filter expr(age == parent(age))
        }

        count :all_tags, Tag, public?: true

        first :first_tag, Tag, :name {
            public? true
            sort name: :asc
        }

        count :unsortable_count, :posts, public?: true, sortable?: false
        count :unfilterable_count, :posts, public?: true, filterable?: false
        count :hidden_count, :posts
    }

    actions {
        defaults [:read, create: :*]

        read :seniors {
            filter expr(is_senior)
        }
    }
}

resource! {
    pub Post, domain: Domain, data_layer: Layer;

    attributes {
        attribute :id, :integer, primary_key?: true, allow_nil?: false, public?: true
        attribute :title, :string, public?: true
        attribute :body, :string, public?: true
        attribute :score, :integer, public?: true
        attribute :views, :integer, public?: true, default: 0
        attribute :price, :decimal, public?: true
        attribute :published, :boolean, public?: true, default: false
        attribute :status, :atom, public?: true, constraints: [one_of: [:draft, :open, :closed]]
        attribute :posted_at, :utc_datetime, public?: true
        attribute :day, :date, public?: true
        attribute :meta, :map, public?: true
        attribute :marks, {:array, :integer}, public?: true
        attribute :internal, :integer
    }

    identities {
        identity :title_author, [:title, :author_id], pre_check_with: Domain
    }

    relationships {
        belongs_to :author, Author, public?: true, attribute_type: :integer, attribute_public?: true
        belongs_to :parent_post, Post, public?: true, attribute_type: :integer, attribute_public?: true

        has_many :replies, Post, public?: true, destination_attribute: :parent_post_id
        has_many :comments, Comment, public?: true

        has_many :liked_comments, Comment {
            public? true
            filter expr(likes > 0)
            sort likes: :desc, id: :asc
        }

        has_one :first_comment, Comment {
            public? true
            from_many? true
            sort :id
        }

        has_many :post_tags, PostTag, public?: true
        has_many :items, Item, public?: true

        many_to_many :tags, Tag {
            public? true
            through PostTag
            source_attribute_on_join_resource :post_id
            destination_attribute_on_join_resource :tag_id
        }

        has_many :same_score, Post {
            public? true
            no_attributes? true
            filter expr(score == parent(score) and id != parent(id))
        }

        has_many :own_comments, Comment {
            public? true
            filter expr(author_id == parent(author_id))
        }
    }

    calculations {
        calculate :double_score, :integer, expr(score * 2), public?: true
        calculate :label, :string, expr(title <> " by " <> author.name), public?: true

        calculate :score_above, :boolean, expr(score > ^arg(:min)) {
            public? true
            argument :min, :integer, default: 1
        }

        calculate :author_greeting, :string, expr(author.greeting(salute: "Dear")), public?: true
        calculate :worth, :decimal, expr(price * views), public?: true
    }

    aggregates {
        count :comment_count, :comments, public?: true
        sum :like_sum, :comments, :likes, public?: true, default: 0

        first :first_comment_body, :comments, :body {
            public? true
            sort :id
        }

        list :tag_names, :tags, :name {
            public? true
            sort :name
        }

        exists :has_comments, :comments, public?: true
        count :item_count, :items, public?: true
        first :author_name, :author, :name, public?: true
        first :author_shout, :author, :shout, public?: true
        first :author_post_count, :author, :post_count, public?: true
    }

    actions {
        defaults [create: :*]

        read :read {
            primary? true
            pagination offset?: true, keyset?: true, countable: true, required?: false
        }

        read :published {
            filter expr(published == true)
        }

        read :by_score {
            argument :min, :integer, allow_nil?: false
            argument :max, :integer
            filter expr(score >= ^arg(:min))
            filter expr(is_nil(^arg(:max)) or score <= ^arg(:max))
        }

        read :recent {
            argument :count, :integer, default: 5, constraints: [min: 1]
            prepare build(sort: [posted_at: :desc_nils_last, id: :asc], limit: 5, load: [:author, :comment_count])
        }

        read :offset_page {
            pagination offset?: true, default_limit: 4, countable: true, max_page_size: 6, required?: false
        }

        read :keyset_page {
            pagination keyset?: true, default_limit: 3, countable: :by_default
        }

        read :any_page {
            pagination offset?: true, keyset?: true, default_limit: 5, countable: true
        }

        read :required_page {
            pagination offset?: true, keyset?: true, countable: false, required?: true
        }

        read :default_page {
            pagination offset?: true,
                                  keyset?: true,
                                  default_limit: 4,
                                  countable: :by_default,
                                  required?: false,
                                  paginate_by_default?: true
        }

        read :stable_page {
            pagination keyset?: true, default_limit: 4, required?: false, stable_sort: [title: :desc, id: :desc]
        }

        read :by_title {
            get_by [:title]
        }

        read :by_hand {
            manual ByHand
            pagination offset?: true, keyset?: true, countable: true, required?: false
        }

        read :mine {
            filter expr(author_id == ^actor(:id))
        }

        read :limited {
            prepare build(limit: 3, sort: [views: :desc_nils_last], select: [:title, :views])
        }
    }
}

resource! {
    pub Comment, domain: Domain, data_layer: Layer;

    attributes {
        attribute :id, :integer, primary_key?: true, allow_nil?: false, public?: true
        attribute :body, :string, public?: true
        attribute :likes, :integer, public?: true
        attribute :hidden, :boolean, public?: true, default: false
        attribute :mention, :ci_string, public?: true
    }

    relationships {
        belongs_to :mentioned, Author {
            public? true
            source_attribute :mention
            destination_attribute :nick
            define_attribute? false
        }

        belongs_to :post, Post, public?: true, attribute_type: :integer, attribute_public?: true
        belongs_to :author, Author, public?: true, attribute_type: :integer, attribute_public?: true

        has_one :post_author, Author {
            public? true
            through [:post, :author]
        }
    }

    calculations {
        calculate :loud, :string, expr(body <> "!!"), public?: true
        calculate :by_post_author, :boolean, expr(author_id == post.author_id), public?: true
    }

    aggregates {
        first :post_title, :post, :title, public?: true
    }

    actions {
        defaults [create: :*]

        read :read {
            primary? true
            pagination offset?: true, keyset?: true, countable: true, required?: false, default_limit: 3
        }

        read :visible {
            filter expr(hidden == false)
            prepare build(sort: [id: :desc])
        }
    }
}

resource! {
    pub Tag, domain: Domain, data_layer: Layer;

    attributes {
        attribute :id, :integer, primary_key?: true, allow_nil?: false, public?: true
        attribute :name, :string, public?: true
        attribute :color, :string, public?: true
    }

    identities {
        identity :unique_name, [:name], pre_check_with: Domain
    }

    relationships {
        many_to_many :posts, Post {
            public? true
            through PostTag
            source_attribute_on_join_resource :tag_id
            destination_attribute_on_join_resource :post_id
        }
    }

    aggregates {
        count :post_count, :posts, public?: true
        sum :score_sum, :posts, :score, public?: true
    }

    actions {
        defaults [create: :*]

        read :read {
            primary? true
            pagination offset?: true, keyset?: true, countable: true, required?: false
        }
    }
}

resource! {
    pub PostTag, domain: Domain, data_layer: Layer;

    attributes {
        attribute :position, :integer, public?: true
    }

    relationships {
        belongs_to :post, Post {
            public? true
            primary_key? true
            allow_nil? false
            attribute_type :integer
            attribute_public? true
        }

        belongs_to :tag, Tag {
            public? true
            primary_key? true
            allow_nil? false
            attribute_type :integer
            attribute_public? true
        }
    }

    actions {
        defaults [:read, create: :*]
    }
}

resource! {
    pub Follow, domain: Domain, data_layer: Layer;

    attributes {
        attribute :follower_id, :integer, primary_key?: true, allow_nil?: false, public?: true
        attribute :followed_id, :integer, primary_key?: true, allow_nil?: false, public?: true
        attribute :note, :string, public?: true
    }

    actions {
        defaults [:read, create: :*]
    }
}

resource! {
    pub Item, domain: Domain, data_layer: Layer;

    resource {
        base_filter expr(archived == false)
    }

    attributes {
        attribute :id, :integer, primary_key?: true, allow_nil?: false, public?: true
        attribute :name, :string, public?: true
        attribute :archived, :boolean, public?: true, default: false
    }

    relationships {
        belongs_to :post, Post, public?: true, attribute_type: :integer, attribute_public?: true
    }

    actions {
        defaults [:read, create: :*]
    }
}

// Attribute multitenancy. Customers can also be read without a tenant.
resource! {
    pub Customer, domain: Domain, data_layer: Layer;

    multitenancy {
        strategy :attribute
        attribute :org_id
        global? true
    }

    attributes {
        attribute :id, :integer, primary_key?: true, allow_nil?: false, public?: true
        attribute :org_id, :integer, public?: true
        attribute :name, :string, public?: true
    }

    identities {
        identity :unique_name, [:name], pre_check_with: Domain
        identity :global_name, [:name, :id], pre_check_with: Domain, all_tenants?: true
    }

    relationships {
        has_many :tickets, Ticket, public?: true
    }

    aggregates {
        count :ticket_count, :tickets, public?: true
        count :all_ticket_count, :tickets, public?: true, multitenancy: :bypass
    }

    actions {
        defaults [:read, create: :*]
    }
}

resource! {
    pub Ticket, domain: Domain, data_layer: Layer;

    multitenancy {
        strategy :attribute
        attribute :org_id
    }

    attributes {
        attribute :id, :integer, primary_key?: true, allow_nil?: false, public?: true
        attribute :org_id, :integer, public?: true
        attribute :subject, :string, public?: true
        attribute :points, :integer, public?: true
    }

    relationships {
        belongs_to :customer, Customer, public?: true, attribute_type: :integer, attribute_public?: true
    }

    actions {
        defaults [create: :*]

        read :read {
            primary? true
            pagination offset?: true, keyset?: true, countable: true, required?: false
        }

        read :everywhere {
            multitenancy :allow_global
        }

        read :bypass {
            multitenancy :bypass
        }

        read :bypass_all {
            multitenancy :bypass_all
        }
    }
}

// Context multitenancy, which Mnesia does not support.
resource! {
    pub Doc, domain: Domain, data_layer: Ets;

    multitenancy {
        strategy :context
    }

    attributes {
        attribute :id, :integer, primary_key?: true, allow_nil?: false, public?: true
        attribute :name, :string, public?: true
        attribute :size, :integer, public?: true
    }

    relationships {
        has_many :sheets, Sheet, public?: true
        belongs_to :author, Author, public?: true, attribute_type: :integer, attribute_public?: true
    }

    aggregates {
        count :sheet_count, :sheets, public?: true
    }

    actions {
        defaults [:read, create: :*]
    }
}

resource! {
    pub Sheet, domain: Domain, data_layer: Ets;

    multitenancy {
        strategy :context
        global? true
    }

    attributes {
        attribute :id, :integer, primary_key?: true, allow_nil?: false, public?: true
        attribute :name, :string, public?: true
    }

    relationships {
        belongs_to :doc, Doc, public?: true, attribute_type: :integer, attribute_public?: true
    }

    actions {
        defaults [:read, create: :*]
    }
}

domain! {
    pub Domain;
        resources {
        resource Author
        resource Post
        resource Comment
        resource Tag
        resource PostTag
        resource Follow
        resource Item
        resource Customer
        resource Ticket
        resource Doc
        resource Sheet
        }
}
