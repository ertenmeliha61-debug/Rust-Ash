# mix run special.exs <file.json>
# What the types `:module`, `:function`, `:file` and `:term` do with every kind of value. The names of modules and functions
# are not the same in Rust, so values are tagged, like in `special.rs` of the tests. Results that are left out are `is invalid`.

defmodule Special.Greets do
  @callback greet() :: term
end

defprotocol Special.Shown do
  def show(value)
end

defmodule Special.Greeter do
  @behaviour Special.Greets
  def greet, do: "hi"
end

defmodule Special.Thing do
  defstruct []

  defimpl Special.Shown do
    def show(_), do: "thing"
  end
end

defmodule Special.Functions do
  def zero, do: 0
  def one(a), do: a
  def two(a, b), do: {a, b}
end

defmodule Special do
  @captures %{
    "zero" => &Special.Functions.zero/0,
    "one" => &Special.Functions.one/1,
    "two" => &Special.Functions.two/2
  }

  def types do
    for(c <- [[], [behaviour: Special.Greets], [protocol: Special.Shown], [behaviour: Special.Greets, protocol: Special.Shown]], do: {:module, c}) ++
      for(c <- [[], [arity: 1], [mfa: true], [mfa: true, arity: 2], [mfa: false, arity: 2]], do: {:function, c}) ++
      [{:file, []}, {:term, []}] ++
      for {type, c} <- [module: [behaviour: Special.Greets], function: [arity: 1], function: [mfa: true], file: [], term: []],
          options <- [[], [nil_items?: true], [min_length: 2]],
          do: {{:array, type}, options ++ [items: c]}
  end

  def constraints, do: [module: [behaviour: 1], module: [behaviour: Special.Nothing], function: [arity: 0], function: [mfa: 1], file: [a: 1], term: [a: 1]]

  def values do
    [
      nil, "", 1, 1.5, true, "text", [], %{}, %{"a" => 1}, %{tuple: [1, %{atom: "a"}]},
      %{mod: "Greeter"}, %{mod: "Thing"}, %{mod: "Missing"}, %{name: "Greeter"}, %{name: "Missing"}, %{atom: "nothing_like_this"},
      %{capture: "zero"}, %{capture: "one"}, %{capture: "two"}, %{closure: 0}, %{closure: 1}, %{closure: 2},
      %{text: "zero/0"}, %{text: "one/1"}, %{text: "one"}, %{text: "one/x"}, %{text: "one/1/1"}, "&one/1", "&",
      %{path: "special.txt"}, %{path: "missing.txt"}, %{upload: ["special.txt", "photo.png", "image/png"]}, %{upload: ["special.txt", "", nil]},
      %{device: "contents"},
      %{stored: 1}, %{stored: "text"}, %{stored: [1, %{"a" => %{tuple: [%{atom: "a"}, 1.5]}}]}, %{stored: %{capture: "one"}}, %{stored: %{closure: 1}}
    ]
  end

  def lists do
    [nil, [], [nil], [%{mod: "Greeter"}, %{mod: "Thing"}, %{mod: "Missing"}], [%{name: "Greeter"}, nil], [%{capture: "one"}, %{closure: 1}, 3],
     [%{closure: 2}, %{closure: 0}], [%{stored: %{capture: "one"}}, %{stored: %{closure: 1}}], [%{stored: 1}, nil, 1],
     [%{path: "special.txt"}], [1, [2]], %{"0" => %{mod: "Greeter"}}, "text"]
  end

  # Values

  def value(%{mod: name}), do: Module.concat(Special, name)
  def value(%{name: name}), do: "Elixir.Special." <> name
  def value(%{atom: name}), do: String.to_atom(name)
  def value(%{capture: name}), do: @captures[name]
  def value(%{closure: 0}), do: fn -> 0 end
  def value(%{closure: 1}), do: fn a -> a end
  def value(%{closure: 2}), do: fn a, b -> {a, b} end
  def value(%{text: text}), do: "&Elixir.Special.Functions." <> text
  def value(%{path: name}), do: Ash.Type.File.from_path(path(name))
  def value(%{upload: [name, filename, type]}), do: %Plug.Upload{path: path(name), filename: filename, content_type: type}

  def value(%{tuple: items}), do: items |> Enum.map(&value/1) |> List.to_tuple()
  def value(%{stored: value}), do: value |> value() |> :erlang.term_to_binary()

  def value(%{device: text}) do
    {:ok, device} = StringIO.open(text)
    Ash.Type.File.from_io(device)
  end

  def value(list) when is_list(list), do: Enum.map(list, &value/1)
  def value(%{} = map), do: Map.new(map, fn {key, value} -> {key, value(value)} end)
  def value(value), do: value

  defp path(name), do: Path.join(System.tmp_dir!(), name)

  def encode(value) when is_nil(value) or is_boolean(value) or is_number(value), do: value

  def encode(<<131, _::binary>> = binary), do: %{stored: binary |> :erlang.binary_to_term() |> encode()}
  def encode("Elixir.Special." <> name), do: %{name: name}
  def encode("&Elixir.Special.Functions." <> text), do: %{text: text}
  def encode(value) when is_binary(value), do: value

  def encode(value) when is_atom(value) do
    case Atom.to_string(value) do
      "Elixir.Special." <> name -> %{mod: name}
      name -> %{atom: name}
    end
  end

  def encode(value) when is_function(value) do
    case Enum.find(@captures, &(elem(&1, 1) == value)) do
      {name, _} -> %{capture: name}
      nil -> %{closure: Function.info(value)[:arity]}
    end
  end

  def encode(%Ash.Type.File{} = file) do
    known = fn
      {:ok, name} -> name
      {:error, :not_supported} -> nil
    end

    path = known.(Ash.Type.File.path(file))

    contents =
      with {:ok, device} <- Ash.Type.File.open(file, [:read]) do
        case IO.read(device, :eof) do
          text when is_binary(text) -> text
          # It was read before.
          _ -> false
        end
      else
        _ -> false
      end

    %{file: [path && Path.basename(path), known.(Ash.Type.File.filename(file)), known.(Ash.Type.File.content_type(file)), contents]}
  end

  def encode(%Plug.Upload{}), do: %{other: "upload"}
  def encode(value) when is_list(value), do: Enum.map(value, &encode/1)
  def encode(value) when is_tuple(value), do: %{tuple: value |> Tuple.to_list() |> encode()}
  def encode(%{} = map), do: %{map: map |> Enum.sort() |> Enum.map(fn {k, v} -> [encode(k), encode(v)] end)}

  # Results

  def run({name, constraints}, values) do
    type = Ash.Type.get_type(name)
    {:ok, constraints} = init(type, constraints)

    %{
      type: name(name),
      constraints: input(constraints),
      describe: Ash.Type.describe(type, constraints) |> String.replace("Special.", ""),
      storage: storage(type, constraints),
      composite: not is_tuple(type) and Ash.Type.composite?(type, constraints),
      cast_in_query: Ash.Type.cast_in_query?(type, constraints),
      stability: Ash.Type.storage_stability(type, constraints),
      values: Enum.map(values, &%{input: input(&1), results: results(type, value(&1), constraints)})
    }
  end

  defp init(type, constraints) do
    with {:ok, constraints} <- Spark.Options.validate(constraints, Ash.Type.constraints_schema(type)), do: Ash.Type.init(type, constraints)
  end

  def refused({type, constraints}) do
    case init(Ash.Type.get_type(type), constraints) do
      {:ok, _} -> %{type: name(type), constraints: input(constraints), ok: true}
      {:error, error} -> %{type: name(type), constraints: input(constraints), error: String.replace(message(error), "Special.", "")}
    end
  end

  defp message(error) when is_exception(error), do: Exception.message(error)
  defp message(error), do: error

  defp storage(type, constraints), do: inspect(Ash.Type.storage_type(type, constraints))
  defp name({:array, type}), do: ["array", name(type)]
  defp name(type), do: to_string(type)

  # Inputs are written as they are, and constraints as pairs
  defp input([{key, _} | _] = pairs) when is_atom(key), do: %{pairs: Enum.map(pairs, fn {key, value} -> [key, input(value)] end)}
  defp input(list) when is_list(list), do: Enum.map(list, &input/1)
  defp input(tuple) when is_tuple(tuple), do: %{tuple: tuple |> Tuple.to_list() |> input()}
  defp input(module) when is_atom(module) and module not in [nil, true, false], do: encode(module)
  defp input(value), do: value

  defp results(type, value, constraints) do
    cast = result(fn -> Ash.Type.cast_input(type, value, constraints) end)
    checked = with {:ok, cast} <- cast, do: result(fn -> Ash.Type.apply_constraints(type, cast, constraints) end)

    then = fn fun ->
      with {:ok, value} <- checked, do: result(fn -> fun.(type, value, constraints) end)
    end

    native = then.(&Ash.Type.dump_to_native/3)
    embedded = then.(&Ash.Type.dump_to_embedded/3)

    [
      cast: cast,
      checked: checked,
      stored: result(fn -> Ash.Type.cast_stored(type, value, constraints) end),
      from_embedded: result(fn -> Ash.Type.cast_from_embedded(type, value, constraints) end),
      untrusted: result(fn -> Ash.Type.cast_from_untrusted_embedded(type, value, constraints) end),
      coerce: result(fn -> Ash.Type.coerce(type, value, constraints) end),
      native: native,
      embedded: embedded,
      back: with({:ok, native} <- native, do: result(fn -> Ash.Type.cast_stored(type, native, constraints) end)),
      embedded_back: with({:ok, embedded} <- embedded, do: result(fn -> Ash.Type.cast_from_embedded(type, embedded, constraints) end)),
      equal: with({:ok, value} <- checked, do: result(fn -> {:ok, Ash.Type.equal?(type, value, value)} end)),
      matches: result(fn -> {:ok, !!Ash.Type.matches_type?(type, value, constraints)} end)
    ]
    |> Map.new(fn {name, result} -> {name, out(result)} end)
    |> Map.reject(fn {_, result} -> result == %{error: ["is invalid"]} end)
  end

  defp result(fun) do
    case fun.() do
      {:ok, value} -> {:ok, value}
      :ok -> {:ok, nil}
      :error -> {:error, :error}
      {:error, error} -> {:error, error}
    end
  rescue
    error -> {:raise, error.__struct__}
  end

  defp out({:ok, value}), do: %{ok: encode(value)}
  defp out({:raise, name}), do: %{raise: inspect(name)}
  defp out({:error, :error}), do: %{error: ["is invalid"]}
  defp out({:error, error}), do: %{error: error |> errors() |> Enum.sort()}

  defp errors(text) when is_binary(text), do: [text]

  defp errors([{key, _} | _] = error) when is_atom(key) do
    text = Regex.replace(~r/%{(\w+)}/, error[:message] || "is invalid", fn _, name -> show(error[String.to_atom(name)]) end)
    [Enum.join(["#{error[:index]}", text], " ") |> String.trim()]
  end

  # `errors ++ [message: .., min: ..]` leaves pairs in a list of errors.
  defp errors(list) when is_list(list) do
    {pairs, errors} = Enum.split_with(list, &match?({key, _} when is_atom(key), &1))
    Enum.flat_map(errors, &errors/1) ++ if(pairs == [], do: [], else: errors(pairs))
  end

  defp errors(error), do: [Exception.message(error)]

  defp show(value) when is_atom(value), do: value |> inspect() |> String.replace("Special.", "")
  defp show(value), do: to_string(value)
end

[file] = System.argv()
File.write!(Path.join(System.tmp_dir!(), "special.txt"), "special")

lines =
  Enum.map(Special.types(), fn
    {{:array, _}, _} = type -> Special.run(type, Special.lists())
    type -> Special.run(type, Special.values())
  end) ++ [%{refused: Enum.map(Special.constraints(), &Special.refused/1)}]

File.write!(file, Enum.map(lines, &[JSON.encode!(&1), "\n"]))
