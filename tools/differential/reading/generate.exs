# Makes random requests: `elixir generate.exs seed count seeds.json requests.jsonl`. The same seed
# gives the same requests.

defmodule Q.Seeds do
  @moduledoc "The records that all requests read: `[resource, tenant, records]`."
  def all do
    [
      ["Author", nil, authors()],
      ["Post", nil, posts()],
      ["Comment", nil, comments()],
      ["Tag", nil, tags()],
      ["PostTag", nil, post_tags()],
      ["Follow", nil, follows()],
      ["Item", nil, items()],
      ["Customer", 1, for({id, name} <- [{1, "Kim"}, {2, "Lee"}], do: m(id: id, org_id: 1, name: name))],
      ["Customer", 2, for({id, name} <- [{3, "Kim"}, {4, "Moe"}], do: m(id: id, org_id: 2, name: name))],
      ["Ticket", 1, for({id, c, s, p} <- [{1, 1, "Broken", 3}, {2, 1, "Lost", nil}, {3, 2, "Late", 5}, {4, nil, "Broken", 1}], do: m(id: id, org_id: 1, customer_id: c, subject: s, points: p))],
      ["Ticket", 2, for({id, c, s, p} <- [{5, 3, "Broken", 8}, {6, 4, "New", 3}, {7, 1, "Stray", 2}], do: m(id: id, org_id: 2, customer_id: c, subject: s, points: p))],
      ["Doc", "acme", for({id, a, n, s} <- [{1, 1, "Plan", 10}, {2, 2, "Memo", nil}, {3, 1, "Plan", 4}], do: m(id: id, author_id: a, name: n, size: s))],
      ["Doc", "zeta", for({id, a, n, s} <- [{1, 3, "Memo", 7}, {4, nil, "Draft", 1}], do: m(id: id, author_id: a, name: n, size: s))],
      ["Sheet", "acme", for({id, d, n} <- [{1, 1, "One"}, {2, 1, "Two"}, {3, 3, "Three"}, {4, nil, "Four"}], do: m(id: id, doc_id: d, name: n))],
      ["Sheet", "zeta", for({id, d, n} <- [{1, 1, "Uno"}, {5, 4, "Dos"}], do: m(id: id, doc_id: d, name: n))],
      ["Sheet", nil, for({id, d, n} <- [{8, 1, "Global"}, {9, nil, "Other"}], do: m(id: id, doc_id: d, name: n))]
    ]
  end

  def m(pairs), do: %{"m" => for({k, v} <- pairs, do: [%{"a" => to_string(k)}, v])}
  defp date(nil), do: nil
  defp date(text), do: %{"date" => text}
  defp time(nil), do: nil
  defp time(text), do: %{"dt" => text}
  defp dec(nil), do: nil
  defp dec(text), do: %{"d" => text}
  defp a(nil), do: nil
  defp a(text), do: %{"a" => text}

  defp authors do
    for {id, name, nick, age, rating, speed, born, active, role, langs, profile, secret, mentor} <- [
          {1, "Ada", "ada", 36, "4.5", 1.5, "1985-12-10", true, "admin", ["en", "fr"], {"London", 3}, "s1", nil},
          {2, "Bob", "bob", 25, "3.25", 2.0, "1996-02-29", true, "writer", [], nil, "s2", 1},
          {3, "Cid", nil, nil, nil, nil, nil, true, "editor", nil, {nil, 1}, nil, 1},
          {4, "Dee", "Dee", 41, "4.5", 0.0, "1980-01-01", false, "writer", ["de"], {"Bonn", nil}, "s1", 3},
          {5, "Eve", "eve", 25, nil, -1.5, "1996-02-29", true, nil, ["en", "de", "en"], {"London", 1}, nil, 2},
          {6, "Fay", "fay", 67, "0", 10.25, nil, nil, "admin", nil, nil, "s3", nil},
          {7, "gus", "GUS", 41, "4.25", 1.5, "1980-01-02", true, "writer", ["en"], {"Oslo", 9}, "s4", 7},
          {8, "Hal", nil, 30, "2", nil, "1991-07-15", false, nil, nil, nil, nil, 4}
        ] do
      profile =
        with {city, level} <- profile, do: m(city: city, level: level)

      homes = %{1 => [m(city: "London", level: 2), m(city: nil, level: 1)], 2 => [], 5 => [m(city: "Rome", level: 5)]}[id]
      contact = %{1 => "ada@example.com", 2 => 555, 4 => "dee"}[id]

      m(
        homes: homes, contact: contact,
        id: id, name: name, nick: nick, age: age, rating: dec(rating), speed: speed, born: date(born),
        active: active, role: a(role), langs: langs, profile: profile, secret: secret,
        big: "big#{id}", mentor_id: mentor
      )
    end
  end

  defp posts do
    for {id, title, body, score, views, price, published, status, at, day, meta, marks, author, parent} <- [
          {1, "Alpha", "first", 10, 100, "1.5", true, "open", "2024-01-01T10:00:00Z", "2024-01-01", m(k: 1), [1, 2], 1, nil},
          {2, "Beta", nil, nil, 0, nil, true, "open", "2024-01-02T10:00:00Z", "2024-01-02", nil, [], 1, 1},
          {3, "Gamma", "third", 3, 30, "20", false, "draft", nil, nil, m([]), nil, 1, 1},
          {4, "Alpha", "", 10, 40, "1.5", true, "closed", "2024-01-01T10:00:00Z", nil, nil, [3], 2, nil},
          {5, "Delta", "fifth", -4, 7, "0.1", false, nil, "2023-06-30T23:59:59Z", "2023-06-30", nil, nil, 2, 4},
          {6, "alpha", "Sixth", 5, 26, nil, true, "open", "2024-03-01T00:00:00Z", "2024-02-29", m(k: 2), [2, 1], 3, 3},
          {7, nil, nil, nil, nil, nil, nil, nil, nil, nil, nil, nil, 3, nil},
          {8, "Epsilon", "eighth", 7, 41, "3", true, "closed", "2024-02-01T12:30:00Z", "2024-02-01", nil, [1], 4, 8},
          {9, "Zeta", "ninth", 7, 1000, "2.25", false, "draft", "2024-02-01T12:30:00Z", "2024-02-02", nil, nil, 4, 1},
          {10, "Eta", nil, 0, 5, "0", true, "open", "2022-12-31T00:00:00Z", "2022-12-31", nil, [], 5, nil},
          {11, "Beta", "eleventh", 3, 3, "9.99", true, "draft", nil, "2024-01-02", nil, [5, 5], nil, 2},
          {12, "Theta", "twelfth", 10, 68, "7", false, "open", "2024-01-03T10:00:00Z", "2024-01-03", nil, nil, 7, nil},
          {13, "Iota", "last", nil, 12, "1", true, nil, "2024-01-04T10:00:00Z", nil, m(z: nil), [9], 7, 12}
        ] do
      m(
        id: id, title: title, body: body, score: score, views: views, price: dec(price),
        published: published, status: a(status), posted_at: time(at), day: date(day), meta: meta,
        marks: marks, internal: rem(id, 3), author_id: author, parent_post_id: parent
      )
    end
  end

  defp comments do
    for {id, body, likes, hidden, post, author} <- [
          {1, "nice", 3, false, 1, 2},
          {2, "nope", 0, false, 1, 3},
          {3, "nice", nil, true, 1, 1},
          {4, nil, 5, false, 2, 1},
          {5, "ok", 1, true, 2, nil},
          {6, "wow", 8, false, 4, 1},
          {7, "nice", 2, false, 4, 2},
          {8, "meh", -1, false, 5, 4},
          {9, "yes", 4, nil, 6, 3},
          {10, "no", 4, false, 6, 5},
          {11, "nice", 0, false, 8, 6},
          {12, "ok", nil, false, 9, 4},
          {13, "wow", 7, true, 10, 5},
          {14, "hm", 1, false, nil, 7},
          {15, "nice", 3, false, 12, 7},
          {16, "bye", 2, false, 12, 1}
        ],
        do: m(id: id, body: body, likes: likes, hidden: hidden, post_id: post, author_id: author, mention: %{2 => "ADA", 3 => "ADA", 5 => "bob", 7 => "GuS", 9 => "zoe", 11 => "Dee"}[id])
  end

  defp tags do
    for {id, name, color} <- [{1, "red", "r"}, {2, "blue", nil}, {3, "Art", "r"}, {4, "code", "g"}, {5, "unused", nil}],
        do: m(id: id, name: name, color: color)
  end

  defp post_tags do
    for {post, tag, position} <- [{1, 1, 2}, {1, 2, 1}, {1, 3, nil}, {2, 1, 1}, {4, 3, 1}, {4, 1, 2}, {5, 2, 1}, {6, 4, 3}, {8, 4, 1}, {8, 2, 1}, {9, 1, nil}, {12, 3, 5}, {13, 4, 0}],
        do: m(post_id: post, tag_id: tag, position: position)
  end

  defp follows do
    for {from, to, note} <- [{1, 2, "a"}, {1, 4, nil}, {2, 1, "b"}, {3, 1, nil}, {4, 6, "c"}, {5, 2, "a"}, {5, 5, "me"}, {6, 1, "d"}, {7, 4, nil}, {7, 6, "e"}],
        do: m(follower_id: from, followed_id: to, note: note)
  end

  defp items do
    for {id, name, archived, post} <- [{1, "pen", false, 1}, {2, "ink", true, 1}, {3, "cup", false, 2}, {4, "pen", false, nil}, {5, "hat", nil, 4}, {6, "map", false, 6}],
        do: m(id: id, name: name, archived: archived, post_id: post)
  end
end

defmodule Q.Cases do
  @moduledoc "Requests that are worth being compared every time."
  def all do
    [
      # Records that are reached in several ways have everything that is loaded on them
      load("Comment", [["post_author", %{"load" => ["post_tags", "posts"]}]]),
      filter("Comment", ["op", "!=", ["ref", ["post_author", "post_tags"], "id"], ["v", 0]]),
      # The base filter also applies to inline aggregates that have a filter
      read("Post", [["calculate", "x", "integer", count(["items"], ["op", "in", ["ref", [], "archived"], ["v", [true, false]]])]]),
      # Loading on the values of calculations
      load("Author", [["best", %{"args" => m([]), "load" => ["replies"]}]], [["select", ["id"]]]),
      load("Author", [["best", %{"args" => m([]), "load" => ["title"]}]], [["select", ["id"]]]),
      load("Author", [["above", %{"args" => m(min: 3), "load" => ["label", ["author", %{"load" => ["shout"]}]]}]], [["select", ["id"]]]),
      load("Author", ["best"], [["select", ["id"]]]),
      # Reads without attributes do not have to be paginated
      load("Post", [["same_score", %{"q" => %{"r" => "Post", "a" => "required_page", "args" => m([])}}]]),
      load("Author", [["top_posts", %{"q" => %{"r" => "Post", "a" => "required_page", "args" => m([])}}]]),
      load("Author", [["posts", %{"q" => %{"r" => "Post", "a" => "required_page", "args" => m([])}}]]),
      load("Post", [["same_score", %{"load" => ["title"]}], "own_comments"], [["select", ["id"]]]),
      # The order and the paths of errors
      read("Post", [["sort", [["nothing", nil]]], ["filter", m(foo: 1)], ["load", ["bar"]]]),
      load("Item", [["post", %{"q" => query("Post", [["sort", [["nothing", nil]]], ["filter", m(foo: 1)], ["load", ["bar"]]])}]]),
      load("Item", [["post", %{"load" => ["aa", "bb"]}], "cc"]),
      read("Post", [["aggregate", "x", "count", ["comments"], %{"query" => %{"filter" => m(foo: 1), "sort" => [["nothing", nil]]}}]]),
      read("Post", [["aggregate", "x", "max", ["comments"], %{"uniq?" => true}]]),
      read("Post", [["calculate", "x", "integer", count(["items"], ["op", "==", ["ref", [], "foo"], ["v", 1]])]]),
      read("Post", [["sort_input", "-title,+secret"]]),
      read("Post", [["sort_input", "comments.id"]]),
      read("Post", [["sort_input", "author.secret"]]),
      read("Comment", [["filter", m(not: k(body: m(lt: "Art"), author: k(active: nil, born: nil)))]]),
      read("Post", [["filter_input", s(internal: 1)]]),
      read("Post", [["filter_input", s(author: [s(nothing: 1), s(name: "Ada")])]]),
      read("Post", [["filter_input", s(author: 2)]]),
      read("Post", [["filter_input", s(author: "x")]]),
      read("Post", [["filter", m(author: %{"k" => [["eq", 2]]})]]),
      read("Post", [["filter", m(author: %{"k" => [["in", [1, 2]], ["name", "Ada"]]})]]),
      read("Comment", [["distinct", [["nothing", nil]]]]),
      %{"op" => "list", "field" => "nothing", "q" => query("Post", [["filter", m(foo: 1)]])},
      # Sorts
      read("Author", [["sort", [["age", "desc"]]], ["sort_first", [["active", nil]]]]),
      read("Author", [["sort", [["age", "desc"]]], ["sort", [["name", "desc"]]]]),
      read("Author", [["sort", [["mentor.mentor.name", "desc_nils_last"], ["id", nil]]]]),
      read("Author", [["sort", [["langs", nil]]]]),
      read("Author", [["sort", [["role", nil], ["nick", "desc"]]]]),
      read("Author", [["sort", [["name", nil]]], ["unset", ["sort"]]]),
      read("Author", [["filter", m(id: 1)], ["limit", 1], ["unset", ["filter", "limit"]]]),
      read("Item", [["filter", m(id: 1)], ["unset", ["filter"]]]),
      # Calculations with other names, and what is added to queries
      read("Author", [["load_as", "greeting", "a", m(salute: "A")], ["load_as", "greeting", "b", m(salute: "B")]]),
      read("Author", [["load_as", "nothing", "a", m([])]]),
      read("Author", [["calculate", "x", "integer", ["op", "+", ["ref", [], "age"], ["v", 1]]], ["calculate", "x", "string", ["ref", [], "name"]]]),
      read("Author", [["aggregate", "x", "count", ["posts"], %{}], ["aggregate", "x", "list", ["posts"], %{"field" => "id"}]]),
      read("Author", [["context", m(shared: m(a: 1))], ["load", ["posts"]]]),
      # Loading on records
      %{"op" => "load", "q" => query("Author", [["load", ["posts"]]]), "load_query" => query("Author", [["load", [["posts", %{"load" => ["comments"]}]]]])},
      %{"op" => "load", "q" => query("Author", []), "load_query" => query("Author", [["filter", m(nothing: 1)]])},
      %{"op" => "load", "q" => query("Author", []), "load_query" => query("Author", [["filter", m(nothing: 1)], ["load", ["shout"]]])},
      %{"op" => "load", "q" => query("Author", [["load", [["posts", %{"q" => query("Post", [["limit", 1]])}]]]]), "load" => [["posts", %{"load" => ["comment_count"]}]], "opts" => %{"lazy?" => true}},
      %{"op" => "load", "q" => query("Author", [["load", [["posts", %{"q" => query("Post", [["limit", 1]])}]]]]), "load" => [["posts", %{"load" => ["comment_count"]}]]},
      %{"op" => "load", "q" => query("Author", [["load", [["greeting", %{"args" => m(salute: "A")}]]]]), "load" => [["greeting", %{"args" => m(salute: "B")}]], "opts" => %{"lazy?" => true}},
      %{"op" => "load", "q" => query("Author", [["load", [["greeting", %{"args" => m(salute: "A")}]]]]), "load" => ["greeting"], "opts" => %{"reuse_values?" => true}},
      %{"op" => "load", "q" => query("Post", [["select", ["score"]]]), "load" => ["title"]},
      %{"op" => "load", "q" => query("Post", [["select", ["score"]]]), "load" => ["title"], "opts" => %{"strict?" => true}},
      %{"op" => "load", "q" => query("Post", [["select", ["score"]]]), "load" => ["double_score"], "opts" => %{"reuse_values?" => true}},
      %{"op" => "load", "q" => query("Post", [["page", k(limit: 2)]]), "load" => ["author"]},
      load("Post", [["first_comment", %{"q" => query("Comment", [["page", k(limit: 3, offset: 1)]])}]]),
      %{"op" => "load", "q" => query("Post", [["load", [["comments", %{"q" => query("Comment", [["page", k(limit: 1)]])}]]]]), "load" => [["comments", %{"load" => ["author"]}]], "opts" => %{"lazy?" => true}},
      # Pages
      %{"op" => "read", "q" => query("Post", [["sort", [["score", "desc"]]]]), "opts" => %{"page" => k(limit: 4)}, "pages" => ~w(next next next next prev prev first self)},
      %{"op" => "read", "q" => query("Post", [["sort", [["score", nil], ["title", "desc_nils_last"]]]]), "opts" => %{"page" => k(limit: 5, count: true)}, "pages" => ~w(next prev next next)},
      %{"op" => "read", "q" => query("Post", [["sort", [["author.name", nil]]]]), "opts" => %{"page" => k(limit: 5)}, "pages" => ~w(next prev next next)},
      %{"op" => "read", "q" => query("Post", [["sort", [["worth", "desc"]]]]), "opts" => %{"page" => k(limit: 5)}, "pages" => ~w(next prev next next)},
      %{"op" => "read", "q" => query("Post", []), "opts" => %{"page" => k(limit: 4, offset: 0, count: true)}, "pages" => ["last", "prev", 2, "next", "self", 9]},
      %{"op" => "read", "q" => Map.merge(query("Post", []), %{"a" => "stable_page", "args" => m([])}), "opts" => %{"page" => k([])}, "pages" => ~w(next next next)},
      %{"op" => "read", "q" => query("Post", []), "opts" => %{"page" => k(limit: 1, after: "abc")}},
      %{"op" => "read", "q" => query("Post", []), "opts" => %{"page" => k(limit: 1, after: "WzIsM10=")}},
      %{"op" => "read", "q" => query("Post", []), "opts" => %{"page" => k(limit: 2, after: "WzEwXQ==")}},
      %{"op" => "read", "q" => query("Post", []), "opts" => %{"page" => k(limit: 2, before: "WzEwXQ==")}},
      %{"op" => "read", "q" => query("Post", [["sort", [["title", nil]]]]), "opts" => %{"page" => k(limit: 2, after: "eyJyZWYiOls0XX0=")}},
      %{"op" => "read", "q" => query("Post", [["sort", [["title", nil]]]]), "opts" => %{"page" => k(limit: 2, after: "eyJyZWYiOls5OV19")}},
      %{"op" => "read", "q" => query("Author", []), "opts" => %{"page" => k(limit: 2)}},
      # Aggregates of nothing
      %{"op" => "sum", "field" => "score", "q" => query("Post", [["filter", m(id: 7)]])},
      %{"op" => "avg", "field" => "score", "q" => query("Post", [["filter", m(id: 7)]])},
      %{"op" => "list", "field" => "score", "q" => query("Post", [["filter", m(id: 7)]]), "opts" => %{"include_nil?" => true}},
      %{"op" => "count", "field" => "score", "q" => query("Post", [["limit", 3], ["offset", 12]])},
      %{"op" => "aggregate", "q" => query("Post", [["limit", 3]]), "aggregates" => [["a", "count", %{}], ["b", "list", %{"field" => "id"}], ["c", "count", %{"query" => %{"filter" => m(id: 1)}}]]}
    ]
  end

  defp m(pairs), do: %{"m" => for({k, v} <- pairs, do: [%{"a" => to_string(k)}, v])}
  defp k(pairs), do: %{"k" => for({k, v} <- pairs, do: [to_string(k), v])}
  defp s(pairs), do: %{"m" => for({k, v} <- pairs, do: [to_string(k), v])}
  defp query(resource, ops), do: %{"r" => resource, "ops" => ops}
  defp read(resource, ops), do: %{"op" => "read", "q" => query(resource, ops)}
  defp load(resource, load, ops \\ []), do: read(resource, ops ++ [["load", load]])
  defp filter(resource, expr), do: read(resource, [["filter", %{"e" => expr}]])
  defp count(path, filter), do: ["call", [], "count", [["ref", [], hd(path)]], [["query", ["kw", [["filter", filter]]]]]]
end

defmodule Q.Generate do
  @orders ~w(asc desc asc_nils_first asc_nils_last desc_nils_first desc_nils_last)

  # What can be read ---------------------------------------------------------------------------------

  # {name, type} of attributes, {name, type, arguments} of calculations and aggregates, and
  # {name, resource, :one | :many} of relationships
  # Without lateral joins, the original can not load relationships with a `through` path or
  # `parent(..)` in their filter
  @needs_lateral_join %{
    "Author" => ~w(post_comments post_tags first_post_comment popular_posts older_following younger post_comment_count),
    "Post" => ~w(own_comments same_score),
    "Comment" => ~w(post_author)
  }
  # The original ignores pages of relationships without attributes,
  # and pages of the ones with a limit go on after it
  @never_paged ~w(later_posts post_comments post_tags first_post_comment post_author younger same_score top_posts)

  def schema(resource) do
    schema = definition(resource)
    dropped = if Process.get(:mnesia), do: @needs_lateral_join[resource] || [], else: []
    keep = fn fields -> Enum.reject(fields, &(elem(&1, 0) in dropped)) end
    %{schema | relationships: keep.(schema.relationships), aggregates: keep.(schema.aggregates)}
  end

  def definition("Author") do
    %{
      attributes: [
        {"id", :int}, {"name", :name}, {"nick", :ci}, {"age", :int}, {"rating", :decimal},
        {"speed", :float}, {"born", :date}, {"active", :bool}, {"role", :role}, {"langs", :strings},
        {"profile", :profile}, {"homes", :profiles}, {"contact", :union}, {"big", :string}, {"mentor_id", :int}
      ],
      private: [{"secret", :string}],
      calculations: [
        {"shout", :name, []}, {"greeting", :name, [{"salute", :name}]}, {"age_plus", :int, [{"n", :int}]},
        {"post_total", :int, []}, {"published_total", :int, []}, {"score_ratio", :float, []},
        {"is_senior", :bool, []}, {"mentor_name", :name, []}, {"mentor_shout", :name, []},
        {"kind", :string, []}, {"upper", :module, [{"suffix", :name}]}, {"summary", :module, [{"salute", :name}]},
        {"best", :record, []}, {"best_title", :module, []}, {"above", :records, [{"min", :int}]}, {"unsortable", :int, []},
        {"unfilterable", :int, []}, {"mine", :bool, []}, {"scoped", :name, []}, {"older_than_mentor", :bool, []},
        {"has_liked", :bool, []}, {"stats", :map, []}, {"no_field", :int, []}
      ],
      aggregates: [
        {"post_count", :int}, {"published_count", :int}, {"scored_count", :int}, {"uniq_title_count", :int},
        {"total_score", :int}, {"total_views", :int}, {"avg_score", :float}, {"avg_price", :decimal},
        {"max_score", :int}, {"min_day", :date}, {"first_title", :title}, {"newest_score", :int},
        {"newest_known_score", :int}, {"titles", :strings}, {"scores", :ints}, {"uniq_scores", :ints},
        {"has_published", :bool}, {"comment_count", :int}, {"like_total", :int}, {"shown_comment_count", :int},
        {"max_comment_count", :int}, {"double_total", :int}, {"tag_count", :int},
        {"following_count", :int}, {"top_count", :int}, {"mentee_names", :strings}, {"post_comment_count", :int},
        {"published_read_count", :int}, {"same_age_count", :int},
        {"later_count", :int}, {"mention_count", :int}, {"last_posted_at", :datetime}, {"mentee_langs", :strings}, {"all_tags", :int}, {"first_tag", :string}, {"unsortable_count", :int},
        {"unfilterable_count", :int}
      ],
      relationships: [
        {"mentor", "Author", :one}, {"mentees", "Author", :many}, {"posts", "Post", :many},
        {"comments", "Comment", :many}, {"latest_post", "Post", :one}, {"best_post", "Post", :one},
        {"published_posts", "Post", :many}, {"top_posts", "Post", :many}, {"read_posts", "Post", :many},
        {"popular_posts", "Post", :many}, {"younger", "Author", :many}, {"post_comments", "Comment", :many},
        {"post_tags", "Tag", :many}, {"first_post_comment", "Comment", :one}, {"following", "Author", :many},
        {"followers", "Author", :many}, {"older_following", "Author", :many}, {"later_posts", "Post", :many},
        {"good_posts", "Post", :many}, {"ordered_posts", "Post", :many}, {"mentions", "Comment", :many},
        {"manual_posts", "Post", :many}
      ],
      actions: [{nil, []}, {"read", []}, {"seniors", []}]
    }
  end

  def definition("Post") do
    %{
      attributes: [
        {"id", :int}, {"title", :title}, {"body", :string}, {"score", :int}, {"views", :int},
        {"price", :decimal}, {"published", :bool}, {"status", :status}, {"posted_at", :datetime},
        {"day", :date}, {"meta", :map}, {"marks", :ints}, {"author_id", :int}, {"parent_post_id", :int}
      ],
      private: [{"internal", :int}],
      calculations: [
        {"double_score", :int, []}, {"label", :title, []}, {"score_above", :bool, [{"min", :int}]},
        {"author_greeting", :name, []}, {"worth", :decimal, []}
      ],
      aggregates: [
        {"comment_count", :int}, {"like_sum", :int}, {"first_comment_body", :string}, {"tag_names", :strings},
        {"has_comments", :bool}, {"item_count", :int}, {"author_name", :name}, {"author_shout", :name},
        {"author_post_count", :int}
      ],
      relationships: [
        {"author", "Author", :one}, {"parent_post", "Post", :one}, {"replies", "Post", :many},
        {"comments", "Comment", :many}, {"liked_comments", "Comment", :many}, {"first_comment", "Comment", :one},
        {"post_tags", "PostTag", :many}, {"items", "Item", :many}, {"tags", "Tag", :many},
        {"same_score", "Post", :many}, {"own_comments", "Comment", :many}
      ],
      actions: [
        {nil, []}, {"read", []}, {"published", []}, {"by_score", [{"min", :int}, {"max", :int}]},
        {"recent", [{"count", :int}]}, {"offset_page", []}, {"keyset_page", []}, {"any_page", []},
        {"required_page", []}, {"default_page", []}, {"stable_page", []}, {"by_title", [{"title", :title}]},
        {"by_hand", []}, {"mine", []}, {"limited", []}
      ]
    }
  end

  def definition("Comment") do
    %{
      attributes: [{"id", :int}, {"body", :string}, {"likes", :int}, {"hidden", :bool}, {"mention", :ci}, {"post_id", :int}, {"author_id", :int}],
      private: [],
      calculations: [{"loud", :string, []}, {"by_post_author", :bool, []}],
      aggregates: [{"post_title", :title}],
      relationships: [{"post", "Post", :one}, {"author", "Author", :one}, {"post_author", "Author", :one}, {"mentioned", "Author", :one}],
      actions: [{nil, []}, {"read", []}, {"visible", []}]
    }
  end

  def definition("Tag") do
    %{
      attributes: [{"id", :int}, {"name", :string}, {"color", :string}],
      private: [],
      calculations: [],
      aggregates: [{"post_count", :int}, {"score_sum", :int}],
      relationships: [{"posts", "Post", :many}],
      actions: [{nil, []}, {"read", []}]
    }
  end

  def definition("PostTag") do
    %{
      attributes: [{"post_id", :int}, {"tag_id", :int}, {"position", :int}],
      private: [],
      calculations: [],
      aggregates: [],
      relationships: [{"post", "Post", :one}, {"tag", "Tag", :one}],
      actions: [{nil, []}]
    }
  end

  def definition("Item") do
    %{
      attributes: [{"id", :int}, {"name", :string}, {"archived", :bool}, {"post_id", :int}],
      private: [],
      calculations: [],
      aggregates: [],
      relationships: [{"post", "Post", :one}],
      actions: [{nil, []}]
    }
  end

  def definition("Customer") do
    %{
      attributes: [{"id", :int}, {"org_id", :int}, {"name", :name}],
      private: [],
      calculations: [],
      aggregates: [{"ticket_count", :int}, {"all_ticket_count", :int}],
      relationships: [{"tickets", "Ticket", :many}],
      actions: [{nil, []}, {"read", []}]
    }
  end

  def definition("Ticket") do
    %{
      attributes: [{"id", :int}, {"org_id", :int}, {"subject", :string}, {"points", :int}, {"customer_id", :int}],
      private: [],
      calculations: [],
      aggregates: [],
      relationships: [{"customer", "Customer", :one}],
      actions: [{nil, []}, {"read", []}, {"everywhere", []}, {"bypass", []}, {"bypass_all", []}]
    }
  end

  def definition("Doc") do
    %{
      attributes: [{"id", :int}, {"name", :string}, {"size", :int}, {"author_id", :int}],
      private: [],
      calculations: [],
      aggregates: [{"sheet_count", :int}],
      relationships: [{"sheets", "Sheet", :many}, {"author", "Author", :one}],
      actions: [{nil, []}]
    }
  end

  def definition("Sheet") do
    %{
      attributes: [{"id", :int}, {"name", :string}, {"doc_id", :int}],
      private: [],
      calculations: [],
      aggregates: [],
      relationships: [{"doc", "Doc", :one}],
      actions: [{nil, []}]
    }
  end

  def primary_key("PostTag"), do: ["post_id", "tag_id"]
  def primary_key(_), do: ["id"]

  # Random choices -----------------------------------------------------------------------------------

  def chance(percent), do: :rand.uniform(100) <= percent
  def pick(list), do: Enum.at(list, :rand.uniform(length(list)) - 1)
  def int(range), do: Enum.random(range)
  def some(list, range), do: list |> Enum.shuffle() |> Enum.take(int(range))
  def a(name), do: %{"a" => name}
  def key(name, true), do: a(name)
  def key(name, false), do: name

  def weighted(choices) do
    at = :rand.uniform(choices |> Enum.map(&elem(&1, 0)) |> Enum.sum())

    Enum.reduce_while(choices, at, fn {weight, choice}, at ->
      if at <= weight, do: {:halt, choice}, else: {:cont, at - weight}
    end)
    |> then(&if is_function(&1), do: &1.(), else: &1)
  end

  def value(type) do
    if chance(6), do: nil, else: known_value(type)
  end

  def known_value(:int), do: pick([-4, 0, 1, 1, 2, 2, 3, 3, 4, 5, 7, 10, 10, 12, 25, 36, 41, 100])
  def known_value(:float), do: pick([-1.5, 0.0, 1.5, 2.0, 5.0, 10.25, 3])
  def known_value(:decimal), do: pick([%{"d" => "0"}, %{"d" => "1.5"}, %{"d" => "4.5"}, %{"d" => "3.25"}, %{"d" => "20"}, 1, "4.5", 2.25])
  def known_value(:name), do: pick(["Ada", "Bob", "Cid", "Dee", "Eve", "gus", "Kim", "x", "Ada!", ""])
  def known_value(:title), do: pick(["Alpha", "alpha", "Beta", "Gamma", "Zeta", "Eta", "nothing"])
  def known_value(:ci), do: pick(["ada", "ADA", "gus", "dee", %{"ci" => "EVE"}, "zoe"])
  def known_value(:string), do: pick(["nice", "ok", "red", "Art", "pen", "Broken", "One", "senior", "first", "", "r"])
  def known_value(:module), do: "ADA"
  def known_value(:bool), do: pick([true, false])
  def known_value(:date), do: %{"date" => pick(["1996-02-29", "2024-01-01", "2024-01-02", "1980-01-01", "2024-02-29"])}
  def known_value(:datetime), do: %{"dt" => pick(["2024-01-01T10:00:00Z", "2024-02-01T12:30:00Z", "2024-01-03T00:00:00Z"])}
  def known_value(:role), do: pick([a("admin"), a("writer"), "editor", a("editor")])
  def known_value(:status), do: pick([a("open"), a("draft"), "closed"])
  def known_value(:strings), do: pick([[], ["en"], ["en", "fr"], ["Alpha", "Beta"]])
  def known_value(:ints), do: pick([[], [1], [1, 2], [10, 3], [3]])
  def known_value(:profile), do: pick([%{"m" => [[a("city"), "London"], [a("level"), 3]]}, %{"m" => []}])
  def known_value(:map), do: pick([%{"m" => []}, %{"m" => [["k", 1]]}, %{"m" => [[a("k"), 1]]}])
  def known_value(:profiles), do: []
  def known_value(:union), do: "dee"
  def known_value(:record), do: nil
  def known_value(:records), do: []

  # Expressions --------------------------------------------------------------------------------------

  def fields(resource) do
    s = schema(resource)

    s.attributes ++
      Enum.flat_map(s.calculations, fn {name, type, args} -> if args == [], do: [{name, type}], else: [] end) ++
      s.aggregates
  end

  def scalar?(type), do: type not in [:strings, :ints, :profile, :profiles, :union, :map, :record, :records]

  def field(resource, types \\ nil) do
    choices =
      Enum.filter(fields(resource), fn {_, type} -> if types, do: type in types, else: scalar?(type) end)

    # Attributes are more likely, so that queries are not all about counts
    attributes = Enum.filter(schema(resource).attributes, &(&1 in choices))
    if choices == [], do: nil, else: pick(if attributes != [] and chance(55), do: attributes, else: choices)
  end

  def related(resource, depth), do: related(resource, depth, fn _ -> true end)

  def related(resource, depth, accept) do
    case Enum.filter(schema(resource).relationships, accept) do
      [] ->
        nil

      relationships ->
        {name, target, _} = pick(relationships)

        case depth > 1 and chance(35) and related(target, depth - 1, accept) do
          {path, target} -> {[name | path], target}
          _ -> {[name], target}
        end
    end
  end

  # A reference and its type. Inside of `exists`, only the first related record counts, which can be any
  # of them in Mnesia
  def ref(resource, depth) do
    accept = if Process.get(:mnesia), do: &(elem(&1, 2) == :one), else: fn _ -> true end

    case depth > 0 and chance(25) and related(resource, 2, accept) do
      {path, target} ->
        {name, type} = field(target)
        {["ref", path, name], type}

      _ ->
        {name, type} = field(resource)
        {["ref", [], name], type}
    end
  end

  # `parents` are the resources around this one, innermost first
  def condition(resource, parents, depth) do
    weighted([
      {40, fn -> comparison(resource, parents) end},
      {5, fn -> membership(resource) end},
      {7, fn -> with({ref, _} <- ref(resource, 1), do: ["call", [], "is_nil", [ref], []]) end},
      {4, fn -> with({ref, _} <- ref(resource, 1), do: ["not", ["call", [], "is_nil", [ref], []]]) end},
      {4, fn -> text_condition(resource) end},
      {if(depth > 0, do: 8, else: 0), fn -> ["and", condition(resource, parents, depth - 1), condition(resource, parents, depth - 1)] end},
      {if(depth > 0, do: 10, else: 0), fn -> ["or", condition(resource, parents, depth - 1), condition(resource, parents, depth - 1)] end},
      {if(depth > 0, do: 5, else: 0), fn -> ["not", condition(resource, parents, depth - 1)] end},
      {if(depth > 0, do: 10, else: 0), fn -> exists(resource, parents, depth) end},
      {if(depth > 0, do: 6, else: 0), fn -> aggregate_condition(resource, depth) end},
      {2, fn -> ["v", chance(60)] end},
      {if(resource == "Author", do: 4, else: 0),
       fn ->
         pick([
           ["op", "==", ["call", [], "greeting", [], [["salute", ["v", "Hi"]]]], ["v", "Hi Ada"]],
           ["op", ">", ["call", [], "age_plus", [], [["n", ["v", int(0..5)]]]], ["v", known_value(:int)]],
           ["op", "==", ["path", ["ref", [], "profile"], [a("city")]], ["v", "London"]],
           ["op", ">", ["path", ["ref", [], "profile"], [a("level")]], ["v", 1]],
           ["op", "in", ["v", "en"], ["ref", [], "langs"]]
         ])
       end},
      {if(resource == "Post", do: 3, else: 0),
       fn ->
         pick([
           ["call", [], "score_above", [], [["min", ["v", int(0..9)]]]],
           ["op", "==", ["call", ["author"], "greeting", [], [["salute", ["v", "Yo"]]]], ["v", "Yo Ada"]],
           ["op", "in", ["v", 1], ["ref", [], "marks"]]
         ])
       end}
    ])
  end

  defp comparison(resource, parents) do
    {left, type} = ref(resource, 1)

    right =
      case {parents, chance(25)} do
        {[parent | _], true} ->
          case parent_field(parent, type) do
            nil -> ["v", known_value(type)]
            {name, _} -> ["parent", ["ref", [], name]]
          end

        {_, true} ->
          case field(resource, [type]) do
            nil -> ["v", known_value(type)]
            {name, _} -> ["ref", [], name]
          end

        _ ->
          ["v", if(chance(4), do: nil, else: known_value(type))]
      end

    ["op", pick(~w(== == == != < > <= >=)), left, right]
  end

  defp parent_field(:unknown, _), do: nil

  defp parent_field({:attributes, resource}, type) do
    case Enum.filter(schema(resource).attributes, &(elem(&1, 1) == type)) do
      [] -> nil
      attributes -> pick(attributes)
    end
  end

  defp parent_field(resource, type), do: field(resource, [type])

  defp membership(resource) do
    {left, type} = ref(resource, 1)
    ["op", "in", left, ["v", for(_ <- 1..int(1..3), do: known_value(type))]]
  end

  defp text_condition(resource) do
    case field(resource, [:name, :title, :string]) do
      nil -> ["v", true]
      {name, _} -> ["call", [], "contains", [["ref", [], name], ["v", pick(["a", "e", "A", "i", ""])]], []]
    end
  end

  defp exists(resource, parents, depth) do
    case related(resource, 2) do
      nil ->
        ["v", true]

      {path, target} ->
        {at_path, path} = if length(path) > 1 and chance(25), do: Enum.split(path, 1), else: {[], path}

        parent =
          if at_path == [], do: resource, else: elem(Enum.find(relationships(resource), &(elem(&1, 0) == hd(at_path))), 1)

        if chance(12) do
          target = pick(~w(Author Post Tag))
          # The original does not load the calculations and aggregates that `parent(..)` refers to
          ["exists_in", target, condition(target, if(parents == [], do: [{:attributes, resource}], else: [:unknown]), depth - 1)]
        else
          # In an `exists` inside of another one, the original can not find what `parent(..)` refers to
          ["exists", at_path, path, condition(target, if(parents == [], do: [parent], else: [:unknown]), depth - 1)]
        end
    end
  end

  defp relationships(resource), do: schema(resource).relationships

  defp aggregate_condition(resource, depth) do
    case inline_aggregate(resource, depth) do
      nil -> ["v", true]
      {aggregate, type} -> ["op", pick(~w(== > < >=)), aggregate, ["v", known_value(type)]]
    end
  end

  # `parent(..)` in the filter of an aggregate over a relationship matches nothing in the original
  def inline_aggregate(resource, depth) do
    case related(resource, 2) do
      nil ->
        nil

      {path, target} ->
        {name, type} = field(target, [:int])
        # What is first is only known with a sort, which Mnesia needs
        kind = pick(if(Process.get(:mnesia), do: ~w(count count sum max min), else: ~w(count count sum max min first)))

        query =
          if chance(40), do: [["query", ["kw", [["filter", condition(target, [], depth - 1)]]]]], else: []

        named = if(kind == "count" and chance(60), do: [], else: [["field", ["v", a(name)]]]) ++ query
        {relationships, [last]} = Enum.split(path, -1)
        {["call", [], kind, [["ref", relationships, last]], named], type}
    end
  end

  # Filter statements --------------------------------------------------------------------------------

  def statement(resource, depth, atoms?) do
    count = weighted([{75, 1}, {20, 2}, {5, 3}])
    entries = for _ <- 1..count, do: statement_entry(resource, depth, atoms?)

    # The order of maps is arbitrary, and `nil and false` is not the same as `false and nil`
    case Enum.uniq_by(entries, &hd/1) do
      [entry] -> %{"m" => [entry]}
      [[%{"a" => _}, _] | _] = entries -> %{"k" => for([%{"a" => name}, value] <- entries, do: [name, value])}
      entries -> for entry <- entries, do: %{"m" => [entry]}
    end
  end

  # A statement about a single related record can not be made of `and`, `or` and `not` in the original
  defp related_statement(target, :one, depth, atoms?) do
    statement = statement(target, depth, atoms?)
    if JSON.encode!(statement) =~ ~r/^[^"]*"[mk]":\[\[(\{"a":)?"(and|or|not)"|\["(and|or|not)",/, do: related_statement(target, :one, depth, atoms?), else: statement
  end

  defp related_statement(target, :many, depth, atoms?), do: statement(target, depth, atoms?)

  defp statement_entry(resource, depth, atoms?) do
    weighted([
      {55,
       fn ->
         {name, type} = field(resource)
         [key(name, atoms?), predicate(type, atoms?)]
       end},
      {if(depth > 0, do: 20, else: 0),
       fn ->
         {name, target, cardinality} = pick(relationships(resource))
         [key(name, atoms?), related_statement(target, cardinality, depth - 1, atoms?)]
       end},
      {if(depth > 0, do: 12, else: 0),
       fn ->
         [key(pick(["and", "or", "or"]), atoms?), for(_ <- 1..int(1..3), do: statement(resource, depth - 1, atoms?))]
       end},
      {if(depth > 0, do: 6, else: 0), fn -> [key("not", atoms?), statement(resource, depth - 1, atoms?)] end},
      {if(resource == "Author", do: 6, else: 0),
       fn ->
         pick([
           [key("greeting", atoms?), %{"m" => [[key("input", atoms?), %{"m" => [[key("salute", atoms?), "Yo"]]}], [key("eq", atoms?), "Yo Ada"]]}],
           [key("age_plus", atoms?), %{"m" => [[key("input", atoms?), %{"m" => [[key("n", atoms?), 5]]}], [key("greater_than", atoms?), 40]]}],
           [key("age_plus", atoms?), %{"m" => [[key("greater_than", atoms?), 40]]}],
           [key("titles", atoms?), %{"m" => [[key("has", atoms?), "Alpha"]]}]
         ])
       end},
      {2,
       fn ->
         pick([
           [key("nothing", atoms?), 1],
           [key("id", atoms?), %{"m" => [[key("frobnicate", atoms?), 1]]}],
           [key("id", atoms?), "abc"],
           [key("id", atoms?), %{"m" => [[key("greater_than", atoms?), "abc"]]}],
           [key("id", atoms?), %{"m" => [[key("in", atoms?), 3]]}]
         ])
       end}
    ])
  end

  defp predicate(type, atoms?) do
    weighted([
      {25, fn -> known_value(type) end},
      {3, nil},
      {50,
       fn ->
         operator =
           pick(~w(eq equals not_eq not_equals gt greater_than lt less_than gte greater_than_or_equal lte less_than_or_equal))

         %{"m" => [[key(operator, atoms?), known_value(type)]]}
       end},
      {12, fn -> %{"m" => [[key("in", atoms?), for(_ <- 1..int(1..3), do: known_value(type))]]} end},
      {10, fn -> %{"m" => [[key("is_nil", atoms?), pick([true, false])]]} end},
      {if(type in [:name, :title, :string, :ci], do: 10, else: 0), fn -> %{"m" => [[key("contains", atoms?), "a"]]} end}
    ])
  end

  # Sorts --------------------------------------------------------------------------------------------

  def sort(resource, range \\ 1..3) do
    for _ <- 1..int(range)//1, do: sort_item(resource)
  end

  defp sort_item(resource) do
    order = if chance(30), do: nil, else: pick(@orders)

    weighted([
      {80, fn -> [elem(field(resource), 0), order] end},
      {6,
       fn ->
         case related(resource, 2, &(elem(&1, 2) == :one)) do
           nil -> [elem(field(resource), 0), order]
           {path, target} -> [Enum.join(path ++ [related_sort_field(target)], "."), order]
         end
       end},
      {if(resource == "Author", do: 8, else: 0),
       fn -> [%{"calc" => "greeting", "args" => %{"m" => [[a("salute"), known_value(:name)]]}}, order || "asc"] end},
      {6,
       fn ->
         case field(resource, [:int]) do
           nil -> ["id", order]
           {name, _} -> [%{"expr" => ["op", pick(~w(+ - *)), ["ref", [], name], ["v", 2]], "type" => "integer"}, order]
         end
       end},
      {1, fn -> [pick(~w(nothing profile posts.id)), order] end}
    ])
  end

  # The average of decimals is not a float, which its type says. That only is an error when a second
  # sort is evaluated, which the original does where the first one is equal
  defp related_sort_field(resource) do
    case field(resource) do
      {"avg_price", _} -> "id"
      {name, _} -> name
    end
  end

  # With the primary key at the end, so that there is one order
  def total_sort(resource) do
    sort(resource, 0..2) ++ for(name <- primary_key(resource), do: [name, pick([nil, "asc", "desc"])])
  end

  def sort_input(resource) do
    names = for _ <- 1..int(1..3), do: pick(["", "", "-", "+", "++", "--"]) <> sort_input_field(resource)
    if chance(80), do: Enum.join(names, ","), else: names
  end

  defp sort_input_field(resource) do
    case chance(15) and related(resource, 2, &(elem(&1, 2) == :one)) do
      {path, target} -> Enum.join(path ++ [related_sort_field(target)], ".")
      _ -> if chance(3), do: pick(~w(nothing secret internal)), else: elem(field(resource), 0)
    end
  end

  # Loads --------------------------------------------------------------------------------------------

  def load(resource, depth, total?) do
    s = schema(resource)

    choices =
      Enum.map(s.attributes ++ s.aggregates, &elem(&1, 0)) ++
        Enum.map(s.calculations, &{:calculation, &1}) ++
        List.duplicate(:relationship, if(depth > 0, do: 18, else: 0))

    # Filters and sorts by the counts use another read action in the original
    choices = if resource == "Author", do: ["read_count", "good_count", {:embedded, "profile"}, {:embedded, "homes"} | choices], else: choices

    for choice <- some(choices, 1..4) do
      case choice do
        :relationship -> relationship_load(resource, depth, total?)
        {:calculation, calculation} -> calculation_load(calculation, depth, total?)
        {:embedded, name} -> [name, %{"load" => ["label"]}]
        name -> name
      end
    end
    |> Enum.uniq_by(fn
      [name | _] -> name
      name -> name
    end)
  end

  defp calculation_load({name, type, args}, depth, total?) do
    values = for {arg, type} <- args, arg == "n" or chance(60), do: [a(arg), known_value(type)]
    nested = if type in [:record, :records] and depth > 0 and chance(60), do: load("Post", depth - 1, total?)

    cond do
      nested && args == [] -> [name, %{"args" => %{"m" => []}, "load" => nested}]
      nested -> [name, %{"args" => %{"m" => values}, "load" => nested}]
      args == [] or (values == [] and chance(50)) -> name
      true -> [name, %{"args" => %{"m" => values}}]
    end
  end

  defp relationship_load(resource, depth, total?) do
    {name, target, _} = pick(relationships(resource))

    weighted([
      {25, name},
      {25, fn -> [name, %{"load" => load(target, depth - 1, total?)}] end},
      {50,
       fn ->
         # Without lateral joins, records without related ones have a list instead of a page
         paged? = name not in @never_paged and not total? and chance(20)

         # `parent(..)` in the filter of a count matches nothing in the original
         query =
           if paged? do
             query(target, depth - 1, [], total?) |> Map.update!("ops", &(without(&1, ~w(page limit offset)) ++ [["page", page()]]))
           else
             query(target, depth - 1, [resource], total?) |> Map.update!("ops", &without(&1, ["page"]))
           end

         # What the module of a relationship raises has no path, and records without related ones have no
         # page of an action by hand
         query = if name == "manual_posts" or (paged? and query["a"] == "by_hand"), do: Map.drop(query, ["a", "args"]), else: query
         # Without lateral joins, limits apply to the related records of all records in the original
         many_to_many? = {resource, name} in [{"Post", "tags"}, {"Tag", "posts"}, {"Author", "following"}, {"Author", "followers"}]
         query = if total? and many_to_many?, do: without_limits(query), else: query
         [name, %{"q" => query}]
       end}
    ])
  end

  defp without_limits(query) do
    query = if query["a"] in ~w(limited recent), do: Map.drop(query, ["a", "args"]), else: query
    Map.update!(query, "ops", &without(&1, ~w(limit offset)))
  end

  # Queries ------------------------------------------------------------------------------------------

  def query(resource, depth, parents, total?) do
    {action, arguments} = if chance(75), do: {nil, []}, else: pick(schema(resource).actions)
    values = for {name, type} <- arguments, name != "max" or chance(40), do: [a(name), known_value(type)]

    ops =
      Enum.concat([
        maybe(35, fn -> [["filter", %{"e" => condition(resource, parents, 2)}]] end),
        maybe(12, fn -> [["filter", statement(resource, 2, true)]] end),
        maybe(12, fn -> [["filter_input", statement(resource, 2, false)]] end),
        maybe(if(total?, do: 1, else: 6), fn -> distinct(resource, total?) end),
        if(total?, do: [["sort", total_sort(resource)]], else: maybe(45, fn -> [["sort", sort(resource)]] end)),
        if(total?, do: [], else: maybe(12, fn -> [["sort_input", sort_input(resource)]] end)),
        maybe(20, fn -> [["limit", int(0..5)]] end),
        maybe(12, fn -> [["offset", int(0..4)]] end),
        maybe(12, fn -> select(resource) end),
        if(depth > 0, do: maybe(45, fn -> [["load", load(resource, depth, total?)]] end), else: []),
        if(depth > 0, do: maybe(5, fn -> [["load", load(resource, depth, total?)]] end), else: []),
        maybe(if(resource == "Author", do: 5, else: 0), fn -> [["load_as", pick(~w(greeting age_plus shout upper)), pick([a("other_name"), "other name"]), %{"m" => [[a("n"), 1]]}]] end),
        maybe(8, fn -> [ad_hoc_aggregate(resource, total?)] end),
        maybe(6, fn -> [ad_hoc_calculation(resource)] end),
        maybe(10, fn -> [["page", page()]] end)
      ])

    ops = if Enum.any?(ops, &(hd(&1) == "page")), do: without(ops, ~w(limit offset)), else: ops
    ops = one_view_of_related(resource, ops)

    %{"r" => resource, "ops" => ops}
    |> Map.merge(if action, do: %{"a" => action, "args" => %{"m" => values}}, else: %{})
  end

  # In the original, `exists(posts, ..)` only sees the post that a statement about `posts` looks at
  defp one_view_of_related(resource, ops) do
    {statements, others} = Enum.split_with(ops, &match?([filter, %{"m" => _}] when filter in ~w(filter filter_input), &1))
    many = for {name, _, :many} <- schema(resource).relationships, do: name
    both? = Enum.any?(many, &(&1 in names(statements) and &1 in names(for ["filter", expr] <- others, do: expr)))
    if both?, do: others, else: ops
  end

  defp names(%{} = map), do: map |> Map.values() |> names()
  defp names(list) when is_list(list), do: Enum.flat_map(list, &names/1)
  defp names(name), do: [name]

  defp without(ops, names), do: Enum.reject(ops, &(hd(&1) in names))

  # The limit and offset of a query work differently together with pages, see `docs/porting.md`
  defp paged_like_original(%{"q" => %{"ops" => ops}} = request) do
    drop =
      cond do
        # This action removes records after the limit was applied
        request["op"] == "stream" and request["q"]["a"] == "by_hand" -> ~w(limit offset)
        request["op"] == "stream" and request["opts"]["stream_with"] != "full_read" -> ~w(offset)
        request["opts"]["page"] || request["read_opts"] || request["q"]["a"] in ~w(offset_page keyset_page any_page required_page default_page stable_page) -> ~w(limit offset)
        true -> []
      end

    put_in(request, ["q", "ops"], without(ops, drop))
  end

  defp paged_like_original(request), do: request

  defp maybe(percent, fun), do: if(chance(percent), do: fun.(), else: [])

  defp distinct(resource, total?) do
    sort = if total?, do: total_sort(resource), else: sort(resource)
    ops = [["distinct", sort(resource, 1..2)]] ++ if(total? or chance(50), do: [["distinct_sort", sort]], else: [])
    # The original does not know the actor and the context here
    if inspect(ops, limit: :infinity) =~ ~r/mine|scoped/, do: [], else: ops
  end

  defp select(resource) do
    names = Enum.map(schema(resource).attributes, &elem(&1, 0))
    [[pick(~w(select select select_only ensure_selected deselect)), some(names, 1..3)]]
  end

  def page do
    limit = if chance(85), do: [["limit", int(1..4)]], else: []
    offset = if chance(30), do: [["offset", int(0..5)]], else: []
    count = if chance(40), do: [["count", chance(85)]], else: []
    if chance(3), do: false, else: %{"k" => limit ++ offset ++ count}
  end

  def ad_hoc_aggregate(resource, total?) do
    kind = pick(~w(count count sum avg min max first list exists))
    name = pick([a("extra"), "extra", a("other")])

    {target, path} =
      case chance(85) and related(resource, 2) do
        {path, target} -> {target, path}
        _ -> with target <- pick(~w(Author Post Tag)), do: {target, target}
      end

    types =
      case kind do
        kind when kind in ~w(sum avg) -> [:int]
        _ -> nil
      end

    # Mnesia does not load the field of an unrelated resource in the original
    {field, _} = if is_binary(path), do: aggregated_field(target, types), else: field(target, types)
    # Without options, the original uses the primary read action instead of the one of the relationship
    options? = total? or (is_list(path) and List.last(path) in ~w(read_posts good_posts))

    opts =
      %{}
      |> put(kind not in ~w(count exists) or chance(30), "field", field)
      # The original ignores these options for unrelated resources
      |> put(is_list(path) and chance(20), "uniq?", true)
      |> put(is_list(path) and chance(20), "include_nil?", true)
      |> put(chance(10), "default", 7)
      |> put(
        chance(50) or options?,
        "query",
        %{}
        |> put(chance(60) or options?, "filter", %{"e" => condition(target, if(is_binary(path), do: [{:attributes, resource}], else: []), 1)})
        |> put(total?, "sort", total? && total_sort(target))
        |> put(not total? and chance(40), "sort", sort(target))
      )
      |> put(
        # The original ignores the one for the last relationship
        is_list(path) and length(path) > 1 and chance(40),
        "join_filters",
        is_list(path) && [[Enum.take(path, 1), %{"e" => condition(path_target(resource, hd(path)), [resource], 1)}]]
      )

    ["aggregate", name, kind, path, opts]
  end

  defp put(map, condition, key, value), do: if(condition, do: Map.put(map, key, value), else: map)
  defp path_target(resource, name), do: elem(Enum.find(relationships(resource), &(elem(&1, 0) == name)), 1)

  defp ad_hoc_calculation(resource) do
    {expr, type} =
      weighted([
        {5,
         fn ->
           case field(resource, [:int]) do
             nil -> {["v", 1], "integer"}
             {name, _} -> {["op", pick(~w(+ - *)), ["ref", [], name], ["v", int(1..3)]], "integer"}
           end
         end},
        {3, fn -> {condition(resource, [], 1), "boolean"} end},
        {2,
         fn ->
           case inline_aggregate(resource, 1) do
             nil -> {["v", 1], "integer"}
             {aggregate, _} -> {aggregate, "integer"}
           end
         end}
      ])

    ["calculate", pick([a("extra_calc"), "extra_calc"]), type, expr]
  end

  # Requests -----------------------------------------------------------------------------------------

  def request do
    resource = pick(~w(Author Author Author Author Post Post Post Post Post Comment Comment Tag PostTag Item))
    mnesia? = chance(25) and Process.get(:kind) != :tenants
    Process.put(:mnesia, mnesia?)

    kinds = [
      read: {45, fn -> %{"op" => "read", "q" => query(resource, 2, [], mnesia?)} |> with_opts(read_opts()) end},
      pages: {12, fn -> pages(mnesia?) end},
      loads: {8, fn -> loads(resource, mnesia?) end},
      aggregates: {10, fn -> aggregates(resource, mnesia?) end},
      statements: {4, fn -> statements(resource) end},
      get: {4, fn -> get(resource) end},
      one: {4, fn -> %{"op" => pick(~w(read_one read_first)), "q" => query(resource, 1, [], mnesia?)} |> with_opts(%{}) end},
      stream: {4, fn -> stream(resource, mnesia?) end},
      combinations: {if(mnesia?, do: 1, else: 5), fn -> combinations(mnesia?) end},
      calculate: {3, fn -> calculate() end},
      tenants: {if(mnesia?, do: 0, else: 7), fn -> tenants() end}
    ]

    request =
      case Process.get(:kind) do
        nil -> kinds |> Keyword.values() |> weighted()
        kind -> elem(kinds[kind], 1).()
      end

    request = request |> paged_like_original() |> with_actor()
    if mnesia?, do: Map.put(request, "layer", "mnesia"), else: request
  end

  # Who reads, and the context for `scoped`
  defp with_actor(%{"q" => _} = request) do
    actor = %{"m" => [[a("id"), int(1..4)]]}
    request = if chance(20), do: Map.update(request, "opts", %{"actor" => actor}, &Map.put(&1, "actor", actor)), else: request
    if chance(15), do: update_in(request, ["q", "ops"], &[["context", %{"m" => [[a("suffix"), "?"]]}] | &1]), else: request
  end

  defp with_actor(request), do: request

  defp with_opts(request, opts) when opts == %{}, do: request
  defp with_opts(request, opts), do: Map.put(request, "opts", opts)

  defp read_opts, do: %{} |> put(chance(10), "page", page()) |> put(chance(5), "authorize?", false)

  defp pages(total?) do
    action = pick(["read", "offset_page", "keyset_page", "any_page", "required_page", "default_page", "stable_page"])
    query = query("Post", 1, [], total?)
    page = page()
    first = if page != false and page["k"] == [] and action == "read", do: %{"k" => [["limit", 3]]}, else: page

    query =
      query
      |> Map.merge(%{"a" => action, "args" => %{"m" => []}})
      |> Map.update!("ops", &without(&1, if(action == "stable_page", do: ~w(page select select_only deselect ensure_selected), else: ["page"])))

    requests = for _ <- 1..int(1..5), do: pick(["next", "next", "next", "prev", "prev", "first", "last", "self", int(1..3)])
    %{"op" => "read", "q" => query, "pages" => requests, "opts" => %{"page" => first}}
  end

  # Several statements, whose result depends on the order when something is `nil`
  defp statements(resource) do
    key = primary_key(resource)
    ops = for _ <- 1..int(1..3), do: [["filter", statement(resource, 2, true)], ["filter_input", statement(resource, 2, false)]] |> pick()
    %{"op" => "read", "q" => %{"r" => resource, "ops" => ops ++ [["sort", Enum.map(key, &[&1, nil])], ["select", key]]}}
  end

  defp loads(resource, total?) do
    source = query(resource, 1, [], total?) |> Map.update!("ops", fn ops -> Enum.filter(ops, &(hd(&1) in ~w(load select sort limit filter))) end)

    %{"op" => "load", "q" => source, "load" => load(resource, 2, total?)}
    |> put(chance(20), "one", true)
    |> put(chance(15), "load_query", query(resource, 2, [], total?))
    |> put(chance(15) and resource in ~w(Post Comment Tag), "read_opts", %{"page" => %{"k" => [["limit", 4]]}})
    |> with_opts(%{} |> put(chance(35), "lazy?", true) |> put(chance(20), "reuse_values?", true) |> put(chance(20), "strict?", true))
  end

  # Mnesia can only aggregate attributes in the original
  defp aggregated_field(resource, types) do
    if Process.get(:mnesia) do
      case Enum.filter(schema(resource).attributes, fn {_, type} -> if types, do: type in types, else: scalar?(type) end) do
        [] -> nil
        attributes -> pick(attributes)
      end
    else
      field(resource, types)
    end
  end

  defp aggregates(resource, total?) do
    query = query(resource, 1, [], total?)

    weighted([
      {3, fn -> %{"op" => "count", "q" => query} |> with_opts(%{} |> put(chance(30), "field", elem(aggregated_field(resource, nil), 0)) |> put(chance(20), "uniq?", true)) end},
      {1, fn -> %{"op" => "exists", "q" => query} end},
      {5,
       fn ->
         op = pick(~w(first sum list max min avg))
         types = if op in ~w(sum avg), do: [:int, :decimal, :float], else: nil

         case aggregated_field(resource, types) do
           nil -> %{"op" => "count", "q" => query}
           # The original looks for its value in a field
           {"no_field", _} when op in ~w(first list) -> %{"op" => "exists", "q" => query}
           {name, _} -> %{"op" => op, "q" => query, "field" => name}
         end
         |> with_opts(
           %{}
           |> put(op == "list" and chance(30), "include_nil?", true)
           |> put(op == "list" and chance(30), "uniq?", true)
           |> put(op != "list" and chance(10), "default", 5)
         )
       end},
      {2,
       fn ->
         aggregates =
           for index <- 1..int(1..3) do
             kind = pick(~w(count sum avg min max first list exists))
             {field, _} = aggregated_field(resource, if(kind in ~w(sum avg), do: [:int, :float], else: nil)) || {"id", :int}

             opts =
               %{}
               |> put(kind not in ~w(count exists) or chance(30), "field", field)
               |> put(chance(20), "uniq?", true)
               |> put(chance(20), "include_nil?", true)
               |> put(chance(50), "query", %{} |> put(chance(70), "filter", %{"e" => condition(resource, [], 1)}) |> put(total?, "sort", total? && total_sort(resource)))

             ["agg#{index}", kind, opts]
           end

         %{"op" => "aggregate", "q" => query, "aggregates" => aggregates}
       end}
    ])
  end

  defp get(resource) do
    id =
      weighted([
        {5, fn -> known_value(:int) end},
        {1, "abc"},
        {1, nil},
        {2, fn -> %{"m" => for(name <- primary_key(resource), do: [a(name), known_value(:int)])} end},
        {2, fn -> %{"k" => for(name <- primary_key(resource), do: [name, known_value(:int)])} end},
        {2, fn -> %{"m" => [[a("name"), known_value(:name)]]} end},
        {1, fn -> %{"m" => [[a("nick"), known_value(:ci)], [a("age"), known_value(:int)]]} end},
        {1, fn -> %{"m" => [[a("title"), known_value(:title)], [a("author_id"), known_value(:int)]]} end},
        {1, fn -> %{"m" => [["id", known_value(:int)]]} end},
        {1, fn -> %{"m" => [[a("name"), known_value(:name)], [a("id"), known_value(:int)]]} end}
      ])

    %{"op" => "get", "r" => resource, "id" => id}
    |> with_opts(
      %{}
      |> put(chance(50), "load", load(resource, 1, true))
      |> put(chance(40), pick(~w(error? not_found_error?)), chance(50))
    )
  end

  defp stream(resource, total?) do
    # A stream that is not read does not tell that its query is wrong
    opts =
      %{"batch_size" => int(1..4)}
      |> put(chance(50), "stream_with", pick(~w(keyset offset full_read)))
      |> put(chance(40), "allow_stream_with", pick(~w(keyset offset full_read)))

    query = query(resource, 1, [], total?)
    # The original can not go through a page
    query = if opts["stream_with"] == "full_read" or opts["allow_stream_with"] == "full_read", do: Map.update!(query, "ops", &without(&1, ["page"])), else: query
    %{"op" => "stream", "q" => Map.update!(query, "ops", &(&1 -- [["limit", 0]])), "opts" => opts}
  end

  defp combinations(total?) do
    resource = pick(~w(Post Post Author Comment))
    calculations? = chance(30)

    parts =
      for index <- 0..int(1..3) do
        type = if index == 0, do: "base", else: pick(~w(union union union_all except intersect))
        limit? = chance(30)

        %{"type" => type}
        |> put(chance(85), "filter", %{"e" => condition(resource, [], 1)})
        |> put(limit?, "limit", int(1..4))
        |> put(limit? and chance(40), "offset", int(0..2))
        |> put(limit? or chance(20), "sort", total_sort(resource))
        |> put(calculations?, "calculations", [["part", "integer", pick([["v", index], ["op", "+", ["ref", [], "id"], ["v", index]]])]])
      end

    ops =
      [["combination_of", parts]] ++
        if(total? or chance(60),
          do: [["sort", if(calculations? and chance(60), do: [[%{"expr" => ["combinations", "part"], "type" => "integer"}, pick(@orders)]], else: []) ++ total_sort(resource)]],
          else: []
        ) ++
        maybe(25, fn -> [["filter", %{"e" => condition(resource, [], 1)}]] end) ++
        maybe(20, fn -> [["limit", int(1..5)]] end) ++
        maybe(20, fn -> [["offset", int(0..3)]] end) ++
        maybe(30, fn -> [["load", load(resource, 1, true)]] end) ++
        maybe(20, fn -> [["distinct", [[elem(field(resource), 0), nil]]]] end) ++
        if(calculations? and chance(40), do: [["calculate", "part", "integer", ["combinations", "part"]]], else: [])

    query = %{"r" => resource, "ops" => ops}

    weighted([
      {8, fn -> %{"op" => "read", "q" => query} end},
      {1, fn -> %{"op" => "read", "q" => query, "opts" => %{"page" => page()}} end}
    ])
  end

  defp calculate do
    resource = pick(~w(Author Author Post))
    {name, _, args} = pick(schema(resource).calculations)
    # Without a record, the original misses the calculations that the first one refers to, and compares
    # with the placeholder of the relationship that is not loaded in the second one
    record? = name in ~w(kind older_than_mentor) or chance(65)
    values = for {arg, type} <- args, chance(80), do: [a(arg), value(type)]
    refs = for {name, type} when name != "id" <- some(schema(resource).attributes, 1..4), do: [a(name), value(type)]

    %{"op" => "calculate", "r" => resource, "calculation" => name}
    |> put(record?, "id", pick([1, 2, 3, 4]))
    |> with_opts(%{} |> put(values != [], "args", %{"m" => values}) |> put(chance(40), "refs", %{"m" => refs}))
  end

  # Mnesia forgets the tenant when it filters and sorts in the original
  defp tenants do
    resource = pick(~w(Customer Ticket Ticket Doc Sheet))
    query = query(resource, 2, [], false)
    tenant = if resource in ~w(Doc Sheet), do: pick(["acme", "zeta", "other", nil]), else: pick([1, 1, 2, 2, 3, nil])
    # Without a tenant, it depends on the order in which things are evaluated which one misses it
    query =
      if tenant do
        query
      else
        ops = for [op, arg] <- query["ops"], op in ~w(load limit select page), do: [op, if(op == "load", do: Enum.map(arg, &hd(List.wrap(&1))), else: arg)]
        %{query | "ops" => ops}
      end
    # The original only evaluates the second field to sort by where the first one is equal, and only
    # then misses the tenant
    ops = Enum.map(query["ops"], fn
      [sort, items] when sort in ~w(sort sort_input) and is_list(items) -> [sort, Enum.take(items, 1)]
      ["sort_input", text] -> ["sort_input", text |> String.split(",") |> hd()]
      op -> op
    end)

    query = %{query | "ops" => ops}
    ops = if tenant && chance(50), do: [["tenant", tenant] | query["ops"]], else: query["ops"]

    %{"op" => pick(~w(read read read count)), "q" => %{query | "ops" => ops}}
    |> with_opts(%{} |> put(tenant != nil and ops == query["ops"], "tenant", tenant))
  end
end

[seed, count, seeds, requests | kind] = System.argv()
seed = String.to_integer(seed)
:rand.seed(:exsss, {seed, seed, seed})
File.write!(seeds, JSON.encode!(Q.Seeds.all()))
# Only one kind of requests, such as `tenants`
Process.put(:kind, if(kind != [], do: String.to_existing_atom(hd(kind))))
cases = Q.Cases.all()
random = for _ <- 1..String.to_integer(count), do: Q.Generate.request()
File.write!(requests, for(request <- cases ++ random, do: [JSON.encode!(request), "\n"]))
