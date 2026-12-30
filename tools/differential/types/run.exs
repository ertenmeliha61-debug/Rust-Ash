# mix run run.exs <inputs.jsonl> <results.jsonl>
# Writes what Ash does with every group of inputs, one line of JSON for each.

Code.require_file("support.exs", __DIR__)

defmodule DiffTypes.Run do
  import DiffTypes.Codec, only: [decode: 1, encode: 1, errors: 1]

  def group(%{"atoms" => atoms}) do
    Enum.each(atoms, &String.to_atom/1)
    nil
  end

  def group(%{"compare" => values}) do
    values = Enum.map(values, &decode/1)

    %{
      compare:
        for left <- values do
          Enum.map_join(values, fn right ->
            case safe(fn -> Comp.compare(left, right) end) do
              :lt -> "<"
              :eq -> "="
              :gt -> ">"
              %{raise: _} -> "!"
            end
          end)
        end
    }
  end

  def group(%{"decimal" => pairs}), do: %{decimal: Enum.map(pairs, &decimal/1)}

  def group(%{"type" => type, "constraints" => constraints} = group) do
    type = type(type)
    constraints = decode_keyword(constraints)

    case init(type, constraints) do
      {:ok, constraints} ->
        results = Enum.map(group["values"] || [], &value(type, decode(&1), constraints))
        checked = results |> Enum.map(&elem(&1, 0)) |> List.to_tuple()
        raw = (group["values"] || []) |> Enum.map(&decode/1) |> List.to_tuple()

        pairs =
          Enum.map(group["pairs"] || [], fn [left, right] ->
            pair(type, elem(checked, left), elem(checked, right), elem(raw, right), constraints)
          end)

        %{
          init: encode(constraints),
          info: info(type, constraints),
          values: Enum.map(results, &elem(&1, 1)),
          pairs: pairs,
          atomics: Enum.map(group["atomics"] || [], &atomic(type, &1, constraints))
        }

      {:error, error} ->
        %{invalid: error}
    end
  end

  def type(["array", inner]), do: {:array, type(inner)}

  def type(<<first, _::binary>> = name) when first in ?a..?z, do: Ash.Type.get_type(String.to_atom(name))
  def type(name), do: Module.concat(DiffTypes, name)

  defp decode_keyword([]), do: []
  defp decode_keyword(value), do: decode(value)

  # What the DSL does with the type of an attribute.
  defp init(type, constraints) do
    with {:ok, constraints} <- validate(type, constraints),
         {:ok, constraints} <- Ash.Type.init(type, constraints) do
      {:ok, constraints}
    else
      {:error, error} -> {:error, text(error)}
    end
  rescue
    error -> {:error, "raise: " <> Exception.message(error)}
  end

  defp validate({:array, _} = type, constraints) do
    items = constraints[:items]

    with {:ok, constraints} <-
           Spark.Options.validate(constraints, Ash.Type.constraints_schema(type)) do
      {:ok, if(items, do: constraints, else: Keyword.delete(constraints, :items))}
    end
  end

  defp validate(_type, constraints), do: {:ok, constraints}

  defp text("** (ErlangError) Erlang error: " <> text), do: text |> Code.string_to_quoted!() |> text()

  defp text(error) when is_binary(error),
    do: error |> String.replace("** (Spark.Options.ValidationError) ", "") |> plain()

  defp text(error) when is_exception(error), do: error |> Exception.message() |> plain()
  defp text(error), do: error |> inspect() |> plain()

  # The names of the test types without their module, and regexes instead of functions for them.
  defp plain(text) when is_binary(text) do
    text =
      text |> String.replace_invalid() |> String.replace("Elixir.", "") |> String.replace("DiffTypes.", "")

    text = Regex.replace(~r/{Keys, :(\w+), \[\]}/, text, "&\\1/0")
    text = String.replace(text, ~r/ +"""}\n$/, "\n")
    text = String.replace(text, "[:caseless]]}", "\"i\"]}")
    Regex.replace(~r/{Spark.Regex, :cache, \["(.*?)", (?:"(i?)"|\[\])\]}/, text, "~r/\\1/\\2")
  end

  defp plain(other), do: other

  defp safe(fun) do
    fun.()
  rescue
    error -> %{raise: error.__struct__ |> inspect()}
  catch
    kind, value -> %{raise: inspect({kind, value})}
  end

  defp result(fun) do
    case safe(fun) do
      {:ok, value} -> {:ok, value}
      :ok -> {:ok, :ok}
      :error -> {:error, :error}
      {:error, error} -> {:error, error}
      %{raise: _} = raised -> raised
      other -> %{raise: inspect(other)}
    end
  end

  defp out({:ok, value}), do: safe(fn -> encode(value) end)
  defp out({:error, error}), do: safe(fn -> %{error: errors(error)} end)
  defp out(%{raise: _} = raised), do: raised

  defp and_then({:ok, value}, fun), do: result(fn -> fun.(value) end)
  defp and_then(other, _fun), do: other

  defp value(type, value, constraints) do
    cast = result(fn -> Ash.Type.cast_input(type, value, constraints) end)
    checked = and_then(cast, &Ash.Type.apply_constraints(type, &1, constraints))
    stored = result(fn -> Ash.Type.cast_stored(type, value, constraints) end)
    embedded = result(fn -> Ash.Type.cast_from_embedded(type, value, constraints) end)
    untrusted = result(fn -> Ash.Type.cast_from_untrusted_embedded(type, value, constraints) end)
    coerce = result(fn -> Ash.Type.coerce(type, value, constraints) end)

    raw = [
      raw_native: result(fn -> Ash.Type.dump_to_native(type, value, constraints) end),
      raw_embedded: result(fn -> Ash.Type.dump_to_embedded(type, value, constraints) end)
    ]

    matches =
      for value <- [{:ok, value}, checked] do
        with {:ok, value} <- value do
          safe(fn -> !!Ash.Type.matches_type?(type, value, constraints) end)
        else
          _ -> nil
        end
      end

    dumps =
      case checked do
        {:ok, checked} when not is_nil(checked) ->
          native = result(fn -> Ash.Type.dump_to_native(type, checked, constraints) end)
          dumped = result(fn -> Ash.Type.dump_to_embedded(type, checked, constraints) end)

          json =
            and_then(dumped, fn value -> {:ok, value |> Jason.encode!() |> Jason.decode!()} end)

          [
            native: native,
            embedded: dumped,
            json: json,
            native_back: and_then(native, &Ash.Type.cast_stored(type, &1, constraints)),
            embedded_back: and_then(json, &Ash.Type.cast_from_embedded(type, &1, constraints))
          ]

        _ ->
          []
      end

    all =
      [
        cast: cast,
        checked: checked,
        stored: stored,
        from_embedded: embedded,
        untrusted: untrusted,
        coerce: coerce
      ] ++ raw ++ dumps

    all = Map.new(all, fn {name, result} -> {name, out(result)} end)
    {checked, all |> Map.put(:matches, matches) |> compact()}
  end

  # Leaves out what is the same as another result, see `REFERENCES` in Rust.
  @references [
    embedded_back: :checked,
    native_back: :checked,
    json: :embedded,
    embedded: :native,
    native: :checked,
    raw_embedded: :raw_native,
    raw_native: :cast,
    coerce: :cast,
    untrusted: :from_embedded,
    from_embedded: :stored,
    stored: :cast,
    checked: :cast
  ]
  defp compact(results) do
    Enum.reduce(@references, results, fn {name, reference}, compacted ->
      if Map.has_key?(results, name) and results[name] === results[reference],
        do: Map.delete(compacted, name),
        else: compacted
    end)
  end

  defp pair(type, {:ok, left}, {:ok, right}, raw, constraints) do
    comparable = fn value ->
      if Ash.Type.simple_equality_comparable?(type),
        do: Ash.Type.to_simple_equality_comparable(type, value),
        else: value
    end

    %{
      equal: safe(fn -> Ash.Type.equal?(type, left, right, constraints) end),
      comparable: safe(fn -> comparable.(left) == comparable.(right) end),
      compare: safe(fn -> Comp.compare(left, right) end),
      handle: out(result(fn -> Ash.Type.handle_change(type, left, right, constraints) end)),
      prepare: out(result(fn -> Ash.Type.prepare_change(type, left, raw, constraints) end))
    }
  end

  defp pair(_type, _left, _right, _raw, _constraints), do: nil

  defp info(type, constraints) do
    %{
      storage: safe(fn -> storage(Ash.Type.storage_type(type, constraints)) end),
      describe: safe(fn -> type |> Ash.Type.describe(constraints) |> plain() end),
      embedded: safe(fn -> Ash.Type.embedded_type?(type) end),
      composite: safe(fn -> not is_tuple(type) and Ash.Type.composite?(type, constraints) end),
      simple_equality: safe(fn -> Ash.Type.simple_equality?(type) end),
      comparable: safe(fn -> Ash.Type.simple_equality_comparable?(type) end),
      stability: safe(fn -> Ash.Type.storage_stability(type, constraints) end),
      acts_as: safe(fn -> type |> Ash.Type.acts_as(constraints) |> name() end),
      can_load: safe(fn -> !!Ash.Type.can_load?(type, constraints) end),
      cast_in_query: safe(fn -> Ash.Type.cast_in_query?(type, constraints) end),
      parameter:
        safe(fn ->
          case Ash.Type.type_parameter(type, constraints) do
            nil -> nil
            {type, constraints} -> [name(type), encode(constraints)]
          end
        end),
      atomic: safe(fn -> may_support_atomic(type, constraints) end)
    }
  end

  defp may_support_atomic({:array, type}, constraints),
    do: may_support_atomic(type, constraints[:items] || [])

  defp may_support_atomic(type, constraints), do: type.may_support_atomic_update?(constraints)

  defp storage({:array, type}), do: "[#{storage(type)}]"
  defp storage(type), do: to_string(type)

  defp name(nil), do: nil
  defp name({:array, type}), do: "[#{name(type)}]"

  defp name(type),
    do: type |> Ash.Type.get_type() |> inspect() |> String.trim_leading("DiffTypes.")

  # Expressions are `"ref"`, or `{"list": [..]}` of them and values.
  defp atomic(type, expression, constraints) do
    expression = expression(expression)

    with {:atomic, expression} <- safe(fn -> Ash.Type.cast_atomic(type, expression, constraints) end),
         {:literal, false} <- {:literal, not Ash.Expr.expr?(expression) and encode(expression)} do
      case result(fn -> Ash.Type.apply_atomic_constraints(type, expression, constraints) end) do
        {:ok, checked} -> %{cast: shape(expression), checked: shape(checked)}
        other -> %{cast: shape(expression), checked: out(other)}
      end
    else
      {:ok, value} -> %{value: encode(value)}
      {:literal, value} -> %{value: value}
      {:not_atomic, reason} -> %{not_atomic: plain(reason)}
      {:error, error} -> %{error: errors(error)}
      :error -> %{error: errors(:error)}
      %{raise: _} = raised -> raised
    end
  end

  defp expression("ref") do
    require Ash.Expr
    Ash.Expr.expr(other)
  end

  defp expression(%{"list" => items}), do: Enum.map(items, &expression/1)
  defp expression(value), do: decode(value)

  # The function or operator, followed by its arguments.
  defp shape(%Ash.Query.Ref{}), do: "ref"
  defp shape(%Ash.Query.Call{name: :if, args: [true, [do: value]]}), do: shape(value)

  defp shape(%Ash.Query.Call{name: :if, args: [condition, [do: yes, else: no]]}),
    do: ["if", shape(condition), shape(yes), shape(no)]

  defp shape(%Ash.Query.Call{name: :error, args: [kind, opts]}),
    do: ["error", kind |> Module.split() |> List.last(), encode(Map.new(opts))]

  defp shape(%Ash.Query.Call{name: name, args: args}),
    do: [to_string(name) | Enum.map(args, &shape/1)]

  defp shape(%Ash.Query.Not{expression: expression}), do: ["not", shape(expression)]

  defp shape(list) when is_list(list) do
    if Ash.Expr.expr?(list), do: ["list" | Enum.map(list, &shape/1)], else: encode(list)
  end

  defp shape(value), do: encode(value)

  @operations [:add, :sub, :mult, :div, :compare, :max, :min, :rem]
  defp decimal([left, right]) do
    left = parse(left)
    right = parse(right)

    pairs =
      if left && right do
        Map.new(@operations, fn operation ->
          {operation, safe(fn -> decimal_out(apply(Decimal, operation, [left, right])) end)}
        end)
      end

    rounded =
      if left do
        for places <- [-2, 0, 1, 3] do
          safe(fn -> left |> Decimal.round(places) |> decimal_out() end)
        end
      end

    %{
      parsed: Enum.map([left, right], &decimal_out/1),
      text: left && Decimal.to_string(left),
      normal: left && left |> Decimal.to_string(:normal) |> String.slice(0, 200),
      inspect: left && inspect(left),
      integer: left && Decimal.integer?(left),
      scale: left && Decimal.scale(left),
      normalized: left && left |> Decimal.normalize() |> decimal_out(),
      float: left && safe(fn -> Decimal.to_float(left) end),
      rounded: rounded,
      operations: pairs
    }
  end

  defp parse(text) when is_binary(text) do
    case Decimal.parse(text) do
      {%Decimal{coef: coef} = decimal, ""} when is_integer(coef) -> positive_zero(decimal)
      _ -> nil
    end
  end

  defp parse(value) when is_float(value), do: value |> Decimal.from_float() |> positive_zero()
  defp parse(value) when is_integer(value), do: Decimal.new(value)

  # Rust has no negative zero.
  defp positive_zero(%Decimal{coef: 0} = decimal), do: %{decimal | sign: 1}
  defp positive_zero(decimal), do: decimal

  defp decimal_out(%Decimal{} = value), do: encode(value)
  defp decimal_out(value), do: value
end

[inputs, results] = System.argv()

# Lists of small numbers are not text.
Inspect.Opts.default_inspect_fun(fn value, opts ->
  Inspect.inspect(value, %{opts | charlists: :as_lists})
end)

lines =
  inputs
  |> File.stream!()
  |> Enum.map(&Jason.decode!/1)

{atoms, groups} = Enum.split_with(lines, &is_map_key(&1, "atoms"))
Enum.each(atoms, &DiffTypes.Run.group/1)

groups
|> Task.async_stream(&Jason.encode_to_iodata!(DiffTypes.Run.group(&1)),
  ordered: true,
  timeout: :infinity
)
|> Stream.map(fn {:ok, line} -> [line, "\n"] end)
|> Enum.into(File.stream!(results))
