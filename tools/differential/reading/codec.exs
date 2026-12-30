# Requests as JSON, their results, and how the original runs them. Used by `run.exs` and `../stories`.

defmodule Q.Longest do
  @moduledoc "A custom aggregate, which the data layers in memory do not know."
  use Ash.Resource.Aggregate.CustomAggregate
end

defmodule Q.Codec do
  @moduledoc "Requests and results as JSON. The same format is in `codec.rs`."
  alias Ash.Query.{BooleanExpression, Call, Exists, Ref}

  # Values -----------------------------------------------------------------------------------------

  def decode(list, l) when is_list(list), do: Enum.map(list, &decode(&1, l))
  def decode(%{"a" => name}, _), do: String.to_atom(name)
  def decode(%{"d" => text}, _), do: Decimal.new(text)
  def decode(%{"date" => text}, _), do: Date.from_iso8601!(text)
  def decode(%{"dt" => text}, _), do: elem(DateTime.from_iso8601(text), 1)
  def decode(%{"ci" => text}, _), do: Ash.CiString.new(text)
  def decode(%{"dur" => text}, _), do: Duration.from_iso8601!(text)

  def decode(%{"range" => [lower, upper, bounds]}, l),
    do: %Ash.Range{lower: decode(lower, l), upper: decode(upper, l), bounds: atom(bounds)}

  def decode(%{"t" => items}, l), do: List.to_tuple(decode(items, l))
  def decode(%{"m" => items}, l), do: Map.new(items, fn [k, v] -> {decode(k, l), decode(v, l)} end)
  def decode(%{"k" => items}, l), do: Enum.map(items, fn [k, v] -> {atom(k), decode(v, l)} end)
  def decode(%{"e" => expr}, l), do: expr(expr, l)
  def decode(%{"res" => name}, l), do: resource(name, l)
  def decode(%{"new" => [name, fields]}, l), do: struct(resource(name, l), decode(fields, l))
  def decode(value, _), do: value

  def atom(nil), do: nil
  def atom(name), do: String.to_atom(name)
  def atoms(names), do: Enum.map(names, &atom/1)
  def resource(name, layer), do: Module.concat([Q, layer, name])

  # Expressions ------------------------------------------------------------------------------------

  def expr(["v", value], l), do: decode(value, l)
  def expr(["ref", path, name], _), do: %Ref{relationship_path: atoms(path), attribute: atom(name)}

  def expr(["op", name, left, right], l),
    do: %Call{name: atom(name), args: [expr(left, l), expr(right, l)], operator?: true}

  def expr(["and", left, right], l),
    do: BooleanExpression.optimized_new(:and, expr(left, l), expr(right, l))

  def expr(["or", left, right], l),
    do: BooleanExpression.optimized_new(:or, expr(left, l), expr(right, l))

  def expr(["not", inner], l), do: Ash.Query.Not.new(expr(inner, l))
  def expr(["parent", inner], l), do: Ash.Query.Parent.new(expr(inner, l))
  def expr(["list", items], l), do: Enum.map(items, &expr(&1, l))
  def expr(["arg", name], _), do: {:_arg, atom(name)}
  def expr(["actor", name], _), do: {:_actor, atom(name)}
  def expr(["tenant"], _), do: :_tenant
  def expr(["context", name], _), do: {:_context, atom(name)}
  def expr(["combinations", name], _), do: {:_combinations, atom(name)}

  def expr(["if", condition, yes, no], l),
    do: %Call{name: :if, args: [expr(condition, l), [do: expr(yes, l), else: expr(no, l)]]}

  def expr(["exists", at_path, path, inner], l),
    do: Exists.new(atoms(path), expr(inner, l), atoms(at_path))

  def expr(["exists_in", name, inner], l) do
    %Exists{path: [], resource: resource(name, l), expr: expr(inner, l), at_path: [], related?: false}
  end

  def expr(["path", value, keys], l) do
    Enum.reduce(keys, expr(value, l), fn key, value ->
      {:ok, call} = Ash.Query.Function.GetPath.new([value, decode(key, l)])
      call
    end)
  end

  # `count(comments, field: :x)`, `full_name(separator: "-")` and functions
  def expr(["call", path, name, args, named], l) do
    named = Enum.map(named, fn [name, value] -> {atom(name), expr(value, l)} end)
    args = Enum.map(args, &expr(&1, l)) ++ if(named == [], do: [], else: [named])
    %Call{name: atom(name), relationship_path: atoms(path), args: args, operator?: false}
  end

  # A keyword list as the value of a named argument: `query: [filter: expr(..)]`
  def expr(["kw", items], l), do: Enum.map(items, fn [name, value] -> {atom(name), expr(value, l)} end)
  def expr(["res", name], l), do: resource(name, l)

  # Results ----------------------------------------------------------------------------------------

  def encode(value) when is_nil(value) or is_boolean(value) or is_integer(value), do: value
  def encode(value) when is_float(value), do: %{"f" => value}
  def encode(value) when is_binary(value), do: clean(value)
  def encode(value) when is_atom(value), do: %{"a" => clean(Atom.to_string(value))}
  def encode(%Decimal{} = value), do: %{"d" => Decimal.to_string(value, :normal)}
  def encode(%Date{year: year}) when year in 2026..2080, do: %{"date" => "today"}
  def encode(%Date{} = value), do: %{"date" => Date.to_iso8601(value)}
  # Calculated from the current time
  def encode(%DateTime{year: year}) when year in 2026..2080, do: %{"dt" => "now"}

  # Only one of the languages knows the precision of times
  def encode(%DateTime{microsecond: {0, _}} = value),
    do: %{"dt" => value |> DateTime.truncate(:second) |> DateTime.to_iso8601()}

  def encode(%DateTime{microsecond: {part, _}} = value),
    do: %{"dt" => DateTime.to_iso8601(%{value | microsecond: {part, 6}})}

  def encode(%Ash.Range{empty?: true}), do: %{"range" => []}

  def encode(%Ash.Range{} = range),
    do: %{"range" => [encode(range.lower), encode(range.upper), to_string(range.bounds)]}

  def encode(%Ash.CiString{} = value), do: %{"ci" => to_string(value)}
  def encode(%Ash.NotLoaded{}), do: %{"not_loaded" => true}
  def encode(%Ash.ForbiddenField{field: field}), do: %{"forbidden" => encode(field)}
  def encode(%Ash.Page.Offset{} = page), do: page(page, "offset", %{"offset" => page.offset})

  def encode(%Ash.Page.Keyset{} = page),
    do: page(page, "keyset", %{"before" => page.before, "after" => page.after})

  def encode(%Ash.Union{type: type, value: value}), do: %{"u" => [to_string(type), encode(value)]}
  def encode(%MapSet{} = set), do: encode(Enum.sort(set))
  def encode(%name{} = record), do: encode_struct(name, record)
  def encode(list) when is_list(list), do: Enum.map(list, &encode/1)
  def encode(tuple) when is_tuple(tuple), do: %{"t" => encode(Tuple.to_list(tuple))}

  def encode(map) when is_map(map) do
    %{"m" => map |> Enum.sort() |> Enum.map(fn {k, v} -> [encode(k), encode(v)] end)}
  end

  def encode(other), do: %{"other" => clean(inspect(other))}

  def page(page, type, own) do
    Map.merge(own, %{
      "page" => type,
      "limit" => page.limit,
      "count" => page.count,
      "more" => page.more?,
      "results" => encode(page.results)
    })
  end

  defp encode_struct(name, record) do
    cond do
      Ash.Resource.Info.resource?(name) ->
        fields = Ash.Resource.Info.fields(name)

        loaded =
          for %{name: field} <- fields,
              {:ok, value} <- [Map.fetch(record, field)],
              not match?(%Ash.NotLoaded{}, value),
              into: %{} do
            {to_string(field), encode(value)}
          end

        # Without what the original leaves there after sorting in memory and counting pages
        extra =
          for key <- [:calculations, :aggregates],
              value = Map.reject(Map.get(record, key) || %{}, &internal?(elem(&1, 0))),
              value != %{},
              into: %{},
              do: {to_string(key), encode(value)}

        metadata =
          for {key, value} when key in [:keyset, :tenant, :as_of] <- record.__metadata__ || %{},
              into: %{},
              do: {to_string(key), encode(value)}

        # Only if it is not everything
        default = name |> Ash.Resource.Info.selected_by_default_attribute_names() |> Enum.sort()

        selected =
          case Enum.sort(record.__metadata__[:selected] || default) do
            ^default -> %{}
            names -> %{"selected" => Enum.join(names, " ")}
          end

        Enum.reduce([extra, metadata, selected], %{"r" => clean(inspect(name)), "f" => loaded}, &Map.merge/2)

      function_exported?(name, :splode_error?, 0) ->
        error(record)

      true ->
        %{"struct" => clean(inspect(name)), "f" => encode(Map.from_struct(record))}
    end
  end

  defp internal?({:__ash_runtime_sort__, _}), do: true
  defp internal?("__paginated_" <> _), do: true
  defp internal?(_), do: false

  # Errors -----------------------------------------------------------------------------------------

  def error(%{errors: errors, class: class}) when is_list(errors),
    do: %{"class" => to_string(class), "errors" => Enum.map(errors, &error/1)}

  def error(%name{} = error) do
    if function_exported?(name, :splode_error?, 0) do
      %{
        "kind" => clean(inspect(name)),
        "class" => to_string(error.class),
        "path" => Enum.map(List.wrap(error.path), &if(is_binary(&1), do: clean(String.replace(&1, ",  ", ", ")), else: encode(&1))),
        "field" => encode(Map.get(error, :field)),
        "message" => clean_error(message(%{error | bread_crumbs: []})),
        # Nothing is raised here
        "crumbs" =>
          error.bread_crumbs
          |> List.wrap()
          |> Enum.map(&String.replace(clean_error(&1), "Exception raised in:", "Error returned from:"))
          |> Enum.dedup()
      }
    else
      %{"exception" => clean(inspect(name)), "message" => clean(message(error))}
    end
  end

  def error(other), do: %{"other_error" => clean(inspect(other))}

  # The query is shown with syntax colors
  defp message(%Ash.Error.Invalid.MultipleResults{query: query} = error) when not is_nil(query),
    do: Exception.message(%{error | query: nil})

  # The text of this error contains the whole definition of the action
  defp message(%Ash.Error.Invalid.ActionRequiresPagination{action: %{name: name} = action} = error),
    do: String.replace(Exception.message(error), inspect(action), inspect(name))

  defp message(error) do
    Exception.message(error)
  rescue
    error -> "raised in message: " <> Exception.message(error)
  end

  # Without the names of modules, which are different
  def clean(text), do: String.replace(text, ~r/(Elixir\.)?Q\.[A-Z]\w*\.(?=[A-Z])/, "")

  # Without some details of how expressions are shown
  defp clean_error(text) do
    text
    |> clean()
    |> String.trim_trailing()
    |> String.replace(", action: :read>", ">")
    |> String.replace(~r/^(Building expression for calculation):.*/s, "\\1")
  end
end

defmodule Q.Runner do
  import Q.Codec

  def run(request, l) do
    case go(request, l) do
      {:ok, result} -> %{"ok" => encode(result)}
      {:error, error} -> %{"error" => error(Ash.Error.to_error_class(error))}
      {:pages, pages} -> %{"pages" => pages}
      {:both, first, more} -> Map.put(more, "ok", first)
    end
  rescue
    error -> raised(error)
  catch
    kind, reason -> %{"error" => %{"exception" => "#{kind}", "message" => clean(inspect(reason))}, "raised" => true}
  end

  defp raised(%name{} = error) do
    error = if function_exported?(name, :splode_error?, 0), do: Ash.Error.to_error_class(error), else: error
    %{"error" => error(error), "raised" => true}
  end

  # Requests ---------------------------------------------------------------------------------------

  def go(%{"op" => "read", "pages" => requests} = r, l) do
    case Ash.read(query(r["q"], l), opts(r, l)) do
      {:ok, page} -> {:pages, [%{"ok" => encode(page)} | follow(page, requests)]}
      other -> other
    end
  end

  def go(%{"op" => "read"} = r, l), do: Ash.read(query(r["q"], l), opts(r, l))
  def go(%{"op" => "read_one"} = r, l), do: Ash.read_one(query(r["q"], l), opts(r, l))
  def go(%{"op" => "read_first"} = r, l), do: Ash.read_first(query(r["q"], l), opts(r, l))
  def go(%{"op" => "count"} = r, l), do: Ash.count(query(r["q"], l), opts(r, l))
  def go(%{"op" => "exists"} = r, l), do: Ash.exists(query(r["q"], l), opts(r, l))

  def go(%{"op" => op} = r, l) when op in ~w(first sum list max min avg),
    do: apply(Ash, atom(op), [query(r["q"], l), atom(r["field"]), opts(r, l)])

  def go(%{"op" => "stream"} = r, l),
    do: {:ok, query(r["q"], l) |> Ash.stream!(opts(r, l)) |> Enum.to_list()}

  def go(%{"op" => "get"} = r, l),
    do: Ash.get(resource(r["r"], l), decode(r["id"], l), opts(r, l))

  # The query that ran, and what reading it again returns
  def go(%{"op" => "read_query"} = r, l) do
    opts = opts(r, l)

    with {:ok, first, query} <- Ash.read(query(r["q"], l), [{:return_query?, true} | opts]),
         again = run_again(query, Keyword.drop(opts, [:page, :load, :action])) do
      {:both, encode(first), %{"query" => query_ran(query), "again" => again}}
    end
  end

  def go(%{"op" => "reload"} = r, l) do
    resource = resource(r["r"], l)
    record = Ash.get!(resource, decode(r["id"], l), opts(%{"opts" => r["read_opts"]}, l))
    record = if r["missing"], do: Map.put(record, hd(Ash.Resource.Info.primary_key(resource)), 999), else: record
    Ash.reload(record, opts(r, l))
  end

  def go(%{"op" => "aggregate"} = r, l) do
    aggregates =
      Enum.map(r["aggregates"], fn [name, kind, opts] -> {atom(name), atom(kind), aggregate_opts(opts, l)} end)

    Ash.aggregate(query(r["q"], l), aggregates, opts(r, l))
  end

  # Loads on what `q` returns
  def go(%{"op" => "load"} = r, l) do
    with {:ok, data} <- Ash.read(query(r["q"], l), opts(%{"opts" => r["read_opts"]}, l)) do
      data = if r["one"], do: List.first(List.wrap(results(data))), else: data
      load = if r["load_query"], do: query(r["load_query"], l), else: load(r["load"], l)
      Ash.load(data, load, opts(r, l))
    end
  end

  def go(%{"op" => "calculate"} = r, l) do
    subject =
      case r["id"] do
        nil -> resource(r["r"], l)
        id -> Ash.get!(resource(r["r"], l), decode(id, l), load: load(r["loaded"] || [], l))
      end

    Ash.calculate(subject, atom(r["calculation"]), opts(r, l))
  end

  defp run_again(query, opts) do
    case Ash.read(query, opts) do
      {:ok, results} -> %{"ok" => encode(results)}
      {:error, error} -> %{"error" => error(Ash.Error.to_error_class(error))}
    end
  rescue
    error -> raised(error)
  end

  defp query_ran(query) do
    names = fn names -> names |> Enum.filter(&is_atom/1) |> Enum.map(&to_string/1) |> Enum.sort() end

    %{
      "limit" => query.limit,
      "offset" => query.offset,
      "select" => query.select && names.(Enum.uniq(query.select)),
      "load" => names.(Keyword.keys(query.load)),
      "sort" => length(query.sort),
      "filtered" => query.filter not in [nil, false] and query.filter.expression not in [nil, true],
      "action" => to_string(query.action.name),
      "valid" => query.valid?
    }
  end

  def results(%{results: results}), do: results
  def results(records), do: records

  defp follow(_, []), do: []

  defp follow(page, [request | rest]) do
    request = if is_binary(request), do: atom(request), else: request

    case Ash.page(page, request) do
      {:ok, page} -> [%{"ok" => encode(page)} | follow(page, rest)]
      {:error, error} -> [%{"error" => error(Ash.Error.to_error_class(error))}]
    end
  rescue
    error -> [raised(error)]
  end

  # Queries ----------------------------------------------------------------------------------------

  def query(%{"r" => name} = q, l) do
    resource = resource(name, l)
    query = Enum.reduce(q["before"] || [], Ash.Query.new(resource), &apply_op(&2, &1, l))

    query =
      if q["a"] do
        Ash.Query.for_read(query, atom(q["a"]), decode(q["args"] || %{"m" => []}, l), opts(q, l))
      else
        query
      end

    Enum.reduce(q["ops"] || [], query, &apply_op(&2, &1, l))
  end

  def apply_op(query, ["filter", filter], l), do: Ash.Query.do_filter(query, decode(filter, l))
  def apply_op(query, ["filter_input", filter], l), do: Ash.Query.filter_input(query, decode(filter, l))
  def apply_op(query, ["sort", sort], l), do: Ash.Query.sort(query, sort(sort, l))
  def apply_op(query, ["sort_first", sort], l), do: Ash.Query.sort(query, sort(sort, l), prepend?: true)
  def apply_op(query, ["sort_input", sort], l), do: Ash.Query.sort_input(query, sort_input(sort, l))
  def apply_op(query, ["distinct", sort], l), do: Ash.Query.distinct(query, sort(sort, l))
  def apply_op(query, ["distinct_sort", sort], l), do: Ash.Query.distinct_sort(query, sort(sort, l))
  def apply_op(query, ["select", names], _), do: Ash.Query.select(query, atoms(names))
  def apply_op(query, ["select_only", names], _), do: Ash.Query.select(query, atoms(names), replace?: true)
  def apply_op(query, ["ensure_selected", names], _), do: Ash.Query.ensure_selected(query, atoms(names))
  def apply_op(query, ["deselect", names], _), do: Ash.Query.deselect(query, atoms(names))
  def apply_op(query, ["limit", limit], _), do: Ash.Query.limit(query, limit)
  def apply_op(query, ["offset", offset], _), do: Ash.Query.offset(query, offset)
  def apply_op(query, ["load", load], l), do: Ash.Query.load(query, load(load, l))
  def apply_op(query, ["page", page], l), do: Ash.Query.page(query, page(page, l))
  def apply_op(query, ["tenant", tenant], l), do: Ash.Query.set_tenant(query, decode(tenant, l))
  def apply_op(query, ["as_of", as_of], l), do: Ash.Query.as_of(query, decode(as_of, l))
  def apply_op(query, ["context", context], l), do: Ash.Query.set_context(query, decode(context, l))
  def apply_op(query, ["unset", parts], _), do: Ash.Query.unset(query, atoms(parts))

  def apply_op(query, ["load_as", calculation, name, args], l),
    do: Ash.Query.load_calculation_as(query, atom(calculation), name(name), decode(args, l))

  def apply_op(query, ["aggregate", name, kind, path, opts], l) do
    path = if is_binary(path), do: resource(path, l), else: atoms(path)
    Ash.Query.aggregate(query, name(name), atom(kind), path, aggregate_opts(opts, l))
  end

  def apply_op(query, ["calculate", name, type, expr], l),
    do: Ash.Query.calculate(query, name(name), atom(type), expr(expr, l))

  def apply_op(query, ["combination_of", combinations], l) do
    combinations =
      Enum.map(combinations, fn c ->
        fields =
          Enum.flat_map(c, fn
            {"type", _} -> []
            {"filter", filter} -> [filter: decode(filter, l)]
            {"sort", sort} -> [sort: sort(sort, l)]
            {"select", names} -> [select: atoms(names)]
            {"limit", limit} -> [limit: limit]
            {"offset", offset} -> [offset: offset]
            {"calculations", calculations} ->
              [calculations: Map.new(calculations, fn [name, type, e] -> {atom(name), calc(e, type, l)} end)]
          end)

        apply(Ash.Query.Combination, atom(c["type"]), [fields])
      end)

    Ash.Query.combination_of(query, combinations)
  end

  defp name(%{"a" => name}), do: atom(name)
  defp name(name), do: name

  defp calc(expr, type, l) do
    type = type && Ash.Type.get_type(atom(type))

    {:ok, calc} =
      Ash.Query.Calculation.new(:__calc__, Ash.Resource.Calculation.Expression, [expr: expr(expr, l)], type, [])

    calc
  end

  def sort(sort, l) do
    Enum.map(sort, fn
      [%{"expr" => expr, "type" => type}, nil] -> calc(expr, type, l)
      [%{"expr" => expr, "type" => type}, order] -> {calc(expr, type, l), atom(order)}
      [%{"calc" => name, "args" => args}, order] -> {atom(name), {decode(args, l), atom(order || "asc")}}
      [name, nil] -> field(name)
      [name, order] -> {field(name), atom(order)}
    end)
  end

  defp field(name), do: if(String.contains?(name, "."), do: name, else: atom(name))

  defp sort_input(sort, _) when is_binary(sort), do: sort
  defp sort_input(sort, l), do: decode(sort, l)

  def load(items, l) do
    Enum.map(items, fn
      name when is_binary(name) -> atom(name)
      [name, %{"q" => query}] -> {atom(name), query(query, l)}
      [name, %{"args" => args, "load" => load}] -> {atom(name), {decode(args, l), load(load, l)}}
      [name, %{"args" => args}] -> {atom(name), decode(args, l)}
      [name, %{"load" => load}] -> {atom(name), load(load, l)}
    end)
  end

  def aggregate_opts(opts, l) do
    Enum.flat_map(opts, fn
      {"filter", filter} -> [filter: decode(filter, l)]
      {"sort", sort} -> [sort: sort(sort, l)]
      {"limit", limit} -> [limit: limit]
      {"query", %{"r" => _} = query} -> [query: query(query, l)]
      {"query", options} -> [query: aggregate_opts(options, l)]
      {"join_filters", filters} -> [join_filters: Map.new(filters, fn [path, f] -> {atoms(path), decode(f, l)} end)]
      {"default", value} -> [default: decode(value, l)]
      {"expr", value} -> [expr: expr(value, l)]
      {"arguments", value} -> [arguments: decode(value, l)]
      {"implementation", name} -> [implementation: {Q.Longest, [name: name]}]
      {name, value} when name in ~w(field read_action type expr_type) -> [{atom(name), atom(value)}]
      {name, value} when name in ~w(uniq? include_nil? authorize?) -> [{atom(name), value}]
    end)
  end

  def page(false, _), do: false
  def page(page, l), do: decode(page, l)

  # The options of a request, or of a query for an action
  def opts(request, l) do
    Enum.flat_map(request["opts"] || %{}, fn
      {"load", load} -> [load: load(load, l)]
      {"page", page} -> [page: page(page, l)]
      {name, value} when name in ~w(stream_with allow_stream_with action field read_action) -> [{atom(name), atom(value)}]
      {name, value} -> [{atom(name), decode(value, l)}]
    end)
  end
end
