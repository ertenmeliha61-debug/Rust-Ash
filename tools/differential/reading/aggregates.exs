# Requests about everything that aggregates can do and `generate.exs` leaves out, for `run.exs`:
# `aggregates.exs <seed> <count> <requests>`. The options `expr`, `arguments`, `type`, `default`, `read_action` and
# so on, and aggregates and `exists` over unrelated resources inside of each other.

defmodule Q.Aggregates do
  @related %{
    "Author" => [{["posts"], "Post"}, {["mentees"], "Author"}, {["following"], "Author"}, {["posts", "comments"], "Comment"}, {["read_posts"], "Post"}, {["mentor"], "Author"}, {["latest_post"], "Post"}],
    "Post" => [{["comments"], "Comment"}, {["tags"], "Tag"}, {["author"], "Author"}, {["replies"], "Post"}, {["author", "posts"], "Post"}, {["liked_comments"], "Comment"}],
    "Comment" => [{["post"], "Post"}, {["post", "author"], "Author"}, {["author"], "Author"}],
    "Tag" => [{["posts"], "Post"}, {["posts", "comments"], "Comment"}]
  }
  @fields %{
    "Author" => %{int: ~w(id age), other: ~w(name), calc: ~w(shout is_senior post_total), agg: ~w(post_count total_score first_title)},
    "Post" => %{int: ~w(id score views), other: ~w(title price published status day), calc: ~w(double_score label), agg: ~w(comment_count like_sum author_name)},
    "Comment" => %{int: ~w(id likes), other: ~w(body hidden), calc: ~w(loud), agg: ~w(post_title)},
    "Tag" => %{int: ~w(id), other: ~w(name color), calc: [], agg: ~w(post_count)}
  }
  # The data layers in memory do not have custom aggregates in the original
  @kinds ~w(count count sum avg min max first list list exists)

  defp chance(percent), do: :rand.uniform(100) <= percent
  defp pick(list), do: Enum.random(list)
  defp a(name), do: %{"a" => name}
  defp put(map, percent, key, value) when is_integer(percent), do: if(chance(percent), do: Map.put(map, key, value.()), else: map)

  def request do
    mnesia? = chance(25)
    Process.put(:mnesia, mnesia?)
    request = request(mnesia?)
    if mnesia?, do: Map.put(request, "layer", "mnesia"), else: request
  end

  defp request(mnesia?) do
    resource = pick(~w(Author Author Post Post Comment Tag))
    aggregates = for n <- 1..pick([1, 1, 2]), do: aggregate(resource, "extra#{n}")

    ops =
      case pick(~w(load load load sort filter calculate calculate exists)) do
        "load" -> aggregates
        "sort" -> [["sort", [[%{"expr" => inline(resource, 1), "type" => "integer"}, pick(~w(asc desc))], ["id", "asc"]]]]
        "filter" -> [["filter", %{"e" => ["op", pick(~w(> == <=)), inline(resource, 1), ["v", pick(0..4)]]}]]
        "calculate" -> [["calculate", a("extra_calc"), "integer", inline(resource, 1)]]
        "exists" -> [["calculate", a("extra_calc"), "boolean", exists(resource, 2)], ["filter", %{"e" => ["not", exists(resource, 1)]}]]
      end

    # Mnesia has no order
    ops = if mnesia? and not Enum.any?(ops, &(hd(&1) == "sort")), do: ops ++ [["sort", [["id", "asc"]]]], else: ops
    %{"op" => "read", "q" => %{"r" => resource, "ops" => [["select", ["id"]] | ops]}}
  end

  # `Ash.Query.aggregate/5`
  defp aggregate(resource, name) do
    kind = pick(@kinds)
    unrelated? = chance(25)
    {path, target} = if unrelated?, do: pick([{"Author", "Author"}, {"Post", "Post"}, {"Tag", "Tag"}]), else: pick(@related[resource])
    fields = @fields[target]
    # Mnesia does not load the field of an unrelated resource in the original
    fields = if Process.get(:mnesia) and unrelated?, do: %{fields | calc: [], agg: []}, else: fields
    loads? = not (Process.get(:mnesia) and unrelated?)

    options =
      cond do
        kind in ~w(count exists) and chance(50) -> %{}
        loads? and chance(20) -> %{"expr" => ["op", pick(~w(+ *)), ["ref", [], pick(fields.int)], ["v", pick(1..3)]]} |> put(85, "expr_type", fn -> "integer" end)
        loads? and target == "Author" and chance(25) -> %{"field" => "age_plus"} |> put(80, "arguments", fn -> %{"m" => [[a("n"), pick(1..5)]]} end)
        kind in ~w(sum avg) -> %{"field" => pick(fields.int)}
        true -> %{"field" => pick(fields.int ++ fields.other ++ fields.calc ++ fields.agg)}
      end

    options =
      options
      # The original ignores these options for unrelated resources
      |> put(if(unrelated?, do: 0, else: 25), "uniq?", fn -> true end)
      |> put(if(unrelated?, do: 0, else: 25), "include_nil?", fn -> true end)
      |> put(20, "default", fn -> pick([0, 7, "none", nil]) end)
      |> put(10, "type", fn -> pick(~w(string float integer)) end)
      |> put(if(target == "Post", do: 15, else: 0), "read_action", fn -> pick(~w(published recent missing)) end)
      |> put(10, "authorize?", fn -> false end)
      |> put(60, "query", fn ->
        query =
          %{}
          |> put(60, "filter", fn -> %{"e" => condition(target, unrelated? && resource)} end)
          |> put(60, "sort", fn -> [[pick(fields.int ++ fields.other), pick(~w(asc desc asc_nils_first desc_nils_last))], ["id", "asc"]] end)

        # A whole query can do more
        if chance(30), do: %{"r" => target, "ops" => Enum.map(query, &Tuple.to_list/1) ++ [["limit", pick(0..3)]]}, else: query
      end)

    options = if Process.get(:mnesia) and kind in ~w(first list), do: Map.put(options, "query", %{"sort" => [["id", pick(~w(asc desc))]]}), else: options

    options =
      cond do
        # The original ignores the limit of an action when there is a query, and the action when there is none
        options["read_action"] == "recent" and options["query"] != nil -> Map.delete(options, "read_action")
        path == ["read_posts"] -> options |> Map.put_new("query", %{"sort" => [["id", "asc"]]}) |> Map.delete("read_action")
        true -> options
      end

    ["aggregate", a(name), kind, path, options]
  end

  # `count(posts, query: [..])` in an expression
  defp inline(resource, depth) do
    unrelated? = chance(40)
    {path, target} = if unrelated?, do: pick([{"Author", "Author"}, {"Post", "Post"}, {"Tag", "Tag"}]), else: pick(@related[resource])
    fields = @fields[target]
    kind = pick(if(Process.get(:mnesia), do: ~w(count count sum min max avg), else: ~w(count count sum min max avg first)))
    over = if unrelated?, do: ["res", path], else: ["ref", Enum.drop(path, -1), List.last(path)]

    named =
      if(kind != "count" or chance(30), do: [["field", ["v", a(pick(fields.int))]]], else: []) ++
        if(chance(60), do: [["query", ["kw", [["filter", inline_condition(target, unrelated? && resource, depth)]]]]], else: []) ++
        if(chance(15), do: [["default", ["v", 9]]], else: []) ++
        if(chance(15) and not unrelated? and kind == "count", do: [["uniq?", ["v", true]]], else: [])

    ["call", [], kind, [over], named]
  end

  defp inline_condition(target, parent, depth) do
    if depth > 0 and chance(30), do: ["op", ">", inline(target, depth - 1), ["v", pick(0..3)]], else: condition(target, parent)
  end

  defp exists(resource, depth) do
    if chance(60) do
      target = pick(~w(Author Post Tag Comment))
      ["exists_in", target, inside(target, resource, depth)]
    else
      {path, target} = pick(@related[resource])
      ["exists", [], path, inside(target, nil, depth)]
    end
  end

  defp inside(target, parent, depth) do
    cond do
      depth > 1 and chance(40) -> ["and", condition(target, parent), exists(target, depth - 1)]
      depth > 1 and chance(30) -> ["op", ">", inline(target, 0), ["v", pick(0..2)]]
      true -> condition(target, parent)
    end
  end

  defp condition(target, parent) do
    field = pick(@fields[target].int)

    if parent && chance(60),
      do: ["op", pick(~w(== > <)), ["ref", [], field], ["parent", ["ref", [], pick(@fields[parent].int)]]],
      else: ["op", pick(~w(== > < >=)), ["ref", [], field], ["v", pick(0..5)]]
  end
end

[seed, count, file] = System.argv()
:rand.seed(:exsss, String.to_integer(seed))
lines = for _ <- 1..String.to_integer(count), do: [JSON.encode!(Q.Aggregates.request()), "\n"]
File.write!(file, lines)
