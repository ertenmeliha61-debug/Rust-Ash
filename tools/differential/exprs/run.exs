# Adds the results of Ash to a file of inputs, see tools/differential/README.md.
#
#     mix run -r resources.exs -r codec.exs run.exs INPUTS OUTPUT

defmodule Diff.Run do
  import Diff.Codec
  alias Ash.Filter
  require Ash.Query

  def run(%{"op" => "records"} = input, _records), do: input

  def run(input, records) do
    result = result(fn -> {:ok, op(input["op"], input, records)} end)
    Map.put(input, "result", result)
  end

  defp thing(input), do: resource(input["resource"] || "Thing")

  defp context(input) do
    %{resource: thing(input), public?: !!input["public"], input?: !!input["public"]}
  end

  # Like in filters, twice. The first time does not mark all fields that come from input.
  defp hydrate(input) do
    with {:ok, expr} <- Filter.hydrate_refs(decode(input["expr"]), context(input)),
         do: Filter.hydrate_refs(expr, context(input))
  end

  defp ok({:ok, value}, fun), do: fun.(value)
  defp ok({:error, error}, _), do: %{"error" => errors(error)}

  # The names in an expression, resolved
  defp op("hydrate", input, _) do
    ok(hydrate(input), fn expr ->
      %{"expr" => encode(expr), "text" => text(expr), "type" => determined(expr)}
    end)
  end

  # The value of an expression
  defp op("eval", input, records) do
    record = input["record"] && Enum.at(records, input["record"])
    parent = input["parent"] && [Enum.at(records, input["parent"])]

    opts = [
      resource: input["bare"] != true && thing(input),
      record: record,
      parent: parent,
      unknown_on_unknown_refs?: !!input["unknown"]
    ]

    context =
      if parent, do: %{parent_stack: Enum.map(parent, & &1.__struct__)}, else: %{}

    opts = Enum.reject(opts, fn {_, value} -> value in [nil, false] end)

    case Ash.Expr.eval(decode(input["expr"]), [context: context] ++ opts) do
      {:ok, value} -> %{"value" => encode(value)}
      :unknown -> "unknown"
      {:error, error} -> %{"error" => errors(error)}
    end
  end

  # An operator or a function on values, without anything around it
  defp op("apply", input, _) do
    call =
      case input["args"] do
        [left, right] when is_map_key(input, "operator") ->
          %{"op" => [input["operator"], left, right]}

        args ->
          %{"call" => [input["function"], args]}
      end

    case Ash.Expr.eval(decode(call)) do
      {:ok, value} -> %{"value" => encode(value)}
      :unknown -> "unknown"
      {:error, error} -> %{"error" => errors(error)}
    end
  end

  # The types that an operator or function takes its arguments as
  defp op("types", input, _) do
    module =
      if name = input["operator"],
        do: Filter.get_operator(name),
        else: Filter.get_function(input["function"], nil, false)

    ok(Filter.hydrate_refs(decode(input["args"]), context(input)), fn args ->
      known = input["known"] && Ash.Type.get_type(decode(%{"type" => input["known"]}))
      {types, returns} = Ash.Expr.determine_types(module, args, known)
      %{"types" => Enum.map(types, &typed/1), "returns" => typed(returns)}
    end)
  end

  defp op("fill", input, records) do
    actor =
      case input["actor"] do
        index when is_integer(index) -> Enum.at(records, index)
        actor -> decode(actor)
      end

    filled =
      Ash.Expr.fill_template(decode(input["expr"]),
        actor: actor,
        args: decode(input["args"]),
        context: decode(input["context"]),
        tenant: decode(input["tenant"])
      )

    %{"expr" => encode(filled), "text" => text(filled)}
  end

  # Filter statements
  defp op("parse", input, _) do
    statement = decode(input["filter"])

    result =
      if input["public"],
        do: Filter.parse_input(thing(input), statement),
        else: Filter.parse(thing(input), statement)

    ok(result, fn
      nil -> nil
      filter -> %{"expr" => encode(filter.expression), "text" => text(filter)}
    end)
  end

  # What can be asked about a filter
  defp op("inspect", input, _) do
    ok(Filter.parse(thing(input), decode(input["filter"])), fn filter ->
      %{
        "refs" => filter |> Filter.list_refs() |> Enum.map(&[encode(&1), !!&1.simple_equality?]),
        "expanded" => filter |> Filter.list_refs(false, false, true) |> encode(),
        "paths" => paths(filter, false),
        "exists_paths" => paths(filter, true),
        "predicates" => filter |> Filter.list_predicates() |> List.wrap() |> encode(),
        "simple" => simple(filter, false),
        "lossy" => simple(filter, true),
        "equal" =>
          Map.new(input["fields"], fn name ->
            case Filter.fetch_simple_equality_predicate(filter, String.to_atom(name)) do
              {:ok, value} -> {name, [encode(value)]}
              :error -> {name, []}
            end
          end),
        "parent" => Filter.has_parent_expr?(filter)
      }
    end)
  end

  defp op("get_filter", input, _) do
    ok(Filter.get_filter(thing(input), decode(input["id"])), &%{"filter" => encode(&1)})
  end

  # Set relations between two filters
  defp op("subset", input, _) do
    [left, right] = Enum.map(["left", "right"], &decode(input[&1]))
    query = Ash.Query.do_filter(thing(input), left)

    with {:ok, left} <- Filter.parse(thing(input), left),
         {:ok, right_filter} <- Filter.parse(thing(input), right) do
      %{
        "strict" => encode(Filter.strict_subset_of(left, right_filter)),
        "certain" => Filter.strict_subset_of?(left, right_filter),
        "subset" => encode(Ash.Query.subset_of(query, ^right)),
        "superset" => encode(Ash.Query.superset_of(query, ^right)),
        "equivalent" => encode(Ash.Query.equivalent_to(query, ^right))
      }
    else
      {:error, error} -> %{"error" => errors(error)}
    end
  end

  # Simplification when expressions are combined
  defp op("combine", input, _) do
    ok(Filter.hydrate_refs(decode([input["left"], input["right"]]), context(input)), fn exprs ->
      [left, right] = exprs

      Map.new([:and, :or], fn op ->
        {op, encode(Ash.Query.BooleanExpression.optimized_new(op, left, right))}
      end)
    end)
  end

  defp op("sort", input, _) do
    sort = decode(input["sort"])

    result =
      if input["public"] do
        Ash.Sort.parse_input(thing(input), sort)
      else
        case Ash.Query.sort(thing(input), sort) do
          %{valid?: true, sort: sort} -> {:ok, sort}
          %{errors: errors} -> {:error, errors}
        end
      end

    ok(result, fn sort ->
      Enum.map(sort || [], fn
        {field, {args, order}} -> [sort_field(field), encode(args), to_string(order)]
        {field, order} -> [sort_field(field), to_string(order)]
      end)
    end)
  end

  # Records that are read, sorted by an expression, with one that is calculated
  defp op("read", input, _) do
    for fields <- input["records"], do: Ash.Seed.seed!(record("Special", fields))
    [type, constraints] = input["type"]
    calculation = {decode(input["calculate"]), String.to_atom(type), decode(constraints)}

    query =
      Diff.Special
      |> Ash.Query.do_filter(decode(input["filter"]))
      |> Ash.Query.sort(Enum.map(input["sort"], fn [field, order] -> {String.to_atom(field), String.to_atom(order)} end))
      |> Ash.Query.sort(:id)
      |> Ash.Query.load(Enum.map(input["load"], &String.to_atom/1))
      |> calculate(calculation)

    ok(Ash.read(query), fn records ->
      Enum.map(records, fn record ->
        loaded = Enum.map(input["load"], &encode(Map.get(record, String.to_atom(&1))))
        [record.id, encode(record.calculations[:made]), loaded]
      end)
    end)
  end

  # Formulas: `[op, left, right]`, `["not", formula]`, variables are numbers
  defp op("solve", input, _) do
    formula = formula(input["formula"])
    cnf = Crux.Formula.from_expression(formula)

    solution =
      case Crux.solve(cnf) do
        {:ok, _} -> true
        {:error, :unsatisfiable} -> false
      end

    %{
      "satisfiable" => solution,
      "simplified" => formula |> Crux.Expression.simplify() |> encode_formula()
    }
  end

  defp op("scenarios", input, _) do
    scenarios =
      formula(input["formula"])
      |> Crux.Formula.from_expression()
      |> Crux.satisfying_scenarios()
      |> Enum.map(fn scenario -> scenario |> Enum.map(&Tuple.to_list/1) |> Enum.sort() end)

    %{"scenarios" => scenarios}
  end

  defp calculate(query, {expr, type, constraints}), do: Ash.Query.calculate(query, :made, type, expr, %{}, constraints)

  defp formula(value) when is_boolean(value) or is_integer(value), do: value
  defp formula(["not", inner]), do: {:not, formula(inner)}
  defp formula([op, left, right]), do: {String.to_atom(op), formula(left), formula(right)}

  defp encode_formula(value) when is_boolean(value) or is_integer(value), do: value
  defp encode_formula({:not, inner}), do: ["not", encode_formula(inner)]
  defp encode_formula({op, l, r}), do: [to_string(op), encode_formula(l), encode_formula(r)]

  defp sort_field(name) when is_atom(name), do: %{"field" => to_string(name)}

  defp sort_field(%Ash.Query.Calculation{} = calculation) do
    expr =
      if Ash.Resource.Calculation.has_expression?(calculation.module) do
        calculation.module
        |> Ash.Resource.Calculation.expression(calculation.opts, calculation.context)
        |> encode()
      end

    %{
      "calculation" => to_string(calculation.calc_name || calculation.name),
      "args" => encode(calculation.context.arguments),
      "expr" => expr
    }
  end

  defp sort_field(%Ash.Query.Aggregate{name: name}), do: %{"aggregate" => to_string(name)}

  defp paths(filter, exists?),
    do: filter |> Filter.relationship_paths(exists?) |> Enum.map(&Enum.map(&1, fn a -> to_string(a) end))

  defp simple(filter, skip_invalid?) do
    result(fn ->
      case Filter.to_simple_filter(filter, skip_invalid?: skip_invalid?).predicates do
        false -> {:ok, false}
        predicates -> {:ok, Enum.map(predicates, &simple_predicate/1)}
      end
    end)
  end

  defp simple_predicate(%Filter.Simple.Not{predicate: predicate}),
    do: %{"not" => simple_predicate(predicate)}

  defp simple_predicate(predicate), do: encode(predicate)

  defp determined(expr) do
    case Ash.Expr.determine_type(expr) do
      {:ok, type} -> typed(type)
      :error -> nil
    end
  end

  defp typed(nil), do: nil
  defp typed({type, constraints}), do: [type(type), encode_constraints(constraints)]
  defp encode_constraints(constraints), do: constraints |> Enum.map(&inspect(elem(&1, 0))) |> Enum.sort()

  # Filters show numbers in color.
  defp text(expr) do
    expr
    |> inspect(limit: :infinity, width: 1_000_000, printable_limit: :infinity, custom_options: [sort_maps: true])
    |> String.replace(~r/\e\[\d+m/, "")
    |> plain()
  end
end

[inputs, output] = System.argv()
inputs = inputs |> File.stream!() |> Stream.map(&Jason.decode!/1) |> Enum.to_list()

records =
  for %{"op" => "records", "records" => records} <- inputs, [resource, fields] <- records do
    Diff.Codec.record(resource, fields)
  end

lines =
  inputs
  |> Task.async_stream(&Diff.Run.run(&1, records), timeout: 20_000, on_timeout: :kill_task)
  |> Enum.zip(inputs)
  |> Enum.map(fn
    {{:ok, result}, _} -> [Jason.encode!(result), "\n"]
    {{:exit, _}, input} -> [Jason.encode!(Map.put(input, "result", "never ends")), "\n"]
  end)

File.write!(output, lines)
IO.puts("#{length(lines)} cases")
