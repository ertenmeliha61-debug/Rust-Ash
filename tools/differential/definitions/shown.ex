# What records, queries and changesets look like, for random ones about the resources in
# cases/shown.ex. Each case says how to make them.
defmodule Shown do
  @id "018ecb40-c457-73e6-a400-000398daddd9"

  def cases(count, seed) do
    :rand.seed(:exsss, {seed, 11, 11})
    for _ <- 1..count, kind <- ["record", "query", "changeset"], do: shown(kind)
  end

  defp shown(kind) do
    spec = spec(kind)
    shown = spec |> make() |> inspect(limit: :infinity, printable_limit: :infinity, width: :infinity, custom_options: [sort_maps: true]) |> clean()

    spec |> Map.new(fn {name, value} -> {to_string(name), Terms.encode(value)} end) |> Map.merge(%{"kind" => kind, "shown" => shown})
  end

  defp clean(text), do: String.replace(text, ~r/, __meta__: #Ecto.Schema.Metadata<.*?>|\e\[\d+m/, "")

  defp pick(list), do: Enum.random(list)
  defp chance(percent), do: :rand.uniform(100) <= percent
  defp some(options, percent), do: Enum.filter(options, fn _ -> chance(percent) end)

  # ------------------------------------------------------------------------------------- Specs

  defp spec("record") do
    resource = pick([Shown.Author, Shown.Post, Shown.Few])
    %{resource: resource, fields: fields(resource)}
  end

  defp spec("query") do
    resource = pick([Shown.Author, Shown.Author, Shown.Post])
    options = for {name, values} <- some(options(resource), 25), do: {name, pick(values)}

    %{
      resource: resource,
      tenant: if(chance(20), do: pick(["org", 5])),
      options: Enum.shuffle(options),
      page: if(chance(15), do: pick([[limit: 5], [limit: 5, offset: 2, count: true], [limit: 1, after: "x"], false])),
      action: if(chance(40), do: action(resource))
    }
  end

  defp spec("changeset") do
    resource = pick([Shown.Author, Shown.Author, Shown.Post])

    {action, input} =
      case resource do
        Shown.Author -> pick([{nil, %{}}, {:create, %{name: "a", age: 5}}, {:register, %{name: "a", code: "secret", posts: [%{title: "t"}]}}, {:register, %{password: "secret"}}, {:rename, %{name: "b", why: "so"}}, {:update, %{age: nil}}, {:destroy, %{}}])
        Shown.Post -> pick([{nil, %{}}, {:create, %{title: "a", score: "1.5"}}, {:update, %{title: nil}}, {:destroy, %{}}])
      end

    %{
      resource: resource,
      fields: fields(resource),
      action: action,
      input: input,
      tenant: if(chance(20), do: "org"),
      steps: resource |> steps() |> some(20)
    }
  end

  defp fields(Shown.Author) do
    some([id: @id, name: pick(["Zed", "a \"b\"\n"]), age: 5, admin?: true, password: "secret", address: %Shown.Address{street: "x", door_code: "1"}, tags: pick([[], ["a", "b"]]), data: %{"a" => 1, b: [1.5]}, posts: pick([[], [%Shown.Post{id: 1, title: "t"}]]), best_post: nil, shout: "Zed!", hidden: "secret", post_count: 2, calculations: %{n: 1}, aggregates: %{"m" => 2}], 40)
  end

  defp fields(Shown.Post), do: some([id: 1, title: "t", body: "long", score: Decimal.new("1.50"), org: "org", inserted_at: ~U[2024-01-31 10:00:00.123456Z], author_id: @id, author: %Shown.Author{id: @id, name: "Zed", password: "secret"}], 40)
  defp fields(Shown.Few), do: some([id: @id, name: "n", a: "a", b: :x, secret: "secret"], 60)

  defp action(Shown.Author), do: pick([{:read, %{}}, {:search, %{min: 1}}, {:search, %{min: 1, secret: "secret", limit: 3}}])
  defp action(Shown.Post), do: {:read, %{}}

  defp options(Shown.Author) do
    [
      filter: [[name: "x"], [age: [gt: 5]], [name: "x", admin?: true], [password: "secret"], [posts: [title: "a"]], [or: [[name: "a"], [age: [is_nil: true]]]], [name: [in: ["a", "b"]]]],
      sort: [[:name], [name: :desc], [name: :asc, age: :desc_nils_last], [:post_count], [shout: :desc], [{:greeting, {%{salute: "Hi"}, :asc}}], "name"],
      distinct: [[:name], [:name, :age]],
      distinct_sort: [[:age], [name: :desc]],
      limit: [0, 5],
      offset: [0, 5],
      load: [[:posts], [posts: [:author]], [:post_count], [greeting: %{salute: "x"}], [:shout, :first_title], [posts: [author: [:shout]]], [:hidden], :name],
      select: [[:name], [:name, :age], []],
      context: [%{a: 1}],
      aggregate: [{:n, :count, :posts}, {:t, :first, [:posts], [field: :title]}, {"s", :sum, :posts, [field: :score]}, {:e, :exists, :posts}]
    ]
  end

  defp options(Shown.Post) do
    [
      filter: [[title: "x"], [author: [name: "x"]], [score: [greater_than: Decimal.new("1.5")]], [inserted_at: ~U[2024-01-31 10:00:00.000001Z]]],
      sort: [[:title], [score: :desc]],
      load: [[:author], [author: [:posts, :shout]]],
      select: [[:title]],
      limit: [1]
    ]
  end

  defp steps(Shown.Author) do
    [
      change_attribute: {:name, pick(["n", nil])},
      change_attribute: {:tags, ["a"]},
      force_change_attribute: {:password, "secret"},
      change_attribute: {:address, %{street: "s"}},
      set_context: %{a: 1},
      set_argument: {:code, "secret"},
      filter: [name: "x"],
      select: [:name, :age],
      load: pick([[:posts], [:shout]]),
      manage_relationship: {:posts, [%{title: "x"}], [type: pick([:append, :direct_control])]},
      manage_relationship: {:best_post, nil, [on_missing: :unrelate, on_match: {:update, :update}]}
    ]
  end

  defp steps(Shown.Post) do
    [
      change_attribute: {:title, "n"},
      change_attribute: {:score, 2},
      set_context: %{a: 1, b: %{c: 2}},
      manage_relationship: {:author, %{name: "x"}, [on_lookup: :relate, on_no_match: :error]},
      filter: [title: "x"]
    ]
  end

  # ------------------------------------------------------------------------------------- Making them

  def make(%{resource: resource, fields: fields, steps: steps} = spec) do
    record = struct(resource, fields)
    changeset = if spec.action in [nil, :create, :register], do: Ash.Changeset.new(resource), else: Ash.Changeset.new(record)

    changeset = if spec.tenant, do: Ash.Changeset.set_tenant(changeset, spec.tenant), else: changeset
    changeset = Enum.reduce(steps, changeset, &step/2)

    changeset =
      case spec.action do
        nil -> changeset
        action when action in [:create, :register] -> Ash.Changeset.for_create(changeset, action, spec.input)
        :destroy -> Ash.Changeset.for_destroy(changeset, :destroy, spec.input)
        action -> Ash.Changeset.for_update(changeset, action, spec.input)
      end

    # The port replaces the type by what it stands for
    relationships =
      Map.new(changeset.relationships, fn {name, inputs} ->
        {name, Enum.map(inputs, fn {input, opts} -> {input, opts |> Keyword.delete(:type) |> Enum.sort_by(&option_index/1)} end)}
      end)

    %{changeset | errors: [], relationships: relationships}
  end

  def make(%{resource: resource, options: options} = spec) do
    query = Ash.Query.new(resource)
    query = if spec.tenant, do: Ash.Query.set_tenant(query, spec.tenant), else: query
    query = Ash.Query.build(query, options)
    query = if is_nil(spec.page), do: query, else: Ash.Query.page(query, spec.page)

    query =
      case spec.action do
        nil -> query
        {action, input} -> Ash.Query.for_read(query, action, input)
      end

    %{query | errors: [], select: query.select && Enum.sort(query.select)}
  end

  def make(%{resource: resource, fields: fields}), do: struct(resource, fields)

  @options ~w(authorize? eager_validate? eager_validate_with on_no_match value_is_key order_is_key identity_priority use_identities on_lookup on_match on_missing error_path join_keys meta ignore? debug? bulk?)a
  defp option_index({name, _}), do: Enum.find_index(@options, &(&1 == name)) || raise("unknown option #{name}")

  defp step({:set_context, context}, changeset), do: Ash.Changeset.set_context(changeset, context)
  defp step({:filter, filter}, changeset), do: Ash.Changeset.filter(changeset, filter)
  defp step({:select, fields}, changeset), do: Ash.Changeset.select(changeset, fields)
  defp step({:load, load}, changeset), do: Ash.Changeset.load(changeset, load)
  defp step({name, arguments}, changeset), do: apply(Ash.Changeset, name, [changeset | Tuple.to_list(arguments)])
end
