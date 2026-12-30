# Values and expressions as JSON. Everything that JSON has no type for is an object with a single key.
# The counterpart is crates/ash/tests/differential/exprs/codec.rs.
defmodule Diff.Codec do
  alias Ash.Query.{BooleanExpression, Call, Exists, Not, Ref}

  @resources %{
    "Thing" => Diff.Thing,
    "Owner" => Diff.Owner,
    "Compound" => Diff.Compound,
    "Friendship" => Diff.Friendship,
    "Special" => Diff.Special
  }
  def resource(name), do: Map.fetch!(@resources, name)

  # Decoding

  @doc "A value, or an expression as `expr/1` yields it."
  def decode(json) when is_map(json) do
    [{tag, content}] = Map.to_list(json)
    decode(tag, content)
  end

  def decode(json) when is_list(json), do: Enum.map(json, &decode/1)
  def decode(json), do: json

  defp decode("i", text), do: String.to_integer(text)
  defp decode("f", text), do: String.to_float(text)
  defp decode("d", text), do: Decimal.new(text)
  defp decode("a", name), do: String.to_atom(name)
  defp decode("ci", text), do: Ash.CiString.new(text)
  defp decode("date", text), do: Date.from_iso8601!(text)
  defp decode("time", text), do: Time.from_iso8601!(text)
  defp decode("ndt", text), do: NaiveDateTime.from_iso8601!(text)

  defp decode("dt", text) do
    {:ok, datetime, _} = DateTime.from_iso8601(text)
    datetime
  end

  defp decode("dur", units) do
    [year, month, week, day, hour, minute, second, microsecond, precision] = units

    Duration.new!(
      year: year,
      month: month,
      week: week,
      day: day,
      hour: hour,
      minute: minute,
      second: second,
      microsecond: {microsecond, precision}
    )
  end

  defp decode("t", items), do: items |> decode() |> List.to_tuple()
  defp decode("m", pairs), do: Map.new(pairs, fn [key, value] -> {decode(key), decode(value)} end)

  defp decode("kw", pairs),
    do: Enum.map(pairs, fn [key, value] -> {String.to_atom(key), decode(value)} end)

  defp decode("bin", hex), do: Base.decode16!(hex, case: :lower)
  defp decode("type", [inner]), do: {:array, decode("type", inner)}
  defp decode("type", name), do: String.to_atom(name)
  defp decode("union", [type, value]), do: %Ash.Union{type: String.to_atom(type), value: decode(value)}

  defp decode("range", [lower, upper, bounds]) do
    %Ash.Range{lower: decode(lower), upper: decode(upper), bounds: String.to_atom(bounds)}
  end

  defp decode("meta", fields), do: struct(Diff.Meta, atom_map(fields))
  defp decode("not_loaded", field), do: %Ash.NotLoaded{field: String.to_atom(field)}

  defp decode("forbidden", field),
    do: %Ash.ForbiddenField{field: String.to_atom(field), type: :attribute}

  defp decode("money", [currency, amount]), do: struct(Diff.Money, currency: currency, amount: amount)
  defp decode("mod", name), do: Module.concat([name])

  # Functions of the application, see `special.exs`
  defp decode("fn", [name, arity]), do: Function.capture(Diff.Functions, String.to_atom(name), arity)
  defp decode("mfa", [name, args]), do: {Diff.Functions, String.to_atom(name), decode(args)}

  defp decode("record", [resource, fields]), do: record(resource, fields)

  # Expressions
  defp decode("ref", [path, name]),
    do: %Ref{relationship_path: atoms(path), attribute: String.to_atom(name)}

  defp decode("call", [name, args]), do: decode("call", [name, args, []])

  defp decode("call", [name, args, path]) do
    %Call{name: String.to_atom(name), args: decode(args), relationship_path: atoms(path)}
  end

  defp decode("op", [name, left, right]),
    do: %Call{name: String.to_atom(name), args: [decode(left), decode(right)], operator?: true}

  defp decode("and", [left, right]),
    do: BooleanExpression.optimized_new(:and, decode(left), decode(right))

  defp decode("or", [left, right]),
    do: BooleanExpression.optimized_new(:or, decode(left), decode(right))

  defp decode("not", expr), do: Not.new(decode(expr))
  defp decode("exists", [path, expr]), do: decode("exists", [path, expr, []])
  defp decode("exists", [path, expr, at]), do: Exists.new(atoms(path), decode(expr), atoms(at))

  defp decode("exists_in", [resource, expr]),
    do: %Exists{path: [], resource: resource(resource), expr: decode(expr), related?: false}

  defp decode("parent", expr), do: Ash.Query.Parent.new(decode(expr))
  defp decode("upsert_conflict", name), do: Ash.Query.UpsertConflict.new(String.to_atom(name))

  defp decode("if", [condition, value]),
    do: %Call{name: :if, args: [decode(condition), [do: decode(value)]]}

  defp decode("if", [condition, value, other]),
    do: %Call{name: :if, args: [decode(condition), [do: decode(value), else: decode(other)]]}

  defp decode("get", [value, path]), do: get(decode(value), decode(path))

  # Templates
  defp decode("actor", path), do: Ash.Expr.actor(template_path(path))
  defp decode("context", path), do: Ash.Expr.context(template_path(path))
  defp decode("arg", name), do: Ash.Expr.arg(String.to_atom(name))
  defp decode("tenant", _), do: Ash.Expr.tenant()
  defp decode("tref", [path, name]), do: Ash.Expr.ref(atoms(path), String.to_atom(name))

  defp template_path([key]), do: decode(key)
  defp template_path(keys), do: decode(keys)

  # `value[:a][0]` as the macro builds it
  defp get(value, path) do
    Enum.reduce(path, value, fn key, value ->
      case Ash.Query.Function.GetPath.new([value, key]) do
        {:ok, call} -> call
        {:error, error} -> raise error
      end
    end)
  end

  defp atoms(names), do: Enum.map(names, &String.to_atom/1)

  def atom_map(fields),
    do: Map.new(fields, fn {name, value} -> {String.to_atom(name), decode(value)} end)

  @doc "A record with the given fields. Everything else is at its default."
  def record(resource, fields), do: struct(resource(resource), atom_map(fields))

  # Encoding

  def encode(nil), do: nil
  def encode(value) when is_boolean(value), do: value

  def encode(value) when is_integer(value) and abs(value) > 9_007_199_254_740_991,
    do: %{"i" => Integer.to_string(value)}

  def encode(value) when is_integer(value), do: value
  def encode(value) when is_float(value), do: %{"f" => inspect(value)}

  def encode(value) when is_binary(value) do
    if String.valid?(value), do: value, else: %{"bin" => Base.encode16(value, case: :lower)}
  end

  def encode(:_tenant), do: %{"tenant" => true}

  def encode(value) when is_atom(value) do
    if match?("Elixir.Ash.Type." <> _, Atom.to_string(value)),
      do: %{"type" => type(value)},
      else: %{"a" => name(value)}
  end

  def encode(value) when is_list(value) do
    if value != [] and Keyword.keyword?(value) and not expr_keys?(value) do
      %{"kw" => Enum.map(value, fn {key, value} -> [Atom.to_string(key), encode(value)] end)}
    else
      Enum.map(value, &encode/1)
    end
  end

  def encode(%Decimal{} = value), do: %{"d" => Decimal.to_string(value)}
  def encode(%Ash.CiString{} = value), do: %{"ci" => value.string}
  def encode(%Date{} = value), do: %{"date" => Date.to_iso8601(value)}
  def encode(%Time{} = value), do: %{"time" => Time.to_iso8601(value)}
  def encode(%NaiveDateTime{} = value), do: %{"ndt" => NaiveDateTime.to_iso8601(value)}
  def encode(%DateTime{} = value), do: %{"dt" => DateTime.to_iso8601(value)}

  def encode(%Duration{microsecond: {microsecond, precision}} = d) do
    units = [d.year, d.month, d.week, d.day, d.hour, d.minute, d.second, microsecond, precision]
    %{"dur" => units}
  end

  def encode(%MapSet{} = set), do: sorted(set)

  def encode(%Ash.Union{type: type, value: value}),
    do: %{"union" => [Atom.to_string(type), encode(value)]}

  def encode(%Ash.Range{} = range),
    do: %{"range" => [encode(range.lower), encode(range.upper), Atom.to_string(range.bounds)]}

  def encode(%Diff.Meta{} = meta),
    do: %{"meta" => Map.new([:label, :rank, :hidden], &{&1, encode(Map.get(meta, &1))})}

  def encode(%{__struct__: Diff.Money} = money), do: %{"money" => [money.currency, money.amount]}

  # These are closures in Rust.
  def encode({Diff.Functions, name, _}), do: %{"mfa" => [name, "args"]}

  def encode(%Ash.CustomExpression{} = custom),
    do: %{"custom" => [encode(custom.arguments), encode(custom.expression), encode(custom.simple_expression)]}

  def encode(%Ash.NotLoaded{field: field}), do: %{"not_loaded" => field}
  def encode(%Ash.ForbiddenField{field: field}), do: %{"forbidden" => field}

  def encode(%Ref{} = ref) do
    path = Enum.map(ref.relationship_path, &to_string/1)

    case ref.attribute do
      %Ash.Query.Calculation{} = calculation ->
        args = calculation.context.arguments
        %{"calculation" => [path, to_string(calculation.name), encode(args), !!ref.input?]}

      %Ash.Query.Aggregate{} = aggregate ->
        %{"aggregate" => [path, to_string(aggregate.name), !!ref.input?]}

      %{name: name} ->
        %{"field" => [path, to_string(name), !!ref.input?]}

      name ->
        %{"ref" => [path, to_string(name)]}
    end
  end

  def encode(%BooleanExpression{op: op, left: left, right: right}),
    do: %{Atom.to_string(op) => [encode(left), encode(right)]}

  def encode(%Not{expression: expr}), do: %{"not" => encode(expr)}
  def encode(%Ash.Query.Parent{expr: expr}), do: %{"parent" => encode(expr)}

  def encode(%Ash.Query.UpsertConflict{attribute: name}),
    do: %{"upsert_conflict" => to_string(name)}

  def encode(%Exists{related?: false} = exists),
    do: %{"exists_in" => [name(exists.resource), encode(exists.expr)]}

  def encode(%Exists{} = exists) do
    path = Enum.map(exists.path, &to_string/1)

    case exists.at_path do
      [] -> %{"exists" => [path, encode(exists.expr)]}
      at -> %{"exists" => [path, encode(exists.expr), Enum.map(at, &to_string/1)]}
    end
  end

  def encode(%Call{operator?: true, name: name, args: [left, right]}),
    do: %{"op" => [name, encode(left), encode(right)]}

  def encode(%Call{name: :if, args: [condition, [do: value, else: other]]}),
    do: %{"call" => ["if", [encode(condition), encode(value), encode(other)], []]}

  def encode(%Call{name: :if, args: [condition, [do: value]]}),
    do: %{"call" => ["if", [encode(condition), encode(value), nil], []]}

  def encode(%Call{} = call) do
    path = Enum.map(call.relationship_path, &to_string/1)
    %{"call" => [call.name, Enum.map(call.args, &encode/1), path]}
  end

  def encode(%{__operator__?: true, operator: operator, left: left, right: right}),
    do: %{"operator" => [operator, encode(left), encode(right)]}

  def encode(%{__function__?: true, name: name, arguments: [value, type | rest]}) when name in [:type, :composite_type],
    do: %{"function" => [name, [encode(value), %{"type" => type(type)} | encode_all(rest)]]}

  def encode(%Ash.Query.Function.Fragment{extra: %{original: args}}), do: %{"function" => ["fragment", encode_all(args)]}

  def encode(%{__function__?: true, name: name, arguments: args}),
    do: %{"function" => [name, Enum.map(args, &encode/1)]}

  def encode(%resource{} = record) when resource in [Diff.Thing, Diff.Owner, Diff.Compound, Diff.Special] do
    key = Map.take(record, Ash.Resource.Info.primary_key(resource))
    %{"key" => [name(resource), encode(key)]}
  end

  def encode(%struct{} = value), do: %{"struct" => [inspect(struct), inspect(value)]}

  def encode(value) when is_map(value),
    do: %{"m" => value |> Enum.map(fn {k, v} -> [encode(k), encode(v)] end) |> Enum.sort_by(&key/1)}

  def encode({:_actor, path}), do: %{"actor" => encode(List.wrap(path))}
  def encode({:_context, path}), do: %{"context" => encode(List.wrap(path))}
  def encode({:_arg, name}), do: %{"arg" => to_string(name)}
  def encode({:_ref, path, name}), do: %{"tref" => [Enum.map(path, &to_string/1), to_string(name)]}
  def encode(value) when is_tuple(value), do: %{"t" => value |> Tuple.to_list() |> encode_all()}

  def encode(value) when is_function(value) do
    info = Function.info(value)

    if info[:module] == Diff.Functions,
      do: %{"fn" => [info[:name], info[:arity]]},
      else: %{"function_value" => inspect(value)}
  end

  defp encode_all(values), do: Enum.map(values, &encode/1)
  defp expr_keys?(list), do: Enum.any?(list, fn {key, _} -> key in [:_actor, :_context, :_arg] end)

  @doc "The members of something without an order."
  def sorted(values), do: values |> Enum.map(&encode/1) |> Enum.sort_by(&key/1)

  # What to sort by: JSON with sorted keys, which is the same in every language
  defp key(json), do: json |> canonical() |> IO.iodata_to_binary()

  defp canonical(map) when is_map(map) do
    fields =
      map
      |> Enum.map(fn {k, v} -> {to_string(k), v} end)
      |> Enum.sort()
      |> Enum.map(fn {k, v} -> [Jason.encode!(k), ":", canonical(v)] end)

    ["{", Enum.intersperse(fields, ","), "}"]
  end

  defp canonical(list) when is_list(list),
    do: ["[", list |> Enum.map(&canonical/1) |> Enum.intersperse(","), "]"]

  defp canonical(other), do: Jason.encode!(other)

  @doc "The name of a module without `Elixir.` and `Ash.Type.`, or of an atom."
  def name(value) do
    case Atom.to_string(value) do
      "Elixir." <> _ -> inspect(value)
      name -> name
    end
  end

  def type(nil), do: nil
  def type({:array, type}), do: [type(type)]

  def type(type) do
    module = Ash.Type.get_type(type)
    short = Enum.find_value(Ash.Type.short_names(), fn {name, m} -> m == module && name end)
    if short, do: to_string(short), else: inspect(module)
  end

  @doc "Text without what Rust does not have: functions with arguments are closures, and sets are lists."
  def plain(text) do
    text
    |> String.replace(~r/{Diff\.Functions, :(\w+), \[[^\]]*\]}/, "&mfa.\\1/0")
    |> String.replace(~r/MapSet\.new\((\[[^\]]*\])\)/, "\\1")
  end

  # Errors

  # Equal errors have different stacktraces, so Ash does not notice that they are equal.
  def errors(errors) when is_list(errors),
    do: errors |> Enum.flat_map(&errors/1) |> Enum.uniq()

  def errors(message) when is_binary(message), do: [%{"message" => plain(message)}]

  def errors(%{errors: errors} = class) when is_exception(class) and is_list(errors),
    do: errors(errors)

  def errors(%struct{} = error) when is_exception(error) do
    if function_exported?(struct, :splode_error?, 0) do
      message = %{error | bread_crumbs: []} |> Exception.message() |> plain()

      %{"kind" => inspect(struct), "class" => error.class, "message" => message}
      |> put("field", if(Map.get(error, :field) != nil, do: to_string(error.field)))
      |> put("path", encode(error.path))
      |> List.wrap()
    else
      [%{"raised" => inspect(struct), "message" => error |> Exception.message() |> String.replace_invalid() |> plain()}]
    end
  end

  def errors(other), do: [%{"message" => inspect(other)}]

  defp put(map, _key, empty) when empty in [nil, []], do: map
  defp put(map, key, value), do: Map.put(map, key, value)

  @doc "Runs a function, with everything that goes wrong as a result."
  def result(fun) do
    case fun.() do
      {:error, error} -> %{"error" => errors(error)}
      {:ok, value} -> value
    end
  rescue
    error -> %{"error" => errors(error), "raised" => true}
  end
end
