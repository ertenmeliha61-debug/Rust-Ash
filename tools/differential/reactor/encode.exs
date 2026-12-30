# How values are written to the files, for the comparisons of signals, notifications, code interfaces and
# tracing.

defmodule Log do
  use Agent
  def start, do: Agent.start_link(fn -> [] end, name: __MODULE__)
  def add(entry), do: Agent.update(__MODULE__, &[entry | &1])
  def take, do: Agent.get_and_update(__MODULE__, &{Enum.reverse(&1), []})
end

defmodule Encode do
  # Atoms start with a colon, and records only have what is loaded.
  def value(value) when is_nil(value) or is_boolean(value) or is_integer(value), do: value
  def value(value) when is_float(value), do: %{"float" => to_string(value)}
  def value(value) when is_binary(value), do: value
  def value(value) when is_atom(value), do: inspect(value)
  def value(value) when is_list(value), do: Enum.map(value, &value/1)
  def value(value) when is_tuple(value), do: %{"tuple" => value |> Tuple.to_list() |> Enum.map(&value/1)}
  def value(%Ash.NotLoaded{}), do: "#not loaded"
  def value(%Ash.ForbiddenField{field: field}), do: "#forbidden #{field}"
  def value(%Ash.CiString{} = value), do: "~i" <> to_string(value)
  def value(%Ash.BulkResult{} = result), do: bulk(result)
  def value(%struct{} = value) when struct in [Date, Time, DateTime, NaiveDateTime, Decimal], do: "#{inspect(struct)} #{value}"
  def value(%struct{results: results} = page) when struct in [Ash.Page.Offset, Ash.Page.Keyset] do
    page |> Map.take([:offset, :limit, :count, :more?]) |> value() |> Map.merge(%{"__struct__" => inspect(struct), "results" => value(results)})
  end
  def value(%struct{} = value) when is_exception(value), do: %{"error" => inspect(struct)}

  def value(%struct{} = value) do
    if Ash.Resource.Info.resource?(struct), do: record(value), else: value |> Map.from_struct() |> value() |> Map.put("__struct__", inspect(struct))
  end

  def value(value) when is_map(value), do: Map.new(value, fn {key, value} -> {key(key), value(value)} end)
  def value(value) when is_function(value), do: "#function"
  def value(value), do: inspect(value)

  def key(key) when is_binary(key), do: key
  def key(key) when is_struct(key), do: value(key)
  def key(key), do: inspect(key)

  def record(%resource{} = record) do
    loaded =
      for %{name: name} <- Ash.Resource.Info.attributes(resource) ++ Ash.Resource.Info.calculations(resource) ++ Ash.Resource.Info.aggregates(resource) ++ Ash.Resource.Info.relationships(resource),
          value <- [Map.get(record, name)],
          not is_struct(value, Ash.NotLoaded),
          into: %{},
          do: {to_string(name), value(value)}

    more = if record.calculations == %{}, do: loaded, else: Map.put(loaded, "calculations", value(record.calculations))
    Map.put(more, "__struct__", inspect(resource))
  end

  # Only sorted when a bulk action was asked to do it
  defp by_id(nil), do: nil
  defp by_id(records), do: Enum.sort_by(records, & &1["id"])

  def bulk(result) do
    %{
      "status" => to_string(result.status),
      "error_count" => result.error_count,
      "records" => result.records |> value() |> by_id(),
      "errors" => result.errors && Enum.map(result.errors, &Support.error/1)
    }
  end

  # The result of a call: `{:ok, value}`, `:ok`, `{:error, error}`, or an exception.
  def result(run) do
    case run.() do
      :ok -> "ok"
      {:ok, value} -> %{"ok" => value(value)}
      {:ok, value, more} -> %{"ok" => value(value), "more" => value(more)}
      {:error, error} -> %{"error" => Support.error(error)}
      other -> %{"returned" => value(other)}
    end
  rescue
    error -> %{"raised" => raised(error)}
  catch
    kind, reason -> %{"thrown" => "#{kind} #{inspect(reason)}"}
  end

  # What an exception says, without the classes that it was wrapped in.
  def raised(%Ash.Error.Unknown{errors: [%Ash.Error.Unknown.UnknownError{error: text}]}) when is_binary(text), do: %{"text" => String.replace(text, ~r/^\*\* \(\w+\) /, "")}
  def raised(error), do: Support.error(error)

  # Errors of a class in an order that does not depend on how they got there.
  def sort_errors(%{"errors" => errors} = error) when is_list(errors), do: %{error | "errors" => errors |> Enum.map(&sort_errors/1) |> Enum.sort_by(&{&1["text"], &1["path"] || []})}
  def sort_errors(map) when is_map(map), do: Map.new(map, fn {key, value} -> {key, sort_errors(value)} end)
  def sort_errors(list) when is_list(list), do: Enum.map(list, &sort_errors/1)
  def sort_errors(other), do: other

  # Random identifiers get numbers, in the order in which they appear.
  def number_ids(term) do
    {term, _} = number(term, %{})
    term
  end

  @id ~r/[0-9a-f]{8}-[0-9a-f]{4}-[47][0-9a-f]{3}-[89ab][0-9a-f]{3}-[0-9a-f]{12}/
  defp number(text, ids) when is_binary(text) do
    ids = Enum.reduce(Regex.scan(@id, text), ids, fn [id], ids -> if id =~ ~r/^00000000/, do: ids, else: Map.put_new(ids, id, "<id #{map_size(ids) + 1}>") end)
    {String.replace(text, @id, &Map.get(ids, &1, &1)), ids}
  end

  defp number(list, ids) when is_list(list), do: Enum.map_reduce(list, ids, &number/2)

  defp number(map, ids) when is_map(map) do
    {pairs, ids} =
      map
      |> Enum.sort()
      |> Enum.map_reduce(ids, fn {key, value}, ids ->
        {value, ids} = number(value, ids)
        {{key, value}, ids}
      end)

    {Map.new(pairs), ids}
  end

  defp number(other, ids), do: {other, ids}

  # JSON as terms. Objects are maps with atoms as keys, and texts that start with a colon are atoms.
  def term(":" <> name), do: String.to_atom(name)
  def term(%{"strings" => map}), do: Map.new(map, fn {key, value} -> {key, term(value)} end)
  def term(map) when is_map(map), do: Map.new(map, fn {key, value} -> {String.to_atom(key), term(value)} end)
  def term(list) when is_list(list), do: Enum.map(list, &term/1)
  def term(other), do: other
end
