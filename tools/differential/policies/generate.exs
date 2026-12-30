# Writes random cases: `mix run generate.exs <seed> <how many> cases.jsonl [feature]`. With `manual`, policies
# of every access type often have checks that can only be decided by looking at the records. The other features
# are in `features.exs`.
[seed, count, output | kind] = System.argv()
[seed, count] = Enum.map([seed, count], &String.to_integer/1)

defmodule Gen do
  def int(from, to), do: from + :rand.uniform(to - from + 1) - 1
  def pick(list), do: Enum.random(list)
  def chance(percent), do: :rand.uniform(100) <= percent
  def maybe(percent, fun), do: if(chance(percent), do: fun.())
  def times(from, to, fun) do
    case int(from, to) do
      0 -> []
      n -> Enum.map(1..n, fn _ -> fun.() end)
    end
  end
  # Weighted choice of a function.
  def one(options) do
    total = options |> Enum.map(&elem(&1, 0)) |> Enum.sum()
    choose(options, :rand.uniform(total))
  end
  defp choose([{weight, fun} | rest], n), do: if(n <= weight, do: fun.(), else: choose(rest, n - weight))
  def compact(map), do: Map.reject(map, fn {_, v} -> is_nil(v) end)
  def a(name), do: %{"a" => name}

  # -------------------------------------------------------------------------------- The schema

  @text %{"name" => "User", "title" => "Post", "body" => "Comment"}
  def names, do: ~w(User Post Comment Tag PostTag)
  def strings("User"), do: ~w(name secret private_note)
  def strings("Post"), do: ~w(title secret private_note)
  def strings("Comment"), do: ~w(body secret)
  def strings("Tag"), do: ~w(name secret)
  def strings("PostTag"), do: []
  def integers("PostTag"), do: ~w(post_id tag_id)
  def integers("Tag"), do: ~w(id score)
  def integers("User"), do: ~w(id score manager_id)
  def integers("Post"), do: ~w(id score owner_id editor_id)
  def integers("Comment"), do: ~w(id score post_id author_id)
  def to_one("User"), do: [{"manager", "User"}]
  def to_one("Post"), do: [{"owner", "User"}, {"editor", "User"}]
  def to_one("Comment"), do: [{"post", "Post"}, {"author", "User"}]
  def to_one("Tag"), do: []
  def to_one("PostTag"), do: [{"post", "Post"}, {"tag", "Tag"}]
  def to_many("User"), do: [{"posts", "Post"}, {"comments", "Comment"}, {"reports", "User"}]
  def to_many("Post"), do: [{"comments", "Comment"}, {"tags", "Tag"}, {"post_tags", "PostTag"}]
  def to_many("Tag"), do: [{"post_tags", "PostTag"}]
  def to_many(_), do: []
  def to_user("User"), do: ["manager"]
  def to_user("Post"), do: ["owner", "editor"]
  def to_user("Comment"), do: ["author"]
  def to_user(_), do: []
  def numbers("User"), do: ~w(score_twice post_count post_scores)
  def numbers("Post"), do: ~w(score_twice comment_count comment_scores)
  def numbers(_), do: []
  def texts("User"), do: ~w(upper_secret first_secret)
  def texts("Post"), do: ~w(upper_secret owner_name first_secret)
  def texts(_), do: []
  def booleans("Post"), do: ~w(has_comments)
  def booleans(_), do: []
  def status?(resource), do: resource in ~w(Post Comment)

  def attributes(resource),
    do: Enum.uniq(strings(resource) ++ integers(resource) ++ if(status?(resource), do: ["status"], else: []) ++ if(resource == "User", do: ["role"], else: []))
  def computed(resource), do: numbers(resource) ++ texts(resource) ++ booleans(resource)
  def fields(resource), do: attributes(resource) ++ computed(resource)
  def key("PostTag"), do: ~w(post_id tag_id)
  def key(_), do: ["id"]
  def relationships(resource), do: to_one(resource) ++ to_many(resource)

  # ------------------------------------------------------------------------------- Expressions

  def text, do: pick(~w(a b c ab))
  def role, do: a(pick(~w(admin user guest)))
  def status, do: a(pick(~w(draft open closed)))
  def comparison, do: pick(~w(== == == != > >= < <=))

  def expr(resource, depth \\ 2, opts \\ []) do
    related = if depth > 0, do: 1, else: 0
    one([
      {6, fn -> [comparison(), ["ref", pick(integers(resource))], int(0, 4)] end},
      {4, fn -> [pick(~w(== !=)), ["ref", pick(integers(resource))], ["actor", pick(~w(id id score org_id manager_id))]] end},
      {if(strings(resource) == [], do: 0, else: 3), fn -> [pick(~w(== != in)), ["ref", pick(strings(resource))], text()] |> fix_in() end},
      {if(status?(resource), do: 3, else: 0), fn -> [pick(~w(== !=)), ["ref", "status"], status()] end},
      {2, fn -> ["==", ["actor", "role"], role()] end},
      {1, fn -> ["is_nil", pick(attributes(resource))] |> then(fn [_, f] -> ["call", "is_nil", ["ref", f]] end) end},
      {1, fn -> ["==", ["context", "flag"], true] end},
      {if(opts[:args], do: 2, else: 0), fn -> ["==", ["ref", pick(integers(resource))], ["arg", pick(~w(score min))]] end},
      {related * if(numbers(resource) == [], do: 0, else: 2), fn -> [comparison(), ["ref", pick(numbers(resource))], int(0, 3)] end},
      {related * if(to_one(resource) == [], do: 0, else: 3), fn ->
        {name, to} = pick(to_one(resource))
        [comparison(), ["ref", [name], pick(integers(to))], pick([int(0, 4), ["actor", "id"]])]
      end},
      {related * 3 * length(Enum.take(relationships(resource), 1)), fn ->
        {name, to} = pick(relationships(resource))
        ["exists", [name], if(chance(15), do: ["val", true], else: expr(to, depth - 1, opts))]
      end},
      {related * if(to_many(resource) == [], do: 0, else: 1), fn ->
        {name, to} = pick(to_many(resource))
        [comparison(), ["agg", "count", [name], compact(%{"filter" => maybe(50, fn -> expr(to, 0) end)})], int(0, 2)]
      end},
      {related, fn -> ["exists_in", "User", ["==", ["ref", pick(~w(id score))], ["parent", ["ref", hd(integers(resource))]]]] end},
      {related * 3, fn -> [pick(~w(and or)), expr(resource, depth - 1, opts), expr(resource, depth - 1, opts)] end},
      {related * 2, fn -> ["not", expr(resource, depth - 1, opts)] end}
    ])
  end
  defp fix_in(["in", ref, value]), do: ["in", ref, %{"l" => [value, text()]}]
  defp fix_in(expr), do: expr

  # ------------------------------------------------------------------------------------ Checks

  def check(resource, opts) do
    if Process.get(:manual) && !opts[:field], do: manual_check(resource, opts), else: any_check(resource, opts)
  end
  # Mostly what a manual check can be mixed up with.
  defp manual_check(resource, _) do
    one([
      {5, fn -> %{"c" => "sees", "k" => pick(integers(resource)), "min" => int(1, 4), "strict" => a("unknown")} end},
      {1, fn -> %{"c" => "sees_later", "k" => pick(integers(resource)), "min" => int(1, 4)} end},
      {6, fn -> %{"c" => "expr", "e" => known_expr(resource)} end},
      {1, fn -> %{"c" => "actor_attribute_equals", "k" => "role", "v" => role()} end},
      {1, fn -> %{"c" => pick(~w(always never))} end},
      {1, fn -> %{"c" => "action_type", "v" => Enum.take_random(~w(read create update destroy action), int(1, 3))} end},
      {1, fn -> %{"c" => pick(~w(actor_present actor_absent))} end}
    ])
  end
  # It is never `nil`, which is neither what a filter nor what its negation matches.
  defp known_expr(resource) do
    one([
      {6, fn -> [comparison(), ["ref", pick(integers(resource))], int(0, 4)] end},
      {2, fn -> [pick(~w(== !=)), ["ref", pick(integers(resource))], ["actor", "id"]] end},
      {if(strings(resource) == [], do: 0, else: 2), fn -> ["not", ["is_nil", pick(strings(resource))] |> then(fn [_, f] -> ["call", "is_nil", ["ref", f]] end)] end},
      {1, fn -> [pick(~w(and or)), known_expr(resource), known_expr(resource)] end}
    ])
  end
  defp any_check(resource, opts) do
    write = if opts[:field], do: 0, else: 1
    runtime = if opts[:runtime], do: 1, else: 0
    paths = to_user(resource)
    one([
      {4, fn -> %{"c" => pick(~w(always always never))} end},
      {4, fn -> %{"c" => "actor_attribute_equals", "k" => "role", "v" => role()} end},
      {1, fn -> %{"c" => "actor_attribute_equals", "k" => pick(~w(score missing)), "v" => pick([1, nil])} end},
      {3, fn -> %{"c" => pick(~w(actor_present actor_absent))} end},
      {2, fn -> %{"c" => "role", "v" => role()} end},
      {1, fn -> %{"c" => "matches", "d" => "matches the role", "k" => "role", "v" => role()} end},
      {12, fn -> %{"c" => "expr", "e" => expr(resource, 2, opts)} end},
      {3, fn -> compact(%{"c" => "where", "d" => "where it is so", "e" => if(chance(10), do: ["val", chance(50)], else: expr(resource, 1)), "reject" => maybe(20, fn -> expr(resource, 1) end)}) end},
      {if(paths == [], do: 0, else: 4), fn ->
        path = pick(for p <- paths, do: pick([[p], [p], [p, "manager"], [p, "reports"]]))
        compact(%{"c" => "relates_to_actor_via", "p" => path, "field" => maybe(15, fn -> "manager" end)})
      end},
      {if(relationships(resource) == [], do: 0, else: 2), fn ->
        {name, to} = pick(relationships(resource))
        compact(%{"c" => "can_read", "p" => [name], "action" => if(to != "PostTag", do: maybe(30, fn -> "visible" end))})
      end},
      {1, fn -> %{"c" => "context_equals", "k" => pick(["flag", ["nested", "flag"]]), "v" => pick([true, nil])} end},
      {2, fn ->
        {source, name} = pick([{"User", "posts"}, {"Post", "comments"}, {"Post", "owner"}, {"Comment", "author"}, {"Comment", "post"}])
        %{"c" => "accessing_from", "r" => source, "k" => name}
      end},
      {2 * write, fn -> %{"c" => "selecting", "k" => pick(attributes(resource))} end},
      {write, fn -> %{"c" => "loading", "k" => pick(Enum.map(relationships(resource), &elem(&1, 0)) ++ computed(resource) ++ ["score"])} end},
      {write, fn -> %{"c" => "filtering_on", "p" => pick([[], [], Enum.map(Enum.take(to_one(resource), 1), &elem(&1, 0))]), "k" => pick(["id" | attributes(resource)])} end},
      {2 * write, fn -> %{"c" => "action_type", "v" => Enum.take_random(~w(read create update destroy action), int(1, 3))} end},
      {2 * write, fn -> %{"c" => "action", "v" => Enum.take_random(~w(read visible create open update bump destroy ping), int(1, 3))} end},
      {write, fn -> %{"c" => "private_action?"} end},
      {write, fn -> %{"c" => "resource", "v" => [pick(names())]} end},
      {write, fn -> %{"c" => "just_created_with_action", "k" => "create"} end},
      {write, fn -> %{"c" => "signal_in", "k" => pick(~w(opened closed))} end},
      {3 * write, fn ->
        changing = Enum.take_random(attributes(resource), int(1, 2))
        %{"c" => "changing_attributes", "v" => Enum.map(changing, &[&1, change_options(&1)])}
      end},
      {if(paths == [], do: 0, else: 2 * write), fn -> %{"c" => "relating_to_actor", "k" => pick(paths)} end},
      {if(relationships(resource) == [], do: 0, else: write), fn ->
        %{"c" => "changing_relationships", "v" => relationships(resource) |> Enum.map(&elem(&1, 0)) |> Enum.take_random(int(1, 2))}
      end},
      {5 * runtime, fn -> %{"c" => "sees", "k" => pick(integers(resource)), "min" => int(1, 4), "strict" => a("unknown")} end},
      {runtime, fn -> %{"c" => "sees", "k" => pick(integers(resource)), "min" => int(1, 4), "strict" => pick([true, false])} end},
      {2 * runtime, fn -> %{"c" => "sees_later", "k" => pick(integers(resource)), "min" => int(1, 4)} end},
      {1, fn -> %{"c" => if(chance(20), do: "fails", else: "never")} end}
    ])
  end
  defp change_options(field) do
    value = fn ->
      cond do
        field in ~w(status) -> status()
        field in ~w(role) -> role()
        field in ~w(name title body secret private_note) -> pick([text(), nil])
        true -> pick([1, 2, 3, nil])
      end
    end
    pick([[], [], [["to", value.()]], [["from", value.()]], [["from", value.()], ["to", value.()]]])
  end

  def rules(resource, opts) do
    rule = fn -> [pick(~w(authorize_if authorize_if authorize_if forbid_if authorize_unless forbid_unless)), check(resource, opts)] end
    rules = times(1, 3, rule)
    if opts[:bypass] and Enum.all?(rules, fn [effect, _] -> effect in ~w(forbid_if forbid_unless) end),
      do: rules ++ [["authorize_if", check(resource, opts)]],
      else: rules
  end
  def conditions(resource, opts) do
    one([
      {3, fn -> nil end},
      {4, fn -> [%{"c" => "action_type", "v" => pick([["read"], ["read"], ["create"], ["update"], ["destroy"], ["create", "update"], ["action"]])}] end},
      {1, fn -> [%{"c" => "action", "v" => [pick(~w(read visible create update destroy bump ping))]}] end},
      {3, fn -> times(1, 2, fn -> check(resource, opts) end) end}
    ])
  end
  def policy(resource, opts \\ []) do
    access = one([{if(Process.get(:manual), do: 50, else: 12), fn -> nil end}, {2, fn -> "strict" end}, {2, fn -> "filter" end}, {4, fn -> "runtime" end}])
    bypass = not Keyword.get(opts, :grouped, false) and chance(20)
    own = [runtime: access == "runtime" or chance(3), bypass: bypass, args: false]
    compact(%{
      "t" => if(bypass, do: "bypass", else: "policy"),
      "cond" => conditions(resource, own),
      "checks" => rules(resource, own),
      "access" => access,
      "desc" => maybe(20, fn -> pick(["Only for some", "The second rule"]) end),
      "msg" => maybe(12, fn -> pick(["not for you", %{"message" => "told so by"}, %{"error" => "replaced"}]) end)
    })
  end
  def policies(resource, allow \\ 45) do
    # Without something that authorizes most of the time, everything would be forbidden.
    base = if chance(allow) and !Process.get(:manual), do: [%{"t" => "policy", "checks" => [["authorize_if", %{"c" => "always"}]]}], else: []
    random =
      times(if(base == [], do: 1, else: 0), 3, fn ->
        if chance(12) do
          %{"t" => "group", "cond" => conditions(resource, []) || [%{"c" => "always"}], "policies" => times(1, 2, fn -> policy(resource, grouped: true) end)}
        else
          policy(resource)
        end
      end)
    Enum.shuffle(base ++ random)
  end

  def field_policies(resource, public) do
    protected = Enum.reject(public, &(&1 in key(resource)))
    protectable = Enum.take_random(protected, int(1, 4))
    own =
      times(1, 3, fn ->
        compact(%{
          "fields" => Enum.take_random(protectable, int(1, length(protectable))),
          "cond" => maybe(35, fn -> times(1, 2, fn -> check(resource, field: true) end) end),
          "checks" => rules(resource, field: true, bypass: false),
          "bypass" => maybe(15, fn -> true end),
          "desc" => maybe(15, fn -> "Some fields" end)
        })
      end)
    rest = [["authorize_if", if(chance(85), do: %{"c" => "always"}, else: check(resource, field: true))]]
    Enum.shuffle(own ++ [%{"fields" => "*", "checks" => rest}])
  end

  # --------------------------------------------------------------------------------- Resources

  defp attribute(name, type, private), do: compact(%{"name" => name, "type" => type, "public" => if(name in private, do: false)})
  defp belongs_to(name, to, extra \\ %{}), do: Map.merge(%{"type" => "belongs_to", "name" => name, "to" => to, "source" => name <> "_id"}, extra)
  defp has_many(name, to, destination, extra \\ %{}), do: Map.merge(%{"type" => "has_many", "name" => name, "to" => to, "destination" => destination}, extra)

  def resource(name, options) do
    private = (["private_note"] ++ if(chance(20), do: [pick(fields(name))], else: [])) -- key(name)
    type = fn
      field when field in ["status", "role"] -> "atom"
      field -> if field in integers(name), do: "integer", else: "string"
    end
    keys = for field <- key(name), do: %{"name" => field, "type" => "integer", "pk" => true, "allow_nil" => false}
    own = for field <- attributes(name) -- key(name), do: attribute(field, type.(field), private)
    own = Enum.map(own, fn field ->
      cond do
        field["name"] == "secret" and options.unselected -> Map.put(field, "select_by_default", false)
        true -> field
      end
    end)
    org = if options.tenancy != "context", do: [%{"name" => "org_id", "type" => "integer"}], else: []
    accepted = Enum.map(keys ++ own ++ org, & &1["name"]) -- ["status"]
    # An action whose filter needs a relationship that is read with it never ends.
    read_action = fn to -> if(not options.related_visible and to != "PostTag" and chance(10), do: %{"read_action" => "visible"}, else: %{}) end
    with_error = fn -> if(chance(10), do: %{"authorize_read_with" => "error"}, else: %{}) end
    allow = fn -> if(chance(12), do: %{"allow_forbidden_field" => true}, else: %{}) end
    filter = fn to -> if(chance(8), do: %{"filter" => expr(to, 0)}, else: %{}) end
    extra = fn to -> read_action.(to) |> Map.merge(with_error.()) |> Map.merge(allow.()) |> Map.merge(filter.(to)) end
    relationships =
      case name do
        "User" -> [belongs_to("manager", "User", extra.("User")), has_many("posts", "Post", "owner_id", extra.("Post")),
                   has_many("comments", "Comment", "author_id", extra.("Comment")), has_many("reports", "User", "manager_id", extra.("User"))]
        "Post" -> [belongs_to("owner", "User", extra.("User")), belongs_to("editor", "User"), has_many("comments", "Comment", "post_id", extra.("Comment")),
                   has_many("post_tags", "PostTag", "post_id"),
                   Map.merge(%{"type" => "many_to_many", "name" => "tags", "to" => "Tag", "through" => "PostTag", "join_source" => "post_id", "join_destination" => "tag_id"}, extra.("Tag"))]
        "Comment" -> [belongs_to("post", "Post", extra.("Post")), belongs_to("author", "User", extra.("User"))]
        "Tag" -> [has_many("post_tags", "PostTag", "tag_id")]
        "PostTag" -> [belongs_to("post", "Post"), belongs_to("tag", "Tag")]
      end
    hidden = fn definition -> if definition["name"] in private, do: Map.put(definition, "public", false), else: definition end
    calculations =
      case name do
        "User" -> [%{"name" => "score_twice", "type" => "integer", "expr" => ["*", ["ref", "score"], 2]}, %{"name" => "upper_secret", "type" => "string", "expr" => ["<>", ["ref", "secret"], "!"]}, %{"name" => "loud", "type" => "string", "upper" => "secret"}]
        "Post" -> [%{"name" => "score_twice", "type" => "integer", "expr" => ["*", ["ref", "score"], 2]}, %{"name" => "upper_secret", "type" => "string", "expr" => ["<>", ["ref", "secret"], "!"]}, %{"name" => "loud", "type" => "string", "upper" => "secret"},
                   %{"name" => "owner_name", "type" => "string", "expr" => ["ref", ["owner"], "name"]},
                   %{"name" => "above", "type" => "boolean", "expr" => [">", ["ref", "score"], ["arg", "min"]], "args" => [%{"name" => "min", "type" => "integer", "default" => 1}]}]
        _ -> []
      end
    aggregates =
      case name do
        "User" -> [%{"name" => "post_count", "kind" => "count", "path" => ["posts"]}, %{"name" => "post_scores", "kind" => "sum", "path" => ["posts"], "field" => "score"},
                   %{"name" => "first_secret", "kind" => "first", "path" => ["posts"], "field" => "secret", "sort" => [["id", "asc"]]}]
        "Post" -> [%{"name" => "comment_count", "kind" => "count", "path" => ["comments"]}, %{"name" => "comment_scores", "kind" => "sum", "path" => ["comments"], "field" => "score"},
                   %{"name" => "first_secret", "kind" => "first", "path" => ["comments"], "field" => "secret", "sort" => [["id", "asc"]]},
                   %{"name" => "has_comments", "kind" => "exists", "path" => ["comments"]}]
        _ -> []
      end
    aggregates = Enum.map(aggregates, fn a -> if chance(8), do: Map.put(a, "authorize", false), else: a end)
    public = Enum.reject(accepted ++ computed(name) ++ if(name == "Post", do: ["above"], else: []) ++ if(name in ~w(Post User), do: ["loud"], else: []) ++ if(status?(name), do: ["status"], else: []), &(&1 in private))
    authorizer = name == "Post" or chance(options.authorized[name])
    fields? = authorizer and chance(50) and public -- key(name) != []
    included? = chance(10)
    transaction? = if chance(10), do: false
    compact(%{
      "name" => name,
      "transactions" => options.transactions,
      "authorizer" => authorizer,
      "multitenancy" => tenancy(options.tenancy, options.global),
      "attributes" => keys ++ own ++ org,
      "relationships" => relationships,
      "calculations" => Enum.map(calculations, hidden),
      "aggregates" => Enum.map(aggregates, hidden),
      "actions" => actions(name, accepted, transaction?, if(options.related_visible, do: 1, else: 0)),
      "policies" => if(authorizer, do: policies(name)),
      "default_access" => if(authorizer, do: maybe(8, fn -> pick(~w(strict runtime)) end)),
      "base_filter" => if(chance(4), do: ["!=", ["ref", "score"], int(0, 4)]) |> then(&if(name == "PostTag", do: nil, else: &1)),
      "field_policies" => if(fields?, do: field_policies(name, if(included?, do: public ++ (private -- computed(name)), else: public))),
      "private_fields" => if(fields?, do: if(included?, do: "include", else: maybe(30, fn -> pick(~w(show hide)) end)))
    })
  end
  defp tenancy(nil, _), do: nil
  defp tenancy("attribute", global), do: %{"strategy" => "attribute", "attribute" => "org_id", "global" => global}
  defp tenancy("context", _), do: %{"strategy" => "context"}

  defp actions("PostTag", accepted, _, _) do
    [%{"type" => "defaults", "v" => ["read", "destroy", ["create", accepted], ["update", accepted]]}]
  end
  defp actions(name, accepted, transaction?, depth) do
    status = if status?(name), do: [["set_attribute", "status", status()]], else: []
    owner = case to_user(name) do
      [] -> []
      [relationship | _] -> [["relate_actor", relationship, %{"allow_nil?" => true}]]
    end
    tx = compact(%{"transaction?" => transaction?})
    post = if chance(15), do: %{"allow_post_action_authorization?" => chance(50), "changes" => status ++ [["before_transaction"]]}, else: %{"changes" => status}
    [
      %{"type" => "defaults", "v" => ["read", "destroy"]},
      compact(%{"type" => "read", "name" => "visible", "filter" => expr(name, depth), "multitenancy" => maybe(12, fn -> pick(~w(bypass allow_global)) end)}),
      %{"type" => "read", "name" => "search", "args" => [%{"name" => "min", "type" => "integer"}], "filter" => ["or", ["call", "is_nil", ["arg", "min"]], [">=", ["ref", "score"], ["arg", "min"]]],
        "pagination" => %{"offset?" => true, "keyset?" => true, "required?" => false, "countable" => true}},
      %{"type" => "read", "name" => "own", "manual" => true},
      Map.merge(%{"type" => "create", "name" => "create", "primary?" => true, "accept" => accepted}, tx),
      Map.merge(%{"type" => "create", "name" => "open", "accept" => accepted}, post),
      %{"type" => "create", "name" => "mine", "accept" => accepted, "changes" => owner},
    ] ++ managing(name, accepted) ++ [
      Map.merge(%{"type" => "update", "name" => "update", "primary?" => true, "accept" => accepted ++ if(status?(name), do: ["status"], else: [])}, tx),
      %{"type" => "update", "name" => "bump", "accept" => [], "changes" => [["atomic_update", "score", ["+", ["ref", "score"], 1]]]},
      %{"type" => "update", "name" => "slow", "accept" => accepted, "require_atomic?" => false, "changes" => owner},
      %{"type" => "action", "name" => "ping", "args" => [%{"name" => "score", "type" => "integer"}], "run" => "score"},
      %{"type" => "action", "name" => "inner", "args" => [%{"name" => "score", "type" => "integer"}], "run" => "score", "public?" => false}
    ]
  end

  # What is written to related resources is authorized as well.
  defp managing("Post", accepted) do
    comments = [%{"name" => "comments", "type" => ["array", "map"]}]
    [
      %{"type" => "create", "name" => "write", "accept" => accepted, "args" => comments, "changes" => [["manage", "comments", "comments", "create"]]},
      %{"type" => "update", "name" => "replace", "accept" => [], "args" => comments, "require_atomic?" => false,
        "changes" => [["manage", "comments", "comments", pick(~w(direct_control append_and_remove append remove))]]}
    ]
  end
  defp managing(_, _), do: []

  # -------------------------------------------------------------------------------------- Data

  def seeds(options) do
    tenant = fn ->
      case options.tenancy do
        "context" -> %{"tenant" => pick([1, 2])}
        _ -> %{"org_id" => pick([1, 1, 2])}
      end
    end
    # In every tenant of a context there are only its own records, so the ids have to be unique.
    rows = fn count, fun -> for id <- 1..count, do: Map.merge(%{"id" => id} |> Map.merge(tenant.()), fun.(id)) end
    nullable = fn value -> if(chance(12) and !Process.get(:manual), do: nil, else: value) end
    user = fn -> nullable.(int(1, 4)) end
    base = fn -> %{"score" => nullable.(int(0, 4)), "secret" => nullable.(text())} end
    %{
      "User" => rows.(4, fn _ -> Map.merge(base.(), %{"name" => nullable.(text()), "role" => role(), "private_note" => text(), "manager_id" => user.()}) end),
      "Post" => rows.(5, fn _ -> Map.merge(base.(), %{"title" => nullable.(text()), "status" => status(), "private_note" => text(), "owner_id" => user.(), "editor_id" => user.()}) end),
      "Comment" => rows.(6, fn _ -> Map.merge(base.(), %{"body" => text(), "status" => status(), "post_id" => nullable.(int(1, 5)), "author_id" => user.()}) end),
      "Tag" => rows.(2, fn _ -> Map.merge(base.(), %{"name" => text()}) end),
      "PostTag" =>
        for post <- 1..5, tag <- 1..2, chance(40) do
          Map.merge(tenant.(), %{"post_id" => post, "tag_id" => tag})
        end
    }
  end

  # ---------------------------------------------------------------------------------- Requests

  def actor(options) do
    one([
      # Without one, `^actor(..)` is `nil`.
      {if(Process.get(:manual), do: 0, else: 3), fn -> nil end},
      {8, fn -> %{"rec" => ["User", int(1, 4)]} end},
      {2, fn -> %{"m" => %{"id" => int(1, 4), "role" => role(), "score" => 1}} end},
      {if(options.tenancy == "context", do: 0, else: 1), fn -> %{"rec" => ["User", int(1, 4), ["manager"]]} end}
    ])
  end
  # `relate_actor` needs a record.
  defp with_record(request) do
    if request["action"] in ~w(mine slow) or request["bulk_action"] in ~w(mine slow),
      do: Map.reject(request, fn {k, v} -> k == "actor" and is_map_key(v, "m") end),
      else: request
  end
  def common(options) do
    compact(%{
      "actor" => actor(options),
      "tenant" => if(options.tenancy, do: if(chance(90), do: pick([1, 1, 2]))),
      "context" => maybe(15, fn -> pick([%{"flag" => true}, %{"nested" => %{"m" => %{"flag" => true}}}, %{"shared" => %{"m" => %{"flag" => true}}}, %{"signal_path" => %{"signal" => "opened"}}]) end),
      "authorize" => maybe(4, fn -> pick([true, false]) end)
    })
  end

  # For `filter_input`: public fields only, mostly.
  def filter_input(resource, depth \\ 1) do
    value = fn field ->
      cond do
        field == "status" -> status()["a"]
        field == "role" -> role()["a"]
        field in integers(resource) or field in numbers(resource) -> int(0, 4)
        field in booleans(resource) -> pick([true, false])
        true -> text()
      end
    end
    one([
      {6, fn ->
        field = pick(fields(resource))
        %{field => pick([value.(field), %{"eq" => value.(field)}, %{"not_eq" => value.(field)}, %{"is_nil" => pick([true, false])}, %{"in" => [value.(field), value.(field)]}, %{"greater_than" => value.(field)}])}
      end},
      {if(depth > 0 and relationships(resource) != [], do: 3, else: 0), fn ->
        {name, to} = pick(relationships(resource))
        %{name => filter_input(to, depth - 1)}
      end},
      {if(depth > 0, do: 1, else: 0), fn -> %{pick(~w(and or)) => [filter_input(resource, depth - 1), filter_input(resource, depth - 1)]} end},
      {if(depth > 0, do: 1, else: 0), fn -> %{"not" => filter_input(resource, depth - 1)} end}
    ])
  end

  def load(resource, depth \\ 2) do
    times(1, 3, fn ->
      one([
        {if(computed(resource) == [], do: 0, else: 3), fn -> pick(computed(resource)) end},
        {if(relationships(resource) == [] or depth <= 0, do: 0, else: 4), fn ->
          {name, to} = pick(relationships(resource))
          pick([name, [name, load(to, depth - 1)], [name, %{"r" => to, "q" => query(to, depth - 1)}]])
        end},
        {1, fn -> pick(strings(resource) ++ ["score"]) |> then(&if(&1 == "score" and resource == "PostTag", do: "post_id", else: &1)) end},
        {if(resource in ~w(Post User), do: 1, else: 0), fn -> "loud" end},
        {if(resource == "Post", do: 1, else: 0), fn -> ["above", %{"args" => %{"min" => int(0, 3)}}] end}
      ])
    end)
    |> Enum.uniq_by(fn item -> if is_list(item), do: hd(item), else: item end)
  end
  def query(resource, depth \\ 2) do
    order = fn -> Enum.map(Enum.take_random(fields(resource), int(1, 2)), &[&1, pick(~w(asc desc desc_nils_last asc_nils_first))]) end
    [
      maybe(20, fn -> ["filter", expr(resource, 1)] end),
      maybe(35, fn -> ["filter_input", filter_input(resource)] end),
      maybe(8, fn -> ["filter_input_expr", expr(resource, 1)] end),
      maybe(25, fn -> ["sort", order.() ++ Enum.map(key(resource), &[&1, "asc"])] end),
      maybe(25, fn ->
        fields = Enum.map(order.(), fn [f, _] -> pick(["", "-", "+", "++", "--"]) <> f end)
        related = for {name, to} <- Enum.take_random(to_one(resource), 1), chance(30), do: name <> "." <> pick(fields(to))
        ["sort_input", Enum.join(fields ++ related ++ key(resource), ",")]
      end),
      maybe(35, fn -> ["load", load(resource, depth - 1)] end),
      maybe(15, fn -> ["select", Enum.take_random(attributes(resource), int(1, 3))] end),
      maybe(8, fn -> ["limit", int(1, 3)] end),
      maybe(4, fn -> ["offset", 1] end),
      if(depth > 0 and to_many(resource) != [], do: maybe(12, fn ->
        {name, to} = pick(to_many(resource))
        kind = pick(~w(count sum first list exists max))
        field = if kind in ~w(count exists), do: %{}, else: %{"field" => if(to == "PostTag", do: "post_id", else: pick(~w(score id)))}
        ["aggregate", "extra", kind, [name], Map.merge(field, compact(%{"filter" => maybe(40, fn -> expr(to, 0) end)}))]
      end)),
      if(depth > 0, do: maybe(6, fn -> ["calculate", "extra_calc", "boolean", expr(resource, 1)] end))
    ]
    |> Enum.reject(&is_nil/1)
  end

  def input(resource, options, create?) do
    missing = if Process.get(:manual), do: 1, else: nil
    text = fn -> pick([text(), text(), missing && "c"]) end
    names = attributes(resource) -- ["status" | key(resource)]
    names = if create? && missing, do: names, else: Enum.take_random(names, int(0, 4))
    values =
      for field <- names, into: %{} do
        {field, if(field == "role", do: role(), else: if(field in integers(resource), do: pick([int(1, 4), missing]), else: text.()))}
      end
    key =
      cond do
        not create? -> %{}
        resource == "PostTag" -> %{"post_id" => int(1, 5), "tag_id" => pick([3, 1])}
        true -> %{"id" => int(20, 99)}
      end
    org = if options.tenancy != "context" and chance(15), do: %{"org_id" => pick([1, 2])}, else: %{}
    values |> Map.merge(key) |> Map.merge(org)
  end

  def data_resource, do: pick(~w(Post Post Post Comment User Tag PostTag))
  def with_id, do: pick(~w(Post Post Post Comment User Tag))

  def request(options) do
    base = common(options)
    make = fn fields -> base |> Map.merge(compact(fields)) |> with_record() end
    reading = fn resource -> pick(if(resource == "PostTag", do: [nil], else: [nil, nil, nil, "visible", "search", "own"])) end
    one([
      {30, fn ->
        r = data_resource()
        action = reading.(r)
        page = if action == "search", do: maybe(40, fn -> pick([%{"limit" => 2}, %{"limit" => 1, "offset" => 1, "count" => true}, %{"limit" => 2, "count" => true}]) end)
        make.(%{"op" => "read", "r" => r, "action" => action, "args" => if(action == "search", do: maybe(50, fn -> %{"min" => int(0, 3)} end)), "q" => query(r),
          "opts" => compact(%{"authorize_with" => maybe(12, fn -> "error" end), "page" => page})})
      end},
      {3, fn -> r = with_id(); make.(%{"op" => "stream", "r" => r, "action" => pick([nil, "visible", "search"]), "q" => query(r), "opts" => compact(%{"authorize_with" => maybe(12, fn -> "error" end), "stream_with" => pick([nil, "full_read"])})}) end},
      {5, fn -> r = with_id(); make.(%{"op" => "altered", "r" => r, "action" => pick(["read", "visible"]), "q" => query(r, 1), "opts" => compact(%{"filter_with" => maybe(15, fn -> "error" end)})}) end},
      {2, fn -> r = with_id(); make.(%{"op" => "read_one", "r" => r, "q" => [["filter", ["==", ["ref", "id"], int(1, 4)]]]}) end},
      {3, fn -> r = with_id(); make.(%{"op" => "get", "r" => r, "id" => int(1, 5), "opts" => compact(%{"authorize_with" => maybe(30, fn -> "error" end), "load" => maybe(40, fn -> load(r, 1) end)})}) end},
      {8, fn ->
        r = with_id()
        make.(%{"op" => "load", "r" => r, "ids" => Enum.take_random(1..2, int(1, 2)), "load" => load(r), "opts" => compact(%{"reuse_values?" => maybe(20, fn -> true end), "lazy?" => maybe(20, fn -> true end), "strict?" => maybe(10, fn -> true end)})})
      end},
      {3, fn -> make.(%{"op" => "calculate", "r" => "Post", "id" => int(1, 5), "name" => pick(~w(score_twice upper_secret owner_name above loud))}) end},
      {5, fn ->
        r = with_id()
        aggregates = [["n", "count", %{}]] ++ times(0, 2, fn -> [pick(~w(s f l m)), pick(~w(sum max min list first)), %{"field" => "score"}] end)
        aggregates = Enum.uniq_by(aggregates, &hd/1)
        make.(%{"op" => "aggregate", "r" => r, "q" => Enum.filter(query(r, 0), fn [k | _] -> k in ~w(filter filter_input limit) end), "aggregates" => aggregates,
          "opts" => compact(%{"authorize_fields?" => maybe(30, fn -> true end)})})
      end},
      {2, fn -> r = with_id(); make.(%{"op" => "count", "r" => r, "action" => reading.(r), "q" => Enum.filter(query(r, 0), fn [k | _] -> k in ~w(filter filter_input) end)}) end},
      {10, fn -> r = data_resource(); make.(%{"op" => "create", "r" => r, "action" => pick(if(r == "PostTag", do: ["create"], else: ~w(create create open mine))), "input" => input(r, options, true),
          "opts" => compact(%{"load" => maybe(30, fn -> load(r, 1) end)}), "fresh" => true}) end},
      {12, fn ->
        r = with_id()
        action = pick(~w(update update bump slow))
        make.(%{"op" => "update", "r" => r, "action" => action, "id" => int(1, 5) |> min(if(r in ~w(Tag), do: 2, else: 4)), "input" => if(action == "bump", do: %{}, else: input(r, options, false)),
          "opts" => compact(%{"load" => maybe(30, fn -> load(r, 1) end), "atomic_upgrade?" => maybe(30, fn -> pick([true, false]) end)}), "fresh" => true})
      end},
      {3, fn ->
        comments = for id <- Enum.take_random(1..6, int(0, 2)), do: %{"m" => %{"id" => id}}
        added = for id <- 1..int(0, 2)//1, do: %{"m" => %{"id" => 50 + id, "body" => text()}}
        pick([
          make.(%{"op" => "create", "r" => "Post", "action" => "write", "input" => Map.put(input("Post", options, true), "comments", %{"l" => added}), "opts" => %{"load" => ["comments"]}, "fresh" => true}),
          make.(%{"op" => "update", "r" => "Post", "action" => "replace", "id" => int(1, 4), "input" => %{"comments" => %{"l" => comments ++ if(chance(30), do: added, else: [])}}, "opts" => %{}, "fresh" => true})
        ])
      end},
      {6, fn -> r = with_id(); make.(%{"op" => "destroy", "r" => r, "action" => "destroy", "id" => pick([1, 2]), "opts" => compact(%{"return_destroyed?" => maybe(30, fn -> true end)}), "fresh" => true}) end},
      {5, fn ->
        r = with_id()
        make.(%{"op" => "bulk_create", "r" => r, "action" => pick(~w(create open mine)), "inputs" => for(i <- 1..int(1, 3), do: %{input(r, options, true) | "id" => 100 + i}),
          "opts" => Map.put(bulk_opts(), "sorted?", true), "fresh" => true})
      end},
      {10, fn ->
        r = with_id()
        action = pick(~w(update bump slow))
        make.(%{"op" => "bulk_update", "r" => r, "bulk_action" => action, "input" => if(action == "bump", do: %{}, else: input(r, options, false)), "fresh" => true}
          |> Map.merge(targets(r)) |> without_end(action) |> Map.put("opts", Map.merge(bulk_opts(), strategies())))
      end},
      {6, fn ->
        r = with_id()
        make.(%{"op" => "bulk_destroy", "r" => r, "bulk_action" => "destroy", "input" => %{}, "fresh" => true} |> Map.merge(targets(r)) |> Map.put("opts", Map.merge(bulk_opts(), strategies())))
      end},
      {4, fn -> r = with_id(); make.(%{"op" => "action", "r" => r, "action" => pick(~w(ping inner)), "input" => %{"score" => int(1, 4)}}) end},
      {24, fn -> can(options, make) end},
      {6, fn ->
        r = with_id()
        subject = pick([%{"on" => "resource"}, %{"on" => "record", "action" => pick(~w(read update)), "id" => pick([1, 2])}, %{"on" => "action", "action" => pick(~w(read create visible))}])
        make.(Map.merge(%{"op" => "can_see_fields", "r" => r, "fields" => Enum.take_random(fields(r), int(1, 4)),
          "opts" => compact(%{"filter_is" => maybe(30, fn -> false end), "run_queries?" => maybe(20, fn -> false end)})}, subject))
      end}
    ])
  end
  # A stream that is sorted by what the action counts up would find its records again and again.
  defp without_end(%{"q" => steps} = request, "bump"), do: %{request | "q" => Enum.reject(steps, &(hd(&1) == "sort"))}
  defp without_end(request, _), do: request
  defp targets(r) do
    one([
      {3, fn -> %{"q" => Enum.filter(query(r, 0), fn [k | _] -> k in ~w(filter filter_input sort limit) end)} end},
      {2, fn -> %{"ids" => Enum.take_random(1..2, int(1, 2))} end}
    ])
  end
  defp strategies do
    pick([%{}, %{"strategy" => ["atomic", "atomic_batches", "stream"]}, %{"strategy" => ["stream"]}, %{"strategy" => ["atomic_batches"]}, %{"strategy" => ["atomic"]}])
    |> Map.merge(compact(%{
      "authorize_query_with" => maybe(15, fn -> "error" end), "authorize_changeset_with" => maybe(15, fn -> "error" end),
      "authorize_query?" => maybe(10, fn -> false end), "allow_stream_with" => maybe(60, fn -> "full_read" end)
    }))
  end
  defp bulk_opts do
    compact(%{"return_records?" => maybe(70, fn -> true end), "return_errors?" => maybe(85, fn -> true end), "stop_on_error?" => maybe(20, fn -> true end),
      "transaction" => maybe(15, fn -> pick([false, %{"a" => "all"}, %{"a" => "batch"}]) end), "batch_size" => maybe(15, fn -> 1 end)})
  end
  defp can(options, make) do
    r = data_resource()
    subject =
      case r do
        "PostTag" -> %{"on" => "action", "action" => pick(~w(read create))}
        _ ->
          one([
            {4, fn -> %{"on" => "action", "action" => pick(~w(read visible create open ping inner)), "input" => %{}} end},
            {5, fn -> action = pick(~w(update bump slow destroy read)); %{"on" => "record", "action" => action, "id" => pick([1, 2]), "input" => if(action in ~w(update slow), do: input(r, options, false), else: %{})} end},
            {3, fn -> %{"on" => "query", "action" => pick(~w(read visible)), "q" => query(r, 1)} end},
            {2, fn -> %{"on" => "changeset", "action" => "create", "input" => input(r, options, true)} end},
            {2, fn -> %{"on" => "changeset", "action" => pick(~w(update slow)), "id" => pick([1, 2]), "input" => input(r, options, false)} end}
          ])
      end
    opts = compact(%{
      "run_queries?" => maybe(20, fn -> false end), "return_forbidden_error?" => maybe(60, fn -> true end), "maybe_is" => maybe(25, fn -> pick([true, false, "perhaps"]) end),
      "pre_flight?" => maybe(12, fn -> false end), "validate?" => maybe(10, fn -> true end), "filter_with" => maybe(8, fn -> "error" end), "reuse_values?" => maybe(8, fn -> true end),
      "data" => if(subject["on"] in ~w(query) and r != "PostTag", do: maybe(30, fn -> [r, Enum.take_random(1..2, int(1, 2))] end))
    })
    # `can?` only returns booleans in the port.
    op = one([{6, fn -> "can" end}, {if(is_binary(opts["maybe_is"]), do: 0, else: 2), fn -> "can?" end}, {if(subject["on"] in ~w(query changeset), do: 2, else: 0), fn -> "strict_check" end}])
    make.(Map.merge(%{"op" => op, "r" => r, "opts" => opts}, subject))
  end

  def world(index, seed) do
    tenancy = one([{60, fn -> nil end}, {25, fn -> "attribute" end}, {15, fn -> "context" end}])
    options = %{
      tenancy: tenancy, global: if(chance(50), do: true), transactions: chance(80), unselected: chance(8), related_visible: chance(50),
      authorized: %{"User" => 60, "Comment" => 80, "Tag" => 50, "PostTag" => 40}
    }
    domain = compact(%{
      "policies" => maybe(25, fn -> Enum.map(policies_of_domain(), & &1) end),
      "authorize" => maybe(10, fn -> pick(~w(always when_requested)) end),
      "require_actor" => maybe(2, fn -> true end)
    })
    compact(%{
      "name" => "W#{seed}x#{index}",
      "config" => %{"show_policy_breakdowns?" => chance(80), "no_filter_static_forbidden_reads?" => chance(60)},
      "tenants" => if(tenancy == "context", do: [1, 2]),
      "domain" => domain,
      "resources" => Enum.map(names(), &resource(&1, options)),
      "seeds" => seeds(options),
      "requests" =>
        (for r <- names(), do: %{"op" => "chart", "r" => r}) ++ [%{"op" => "describe", "r" => "Post"}] ++ Enum.map(1..30, fn _ -> request(options) end)
    })
  end
  # Policies of a domain apply to every resource, so they only use what all of them have.
  defp policies_of_domain do
    check = fn -> one([
      {3, fn -> %{"c" => pick(~w(always actor_present actor_absent never))} end},
      {3, fn -> %{"c" => "actor_attribute_equals", "k" => "role", "v" => role()} end},
      {2, fn -> %{"c" => "action_type", "v" => Enum.take_random(~w(read create update destroy action), int(1, 3))} end},
      {2, fn -> %{"c" => "resource", "v" => [pick(names())]} end},
      {2, fn -> %{"c" => "expr", "e" => ["==", ["actor", "role"], role()]} end},
      {1, fn -> %{"c" => "private_action?"} end}
    ]) end
    times(1, 2, fn ->
      bypass = chance(50)
      %{"t" => if(bypass, do: "bypass", else: "policy"), "cond" => times(1, 2, check), "checks" => times(0, 1, fn -> [pick(~w(forbid_if authorize_if)), check.()] end) ++ [["authorize_if", check.()]]}
    end)
  end

  def unused, do: @text
end

:rand.seed(:exsss, {seed, 7, 11})
if kind == ["manual"], do: Process.put(:manual, true)
Code.require_file("features.exs", __DIR__)
case = fn index -> List.first(kind) |> Features.apply(Gen.world(index, seed)) |> Jason.encode!() end
File.write!(output, for(index <- 1..count, do: [case.(index), "\n"]))
