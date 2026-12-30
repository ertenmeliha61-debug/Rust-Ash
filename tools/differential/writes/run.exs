# Runs the scenarios of a file with the original, and writes one result per line:
#
#     mix run --no-compile --no-deps-check run.exs domain.exs scenarios.jsonl results.jsonl
#
# See ../README.md.

[domain, scenarios, results] = System.argv()
Code.require_file("support.exs", __DIR__)
Code.require_file(domain)

defmodule Diff.Decode do
  @moduledoc "Input and options, written as JSON."
  import Ash.Expr

  def value(":" <> atom), do: String.to_atom(atom)
  def value(list) when is_list(list), do: Enum.map(list, &value/1)

  def value(%{} = map) do
    case Map.to_list(map) do
      [{"$dec", text}] -> Decimal.new(text)
      [{"$ci", text}] -> Ash.CiString.new(text)
      [{"$date", text}] -> Date.from_iso8601!(text)
      [{"$at", text}] -> text |> DateTime.from_iso8601() |> elem(1)
      [{"$map", pairs}] -> Map.new(pairs, fn [key, value] -> {value(key), value(value)} end)
      [{"$kw", pairs}] -> Enum.map(pairs, fn [key, value] -> {String.to_atom(key), value(value)} end)
      [{"$tuple", items}] -> items |> Enum.map(&value/1) |> List.to_tuple()
      [{"$expr", name}] -> expression(name)
      [{"$record", reference}] -> Diff.Run.record(reference)
      [{"$detail", fields}] -> struct(Diff.Detail, value(fields))
      pairs -> Map.new(pairs, fn {key, value} -> {key, value(value)} end)
    end
  end

  def value(value), do: value

  def expression("qty+1"), do: expr(qty + 1)
  def expression("qty*2"), do: expr(qty * 2)
  def expression("qty-60"), do: expr(qty - 60)
  def expression("7"), do: expr(3 + 4)
  def expression("name<>x"), do: expr(name <> "x")
  def expression("nil"), do: expr(nil)
  def expression("active"), do: expr(active)
  def expression("active==true"), do: expr(active == true)
  def expression("qty>10"), do: expr(qty > 10)
  def expression("count>0"), do: expr(count > 0)
  def expression("qty<50"), do: expr(qty < 50)
  def expression("false"), do: expr(false)
  def expression("kind==a"), do: expr(kind == :a)
  def expression("id in 1,2,3"), do: expr(id in [1, 2, 3])
  def expression("state==open"), do: expr(state == :open)
  def expression("hidden==false"), do: expr(hidden == false)
  def expression("upsert qty"), do: expr(upsert_conflict(:qty) > 10)
  def expression("error"), do: expr(error(Ash.Error.Changes.InvalidAttribute, %{field: :qty, message: "from the filter"}))

  @doc "Options: a map of names to values."
  def options(nil), do: []

  def options(options) do
    options
    |> Enum.sort()
    |> Enum.map(fn
      {"context", %{} = context} ->
        {:context, context |> value() |> Map.new(fn {key, value} -> {String.to_atom(key), context(key, value)} end)}

      {name, %{} = updates} when name in ["atomic_update", "private_arguments"] ->
        {String.to_atom(name), Map.new(updates, fn {key, value} -> {String.to_atom(key), value(value)} end)}

      {name, value} ->
        {String.to_atom(name), value(value)}
    end)
  end

  defp context("shared", shared), do: Map.new(shared, fn {key, value} -> {String.to_atom(key), value} end)
  defp context(_, value), do: value
end

defmodule Diff.Encode do
  @moduledoc "Results, written as JSON."
  def value(nil), do: nil
  def value(value) when is_boolean(value) or is_integer(value), do: value
  def value(value) when is_binary(value), do: if(String.valid?(value), do: value, else: %{"$binary" => Base.encode16(value)})
  def value(value) when is_float(value), do: %{"$float" => value}

  def value(value) when is_atom(value) do
    case Atom.to_string(value) do
      "Elixir." <> name -> %{"$module" => name}
      name -> ":" <> name
    end
  end

  def value(value) when is_function(value), do: "$function"
  def value({Spark.Regex, :cache, [source, _]}), do: %{"$regex" => source}
  def value(value) when is_tuple(value), do: %{"$tuple" => value |> Tuple.to_list() |> Enum.map(&value/1)}

  def value([{key, _} | _] = list) when is_atom(key) do
    if Keyword.keyword?(list),
      do: %{"$kw" => Enum.map(list, fn {key, value} -> [to_string(key), value(value)] end)},
      else: Enum.map(list, &value/1)
  end

  def value(value) when is_list(value), do: Enum.map(value, &value/1)
  def value(%Decimal{} = value), do: %{"$dec" => Decimal.to_string(value, :normal)}
  def value(%Ash.CiString{} = value), do: %{"$ci" => to_string(value)}
  def value(%Date{} = value), do: %{"$date" => Date.to_iso8601(value)}
  def value(%DateTime{year: year}) when year > 2025, do: "$now"
  def value(%DateTime{} = value), do: %{"$at" => DateTime.to_iso8601(value)}
  def value(%Ash.Union{} = value), do: %{"$union" => [value(value.type), value(value.value)]}
  def value(%Ash.NotLoaded{}), do: "$not_loaded"
  def value(%Ash.ForbiddenField{}), do: "$forbidden"
  def value(%Regex{} = value), do: %{"$regex" => value.source}
  def value(%Ash.Resource.Actions.Argument{} = value), do: %{"$argument" => value.name}
  def value(%Ash.Notifier.Notification{} = value), do: notification(value)
  def value(%Ash.Changeset{}), do: "$changeset"
  def value(%Ash.Query{}), do: "$query"

  def value(%struct{} = value) do
    cond do
      is_exception(value) -> error(value)
      Ash.Resource.Info.resource?(struct) -> record(value)
      Ash.Expr.expr?(value) -> "$expr"
      true -> %{"$struct" => inspect(struct)}
    end
  end

  def value(%{} = map) do
    pairs = Enum.map(map, fn {key, value} -> [value(key), value(value)] end)
    %{"$map" => Enum.sort_by(pairs, fn [key, _] -> JSON.encode!(key) end)}
  end

  @doc "Fields without a value are left out."
  def record(%resource{} = record) do
    names =
      Enum.map(Ash.Resource.Info.attributes(resource), & &1.name) ++
        Enum.map(Ash.Resource.Info.calculations(resource), & &1.name) ++
        Enum.map(Ash.Resource.Info.aggregates(resource), & &1.name)

    fields =
      for name <- names,
          value <- [value(Map.get(record, name))],
          not is_nil(value),
          not (value == "$not_loaded" and is_nil(Ash.Resource.Info.attribute(resource, name))),
          into: %{},
          do: {to_string(name), value}

    related =
      for relationship <- Ash.Resource.Info.relationships(resource),
          value <- [Map.get(record, relationship.name)],
          not match?(%Ash.NotLoaded{}, value),
          into: %{},
          do: {to_string(relationship.name), related(value)}

    state = with %{state: state} <- Map.get(record, :__meta__), do: state
    state = if Ash.Resource.Info.embedded?(resource), do: nil, else: state

    fields
    |> Map.merge(related)
    |> Map.put("$is", resource |> Module.split() |> List.last())
    |> Map.put("$state", if(state && state != :loaded, do: to_string(state)))
    |> Map.reject(fn {_, value} -> value == nil end)
  end

  # Related records have no defined order
  defp related(records) when is_list(records),
    do: records |> Enum.map(&value/1) |> Enum.sort_by(&JSON.encode!(&1["id"] || [&1["item_id"], &1["label_id"]]))

  defp related(record), do: value(record)

  def notification(notification) do
    # What hooks return is completed in different cases, see `docs/porting.md`
    case notification.metadata do
      %{from: from} -> %{"resource" => value(notification.resource), "from" => from}
      _ -> full_notification(notification)
    end
  end

  defp full_notification(notification) do
    changeset = notification.changeset

    %{
      "resource" => value(notification.resource),
      "action" => value(notification.action && notification.action.name),
      "data" => value(notification.data),
      "actor" => value(notification.actor),
      "metadata" => value(notification.metadata),
      "for" => value(notification.for),
      "changes" =>
        case changeset do
          nil -> nil
          changeset -> value(changeset.attributes)
        end,
      "arguments" =>
        case changeset do
          nil -> nil
          changeset -> value(changeset.arguments)
        end,
      "before" =>
        case changeset do
          %{data: %{__struct__: Ash.Changeset.OriginalDataNotAvailable}} -> "$not_available"
          %{data: data, action_type: type} when type != :create -> value(data)
          _ -> nil
        end
    }
    |> Map.reject(fn {_, value} -> value == nil or value == %{"$map" => []} end)
  end

  def error(%{__struct__: struct} = error) when is_exception(error) do
    splode? = function_exported?(struct, :splode_error?, 0)

    cond do
      splode? and struct.error_class?() ->
        %{"class" => value(error.class), "errors" => Enum.map(error.errors, &error/1)}

      splode? ->
        %{
          "kind" => inspect(struct),
          "class" => value(error.class),
          "path" => value(error.path),
          "crumbs" => Enum.map(error.bread_crumbs, &String.replace(&1, ~r/^Exception raised in: /, "Error returned from: ")),
          "field" => value(Map.get(error, :field)),
          "fields" => value(Map.get(error, :fields)),
          "value" => value(Map.get(error, :value)),
          "vars" => %{"$map" => for({key, value} <- Enum.sort(error.vars || []), value != nil, do: [to_string(key), value(value)])},
          "text" => text(%{error | bread_crumbs: []})
        }
        |> Map.reject(fn {_, value} -> value in [nil, [], %{"$map" => []}] end)

      true ->
        %{"kind" => inspect(struct), "text" => Exception.message(error)}
    end
  end

  # Sometimes the changeset is returned as the error
  def error(%Ash.Changeset{errors: [error]}), do: error(error)
  def error(%Ash.Changeset{errors: errors}), do: error(Ash.Error.to_error_class(errors))
  def error(text) when is_binary(text), do: error(Ash.Error.to_ash_error(text))
  def error(other), do: %{"other" => inspect(other)}

  # The valid inputs are listed in no particular order.
  defp text(error) do
    text = error |> Exception.message() |> String.trim_trailing()

    # Expressions are written in the syntax of the language
    text = String.replace(text, ~r/( with filter: (.* )?if ).*/s, "\\1")
    # The end of a text of the original that was meant to be code
    text = String.replace(text, ~r/\s+"""}/, "")
    text = String.replace(text, "stale record of nil", "stale record of #{inspect(Diff.Run.resource(:Item))}")
    text = String.replace(text, ~r/`(atomic|change|batch_change|validate)\/\d`/, "`\\1`")

    text = String.replace(text, ~r/, __meta__: #Ecto.Schema.Metadata<.*?>/, "")
    # So do maps in texts
    text = Regex.replace(~r/^record with (.*) not found$/, text, fn _, keys ->
      "record with #{keys |> String.split(" | ") |> Enum.sort() |> Enum.join(" | ")} not found"
    end)

    case String.split(text, "\n* ") do
      [_] -> text
      [head | items] -> Enum.join([head | Enum.sort(items)], "\n* ")
    end
  end


  def log({:notification, notification}), do: ["notified", notification(notification)]
  def log({:other_notification, notification}), do: ["notified other", notification(notification)]
  def log(%Diff.Entry{value: value}), do: value(value)
end

defmodule Diff.Run do
  @moduledoc "Runs scenarios."
  alias Diff.{Decode, Encode}

  @resources [:Group, :Item, :Note, :Profile, :Label, :ItemLabel, :Flow, :Doc, :Page, :Memo]
  # Of resources that store the records of each one separately
  @tenants ["t1", "t2"]

  def scenario(%{"layer" => layer, "ops" => ops} = scenario) do
    Process.put(:layer, layer)
    Diff.State.reset(1)
    for resource <- resources(), do: clear(resource)

    for [name, attributes] <- scenario["seed"] || [] do
      resource = resource(name)
      {tenant, attributes} = Map.pop(attributes, "$tenant")
      attributes = Map.new(attributes, fn {key, value} -> {String.to_atom(key), Decode.value(value)} end)
      Ash.Seed.seed!(resource, attributes, tenant: tenant)
    end

    Diff.State.take_log()
    Process.put(:history, [snapshot()])

    results =
      ops
      |> Enum.with_index(1)
      |> Enum.map(fn {op, index} ->
        Diff.State.set_next_id(index * 1000)
        result = op(op)
        log = Diff.State.take_log() |> Enum.map(&Encode.log/1) |> by_resource()
        before = hd(Process.get(:history))
        now = snapshot()
        Process.put(:history, [now | Process.get(:history)])
        Diff.State.take_log()

        %{"result" => result, "log" => log, "state" => changes(before, now)}
        |> Map.reject(fn {_, value} -> value in [[], %{}] end)
      end)

    %{"id" => scenario["id"], "results" => results}
  end

  # Notifications are sent grouped by resource, in no particular order of the resources.
  defp by_resource(log) do
    log
    |> Enum.chunk_by(&(hd(&1) == "notified"))
    |> Enum.flat_map(fn
      [["notified" | _] | _] = sent -> Enum.sort_by(sent, fn [_, entry] -> JSON.encode!(entry["resource"]) end)
      others -> others
    end)
  end

  def resources do
    for name <- @resources, Code.ensure_loaded?(resource(name)), do: resource(name)
  end

  def resource(name), do: Module.concat([Diff, Process.get(:layer), name])

  defp clear(resource) do
    case Ash.DataLayer.data_layer(resource) do
      Ash.DataLayer.Ets ->
        for tenant <- tenants(resource), do: Ash.DataLayer.Ets.stop(resource, tenant)

      Ash.DataLayer.Mnesia ->
        {:atomic, :ok} = :mnesia.clear_table(Ash.DataLayer.Mnesia.Info.table(resource))
    end
  end

  @doc "Everything that is stored."
  def snapshot do
    Map.new(resources(), fn resource ->
      action = if Ash.Resource.Info.action(resource, :all), do: :all, else: :read

      records =
        for tenant <- tenants(resource),
            record <- Ash.read!(resource, action: action, tenant: tenant, authorize?: false, page: false),
            into: %{} do
          key = resource |> Ash.Resource.Info.primary_key() |> Enum.map(&Map.get(record, &1))
          {List.wrap(tenant) ++ key, record}
        end

      {resource, records}
    end)
  end

  defp tenants(resource) do
    if Ash.Resource.Info.multitenancy_strategy(resource) == :context, do: @tenants, else: [nil]
  end

  @doc "The records that are different now. Removed ones are `nil`."
  def changes(before, now) do
    for {resource, records} <- now,
        old = before[resource],
        changed =
          (for {key, record} <- records, Encode.value(old[key]) != Encode.value(record), do: [key, Encode.value(record)]) ++
            (for {key, _} <- old, not is_map_key(records, key), do: [key, nil]),
        changed != [],
        into: %{},
        do: {resource |> Module.split() |> List.last(), Enum.sort(changed)}
  end

  @doc "A record as it was some operations ago, read for a tenant or for none."
  def record([name, key, back, tenant]) do
    Ash.Resource.put_metadata(record([name, key, back]), :tenant, tenant)
  end

  def record([name, key, back]) do
    resource = resource(name)
    key = List.wrap(key)

    record =
      Process.get(:history)
      |> Enum.drop(back)
      |> Enum.find_value(fn snapshot -> snapshot[resource][key] end)

    record || throw(:skipped)
  end

  def op(op) do
    run(op)
  rescue
    # The port returns what the original raises
    error -> %{"error" => Encode.error(Ash.Error.to_error_class(error))}
  catch
    :throw, :skipped ->
      "skipped"

    kind, reason ->
      # The rest of a function does not run when its transaction is rolled back.
      if Process.get(:transactions, 0) > 0, do: :erlang.raise(kind, reason, __STACKTRACE__)
      %{"caught" => [to_string(kind), inspect(reason, limit: 5)]}
  end

  defp run(%{"op" => "create"} = op) do
    resource = resource(op["resource"])
    options = options(op)

    case op["changeset"] do
      nil -> Ash.create(resource, input(op), options)
      steps -> changeset(resource, :create, op, steps) |> finish(&Ash.create(&1, Keyword.drop(options, build_options())))
    end
    |> single()
  end

  defp run(%{"op" => "update"} = op) do
    record = record(op["record"])
    options = options(op)

    case op["changeset"] do
      nil -> Ash.update(record, input(op), options)
      steps -> changeset(record, :update, op, steps) |> finish(&Ash.update(&1, Keyword.drop(options, build_options())))
    end
    |> single()
  end

  defp run(%{"op" => "destroy"} = op) do
    record = record(op["record"])
    options = options(op)

    changeset(record, :destroy, op, op["changeset"] || [])
    |> finish(fn changeset ->
      case Ash.destroy(changeset, Keyword.drop(options, build_options())) do
        # Without `return_destroyed?`, the notifications are the result
        {:ok, notifications} when is_list(notifications) -> {:ok, nil, notifications}
        # A hook that replaces an error can return a record anyway
        {:ok, record} -> if options[:return_destroyed?], do: {:ok, record}, else: :ok
        result -> result
      end
    end)
    |> single()
  end

  defp run(%{"op" => "bulk_create"} = op) do
    op["inputs"]
    |> Enum.map(&Decode.value/1)
    |> Ash.bulk_create(resource(op["resource"]), action(op), options(op))
    |> bulk(op)
  end

  defp run(%{"op" => "bulk_update"} = op) do
    target(op) |> Ash.bulk_update(action(op), input(op), options(op)) |> bulk(op)
  end

  defp run(%{"op" => "bulk_destroy"} = op) do
    target(op) |> Ash.bulk_destroy(action(op), input(op), options(op)) |> bulk(op)
  end

  defp run(%{"op" => "update_many"} = op) do
    op["inputs"]
    |> Enum.map(fn [target, input] -> {Decode.value(target), Decode.value(input)} end)
    |> Ash.update_many(resource(op["resource"]), action(op), options(op))
    |> bulk(op)
  end

  defp run(%{"op" => "action"} = op) do
    resource(op["resource"])
    |> Ash.ActionInput.for_action(action(op), input(op), options(op))
    |> Ash.run_action()
    |> single()
  end

  defp run(%{"op" => "transaction", "ops" => ops} = op) do
    Process.put(:transactions, Process.get(:transactions, 0) + 1)

    resources()
    |> Ash.transact(fn ->
      results = Enum.map(ops, &op/1)
      if op["fail"], do: {:error, Diff.Fun.error("transaction")}, else: results
    end)
    |> case do
      # Nothing can be rolled back
      {:ok, {:error, error}} -> %{"error" => Encode.error(Ash.Error.to_error_class(error))}
      {:ok, results} -> %{"ok" => results}
      {:error, error} -> %{"error" => Encode.error(Ash.Error.to_error_class(error))}
    end
  after
    Process.put(:transactions, Process.get(:transactions) - 1)
  end

  defp action(op), do: String.to_atom(op["action"])
  defp input(op), do: Decode.value(op["input"] || %{})
  defp options(op), do: Decode.options(op["options"]) ++ if(op["op"] in ~w(create update), do: [action: action(op)], else: [])

  # `Ash.create/3` with input does not use these to build the changeset
  defp upsert_options, do: [:upsert?, :upsert_identity, :upsert_fields, :upsert_condition, :return_skipped_upsert?]
  defp build_options, do: [:context, :actor, :tenant, :authorize?, :action, :private_arguments, :skip_unknown_inputs]

  defp target(%{"records" => records}), do: Enum.map(records, &record/1)
  defp target(%{"query" => query} = op), do: query(resource(op["resource"]), query)

  defp query(resource, query) do
    Enum.reduce(query, Ash.Query.new(resource), fn
      {"filter", filter}, query -> Ash.Query.do_filter(query, Decode.value(filter))
      {"sort", sort}, query -> Ash.Query.sort(query, Decode.value(sort))
      {"limit", limit}, query -> Ash.Query.limit(query, limit)
      {"offset", offset}, query -> Ash.Query.offset(query, offset)
      {"action", action}, query -> Ash.Query.for_read(query, String.to_atom(action))
      {"tenant", tenant}, query -> Ash.Query.set_tenant(query, tenant)
    end)
  end

  # Steps before and after the changeset is built for its action
  defp changeset(initial, type, op, steps) do
    {before, later} = Enum.split_while(steps, &(&1 != "build"))
    build = options(op) |> Keyword.take(build_options() ++ upsert_options()) |> Keyword.delete(:action)
    changeset = before |> Enum.reduce(Ash.Changeset.new(initial), &step/2)

    changeset =
      case type do
        :create -> Ash.Changeset.for_create(changeset, action(op), input(op), build)
        :update -> Ash.Changeset.for_update(changeset, action(op), input(op), build)
        :destroy -> Ash.Changeset.for_destroy(changeset, action(op), input(op), build)
      end

    later |> Enum.drop(1) |> Enum.reduce(changeset, &step/2)
  end

  defp step([name | arguments], changeset) do
    arguments = Enum.map(arguments, &Decode.value/1)

    case [name | arguments] do
      ["change", name, value] -> Ash.Changeset.change_attribute(changeset, name, value)
      ["force", name, value] -> Ash.Changeset.force_change_attribute(changeset, name, value)
      ["new", name, value] -> Ash.Changeset.change_new_attribute(changeset, name, value)
      ["atomic", name, value] -> Ash.Changeset.atomic_update(changeset, name, value)
      ["argument", name, value] -> Ash.Changeset.set_argument(changeset, name, value)
      ["filter", value] -> Ash.Changeset.filter(changeset, value)
      ["select", names] -> Ash.Changeset.select(changeset, names)
      ["load", load] -> Ash.Changeset.load(changeset, load)
      ["error", message] -> Ash.Changeset.add_error(changeset, field: :name, message: message)
      ["clear", name] -> Ash.Changeset.clear_change(changeset, name)
      ["delete_argument", name] -> Ash.Changeset.delete_argument(changeset, name)
      ["manage", name, value, options] -> Ash.Changeset.manage_relationship(changeset, name, value, options)
      ["hooks", tag] -> Diff.Hooks.add(changeset, tag)
      ["late_hooks", tag] -> changeset |> Diff.Hooks.after_action(tag) |> Diff.Hooks.after_transaction(tag)
    end
  end

  # Also notes what the changeset looks like
  defp finish(changeset, run) do
    seen = %{
      "valid" => changeset.valid?,
      "changes" => Encode.value(changeset.attributes),
      "arguments" => Encode.value(changeset.arguments),
      "atomics" => Enum.map(changeset.atomics, fn {name, _} -> to_string(name) end),
      "defaults" => Enum.map(changeset.defaults, &to_string/1) |> Enum.sort()
    }

    Diff.Fun.log(["changeset"])
    {seen, run.(changeset)}
  end

  defp single({%{"valid" => _} = seen, result}), do: Map.put(single(result), "changeset", seen)
  defp single(:ok), do: %{"ok" => nil}
  defp single({:ok, result}), do: %{"ok" => Encode.value(result)}

  defp single({:ok, result, []}), do: single({:ok, result})

  defp single({:ok, result, notifications}),
    do: %{"ok" => Encode.value(result), "notifications" => Enum.map(notifications, &Encode.value/1)}

  defp single({:error, error}), do: %{"error" => Encode.error(error)}

  # The original returns a result instead of a stream for what it writes in one statement.
  defp bulk(%Ash.BulkResult{} = result, %{"options" => %{"return_stream?" => true}}) do
    case result.errors do
      [%{errors: [%Ash.Error.Invalid.NoMatchingBulkStrategy{}]} = error] ->
        %{"error" => Encode.error(error)}

      errors ->
        records = for record <- result.records || [], do: ["ok", Encode.value(record)]
        errors = for error <- errors || [], do: ["error", Encode.error(error)]
        sent = for notification <- result.notifications || [], do: ["notification", Encode.value(notification)]
        %{"stream" => records ++ errors ++ sent}
    end
  end

  defp bulk(result, _op), do: bulk(result)

  defp bulk(%Ash.BulkResult{} = result) do
    %{
      "status" => to_string(result.status),
      # The original counts no error when a transaction around everything is rolled back
      "error_count" => if(result.status == :error, do: max(result.error_count, 1), else: result.error_count),
      "errors" => result.errors && Enum.map(result.errors, &Encode.error/1),
      "records" => result.records && Enum.map(result.records, &Encode.value/1),
      # `:ok` when they were sent after a transaction around everything
      "notifications" => is_list(result.notifications) && Enum.map(result.notifications, &Encode.value/1)
    }
    |> Map.reject(fn {name, value} -> value in [nil, false] or {name, value} == {"notifications", []} end)
  end

  # `return_stream?: true`
  defp bulk(stream) do
    %{
      "stream" =>
        Enum.map(stream, fn
          {:ok, record} -> ["ok", Encode.value(record)]
          {:error, error} -> ["error", Encode.error(error)]
          {:notification, notification} -> ["notification", Encode.value(notification)]
          # Batches that are written in one statement
          %Ash.Notifier.Notification{} = notification -> ["notification", Encode.value(notification)]
          %{__meta__: _} = record -> ["ok", Encode.value(record)]
        end)
    }
  end
end

Diff.State.start()
Ash.DataLayer.Mnesia.start(Diff.Mnesia.Domain)

File.open!(results, [:write, :utf8, :delayed_write], fn file ->
  for line <- File.stream!(scenarios) do
    IO.write(file, [line |> JSON.decode!() |> Diff.Run.scenario() |> JSON.encode!(), "\n"])
  end
end)
