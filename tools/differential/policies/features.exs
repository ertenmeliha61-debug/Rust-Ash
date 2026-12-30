# Changes random cases, so that they are about one of the features below. Used by `generate.exs`.
defmodule Features do
  import Gen, only: [int: 2, pick: 1, chance: 1, maybe: 2, times: 3, one: 1, compact: 1, expr: 2, check: 2]

  def names, do: ~w(scopes logs domains manual_actions results embedded managed upserts keysets temporal mnesia authorizers interfaces)

  def apply(nil, w), do: w
  def apply("manual", w), do: w
  # The worlds of different features have names of their own, so that their cases can be mixed.
  def apply(name, w) do
    world = Map.update!(w, "name", &String.replace_prefix(&1, "W", Macro.camelize(name)))
    feature(name, world) |> Map.put("feature", name)
  end

  defp resources(w, fun), do: Map.update!(w, "resources", fn all -> Enum.map(all, fun) end)
  defp requests(w, fun), do: Map.update!(w, "requests", fn all -> Enum.map(all, fun) end)
  # Replaces some of the requests.
  defp more(w, percent, fun), do: requests(w, fn q -> if(q["op"] not in ~w(chart describe) and chance(percent), do: fun.(q), else: q) end)
  defp options(w) do
    tenancy = w["resources"] |> hd() |> get_in(["multitenancy", "strategy"])
    %{tenancy: tenancy, global: true}
  end
  defp put_opts(q, opts), do: Map.update(q, "opts", compact(opts), &Map.merge(&1, compact(opts)))
  defp actions(r, fun), do: Map.update!(r, "actions", fn all -> Enum.flat_map(all, &List.wrap(fun.(&1))) end)

  # ------------------------------------------------------------------------------------ Requests

  # The actor, tenant and context come from a scope, from options, or from both.
  defp feature("scopes", w) do
    more(w, 85, fn q ->
      {given, rest} = Map.split(q, ~w(actor tenant context authorize))
      other = Gen.common(options(w))
      scope = Enum.reduce(~w(actor tenant context authorize), %{}, fn name, scope ->
        cond do
          is_map_key(given, name) and chance(85) -> Map.put(scope, name, given[name])
          name == "actor" and chance(50) -> Map.put(scope, name, nil)
          true -> scope
        end
      end)
      # Given explicitly as well, sometimes with other values.
      own = for name <- ~w(actor tenant context authorize), chance(18), is_map_key(other, name), into: %{}, do: {name, other[name]}
      own = if chance(8), do: Map.put(own, "actor", nil), else: own
      own = if not is_map_key(scope, "tenant") and is_map_key(given, "tenant") and chance(70), do: Map.put_new(own, "tenant", given["tenant"]), else: own
      q = rest |> Map.merge(own) |> Map.put("scope", scope)
      # The changes of these need a record as the actor.
      q = if q["action"] in ~w(mine slow) or q["bulk_action"] in ~w(mine slow), do: Map.merge(q, %{"scope" => fix_actor(q["scope"])}) |> fix_actor(), else: q
      if chance(25) and (q["op"] in ~w(create update destroy action) or is_binary(q["action"])) and q["op"] in ~w(read stream count create update destroy action aggregate), do: Map.put(q, "built", true), else: q
    end)
  end
  defp fix_actor(q), do: if(is_map(q["actor"]) and is_map_key(q["actor"], "m"), do: Map.put(q, "actor", %{"rec" => ["User", 1]}), else: q)

  defp feature("logs", w) do
    config = %{
      "logs" => true,
      "log_policy_breakdowns" => maybe(50, fn -> pick(~w(error warning info)) end),
      "log_successful_policy_breakdowns" => maybe(35, fn -> pick(~w(error info debug)) end)
    }
    w
    |> Map.update!("config", &Map.merge(&1, compact(config)))
    |> more(100, fn q ->
      if q["op"] in ~w(can can? altered), do: put_opts(q, %{"log?" => maybe(35, fn -> chance(80) end), "log_policy_breakdown?" => maybe(35, fn -> chance(50) end)}), else: q
    end)
  end

  defp feature("domains", w) do
    domain = compact(%{"authorize" => one([{3, fn -> "always" end}, {3, fn -> "when_requested" end}, {1, fn -> nil end}]), "require_actor" => maybe(40, fn -> true end)})
    w
    |> Map.update!("domain", &Map.merge(&1, domain))
    |> more(45, fn q ->
      q = Map.put(q, "authorize", chance(50))
      if chance(30), do: Map.delete(q, "actor"), else: q
    end)
  end

  defp feature("keysets", w) do
    paged = %{"offset?" => true, "keyset?" => true, "required?" => false, "countable" => true}
    w = if chance(40), do: put_in(w, ["config", "secret"], "a secret"), else: w
    w
    |> resources(&actions(&1, fn a -> if a["name"] == "visible", do: Map.put(a, "pagination", paged), else: a end))
    |> more(80, fn q ->
      r = Gen.with_id()
      order = for name <- Enum.take_random(Gen.fields(r), int(1, 2)), do: [name, pick(~w(asc desc desc_nils_last asc_nils_first))]
      sort = one([
        {5, fn -> [["sort", order ++ [["id", "asc"]]]] end},
        {2, fn -> [["sort_input", Enum.map_join(order, ",", fn [f, _] -> pick(["", "-", "++", "--"]) <> f end) <> ",id"]] end},
        {1, fn -> [["sort", order], ["sort_input", pick(["", "-"]) <> pick(Gen.fields(r))]] end}
      ])
      steps = Enum.filter(Gen.query(r, 1), fn [k | _] -> k in ~w(filter filter_input select load) end)
      Map.take(q, ~w(actor tenant context))
      |> Map.merge(compact(%{"op" => "pages", "r" => r, "action" => pick(~w(search visible search)), "limit" => int(1, 3), "q" => steps ++ sort,
        "opts" => compact(%{"authorize_with" => maybe(10, fn -> "error" end)})}))
    end)
  end

  defp feature("upserts", w) do
    options = options(w)
    w
    # Of the identity, which is about a tenant when there are some.
    |> Map.update!("seeds", fn seeds -> Map.new(seeds, fn {name, rows} -> {name, if(name == "PostTag", do: rows, else: Enum.map(rows, &Map.put(&1, "score", &1["id"])))} end) end)
    |> resources(fn r -> if r["name"] in ~w(User Post Comment Tag), do: Map.put(r, "identities", [["by_score", ["score"]]]), else: r end)
    |> more(75, fn q ->
      r = Gen.with_id()
      one = fn i -> input = Gen.input(r, options, true); if(chance(75), do: Map.put(input, "id", i), else: Map.put(input, "score", int(0, 4))) end
      fields = Gen.attributes(r) -- ["id", "role"]
      opts = compact(%{
        "upsert?" => true, "upsert_identity" => maybe(20, fn -> "by_score" end), "upsert_fields" => maybe(40, fn -> Enum.take_random(fields, int(1, 3)) end),
        "upsert_condition" => maybe(20, fn -> expr(r, 0) end), "return_skipped_upsert?" => maybe(15, fn -> true end)
      })
      base = q |> Map.take(~w(actor tenant context authorize)) |> Map.merge(%{"r" => r, "action" => pick(~w(create create open)), "fresh" => true})
      if chance(60),
        do: Map.merge(base, %{"op" => "create", "input" => one.(int(1, 5)), "opts" => opts}),
        else: Map.merge(base, %{"op" => "bulk_create", "inputs" => for(i <- Enum.take_random(1..6, int(1, 3)), do: one.(i)), "opts" => Map.merge(opts, %{"return_records?" => true, "return_errors?" => true, "sorted?" => true})})
    end)
  end

  defp feature("interfaces", w) do
    defined = [
      %{"name" => "visible"}, %{"name" => "list", "action" => "read"}, %{"name" => "fetch", "action" => "read", "get_by" => ["id"]},
      %{"name" => "above_min", "action" => "search", "args" => ["min"]}, %{"name" => "make", "action" => "create"}, %{"name" => "change", "action" => "update"},
      %{"name" => "bump"}, %{"name" => "remove", "action" => "destroy"}, %{"name" => "ping", "args" => ["score"]}
    ]
    options = options(w)
    w
    |> resources(fn r -> if r["name"] != "PostTag", do: Map.put(r, "interfaces", defined), else: r end)
    |> more(80, fn q ->
      r = Gen.with_id()
      base = Map.take(q, ~w(actor tenant context)) |> Map.merge(%{"op" => "interface", "r" => r, "fresh" => true})
      target = fn -> one([{3, fn -> %{"id" => pick([1, 2])} end}, {1, fn -> %{"q" => Enum.filter(Gen.query(r, 0), fn [k | _] -> k in ~w(filter filter_input) end)} end}]) end
      call = one([
        {2, fn -> %{"function" => pick(~w(visible list)), "opts" => compact(%{"load" => maybe(40, fn -> Gen.load(r, 1) end)})} end},
        {2, fn -> %{"function" => "fetch", "args" => [int(1, 5)]} end},
        {1, fn -> %{"function" => "above_min", "args" => [int(0, 3)]} end},
        {2, fn -> %{"function" => "make", "input" => Gen.input(r, options, true)} end},
        {2, fn -> Map.merge(target.(), %{"function" => "change", "input" => Gen.input(r, options, false)}) end},
        {1, fn -> Map.put(target.(), "function", "bump") end},
        {1, fn -> Map.put(target.(), "function", "remove") end},
        {1, fn -> %{"function" => "ping", "args" => [int(1, 3)]} end}
      ])
      ask = compact(%{"ask" => maybe(35, fn -> "can_" end)})
      ask = if ask["ask"] && chance(50), do: Map.put(ask, "question", true), else: ask
      call = if ask["ask"], do: Map.delete(call, "opts"), else: call
      base |> Map.merge(call) |> Map.merge(ask)
    end)
  end

  # ---------------------------------------------------------------------------------- Definitions

  defp feature("manual_actions", w) do
    resources(w, fn r ->
      actions(r, fn
        %{"type" => "defaults", "v" => ["read", "destroy"]} ->
          [%{"type" => "defaults", "v" => ["read"]}, compact(%{"type" => "destroy", "name" => "destroy", "primary?" => true, "manual" => maybe(70, fn -> true end), "require_atomic?" => false})]
        %{"type" => type, "name" => name} = a when type in ~w(create update) and name in ~w(create open update slow) ->
          if chance(60), do: Map.merge(a, %{"manual" => true} |> Map.merge(if(type == "update", do: %{"require_atomic?" => false}, else: %{}))), else: a
        a -> a
      end)
    end)
  end

  defp feature("results", w) do
    w
    |> resources(fn r ->
      if r["name"] == "PostTag" do
        r
      else
        fetch = for as <- ~w(one many map) do
          load = Enum.take_random(Gen.computed(r["name"]) ++ Enum.map(Gen.relationships(r["name"]), &elem(&1, 0)), int(0, 2))
          %{"type" => "action", "name" => "fetch_#{as}", "run" => %{"records" => as, "load" => load}, "of" => r["name"]}
        end
        r = Map.update!(r, "actions", &(&1 ++ fetch))
        r = if r["authorizer"] && !r["field_policies"] && chance(70), do: Map.put(r, "field_policies", Gen.field_policies(r["name"], public(r))), else: r
        # Filters can not decide generic actions.
        if r["policies"] && chance(70), do: Map.update!(r, "policies", &([%{"t" => "bypass", "cond" => [%{"c" => "action_type", "v" => ["action"]}], "checks" => [["authorize_if", %{"c" => "always"}]]} | &1])), else: r
      end
    end)
    |> more(60, fn q ->
      r = Gen.with_id()
      q |> Map.take(~w(actor tenant context authorize)) |> Map.merge(%{"op" => "action", "r" => r, "action" => pick(~w(fetch_one fetch_many fetch_map)), "input" => %{}})
    end)
  end
  defp public(r) do
    for kind <- ~w(attributes calculations aggregates), f <- r[kind], f["public"] != false, do: f["name"]
  end

  defp feature("managed", w) do
    w
    |> resources(fn r ->
      actions(r, fn a ->
        if is_list(a["changes"]) and Enum.any?(a["changes"], &(hd(&1) == "manage")),
          do: Map.update!(a, "changes", &Enum.map(&1, fn
            ["manage", arg, name, type] -> ["manage", arg, name, type, compact(%{"authorize?" => maybe(35, fn -> chance(30) end), "bulk?" => maybe(20, fn -> true end)})]
            change -> change
          end)),
          else: a
      end)
    end)
    |> more(70, fn q ->
      options = options(w)
      comments = for id <- Enum.take_random(1..6, int(0, 3)), do: %{"m" => compact(%{"id" => id, "body" => maybe(30, &Gen.text/0)})}
      added = for id <- 1..int(0, 2)//1, do: %{"m" => %{"id" => 50 + id, "body" => Gen.text()}}
      base = Map.take(q, ~w(actor tenant context authorize)) |> Map.merge(%{"r" => "Post", "fresh" => true})
      pick([
        Map.merge(base, %{"op" => "create", "action" => "write", "input" => Map.put(Gen.input("Post", options, true), "comments", %{"l" => added}), "opts" => %{"load" => ["comments"]}}),
        Map.merge(base, %{"op" => "update", "action" => "replace", "id" => int(1, 4), "input" => %{"comments" => %{"l" => comments ++ if(chance(40), do: added, else: [])}}, "opts" => compact(%{"load" => maybe(40, fn -> ["comments"] end)})}),
        Map.merge(base, %{"op" => "bulk_update", "bulk_action" => "replace", "ids" => [1, 2], "input" => %{"comments" => %{"l" => comments}}, "opts" => %{"strategy" => ["stream"], "return_records?" => true, "return_errors?" => true}})
      ])
    end)
  end

  defp feature("embedded", w) do
    # Policies of embedded resources are asked like the ones of others, and only know the actor.
    simple = fn -> pick([%{"c" => "always"}, %{"c" => "always"}, %{"c" => "never"}, %{"c" => "actor_present"}, %{"c" => "actor_attribute_equals", "k" => "role", "v" => Gen.role()},
      %{"c" => "expr", "e" => ["==", ["ref", "number"], int(0, 3)]}, %{"c" => "expr", "e" => ["==", ["ref", "holder"], ["actor", "id"]]}]) end
    rules = fn -> times(1, 2, fn -> [pick(~w(authorize_if authorize_if forbid_if authorize_unless)), simple.()] end) end
    card = compact(%{
      "name" => "Card", "embedded" => true,
      "attributes" => [%{"name" => "number", "type" => "integer"}, %{"name" => "holder", "type" => "integer"}, %{"name" => "pin", "type" => "string"}],
      "calculations" => [%{"name" => "shown", "type" => "string", "expr" => ["<>", ["ref", "pin"], "!"]}],
      "actions" => [%{"type" => "defaults", "v" => ["read", "destroy", ["create", ~w(number holder pin)], ["update", ~w(number holder pin)]]}],
      "policies" => [%{"t" => "policy", "checks" => [["authorize_if", %{"c" => "always"}]]}] ++ if(chance(30), do: [%{"t" => "policy", "cond" => [%{"c" => "action_type", "v" => [pick(~w(read create update))]}], "checks" => rules.()}], else: []),
      "field_policies" => [%{"fields" => pick([["pin"], ["pin", "shown"], ["number"], ["shown"]]), "checks" => rules.()}, %{"fields" => "*", "checks" => [["authorize_if", %{"c" => "always"}]]}]
    })
    fields = fn -> %{"number" => int(0, 3), "holder" => int(1, 4), "pin" => Gen.text()} end
    value = fn -> %{"m" => fields.()} end
    made = fn -> %{"embed" => ["Card", fields.()]} end
    attributes = [%{"name" => "card", "type" => ["embedded", "Card"]}, %{"name" => "cards", "type" => ["array", ["embedded", "Card"]]}]
    w = Map.put(w, "embedded", [card])
    w = resources(w, fn r ->
      if r["name"] in ~w(User Post) do
        r
        |> Map.update!("attributes", &(&1 ++ attributes))
        |> actions(fn a -> if a["accept"] && a["name"] != "bump", do: Map.update!(a, "accept", &(&1 ++ ["card", "cards"])), else: a end)
      else
        r
      end
    end)
    w = Map.update!(w, "seeds", fn seeds ->
      Map.new(seeds, fn {name, rows} ->
        {name, if(name in ~w(User Post), do: Enum.map(rows, &Map.merge(&1, compact(%{"card" => maybe(80, made), "cards" => %{"l" => times(0, 2, made)}}))), else: rows)}
      end)
    end)
    more(w, 60, fn q ->
      cond do
        q["r"] not in ~w(User Post) -> q
        q["op"] in ~w(create update) -> Map.update(q, "input", %{}, &Map.merge(&1, compact(%{"card" => maybe(60, value), "cards" => maybe(40, fn -> %{"l" => times(0, 2, value)} end)})))
        q["op"] == "read" -> Map.update(q, "q", [], &(&1 ++ [["load", [pick([["card", ["shown"]], ["cards", ["shown"]]])]]]))
        true -> q
      end
    end)
  end

  defp feature("temporal", w) do
    # Two versions of every record, the second one with other values.
    versions = fn row ->
      changed = Map.merge(row, compact(%{"score" => int(0, 4), "secret" => Gen.text()}))
      change = int(20, 40)
      [Map.put(row, "valid_at", %{"period" => [0, change]}), Map.put(changed, "valid_at", %{"period" => [change, if(chance(80), do: nil, else: 60)]})]
    end
    temporal = Enum.take_random(~w(Post Comment User Tag), int(1, 4))
    w
    |> resources(fn r -> if r["name"] in temporal, do: Map.put(r, "temporal", "valid_at"), else: r end)
    |> Map.update!("seeds", fn seeds -> Map.new(seeds, fn {name, rows} -> {name, if(name in temporal, do: Enum.flat_map(rows, versions), else: rows)} end) end)
    |> more(75, fn q ->
      day = pick([5, 10, 25, 30, 35, 50, 70])
      # An actor from another instant is refused.
      case q do
        %{"op" => "can_see_fields"} -> q
        %{"actor" => %{"rec" => [resource, id | load]}} ->
          if chance(90), do: Map.merge(q, %{"as_of" => day, "actor" => %{"rec" => [resource, id, List.first(load) || [], day]}}), else: Map.put(q, "as_of", day)
        _ -> Map.put(q, "as_of", day)
      end
    end)
  end

  defp feature("mnesia", w) do
    resources(w, fn r ->
      if get_in(r, ["multitenancy", "strategy"]) != "context", do: r |> Map.put("layer", "mnesia") |> Map.delete("transactions"), else: r
    end)
  end

  defp feature("authorizers", w) do
    small = fn r -> pick([expr(r, 0), ["val", true], ["val", false], expr(r, 1)]) end
    script = fn r ->
      strict = for type <- ~w(read create update destroy action), chance(45), into: %{} do
        {type, one([
          {3, fn -> ["filter", small.(r)] end}, {2, fn -> "continue" end}, {2, fn -> ["filter_and_continue", small.(r)] end},
          {2, fn -> "authorized" end}, {1, fn -> "forbidden" end}, {if(chance(30), do: 1, else: 0), fn -> "error" end}
        ])}
      end
      compact(%{
        "strict" => strict,
        "check" => one([{4, fn -> ["data", pick(Gen.integers(r)), int(1, 3)] end}, {3, fn -> "authorized" end}, {1, fn -> "forbidden" end}, {if(chance(30), do: 1, else: 0), fn -> "error" end}]),
        "alter_filter" => maybe(25, fn -> if(chance(90), do: expr(r, 0), else: "error") end),
        "alter_sort" => maybe(20, fn -> if(chance(90), do: "reverse", else: "error") end),
        "add_calculations" => maybe(25, fn -> if(chance(90) and Gen.computed(r) != [], do: pick(Gen.computed(r)), else: "error") end),
        "hides" => maybe(30, fn -> if(chance(90), do: pick(Gen.strings(r) ++ ["score"]), else: "error") end)
      })
    end
    w
    |> Map.put("events", true)
    |> resources(fn r ->
      if r["name"] == "PostTag" do
        r
      else
        names = Enum.take_random(~w(first second) ++ if(r["authorizer"], do: ["policies"], else: []), int(1, 3))
        r = Map.merge(r, %{"authorizers" => names, "scripts" => Map.new(names -- ["policies"], &{&1, script.(r["name"])})})
        if "policies" in names, do: r, else: r |> Map.drop(~w(policies field_policies private_fields default_access)) |> Map.put("authorizer", false)
      end
    end)
  end

  def unused, do: {&check/2, &compact/1}
end
