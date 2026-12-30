# Runs stories with the original:
#
#     mix run --no-compile --no-deps-check run.exs worlds.exs stories.jsonl results.jsonl
#
# Every line of `stories.jsonl` has a world, records to begin with and operations. A line of the results has
# what each of them returns, and what it changes in the tables. See ../README.md.

[worlds, stories, results] = System.argv()
Code.require_file("../reading/codec.exs", __DIR__)
Code.require_file("support.exs", __DIR__)
Code.require_file(worlds)

defmodule Q.Story do
  import Q.Codec
  alias Q.Runner

  # Between them, and long before and after, records are read to see everything that is stored
  @instants ~w(1990-01-01T00:00:00Z 2020-06-15T06:00:00Z 2095-01-01T00:00:00Z) ++
              for(y <- [2020, 2021], m <- 1..12, do: "#{y}-#{String.pad_leading("#{m}", 2, "0")}-01T00:00:00Z")
  @tenants [nil, 1, 2, "t1", "t2"]

  def run(%{"world" => world} = story) do
    world = String.to_atom(world)
    resources = Module.concat([Q, world, Domain]) |> Ash.Domain.Info.resources() |> Enum.reject(&Ash.Resource.Info.embedded?/1)
    Enum.each(resources, &clear/1)
    Process.delete(:seen)
    for seed <- story["seed"] || [], do: go(seed, world)

    {results, _} =
      Enum.map_reduce(story["ops"], snapshot(resources), fn op, before ->
        result = result(op, world)
        seen = Process.delete(:seen)
        now = if op["op"] in ~w(create update destroy bulk_create bulk_update bulk_destroy update_many seed action), do: snapshot(resources), else: before

        result = if seen, do: Map.put(result, "seen", encode(seen)), else: result
        changes = changes(before, now)
        {if(changes == %{}, do: result, else: Map.put(result, "state", changes)), now}
      end)

    %{"id" => story["id"], "results" => results}
  end

  # Tables -----------------------------------------------------------------------------------------

  defp clear(resource) do
    case Ash.DataLayer.data_layer(resource) do
      Ash.DataLayer.Ets -> for tenant <- tenants(resource), do: Ash.DataLayer.Ets.stop(resource, tenant)
      Ash.DataLayer.Mnesia -> clear_mnesia(resource)
    end
  end

  # Tables of tenants are made when they are used
  defp clear_mnesia(resource) do
    name = to_string(Ash.DataLayer.Mnesia.Info.table(resource))

    for table <- :mnesia.system_info(:tables), String.starts_with?(to_string(table), name),
        do: :mnesia.clear_table(table)
  end

  defp tenants(resource),
    do: if(Ash.Resource.Info.multitenancy_strategy(resource) == :context, do: @tenants, else: [nil])

  @doc "All records, with every version of temporal ones. The table is read as the data layer does it."
  def snapshot(resources) do
    Map.new(resources, fn resource ->
      instants =
        if Ash.Resource.Info.temporal?(resource),
          do: [nil | Enum.map(@instants, &elem(DateTime.from_iso8601(&1), 1))],
          else: [nil]

      records =
        for tenant <- tenants(resource), instant <- instants, record <- all(resource, tenant, instant), into: %{} do
          record = encode(record)
          fields = Map.reject(record["f"], fn {_, value} -> is_nil(value) end)
          key = Enum.map(key_fields(resource), &fields[to_string(&1)])
          {JSON.encode!([tenant | key]), if(tenant, do: Map.put(fields, "$tenant", tenant), else: fields)}
        end

      {resource |> Module.split() |> List.last(), records}
    end)
  end

  defp key_fields(resource),
    do: Ash.Resource.Info.primary_key(resource) ++ List.wrap(Ash.Resource.Info.temporal_attribute(resource))

  defp all(resource, tenant, instant) do
    query = Ash.DataLayer.resource_to_query(resource, nil)
    {:ok, query} = Ash.DataLayer.set_context(resource, query, %{})
    {:ok, query} = if tenant, do: Ash.DataLayer.set_tenant(resource, query, tenant), else: {:ok, query}
    instant = if Ash.Resource.Info.temporal?(resource), do: instant || DateTime.utc_now(), else: nil
    {:ok, query} = if instant, do: Ash.DataLayer.set_as_of(resource, query, instant), else: {:ok, query}
    {:ok, records} = Ash.DataLayer.run_query(query, resource)
    records
  end

  defp changes(before, now) do
    for {name, records} <- now,
        old = before[name],
        added = for({key, record} <- Enum.sort(records), old[key] != record, do: record),
        removed = for({key, _} <- Enum.sort(old), not is_map_key(records, key), do: key),
        added != [] or removed != [],
        into: %{},
        do: {name, %{"+" => added, "-" => removed}}
  end

  # Operations -------------------------------------------------------------------------------------

  defp result(op, l) do
    case go(op, l) do
      %{} = result when not is_struct(result) -> result
      {:ok, result} -> %{"ok" => encode(result)}
      {:ok, result, _notifications} -> %{"ok" => encode(result)}
      :ok -> %{"ok" => nil}
      {:error, error} -> %{"error" => error(Ash.Error.to_error_class(error))}
      {:pages, pages} -> %{"pages" => pages}
    end
  rescue
    error -> %{"error" => raised(error), "raised" => true}
  catch
    :throw, :skipped -> %{"skipped" => true}
    kind, reason -> %{"error" => %{"exception" => "#{kind}", "message" => clean(inspect(reason))}}
  end

  defp raised(%name{} = error) do
    error(if function_exported?(name, :splode_error?, 0), do: Ash.Error.to_error_class(error), else: error)
  end

  defp go(%{"op" => "seed"} = op, l), do: {:ok, Ash.Seed.seed!(resource(op["r"], l), input(op, l), opts(op, l))}

  defp go(%{"op" => "create"} = op, l) do
    resource = resource(op["r"], l)

    write(op, l, fn action, input, opts -> Ash.Changeset.for_create(resource, action, input, opts) end, fn
      :input, input, opts -> Ash.create(resource, input, opts)
      changeset, nil, opts -> Ash.create(changeset, opts)
    end)
  end

  defp go(%{"op" => "update"} = op, l) do
    record = record(op["rec"], l)

    write(op, l, fn action, input, opts -> Ash.Changeset.for_update(record, action, input, opts) end, fn
      :input, input, opts -> Ash.update(record, input, opts)
      changeset, nil, opts -> Ash.update(changeset, opts)
    end)
  end

  defp go(%{"op" => "destroy"} = op, l) do
    record = record(op["rec"], l)
    returned = op["opts"]["return_destroyed?"]

    write(op, l, fn action, input, opts -> Ash.Changeset.for_destroy(record, action, input, opts) end, fn
      :input, input, opts -> Ash.destroy(record, Keyword.put(opts, :input, input))
      changeset, nil, opts -> Ash.destroy(changeset, opts)
    end)
    |> case do
      {:ok, record} -> if returned, do: {:ok, record}, else: :ok
      other -> other
    end
  end

  defp go(%{"op" => "bulk_create"} = op, l),
    do: decode(op["inputs"], l) |> Ash.bulk_create(resource(op["r"], l), atom(op["a"]), opts(op, l)) |> bulk()

  defp go(%{"op" => "bulk_update"} = op, l),
    do: target(op, l) |> Ash.bulk_update(atom(op["a"]), input(op, l), opts(op, l)) |> bulk()

  defp go(%{"op" => "bulk_destroy"} = op, l),
    do: target(op, l) |> Ash.bulk_destroy(atom(op["a"]), input(op, l), opts(op, l)) |> bulk()

  defp go(%{"op" => "update_many"} = op, l) do
    op["inputs"]
    |> Enum.map(fn [target, input] ->
      {if(is_map_key(target, "r"), do: record(target, l), else: decode(target, l)), decode(input, l)}
    end)
    |> Ash.update_many(resource(op["r"], l), atom(op["a"]), opts(op, l))
    |> bulk()
  end

  defp go(%{"op" => "action"} = op, l) do
    {late, opts} = late(op, l)
    resource(op["r"], l) |> Ash.ActionInput.for_action(atom(op["a"]), input(op, l), opts) |> Ash.run_action(late)
  end

  # What a changeset, query or input looks like
  defp go(%{"op" => "build"} = op, l) do
    subject = subject(op, l)
    subject = Enum.reduce(op["then"] || [], subject, fn ["as_of", at], subject -> set_as_of(subject, decode(at, l)) end)

    changes =
      case subject do
        %Ash.Changeset{} -> encode([subject.attributes, Enum.map(subject.atomics, &elem(&1, 0))])
        _ -> nil
      end

    %{
      "ok" => encode([subject.as_of, subject.context[:shared][:as_of], subject.valid?]),
      "changes" => changes,
      "errors" => Enum.map(subject.errors, &error/1)
    }
  end

  defp go(%{"op" => "can"} = op, l) do
    {actor, opts} = Keyword.pop(opts(op, l), :actor)

    subject =
      if op["subject"] do
        subject(op, l)
      else
        target = if op["rec"], do: record(op["rec"], l), else: resource(op["r"], l)
        {target, atom(op["a"]), input(op, l)}
      end

    Ash.can(subject, actor_record(actor, op, l), opts)
  end

  defp go(%{"op" => "loaded"} = op, l) do
    record = Ash.load!(record(op["rec"], l), Runner.load(op["load"], l))
    {:ok, for(path <- op["paths"], do: Ash.Resource.loaded?(record, atoms(path), opts(op, l)))}
  end

  # Reads something again, or loads on it, as of when it was read
  defp go(%{"op" => "again"} = op, l) do
    record = record(op["rec"], l)
    if op["load"], do: Ash.load(record, Runner.load(op["load"], l), opts(op, l)), else: Ash.reload(record, opts(op, l))
  end

  defp go(op, l), do: Runner.go(op, l)

  defp actor_record(actor, op, l), do: if(op["actor"], do: record(op["actor"], l), else: actor)

  defp subject(op, l) do
    opts = opts(op, l)

    case op["subject"] do
      "create" -> Ash.Changeset.for_create(resource(op["r"], l), atom(op["a"]), input(op, l), opts)
      "update" -> Ash.Changeset.for_update(record(op["rec"], l), atom(op["a"]), input(op, l), opts)
      "destroy" -> Ash.Changeset.for_destroy(record(op["rec"], l), atom(op["a"]), input(op, l), opts)
      "read" -> Ash.Query.for_read(resource(op["r"], l), atom(op["a"]), input(op, l), opts)
      "action" -> Ash.ActionInput.for_action(resource(op["r"], l), atom(op["a"]), input(op, l), opts)
    end
  end

  defp set_as_of(%Ash.Query{} = query, at), do: Ash.Query.as_of(query, at)
  defp set_as_of(%Ash.Changeset{} = changeset, at), do: Ash.Changeset.as_of(changeset, at)
  defp set_as_of(%Ash.ActionInput{} = input, at), do: Ash.ActionInput.set_as_of(input, at)

  # Single writes: with input, or with a changeset. Some options can be given when it is run, too.
  defp write(op, l, build, run) do
    if op["via"] == "input" do
      run.(:input, input(op, l), [{:action, atom(op["a"])} | opts(op, l)])
    else
      {late, opts} = late(op, l)
      {own, build_opts} = Keyword.split(opts, [:return_destroyed?, :load])
      changeset = build.(atom(op["a"]), input(op, l), build_opts)
      changeset = if op["as_of"], do: Ash.Changeset.as_of(changeset, decode(op["as_of"], l)), else: changeset
      run.(changeset, nil, own ++ late)
    end
  end

  defp late(op, l) do
    late = op["late"] || []
    Keyword.split(opts(op, l), Enum.map(late, &String.to_atom/1))
  end

  defp input(op, l), do: decode(op["input"] || %{"m" => []}, l)
  defp target(%{"recs" => records}, l), do: Enum.map(records, &record(&1, l))
  defp target(%{"q" => query}, l), do: Runner.query(query, l)

  @doc "A record, as it was at some time and for some tenant."
  def record(%{"r" => name, "id" => id} = reference, l) do
    case Ash.get(resource(name, l), decode(id, l), [authorize?: false, error?: false] ++ opts(reference, l)) do
      {:ok, %{} = record} -> record
      _ -> throw(:skipped)
    end
  end

  defp opts(op, l) do
    {own, others} = Map.split(op["opts"] || %{}, ~w(strategy transaction upsert_fields upsert_identity upsert_condition
      select return_nothing? input))

    Runner.opts(%{"opts" => others}, l) ++
      Enum.map(own, fn
        {name, names} when name in ~w(strategy upsert_fields select) and is_list(names) -> {atom(name), atoms(names)}
        {"upsert_condition", expr} -> {:upsert_condition, expr(expr, l)}
        {name, value} when is_binary(value) -> {atom(name), atom(value)}
        {name, value} -> {atom(name), value}
      end)
  end

  defp bulk(%Ash.BulkResult{} = result) do
    %{
      "status" => to_string(result.status),
      # The original counts no error when a transaction around everything is rolled back
      "error_count" => if(result.status == :error, do: max(result.error_count, 1), else: result.error_count),
      "errors" => result.errors && Enum.map(result.errors, &error(Ash.Error.to_error_class(&1))),
      "records" => result.records && encode(result.records)
    }
  end
end

# Errors in other processes would end this one
Application.put_env(:ash, :disable_async?, true)
for world <- [Q.TenantsMnesia, Q.Layers, Q.LayersMnesia], do: Ash.DataLayer.Mnesia.start(Module.concat(world, Domain))

File.open!(results, [:write, :utf8, :delayed_write], fn file ->
  for line <- File.stream!(stories) do
    IO.write(file, [line |> JSON.decode!() |> Q.Story.run() |> JSON.encode!(), "\n"])
  end
end)
