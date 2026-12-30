# What seeds and generators make of random input about the resources in cases/seeded.ex.
defmodule Seeds do
  def cases(count, seed) do
    :rand.seed(:exsss, {seed, 5, 5})
    for index <- 1..count, do: seed(index)
  end

  defp pick(list), do: Enum.random(list)
  defp some(options, percent), do: Enum.filter(options, fn _ -> :rand.uniform(100) <= percent end)

  # ------------------------------------------------------------------------------------- Seeds

  defp seed(index) do
    resource = pick([Seeded.Author, Seeded.Author, Seeded.Post, Seeded.Group, Seeded.Profile])
    kind = pick(["seed", "seed", "record", "upsert", "update"])
    # Updates only know markers in the port
    input = input(resource, index, 2)
    input = if kind == "update", do: Map.reject(input, fn {_, value} -> value in [:__keep_nil__, :__skip__] end), else: input
    first = Map.merge(%{id: id(index)}, required(resource, index))

    spec = %{
      kind: kind,
      resource: resource,
      first: if(kind in ["upsert", "update"], do: first),
      input: Map.merge(input, if(kind == "upsert", do: pick([%{id: id(index)}, Map.take(first, [:email])]), else: %{})),
      identity: if(kind == "upsert" and resource == Seeded.Author, do: pick([nil, :unique_email])),
      tenant: if(:rand.uniform(5) == 1, do: "org")
    }

    result =
      try do
        %{"ok" => show(run(spec), index)}
      rescue
        error -> %{"error" => error(error)}
      end

    spec |> Map.new(fn {name, value} -> {to_string(name), Terms.encode(value)} end) |> Map.merge(%{"index" => index, "result" => result})
  end

  defp id(index), do: "00000000-0000-4000-8000-" <> String.pad_leading(to_string(index), 12, "0")

  defp required(Seeded.Author, index), do: %{name: "First", email: "first#{index}@x.y"}
  defp required(Seeded.Post, _), do: %{title: "first"}
  defp required(Seeded.Profile, index), do: %{author: %{name: "Zed", id: id(index + 1_000_000)}}
  defp required(_, _), do: %{}

  defp input(resource, index, depth) do
    values =
      case resource do
        Seeded.Author -> [name: pick(["Zed", "Zed", nil, 5]), email: "Zed#{index}@x.y", age: pick([5, "7", "x", 200, nil, :__keep_nil__, :__skip__]), color: pick([:red, "green", "blue"]), tags: pick([[], ["a"], nil, [1]]), state: pick([:old, "new"]), score: pick(["2.5", 3, nil]), nothing: 1]
        Seeded.Post -> [title: pick(["t", "t", nil, :__keep_nil__]), likes: pick([1, nil, :__skip__]), hidden: true]
        Seeded.Profile -> [bio: pick(["b", "", nil])]
        Seeded.Group -> [name: "g", org: "other"]
      end

    related = if depth > 0, do: related(resource, index, depth - 1), else: []
    Map.new(some(values, 60) ++ some(related, 30)) |> Map.merge(if(:rand.uniform(6) > 1, do: Map.take(required(resource, index), [:name, :title]), else: %{}))
  end

  defp related(Seeded.Author, index, depth) do
    [
      posts: pick([[], [input(Seeded.Post, index, depth)], [input(Seeded.Post, index, depth), %{title: "b"}], input(Seeded.Post, index, depth), nil]),
      profile: pick([nil, %{}, input(Seeded.Profile, index, depth)]),
      groups: pick([[], [%{name: "one"}, input(Seeded.Group, index, depth)]])
    ]
  end

  defp related(resource, index, depth) when resource in [Seeded.Post, Seeded.Profile], do: [author: input(Seeded.Author, index + 2_000_000, depth)]
  defp related(_, _, _), do: []

  defp run(%{kind: kind, resource: resource, input: input, tenant: tenant} = spec) do
    opts = [tenant: tenant]

    case kind do
      "seed" -> Ash.Seed.seed!(resource, input, opts)
      "record" -> Ash.Seed.seed!(struct(resource, input))
      # The port remembers the tenant like the others do
      "upsert" -> Ash.Seed.seed!(resource, spec.first, opts) && Ash.Seed.upsert!(resource, input, opts ++ [identity: spec.identity]) |> Ash.Resource.set_metadata(%{tenant: tenant})
      "update" -> Ash.Seed.seed!(resource, spec.first, opts) |> Ash.Seed.update!(input, opts)
    end
  end

  # The fields that are loaded. Generated ids are left out
  defp show(%resource{} = record, index) do
    names = Enum.map(Ash.Resource.Info.attributes(resource) ++ Ash.Resource.Info.relationships(resource), & &1.name)

    fields =
      for name <- names, value = Map.get(record, name), not match?(%Ash.NotLoaded{}, value), into: %{} do
        {to_string(name), show_field(value, index)}
      end

    %{"resource" => inspect(resource), "fields" => fields, "tenant" => record.__metadata__[:tenant]}
  end

  defp show_field(%{__meta__: _} = record, index), do: show(record, index)
  defp show_field([%{__meta__: _} | _] = records, index), do: Enum.map(records, &show(&1, index))
  defp show_field(<<_::binary-size(8), "-", _::binary-size(27)>> = id, _), do: if(String.starts_with?(id, "00000000"), do: id, else: "generated")
  defp show_field(value, _), do: Terms.encode(value)

  defp error(%{errors: errors}) do
    errors |> Enum.map(&[inspect(&1.__struct__), &1 |> Exception.message() |> String.trim()]) |> Enum.sort()
  end

  defp error(error), do: [["other", error |> Exception.message() |> String.split("\n") |> hd()]]

  # ------------------------------------------------------------------------------------- Generators

  @samples 300

  @doc "Which names generated input always has, may have, and which can be nil"
  def generators do
    actions = for {resource, names} <- [{Seeded.Author, [:create, :update, :register, :rename, :named, :destroy]}, {Seeded.Post, [:create, :update, :read]}, {Seeded.Profile, [:create]}, {Seeded.Group, [:create]}], name <- names, do: {resource, name}

    for {resource, action} <- actions, overrides <- [%{}, %{name: "given", title: "given"}, %{age: nil, posts: [%{title: "x"}], nothing: 1, secret: "s"}] do
      inputs = resource |> Ash.Generator.action_input(action, overrides) |> Enum.take(@samples)
      Map.merge(summary(inputs), %{"generator" => "action_input", "resource" => Terms.encode(resource), "action" => to_string(action), "overrides" => Terms.encode(overrides)})
    end ++
      for resource <- [Seeded.Author, Seeded.Post, Seeded.Profile, Seeded.Group, Seeded.Membership], overrides <- [%{}, %{name: "given", title: "given"}, %{posts: [%{title: "x"}], nothing: 1}] do
        inputs = resource |> Ash.Generator.seed_input(overrides) |> Enum.take(@samples)
        Map.merge(summary(inputs), %{"generator" => "seed_input", "resource" => Terms.encode(resource), "overrides" => Terms.encode(overrides)})
      end
  end

  defp summary(inputs) do
    names = inputs |> Enum.flat_map(&Map.keys/1) |> Enum.uniq()

    names =
      for name <- names, into: %{} do
        values = for input <- inputs, Map.has_key?(input, name), do: input[name]
        kinds = values |> Enum.map(&kind/1) |> Enum.uniq() |> Enum.sort()
        {to_string(name), %{"always" => length(values) == length(inputs), "kinds" => kinds}}
      end

    %{"names" => names}
  end

  defp kind(nil), do: "nil"
  defp kind(:__keep_nil__), do: "keep nil"
  defp kind(value) when is_integer(value), do: "integer"
  defp kind(value) when is_float(value), do: "float"
  defp kind(value) when is_boolean(value), do: "boolean"
  defp kind(value) when is_atom(value), do: "atom"
  defp kind(value) when is_binary(value), do: "text"
  defp kind(value) when is_list(value), do: "list"
  defp kind(%Decimal{}), do: "decimal"
  defp kind(%Ash.CiString{}), do: "case insensitive text"
  defp kind(%{}), do: "map"
end
