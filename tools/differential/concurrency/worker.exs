# Runs the operations of a scenario, and writes down what they do.

defmodule Locks.Encode do
  @moduledoc "Results as short texts, the same as in `encode.rs` next to the test."

  def name(resource), do: resource |> Module.split() |> List.last()

  def record(nil), do: "nil"

  def record(%resource{} = record) do
    fields = for field <- [:id, :name, :n, :version, :ref], do: value(Map.get(record, field))
    "#{name(resource)}(#{Enum.join(fields, " ")})"
  end

  defp value(nil), do: "-"
  defp value(%Ash.NotLoaded{}), do: "?"
  defp value(value), do: to_string(value)

  def result(:ok), do: "ok"
  def result({:ok, value}), do: value(:ok, value)
  def result({:ok, value, notifications}), do: [value(:ok, value), Enum.map(notifications, &notification/1)]
  def result({:error, error}), do: error(error)

  defp value(:ok, value) when is_list(value), do: Enum.map(value, &record/1)
  defp value(:ok, %{id: _} = record), do: record(record)
  defp value(:ok, value) when is_nil(value) or is_atom(value) or is_integer(value), do: inspect(value)

  def notification(%{resource: resource, action: action, data: data, metadata: metadata}) do
    from = if metadata[:from], do: " " <> metadata[:from], else: ""
    "#{name(resource)}.#{action.name} #{data && data.id}#{from}"
  end

  def bulk(%Ash.BulkResult{} = result) do
    %{
      "status" => to_string(result.status),
      "errors" => result.errors && result.errors |> Enum.map(&error/1) |> Enum.sort(),
      "records" => result.records && result.records |> Enum.map(&record/1) |> Enum.sort()
    }
    |> Map.reject(fn {_, value} -> value in [nil, []] end)
  end

  # The class and the errors inside of it. A single error without a class counts as one of its class.
  def error(error) do
    error = Ash.Error.to_error_class(error)
    errors = error.errors |> List.wrap() |> Enum.flat_map(&flatten/1)
    text = if errors == [], do: "#{error.class}", else: Enum.join(["#{error.class}" | Enum.sort(errors)], " | ")
    # Creates, updates and destroys take the reasons of the data layer to end a transaction for invalid input
    String.replace(text, ~r/^invalid \| InvalidChanges\(\) (?=deadlock|a table written)/, "unknown | ")
  end

  defp flatten(%{errors: [_ | _] = errors} = error) when is_exception(error), do: Enum.flat_map(errors, &flatten/1)
  defp flatten(%Ash.Changeset{errors: errors}), do: Enum.flat_map(errors, &flatten/1)
  defp flatten(%Ash.Query{errors: errors}), do: Enum.flat_map(errors, &flatten/1)
  defp flatten(%Ash.Error.Unknown.UnknownError{error: text}) when is_binary(text), do: [clean(text)]

  defp flatten(error) when is_exception(error) do
    kind = error.__struct__ |> Module.split() |> List.last()
    field = Map.get(error, :field) || (Map.get(error, :fields) || []) |> List.wrap() |> Enum.join(",")
    text = %{error | path: [], bread_crumbs: []} |> Exception.message() |> clean()
    ["#{kind}(#{field}) #{text}"]
  end

  defp flatten(other), do: [clean(inspect(other))]

  # Filters and hints are shown in the syntax of the language
  defp clean(text) do
    text
    |> String.replace(~r/ timed out after (\d+)ms.*/s, " timed out after \\1ms")
    |> String.replace(~r/ with filter: .*/s, "")
    |> String.replace(~r/^\*\* \(\w+\) /, "")
    |> String.split()
    |> Enum.join(" ")
  end
end

defmodule Locks.Worker do
  @moduledoc """
  A worker runs its operations one by one. It asks for permission before each one, and before a transaction
  ends. `:locks_state` has what the processes of a scenario share.
  """
  alias Locks.Encode

  # -- What the processes share

  def share(scheduler, scenario) do
    for table <- [:locks_state, :locks_log], :ets.whereis(table) != :undefined, do: :ets.delete(table)
    :ets.new(:locks_state, [:named_table, :public])
    :ets.new(:locks_log, [:named_table, :public, :ordered_set])
    :ets.insert(:locks_state, scheduler: scheduler, free: scenario["free"] == true)
    register(scenario["workers"], "")
  end

  # Gives each operation with hooks a name, so that the actions find them
  defp register(ops, path) when is_list(ops),
    do: ops |> Enum.with_index() |> Enum.map(fn {op, n} -> register(op, "#{path}#{n}.") end)

  defp register(%{} = op, path) do
    op = Map.new(op, fn {key, value} -> {key, register(value, "#{path}#{key}.")} end)
    op = if op["op"], do: Map.put(op, "path", path), else: op
    if op["hooks"], do: :ets.insert(:locks_state, {{:hooks, path}, op["hooks"]})
    op
  end

  defp register(other, _), do: other

  def hooks(context) do
    case context[:program] do
      nil -> %{}
      path -> :ets.lookup_element(:locks_state, {:hooks, path}, 2) || %{}
    end
  end

  # -- The process of a worker

  def start(index, ops, seed) do
    spawn(fn ->
      Process.put(:worker, index)
      Process.put(:records, seed)
      # Records that a transaction wrote before it was rolled back are remembered as well
      result = run(ops)
      log("end", if(result == :ok, do: "ok", else: "stopped"))
      send(get(:scheduler), {:done, index})
    end)
  end

  defp get(key), do: :ets.lookup_element(:locks_state, key, 2)

  # Tasks that a worker starts belong to it
  def index do
    Process.get(:worker) ||
      Enum.find_value(Process.get(:"$callers", []) ++ Process.get(:"$ancestors", []), fn
        pid when is_pid(pid) ->
          with {:dictionary, dictionary} <- Process.info(pid, :dictionary), do: dictionary[:worker]

        _ ->
          nil
      end)
  end

  def log(what, value) do
    helper = if Process.get(:worker), do: "", else: "'"
    position = :erlang.unique_integer([:monotonic])
    :ets.insert(:locks_log, {position, index(), what <> helper, value})
    :ok
  end

  def take_log do
    entries = :ets.tab2list(:locks_log)
    for {position, _, _, _} <- entries, do: :ets.delete(:locks_log, position)
    entries |> Enum.sort_by(&elem(&1, 1)) |> Enum.map(fn {_, worker, what, value} -> [worker, what, value] end)
  end

  def free?, do: get(:free)

  defp permit do
    unless free?() do
      send(get(:scheduler), {:ready, index(), self()})

      receive do
        :go -> :ok
      end
    end
  end

  def error(text), do: Ash.Error.Changes.InvalidAttribute.exception(field: :name, message: "#{text} failed")

  # -- Operations

  @doc "Runs operations until one of them ends the function that they are in."
  def run(ops) do
    Enum.reduce_while(ops, :ok, fn op, :ok ->
      case step(op) do
        {:stop, error} -> {:halt, {:error, error}}
        _ -> {:cont, :ok}
      end
    end)
  end

  # What only says how a hook ends is no step
  defp step(%{"op" => op}) when op in ~w(notify rescue set_result), do: :ok

  defp step(%{"op" => "log", "text" => text}), do: log("log", text)

  defp step(%{"op" => "sleep", "ms" => ms}) do
    permit()
    Process.sleep(ms)
  end

  defp step(%{"op" => "pause"}), do: permit()

  defp step(%{"op" => "fail"} = op) do
    permit()
    {:stop, error(op["text"] || "hook")}
  end

  defp step(%{"op" => "raise"}) do
    permit()
    raise "boom"
  end

  defp step(%{"op" => "kill"}) do
    permit()
    Process.exit(self(), :kill)
    Process.sleep(:infinity)
  end

  defp step(%{"op" => "rollback"} = op) do
    permit()
    # Not for the port, which returns the error: whoever gets it should return it
    if Ash.DataLayer.in_transaction?(resource(op)), do: Ash.DataLayer.rollback(resource(op), error("rollback"))
    {:stop, error("rollback")}
  end

  defp step(%{"op" => "try", "body" => body}) do
    run(body)
  rescue
    error ->
      if boom?(error), do: log("try", "boom"), else: log("try", Encode.result({:error, error}))
      :ok
  else
    :ok -> log("try", "ok")
    {:error, error} -> log("try", Encode.result({:error, error}))
  end

  defp step(op) do
    unless op["op"] == "transact", do: permit()

    result =
      try do
        perform(op)
      rescue
        # The port returns what the original raises
        error -> if boom?(error), do: reraise(error, __STACKTRACE__), else: {:error, error}
      end

    remember(result)

    case result do
      %Ash.BulkResult{} = result ->
        for error <- result.errors || [], boom?(error), do: raise("boom")
        for error <- result.errors || [], do: note_crash(error)
        log(op["op"], Encode.bulk(result))
        if op["must"] && result.status == :error, do: {:stop, hd(result.errors || [error("bulk")])}

      {:error, error} ->
        # Mnesia returns what is raised in a transaction
        if boom?(error), do: raise("boom")
        note_crash(error)
        log(op["op"], Encode.result(result))
        if op["must"], do: {:stop, error}

      result ->
        log(op["op"], Encode.result(result))
    end
  end

  # A bulk create in Mnesia can not return an error of the data layer
  defp note_crash(error) do
    if Encode.error(error) =~ "no case clause matching: {:atomic, {:error,", do: :ets.insert(:locks_state, {:skip, true})
  end

  def boom?(%RuntimeError{message: "boom"}), do: true
  def boom?(%{errors: errors}) when is_list(errors), do: Enum.any?(errors, &boom?/1)
  def boom?(%Ash.Error.Unknown.UnknownError{error: text}) when is_binary(text), do: text =~ ~r/^(\*\* \(RuntimeError\) )?boom/
  def boom?(_), do: false

  def resource(op), do: Module.concat(Locks, op["r"])
  defp action(op, default), do: String.to_atom(op["action"] || default)
  defp input(op), do: Map.new(op["input"] || %{}, fn {key, value} -> {String.to_atom(key), value} end)

  @atoms ~w(strategy transaction upsert_identity upsert_fields)
  defp options(op) do
    options =
      for {name, value} <- op["opts"] || %{} do
        {String.to_atom(name), option(name, value)}
      end

    if op["hooks"], do: [{:context, %{program: op["path"]}} | options], else: options
  end

  defp option("domain", name), do: Module.concat(Locks, name)
  defp option(name, value), do: if(name in @atoms, do: atoms(value), else: value)

  defp atoms(list) when is_list(list), do: Enum.map(list, &String.to_atom/1)
  defp atoms(text) when is_binary(text), do: String.to_atom(text)
  defp atoms(other), do: other

  # The record as this worker saw it last, or as it was at the beginning. An update in Mnesia writes all of
  # it, so there it is read again. Reading it by its key would lock less in the port.
  defp record(op) do
    key = {resource(op), op["id"]}
    if mnesia?(op), do: op |> resource() |> Ash.read!() |> remember()
    records = Process.get(:records) || %{}

    Map.get(records, key) ||
      %{struct(resource(op), id: op["id"], name: nil, n: 0, version: 1) | __meta__: %Ecto.Schema.Metadata{state: :loaded, schema: resource(op)}}
  end

  defp remember({:ok, result}), do: remember(result)
  defp remember({:ok, result, _}), do: remember(result)
  defp remember(%Ash.BulkResult{records: records}), do: remember(records)
  defp remember(records) when is_list(records), do: Enum.each(records, &remember/1)

  defp remember(%resource{id: id, __meta__: _} = record),
    do: Process.put(:records, Map.put(Process.get(:records) || %{}, {resource, id}, record))

  defp remember(_), do: :ok

  defp query(op) do
    query = Ash.Query.new(resource(op))

    cond do
      is_nil(op["ids"]) -> query
      # The port does not lock the whole table when it only needs some keys
      mnesia?(op) -> Ash.Query.do_filter(query, or: [[id: [in: op["ids"]]], [version: -1]])
      true -> Ash.Query.do_filter(query, id: [in: op["ids"]])
    end
  end

  defp mnesia?(op), do: op["r"] in ["Vault", "Item"]

  defp perform(%{"op" => "read"} = op) do
    options = options(op)

    op
    |> query()
    |> Ash.Query.sort(:id)
    |> Ash.Query.for_read(action(op, "read"), input(op), Keyword.take(options, [:context, :domain]))
    |> Ash.read(Keyword.delete(options, :context))
  end

  defp perform(%{"op" => "get"} = op), do: Ash.get(resource(op), op["id"], not_found_error?: false)

  defp perform(%{"op" => "create"} = op),
    do: Ash.create(resource(op), input(op), [{:action, action(op, "create")} | options(op)])

  defp perform(%{"op" => "update"} = op),
    do: Ash.update(record(op), input(op), [{:action, action(op, "update")} | options(op)])

  defp perform(%{"op" => "destroy"} = op) do
    options = options(op)

    record(op)
    |> Ash.Changeset.for_destroy(action(op, "destroy"), input(op), Keyword.take(options, [:context, :domain]))
    |> Ash.Changeset.timeout(op["changeset_timeout"])
    |> Ash.destroy(Keyword.delete(options, :context))
  end

  defp perform(%{"op" => "run"} = op) do
    resource(op)
    |> Ash.ActionInput.for_action(action(op, "act_run"), input(op), options(op) |> Keyword.take([:context]))
    |> Ash.run_action(options(op) |> Keyword.delete(:context))
  end

  @bulk [return_errors?: true, notify?: true]
  defp perform(%{"op" => "bulk_create"} = op) do
    op["inputs"]
    |> Enum.map(&input(%{"input" => &1}))
    |> Ash.bulk_create(resource(op), action(op, "create"), options(op) ++ @bulk)
  end

  defp perform(%{"op" => "bulk_update"} = op),
    do: Ash.bulk_update(query(op), action(op, "update"), input(op), options(op) ++ @bulk)

  defp perform(%{"op" => "bulk_destroy"} = op),
    do: Ash.bulk_destroy(query(op), action(op, "destroy"), input(op), options(op) ++ @bulk)

  defp perform(%{"op" => "stop"} = op), do: Ash.DataLayer.Ets.stop(resource(op))

  defp perform(%{"op" => "transact"} = op) do
    permit()
    resources = Enum.map(op["rs"], &resource(%{"r" => &1}))

    body = fn ->
      result = run(op["body"])
      permit()
      if result == :ok, do: :done, else: result
    end

    case op["api"] do
      nil -> Ash.transact(resources, body, options(op))
      "data_layer" -> data_layer(resources, body, op["opts"] || %{})
    end
  end

  # Without `Ash.transact`, an error only rolls back when it is asked to
  defp data_layer(resources, body, options) do
    reason = %{type: :custom, metadata: %{}}

    case Ash.DataLayer.transaction(resources, body, options["timeout"], reason, rollback_on_error?: options["rollback"] == true) do
      {:ok, {:error, error}} -> {:error, error}
      result -> result
    end
  end
end
