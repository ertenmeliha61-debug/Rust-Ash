# Resources of different data layers that are related to each other. `Author` and `Shelf` are on the one of the world.

world Layers: Ets
world LayersMnesia variant: Mnesia

resource Author
attributes do
  attribute :id, :integer, primary_key?: true, allow_nil?: false, public?: true
  attribute :name, :string, public?: true
  attribute :age, :integer, public?: true
end
relationships do
  belongs_to :boss, Author, public?: true, attribute_type: :integer
  has_many :staff, Author, public?: true, destination_attribute: :boss_id
  has_many :books, Book, public?: true
  has_many :critiques, Review, public?: true, destination_attribute: :critic_id
  has_many :long_books, Book do
    public? true
    filter expr(pages > 100)
  end
  has_many :praised_books, Book do
    public? true
    filter expr(exists(reviews, stars >= 4))
  end
  has_one :first_book, Book do
    public? true
    from_many? true
    sort id: :asc
  end
  has_many :namesakes, Shelf do
    public? true
    no_attributes? true
    filter expr(name == parent(name))
  end
end
calculations do
  calculate :label, :string, expr(name <> "!"), public?: true
  calculate :boss_name, :string, expr(boss.name), public?: true
  calculate :first_title, :string, expr(first_book.title), public?: true
  calculate :busy, :boolean, expr(book_count > 1), public?: true
  calculate :praised, :boolean, expr(exists(books, exists(reviews, stars == 5))), public?: true
end
aggregates do
  count :book_count, :books, public?: true
  sum :page_count, :books, :pages, public?: true
  list :titles, :books, :title, public?: true, sort: [id: :asc]
  max :best_stars, [:books, :reviews], :stars, public?: true
  count :review_count, [:books, :reviews], public?: true
  exists :has_praise, :praised_books, public?: true
  count :shelf_count, :namesakes, public?: true
  first :first_label, :books, :label, public?: true, sort: [id: :asc]
  count :long_count, :books do
    public? true
    filter expr(pages > 100 and author.age > 30)
  end
end
actions do
  defaults [:read, :destroy, create: :*, update: :*]
  default_accept :*
  read :of_shelf do
    argument :shelf, :string
    filter expr(exists(books, shelf.name == ^arg(:shelf)))
  end
end

resource Book @ Mnesia
attributes do
  attribute :id, :integer, primary_key?: true, allow_nil?: false, public?: true
  attribute :title, :string, public?: true
  attribute :pages, :integer, public?: true
end
relationships do
  belongs_to :author, Author, public?: true, attribute_type: :integer
  belongs_to :shelf, Shelf, public?: true, attribute_type: :integer
  has_many :reviews, Review, public?: true
  many_to_many :genres, Genre do
    public? true
    through BookGenre
    source_attribute_on_join_resource :book_id
    destination_attribute_on_join_resource :genre_id
  end
end
calculations do
  calculate :label, :string, expr(title <> "?"), public?: true
  calculate :author_name, :string, expr(author.name), public?: true
  calculate :older, :boolean, expr(pages > author.age), public?: true
  calculate :place, :string, expr(shelf.name <> "/" <> author.label), public?: true
end
aggregates do
  count :review_count, :reviews, public?: true
  avg :stars, :reviews, :stars, public?: true
  first :boss_name, [:author, :boss], :name, public?: true
  list :genre_names, :genres, :name, public?: true, sort: [name: :asc]
  list :critics, [:reviews, :critic], :name, public?: true, sort: [id: :asc]
end
actions do
  defaults [:read, :destroy, create: :*, update: :*]
  default_accept :*
  create :create_reviews do
    argument :reviews, {:array, :map}
    argument :author, :map
    change manage_relationship(:reviews, type: :direct_control)
    change manage_relationship(:author, type: :append_and_remove, on_no_match: :create)
  end
end

resource Review @ Ets
attributes do
  attribute :id, :integer, primary_key?: true, allow_nil?: false, public?: true
  attribute :stars, :integer, public?: true
  attribute :text, :string, public?: true
end
relationships do
  belongs_to :book, Book, public?: true, attribute_type: :integer
  belongs_to :critic, Author, public?: true, attribute_type: :integer
end
calculations do
  calculate :title, :string, expr(book.title), public?: true
  calculate :by_boss, :boolean, expr(critic_id == book.author.boss_id), public?: true
end
aggregates do
  first :author_name, [:book, :author], :name, public?: true
  count :siblings, [:book, :reviews], public?: true
end
actions do
  defaults [:read, :destroy, create: :*, update: :*]
  default_accept :*
  update :rename do
    accept []
    change atomic_update(:text, expr(text <> "." <> text))
    change filter(expr(book.pages > 50 or critic.name == "A"))
  end
end

resource Shelf
attributes do
  attribute :id, :integer, primary_key?: true, allow_nil?: false, public?: true
  attribute :name, :string, public?: true
end
relationships do
  has_many :books, Book, public?: true
end
calculations do
  calculate :heavy, :boolean, expr(weight > 200), public?: true
end
aggregates do
  sum :weight, :books, :pages, public?: true
  list :authors, [:books, :author], :name, public?: true, sort: [id: :asc]
end
actions do
  defaults [:read, :destroy, create: :*, update: :*]
  default_accept :*
end

resource Genre @ Mnesia
attributes do
  attribute :id, :integer, primary_key?: true, allow_nil?: false, public?: true
  attribute :name, :string, public?: true
end
relationships do
  many_to_many :books, Book do
    public? true
    through BookGenre
    source_attribute_on_join_resource :genre_id
    destination_attribute_on_join_resource :book_id
  end
end
aggregates do
  count :book_count, :books, public?: true
end
actions do
  defaults [:read, :destroy, create: :*, update: :*]
  default_accept :*
end

resource BookGenre @ Ets
relationships do
  belongs_to :book, Book, public?: true, primary_key?: true, allow_nil?: false, attribute_type: :integer
  belongs_to :genre, Genre, public?: true, primary_key?: true, allow_nil?: false, attribute_type: :integer
end
actions do
  defaults [:read, :destroy, create: :*, update: :*]
  default_accept :*
end
