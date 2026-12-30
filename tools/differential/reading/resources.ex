# The resources that are read, in the original. `run.exs` compiles this file once for ETS and once
# for Mnesia, by replacing `Q.Ets` and `LAYER`. The Rust side is
# `crates/ash/tests/differential/reading/resources.rs`: keep both in sync.

defmodule Q.Ets.Upper do
  use Ash.Resource.Calculation

  def load(_, _, _), do: [:name]

  def calculate(records, _, context) do
    Enum.map(records, &(String.upcase(&1.name) <> (context.arguments[:suffix] || "")))
  end
end

defmodule Q.Ets.Summary do
  use Ash.Resource.Calculation

  def load(_, _, context) do
    [:post_count, greeting: %{salute: context.arguments[:salute]}, mentor: [:name, :post_count]]
  end

  def calculate(records, _, _) do
    Enum.map(records, fn author ->
      mentor = if author.mentor, do: "#{author.mentor.name}/#{author.mentor.post_count}", else: "-"
      "#{author.greeting}: #{author.post_count} (#{mentor})"
    end)
  end
end

defmodule Q.Ets.BestPost do
  use Ash.Resource.Calculation

  def load(_, _, _), do: [posts: [:score, :id]]

  def calculate(records, _, _) do
    Enum.map(records, fn author ->
      author.posts |> Enum.sort_by(&{&1.score || -1000, &1.id}, :desc) |> List.first()
    end)
  end
end

defmodule Q.Ets.BestTitle do
  use Ash.Resource.Calculation

  def load(_, _, _), do: [best: {%{}, [:comment_count]}]

  def calculate(records, _, _) do
    Enum.map(records, fn
      %{best: nil} -> nil
      %{best: best} -> "#{best.id}/#{best.comment_count}"
    end)
  end
end

defmodule Q.Ets.PostsAbove do
  use Ash.Resource.Calculation

  def load(_, _, _), do: [posts: [:score, :id]]

  def calculate(records, _, %{arguments: arguments}) do
    Enum.map(records, fn author ->
      author.posts |> Enum.filter(&(&1.score && &1.score >= arguments.min)) |> Enum.sort_by(& &1.id)
    end)
  end
end

defmodule Q.Ets.ManualPosts do
  use Ash.Resource.ManualRelationship
  require Ash.Query

  def load(records, _, %{query: query} = context) do
    ids = Enum.map(records, & &1.id)

    posts =
      query
      |> Ash.Query.ensure_selected([:author_id])
      |> Ash.Query.filter(author_id in ^ids and views > 10)
      |> Ash.read!(Ash.Context.to_opts(context))

    {:ok, Enum.group_by(posts, & &1.author_id)}
  end
end

defmodule Q.Ets.ManualRead do
  use Ash.Resource.ManualRead

  def read(query, data_layer_query, _, _) do
    with {:ok, records} <- Ash.DataLayer.run_query(data_layer_query, query.resource) do
      {:ok, Enum.reject(records, &(&1.id == 1)), %{full_count: 99}}
    end
  end
end

defmodule Q.Ets.Profile do
  use Ash.Resource, data_layer: :embedded

  attributes do
    attribute :city, :string, public?: true
    attribute :level, :integer, public?: true
    attribute :note, :string
  end

  calculations do
    calculate :label, :string, expr(city <> "#" <> type(level, :string)), public?: true
  end
end

defmodule Q.Ets.Author do
  use Ash.Resource, domain: Q.Ets.Domain, data_layer: LAYER

  attributes do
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
    attribute :profile, Q.Ets.Profile, public?: true
    attribute :homes, {:array, Q.Ets.Profile}, public?: true
    attribute :contact, :union, public?: true, constraints: [types: [email: [type: :string], phone: [type: :integer]]]
    attribute :secret, :string
    attribute :big, :string, public?: true, select_by_default?: false
  end

  identities do
    identity :unique_name, [:name], pre_check_with: Q.Ets.Domain
    identity :nick_and_age, [:nick, :age], pre_check_with: Q.Ets.Domain
  end

  relationships do
    belongs_to :mentor, Q.Ets.Author, public?: true, attribute_type: :integer, attribute_public?: true

    has_many :mentees, Q.Ets.Author, public?: true, destination_attribute: :mentor_id
    has_many :posts, Q.Ets.Post, public?: true
    has_many :comments, Q.Ets.Comment, public?: true

    has_one :latest_post, Q.Ets.Post do
      public? true
      from_many? true
      sort posted_at: :desc_nils_last, id: :asc
    end

    has_one :best_post, Q.Ets.Post do
      public? true
      from_many? true
      filter expr(published == true)
      sort score: :desc_nils_last, id: :desc
    end

    has_many :published_posts, Q.Ets.Post do
      public? true
      filter expr(published == true)
      sort title: :asc, id: :asc
    end

    has_many :top_posts, Q.Ets.Post do
      public? true
      sort score: :desc, id: :asc
      limit 2
    end

    has_many :read_posts, Q.Ets.Post do
      public? true
      read_action :published
    end

    has_many :popular_posts, Q.Ets.Post do
      public? true
      filter expr(views > parent(age))
      sort :id
    end

    has_many :younger, Q.Ets.Author do
      public? true
      no_attributes? true
      filter expr(age < parent(age))
      sort :id
    end

    has_many :private_posts, Q.Ets.Post

    has_many :later_posts, Q.Ets.Post do
      public? true
      sort :id
      offset 1
    end

    has_many :good_posts, Q.Ets.Post do
      public? true
      read_action :by_score
      read_action_arguments %{min: 5}
    end

    has_many :ordered_posts, Q.Ets.Post do
      public? true
      default_sort score: :desc, id: :asc
    end

    has_many :mentions, Q.Ets.Comment do
      public? true
      source_attribute :nick
      destination_attribute :mention
    end

    has_many :manual_posts, Q.Ets.Post do
      public? true
      manual Q.Ets.ManualPosts
    end

    has_many :post_comments, Q.Ets.Comment do
      public? true
      through [:posts, :comments]
    end

    has_many :post_tags, Q.Ets.Tag do
      public? true
      through [:posts, :tags]
      sort :id
    end

    has_one :first_post_comment, Q.Ets.Comment do
      public? true
      through [:latest_post, :first_comment]
    end

    many_to_many :following, Q.Ets.Author do
      public? true
      through Q.Ets.Follow
      source_attribute_on_join_resource :follower_id
      destination_attribute_on_join_resource :followed_id
    end

    many_to_many :followers, Q.Ets.Author do
      public? true
      through Q.Ets.Follow
      source_attribute_on_join_resource :followed_id
      destination_attribute_on_join_resource :follower_id
      sort name: :desc
    end

    many_to_many :older_following, Q.Ets.Author do
      public? true
      through Q.Ets.Follow
      source_attribute_on_join_resource :follower_id
      destination_attribute_on_join_resource :followed_id
      filter expr(age > parent(age))
    end
  end

  calculations do
    calculate :shout, :string, expr(name <> "!"), public?: true

    calculate :greeting, :string, expr(^arg(:salute) <> " " <> name) do
      public? true
      argument :salute, :string, default: "Hi", allow_nil?: false
    end

    calculate :age_plus, :integer, expr(age + ^arg(:n)) do
      public? true
      argument :n, :integer, allow_nil?: false
    end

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
              expr(
                cond do
                  is_nil(age) -> "unknown"
                  age < 30 -> "young"
                  is_senior -> "senior"
                  true -> "adult"
                end
              ),
              public?: true

    calculate :upper, :string, Q.Ets.Upper do
      public? true
      argument :suffix, :string
    end

    calculate :summary, :string, Q.Ets.Summary do
      public? true
      argument :salute, :string, default: "Yo", allow_nil?: false
    end

    calculate :best, :struct, Q.Ets.BestPost do
      public? true
      constraints instance_of: Q.Ets.Post
    end

    calculate :best_title, :string, Q.Ets.BestTitle, public?: true

    calculate :above, {:array, :struct}, Q.Ets.PostsAbove do
      public? true
      constraints items: [instance_of: Q.Ets.Post]
      argument :min, :integer, default: 0
    end

    calculate :mine, :boolean, expr(id == ^actor(:id)), public?: true
    calculate :scoped, :string, expr(name <> ^context(:suffix)), public?: true
    calculate :older_than_mentor, :boolean, expr(age > mentor.age), public?: true
    calculate :has_liked, :boolean, expr(exists(posts.comments, likes > 4)), public?: true

    calculate :stats, :map, expr(%{posts: post_count, score: total_score}) do
      public? true
      constraints fields: [posts: [type: :integer], score: [type: :integer]]
    end

    calculate :no_field, :integer, expr(age + 1), public?: true, field?: false
    calculate :unsortable, :integer, expr(age * 2), public?: true, sortable?: false
    calculate :unfilterable, :integer, expr(age * 2), public?: true, filterable?: false
    calculate :hidden_calc, :string, expr(secret <> "?")
  end

  aggregates do
    count :post_count, :posts, public?: true

    count :published_count, :posts do
      public? true
      filter expr(published == true)
    end

    count :scored_count, :posts, public?: true, field: :score
    count :uniq_title_count, :posts, public?: true, field: :title, uniq?: true
    sum :total_score, :posts, :score, public?: true
    sum :total_views, :posts, :views, public?: true, default: 0
    avg :avg_score, :posts, :score, public?: true
    avg :avg_price, :posts, :price, public?: true
    max :max_score, :posts, :score, public?: true
    min :min_day, :posts, :day, public?: true

    first :first_title, :posts, :title do
      public? true
      sort id: :asc
    end

    first :newest_score, :posts, :score do
      public? true
      include_nil? true
      sort posted_at: :desc_nils_last, id: :asc
    end

    first :newest_known_score, :posts, :score do
      public? true
      sort posted_at: :desc_nils_last, id: :asc
    end

    list :titles, :posts, :title do
      public? true
      sort title: :desc, id: :asc
    end

    list :scores, :posts, :score do
      public? true
      include_nil? true
      sort score: :asc, id: :asc
    end

    list :uniq_scores, :posts, :score do
      public? true
      uniq? true
      sort score: :asc
    end

    exists :has_published, :posts do
      public? true
      filter expr(published == true)
    end

    count :comment_count, [:posts, :comments], public?: true
    sum :like_total, [:posts, :comments], :likes, public?: true

    count :shown_comment_count, [:posts, :comments] do
      public? true
      filter expr(hidden == false)
      join_filter :posts, expr(published == true)
    end

    count :own_comment_count, [:posts, :comments] do
      public? true
      join_filter [:posts, :comments], expr(author_id == parent(author_id))
    end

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

    count :same_age_count, Q.Ets.Author do
      public? true
      filter expr(age == parent(age))
    end

    count :all_tags, Q.Ets.Tag, public?: true

    first :first_tag, Q.Ets.Tag, :name do
      public? true
      sort name: :asc
    end

    count :unsortable_count, :posts, public?: true, sortable?: false
    count :unfilterable_count, :posts, public?: true, filterable?: false
    count :hidden_count, :posts
  end

  actions do
    defaults [:read, create: :*]

    read :seniors do
      filter expr(is_senior)
    end
  end
end

defmodule Q.Ets.Post do
  use Ash.Resource, domain: Q.Ets.Domain, data_layer: LAYER

  attributes do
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
  end

  identities do
    identity :title_author, [:title, :author_id], pre_check_with: Q.Ets.Domain
  end

  relationships do
    belongs_to :author, Q.Ets.Author, public?: true, attribute_type: :integer, attribute_public?: true
    belongs_to :parent_post, Q.Ets.Post, public?: true, attribute_type: :integer, attribute_public?: true

    has_many :replies, Q.Ets.Post, public?: true, destination_attribute: :parent_post_id
    has_many :comments, Q.Ets.Comment, public?: true

    has_many :liked_comments, Q.Ets.Comment do
      public? true
      filter expr(likes > 0)
      sort likes: :desc, id: :asc
    end

    has_one :first_comment, Q.Ets.Comment do
      public? true
      from_many? true
      sort :id
    end

    has_many :post_tags, Q.Ets.PostTag, public?: true
    has_many :items, Q.Ets.Item, public?: true

    many_to_many :tags, Q.Ets.Tag do
      public? true
      through Q.Ets.PostTag
      source_attribute_on_join_resource :post_id
      destination_attribute_on_join_resource :tag_id
    end

    has_many :same_score, Q.Ets.Post do
      public? true
      no_attributes? true
      filter expr(score == parent(score) and id != parent(id))
    end

    has_many :own_comments, Q.Ets.Comment do
      public? true
      filter expr(author_id == parent(author_id))
    end
  end

  calculations do
    calculate :double_score, :integer, expr(score * 2), public?: true
    calculate :label, :string, expr(title <> " by " <> author.name), public?: true

    calculate :score_above, :boolean, expr(score > ^arg(:min)) do
      public? true
      argument :min, :integer, default: 1
    end

    calculate :author_greeting, :string, expr(author.greeting(salute: "Dear")), public?: true
    calculate :worth, :decimal, expr(price * views), public?: true
  end

  aggregates do
    count :comment_count, :comments, public?: true
    sum :like_sum, :comments, :likes, public?: true, default: 0

    first :first_comment_body, :comments, :body do
      public? true
      sort :id
    end

    list :tag_names, :tags, :name do
      public? true
      sort :name
    end

    exists :has_comments, :comments, public?: true
    count :item_count, :items, public?: true
    first :author_name, :author, :name, public?: true
    first :author_shout, :author, :shout, public?: true
    first :author_post_count, :author, :post_count, public?: true
  end

  actions do
    defaults create: :*

    read :read do
      primary? true
      pagination offset?: true, keyset?: true, countable: true, required?: false
    end

    read :published do
      filter expr(published == true)
    end

    read :by_score do
      argument :min, :integer, allow_nil?: false
      argument :max, :integer
      filter expr(score >= ^arg(:min))
      filter expr(is_nil(^arg(:max)) or score <= ^arg(:max))
    end

    read :recent do
      argument :count, :integer, default: 5, constraints: [min: 1]
      prepare build(sort: [posted_at: :desc_nils_last, id: :asc], limit: 5, load: [:author, :comment_count])
    end

    read :offset_page do
      pagination offset?: true, default_limit: 4, countable: true, max_page_size: 6, required?: false
    end

    read :keyset_page do
      pagination keyset?: true, default_limit: 3, countable: :by_default
    end

    read :any_page do
      pagination offset?: true, keyset?: true, default_limit: 5, countable: true
    end

    read :required_page do
      pagination offset?: true, keyset?: true, countable: false, required?: true
    end

    read :default_page do
      pagination offset?: true,
                 keyset?: true,
                 default_limit: 4,
                 countable: :by_default,
                 required?: false,
                 paginate_by_default?: true
    end

    read :stable_page do
      pagination keyset?: true, default_limit: 4, required?: false, stable_sort: [title: :desc, id: :desc]
    end

    read :by_title do
      get_by [:title]
    end

    read :by_hand do
      manual Q.Ets.ManualRead
      pagination offset?: true, keyset?: true, countable: true, required?: false
    end

    read :mine do
      filter expr(author_id == ^actor(:id))
    end

    read :limited do
      prepare build(limit: 3, sort: [views: :desc_nils_last], select: [:title, :views])
    end
  end
end

defmodule Q.Ets.Comment do
  use Ash.Resource, domain: Q.Ets.Domain, data_layer: LAYER

  attributes do
    attribute :id, :integer, primary_key?: true, allow_nil?: false, public?: true
    attribute :body, :string, public?: true
    attribute :likes, :integer, public?: true
    attribute :hidden, :boolean, public?: true, default: false
    attribute :mention, :ci_string, public?: true
  end

  relationships do
    belongs_to :mentioned, Q.Ets.Author do
      public? true
      source_attribute :mention
      destination_attribute :nick
      define_attribute? false
    end

    belongs_to :post, Q.Ets.Post, public?: true, attribute_type: :integer, attribute_public?: true
    belongs_to :author, Q.Ets.Author, public?: true, attribute_type: :integer, attribute_public?: true

    has_one :post_author, Q.Ets.Author do
      public? true
      through [:post, :author]
    end
  end

  calculations do
    calculate :loud, :string, expr(body <> "!!"), public?: true
    calculate :by_post_author, :boolean, expr(author_id == post.author_id), public?: true
  end

  aggregates do
    first :post_title, :post, :title, public?: true
  end

  actions do
    defaults create: :*

    read :read do
      primary? true
      pagination offset?: true, keyset?: true, countable: true, required?: false, default_limit: 3
    end

    read :visible do
      filter expr(hidden == false)
      prepare build(sort: [id: :desc])
    end
  end
end

defmodule Q.Ets.Tag do
  use Ash.Resource, domain: Q.Ets.Domain, data_layer: LAYER

  attributes do
    attribute :id, :integer, primary_key?: true, allow_nil?: false, public?: true
    attribute :name, :string, public?: true
    attribute :color, :string, public?: true
  end

  identities do
    identity :unique_name, [:name], pre_check_with: Q.Ets.Domain
  end

  relationships do
    many_to_many :posts, Q.Ets.Post do
      public? true
      through Q.Ets.PostTag
      source_attribute_on_join_resource :tag_id
      destination_attribute_on_join_resource :post_id
    end
  end

  aggregates do
    count :post_count, :posts, public?: true
    sum :score_sum, :posts, :score, public?: true
  end

  actions do
    defaults create: :*

    read :read do
      primary? true
      pagination offset?: true, keyset?: true, countable: true, required?: false
    end
  end
end

defmodule Q.Ets.PostTag do
  use Ash.Resource, domain: Q.Ets.Domain, data_layer: LAYER

  attributes do
    attribute :position, :integer, public?: true
  end

  relationships do
    belongs_to :post, Q.Ets.Post do
      public? true
      primary_key? true
      allow_nil? false
      attribute_type :integer
      attribute_public? true
    end

    belongs_to :tag, Q.Ets.Tag do
      public? true
      primary_key? true
      allow_nil? false
      attribute_type :integer
      attribute_public? true
    end
  end

  actions do
    defaults [:read, create: :*]
  end
end

defmodule Q.Ets.Follow do
  use Ash.Resource, domain: Q.Ets.Domain, data_layer: LAYER

  attributes do
    attribute :follower_id, :integer, primary_key?: true, allow_nil?: false, public?: true
    attribute :followed_id, :integer, primary_key?: true, allow_nil?: false, public?: true
    attribute :note, :string, public?: true
  end

  actions do
    defaults [:read, create: :*]
  end
end

defmodule Q.Ets.Item do
  use Ash.Resource, domain: Q.Ets.Domain, data_layer: LAYER

  resource do
    base_filter expr(archived == false)
  end

  attributes do
    attribute :id, :integer, primary_key?: true, allow_nil?: false, public?: true
    attribute :name, :string, public?: true
    attribute :archived, :boolean, public?: true, default: false
  end

  relationships do
    belongs_to :post, Q.Ets.Post, public?: true, attribute_type: :integer, attribute_public?: true
  end

  actions do
    defaults [:read, create: :*]
  end
end

# Attribute multitenancy. Customers can also be read without a tenant.
defmodule Q.Ets.Customer do
  use Ash.Resource, domain: Q.Ets.Domain, data_layer: LAYER

  multitenancy do
    strategy :attribute
    attribute :org_id
    global? true
  end

  attributes do
    attribute :id, :integer, primary_key?: true, allow_nil?: false, public?: true
    attribute :org_id, :integer, public?: true
    attribute :name, :string, public?: true
  end

  identities do
    identity :unique_name, [:name], pre_check_with: Q.Ets.Domain
    identity :global_name, [:name, :id], pre_check_with: Q.Ets.Domain, all_tenants?: true
  end

  relationships do
    has_many :tickets, Q.Ets.Ticket, public?: true
  end

  aggregates do
    count :ticket_count, :tickets, public?: true
    count :all_ticket_count, :tickets, public?: true, multitenancy: :bypass
  end

  actions do
    defaults [:read, create: :*]
  end
end

defmodule Q.Ets.Ticket do
  use Ash.Resource, domain: Q.Ets.Domain, data_layer: LAYER

  multitenancy do
    strategy :attribute
    attribute :org_id
  end

  attributes do
    attribute :id, :integer, primary_key?: true, allow_nil?: false, public?: true
    attribute :org_id, :integer, public?: true
    attribute :subject, :string, public?: true
    attribute :points, :integer, public?: true
  end

  relationships do
    belongs_to :customer, Q.Ets.Customer, public?: true, attribute_type: :integer, attribute_public?: true
  end

  actions do
    defaults create: :*

    read :read do
      primary? true
      pagination offset?: true, keyset?: true, countable: true, required?: false
    end

    read :everywhere do
      multitenancy :allow_global
    end

    read :bypass do
      multitenancy :bypass
    end

    read :bypass_all do
      multitenancy :bypass_all
    end
  end
end

# Context multitenancy, which Mnesia does not support.
defmodule Q.Ets.Doc do
  use Ash.Resource, domain: Q.Ets.Domain, data_layer: Ash.DataLayer.Ets

  multitenancy do
    strategy :context
  end

  attributes do
    attribute :id, :integer, primary_key?: true, allow_nil?: false, public?: true
    attribute :name, :string, public?: true
    attribute :size, :integer, public?: true
  end

  relationships do
    has_many :sheets, Q.Ets.Sheet, public?: true
    belongs_to :author, Q.Ets.Author, public?: true, attribute_type: :integer, attribute_public?: true
  end

  aggregates do
    count :sheet_count, :sheets, public?: true
  end

  actions do
    defaults [:read, create: :*]
  end
end

defmodule Q.Ets.Sheet do
  use Ash.Resource, domain: Q.Ets.Domain, data_layer: Ash.DataLayer.Ets

  multitenancy do
    strategy :context
    global? true
  end

  attributes do
    attribute :id, :integer, primary_key?: true, allow_nil?: false, public?: true
    attribute :name, :string, public?: true
  end

  relationships do
    belongs_to :doc, Q.Ets.Doc, public?: true, attribute_type: :integer, attribute_public?: true
  end

  actions do
    defaults [:read, create: :*]
  end
end

defmodule Q.Ets.Domain do
  use Ash.Domain

  resources do
    resource Q.Ets.Author
    resource Q.Ets.Post
    resource Q.Ets.Comment
    resource Q.Ets.Tag
    resource Q.Ets.PostTag
    resource Q.Ets.Follow
    resource Q.Ets.Item
    resource Q.Ets.Customer
    resource Q.Ets.Ticket
    resource Q.Ets.Doc
    resource Q.Ets.Sheet
  end
end
