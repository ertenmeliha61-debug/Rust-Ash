# Compares random definitions with several mistakes each: what is reported first, and what else. Run it inside of a
# compiled checkout of the original, before the test `definitions::reports::broken_definitions`:
#
#     MIX_ENV=test mix run --no-compile --no-deps-check path/to/broken.exs <count> <seed> [<file with names to leave out>]
here = __DIR__
for file <- ~w(terms to_rust generate report dump random), do: Code.require_file("#{file}.ex", here)
Logger.configure(level: :none)
{:ok, modules} = :application.get_key(:ash, :modules)
Enum.each(modules, &Code.ensure_loaded/1)

defmodule Broken do
  @moduledoc "Makes mistakes in the syntax tree of a resource."

  @types ~w(string integer boolean uuid date atom map float decimal)a
  @entities ~w(attribute belongs_to has_many has_one many_to_many calculate create read update destroy action argument identity
    count sum first list max min exists uuid_primary_key uuid_v7_primary_key integer_primary_key policy publish change validate prepare)a

  def resource({:defmodule, meta, [name, [do: body]]}) do
    # Interfaces of what does not exist do not compile in Rust
    body = Macro.prewalk(body, fn {:__block__, meta, nodes} -> {:__block__, meta, Enum.reject(nodes, &match?({:code_interface, _, _}, &1))}; node -> node end)
    count = Enum.random([1, 2, 2, 3, 3, 4])
    {:defmodule, meta, [name, [do: Enum.reduce(1..count, body, fn _, body -> mistake(body) end)]]}
  end

  defp mistake(body) do
    names = names(body)

    kind = Enum.random([:rename, :rename, :rename, :rename, :drop, :drop, :copy, :flip, :type, :number, :field])

    at_random(body, fn node -> applies?(kind, node, names) end, fn node -> change(kind, node, names) end)
  end

  defp names(body) do
    {_, names} =
      Macro.prewalk(body, [], fn
        {entity, _, [name | _]} = node, names when entity in @entities and is_atom(name) -> {node, [name | names]}
        node, names -> {node, names}
      end)

    Enum.uniq(names)
  end

  # Entities, names, options and fields are wrapped, so that a node says what it is
  defp applies?(:rename, atom, names) when is_atom(atom), do: atom in names
  defp applies?(:flip, value, _), do: is_boolean(value)
  defp applies?(:number, value, _), do: is_integer(value)
  defp applies?(:type, value, _), do: value in @types
  defp applies?(:field, {name, _, context}, names) when is_atom(name) and is_atom(context), do: name in names
  defp applies?(kind, {:__block__, _, nodes}, _) when kind in [:drop, :copy], do: Enum.any?(nodes, &entity?/1)
  defp applies?(_, _, _), do: false

  defp entity?({name, _, [_ | _]}), do: name in @entities
  defp entity?(_), do: false

  defp change(:rename, name, names), do: Enum.random([:nothing, :nothing | names] -- [name])
  defp change(:flip, value, _), do: not value
  defp change(:number, value, _), do: Enum.random([0, 0, value + 1, 1000])
  defp change(:type, value, _), do: Enum.random(@types -- [value])
  defp change(:field, {name, meta, context}, names), do: {Enum.random([:nothing | names] -- [name]), meta, context}

  defp change(:drop, {:__block__, meta, nodes}, _) do
    dropped = nodes |> Enum.filter(&entity?/1) |> Enum.random()
    {:__block__, meta, List.delete(nodes, dropped)}
  end

  defp change(:copy, {:__block__, meta, nodes}, _) do
    copied = nodes |> Enum.filter(&entity?/1) |> Enum.random()
    {:__block__, meta, nodes ++ [copied]}
  end

  # Changes one of the nodes that qualify. The keys of options are no nodes.
  defp at_random(body, applies?, change) do
    count = body |> walk(0, fn node, count -> {node, if(applies?.(node), do: count + 1, else: count)} end) |> elem(1)

    if count == 0 do
      body
    else
      chosen = :rand.uniform(count)

      body
      |> walk(0, fn node, index ->
        cond do
          not applies?.(node) -> {node, index}
          index + 1 == chosen -> {change.(node), index + 1}
          true -> {node, index + 1}
        end
      end)
      |> elem(0)
    end
  end

  defp walk({name, meta, args}, acc, fun) when is_list(args) do
    {{name, meta, args}, acc} = fun.({name, meta, args}, acc)
    {args, acc} = walk(args, acc, fun)
    {{name, meta, args}, acc}
  end

  defp walk({key, value}, acc, fun) when is_atom(key) do
    {value, acc} = walk(value, acc, fun)
    {{key, value}, acc}
  end

  defp walk({left, right}, acc, fun) do
    {left, acc} = walk(left, acc, fun)
    {right, acc} = walk(right, acc, fun)
    {{left, right}, acc}
  end

  defp walk(list, acc, fun) when is_list(list), do: Enum.map_reduce(list, acc, &walk(&1, &2, fun))
  defp walk(node, acc, fun), do: fun.(node, acc)
end

[count, seed | rest] = System.argv()
left_out = for file <- rest, name <- file |> File.read!() |> String.split(), do: Module.concat([name])

source = Random.source(String.to_integer(count), String.to_integer(seed), "Broken")
{:__block__, meta, nodes} = Code.string_to_quoted!(source)

nodes =
  Enum.map(nodes, fn
    {:defmodule, _, [{:__aliases__, _, [name]}, _]} = module -> if String.starts_with?(to_string(name), "Broken"), do: Broken.resource(module), else: module
    node -> node
  end)

path = Path.join(System.tmp_dir!(), "broken_definitions.ex")
File.write!(path, Macro.to_string({:__block__, meta, nodes}))
target = Path.join(here, "../../../crates/ash/tests/differential/definitions") |> Path.expand()

{source, modules, skipped} = Generate.rust([path], left_out)
translated = for %{name: name} <- modules, String.starts_with?(inspect(name), "Broken"), into: MapSet.new(), do: name
for {module, reason} <- skipped, module not in left_out, do: IO.puts("without #{inspect(module)}: #{String.slice(reason, 0, 150)}")

lines =
  for {module, _, result} <- Report.file(path), module in translated do
    result = with {:error, error} <- result, do: %{"error" => error}
    Jason.encode!([inspect(module), result])
  end

errors = Enum.count(lines, &(&1 =~ ~r/"error":/))
IO.puts("#{length(lines)} definitions, #{errors} that can not be defined")
File.write!(Path.join(target, "broken.rs"), source)
File.write!(Path.join(target, "broken.jsonl"), Enum.map(lines, &[&1, "\n"]))
