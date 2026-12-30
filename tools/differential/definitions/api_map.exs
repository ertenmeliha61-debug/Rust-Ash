# Writes docs/api-map.md: the counterpart in Rust of every public module and function of the original.
# Run it inside of a compiled checkout of the original, after `cargo doc --no-deps --workspace --all-features` here:
#
#     MIX_ENV=test mix run --no-compile --no-deps-check path/to/api_map.exs
#
# `api_map.txt` says which types belong to a module, and what differs in name. Everything else has to
# have the same name. It is an error when a function is not covered, or when an item does not exist in
# the documentation of the crates.
defmodule ApiMap do
  @root Path.expand("../../..", __DIR__)
  def root, do: @root

  # ------------------------------------------------------------------------------------- Rust

  @kinds ~w(struct enum trait type)

  # The names of all documented items: `Changeset::new`, `seed::upsert`, `resource!`
  def items do
    doc = Path.join(@root, "target/doc")

    for crate <- ["ash", "ash_sat", "reactor"], file <- Path.wildcard("#{doc}/#{crate}/**/*.html"), [kind, name, "html"] <- [String.split(Path.basename(file), ".")], reduce: MapSet.new() do
      items ->
        modules = file |> Path.relative_to(doc) |> Path.dirname() |> String.split("/")
        # Any number of the last modules can be in front
        paths = for count <- 0..length(modules), do: modules |> Enum.take(-count) |> Kernel.++([name]) |> Enum.join("::")

        names =
          cond do
            kind == "macro" -> [name <> "!"]
            kind in @kinds -> paths ++ for([_, member] <- Regex.scan(~r/id="(?:method|tymethod|variant|structfield)\.(\w+)"/, File.read!(file)), path <- paths, do: path <> "::" <> member)
            kind == "fn" -> Enum.drop(paths, 1)
            kind in ["attr", "derive", "constant"] -> paths
            true -> []
          end

        Enum.into(names, items)
    end
  end

  def modules(items) do
    for item <- items, parts = String.split(item, "::"), length(parts) > 1, into: MapSet.new(), do: parts |> Enum.drop(-1) |> Enum.join("::")
  end

  # ------------------------------------------------------------------------------------- Elixir

  def original do
    {:ok, modules} = :application.get_key(:ash, :modules)

    for module <- Enum.sort(modules),
        match?("Elixir." <> _, to_string(module)),
        to_string(module.module_info(:compile)[:source]) =~ "/lib/",
        {:docs_v1, _, _, _, moduledoc, _, docs} <- [Code.fetch_docs(module)],
        moduledoc != :hidden do
      names = for {{kind, name, _}, _, _, doc, meta} <- docs, kind in [:function, :macro], doc != :hidden, meta[:deprecated] == nil, not implied?(inspect(module), name), do: to_string(name)
      {inspect(module), names |> Enum.uniq() |> Enum.sort()}
    end
  end

  # What the entry of the module already says
  defp implied?(_, :__using__), do: true
  defp implied?("Ash.Error." <> _, :exception), do: true
  defp implied?("Ash.Type." <> _, name), do: name in [:handle_change?, :prepare_change?]
  defp implied?("Mix.Tasks." <> _, :run), do: true
  defp implied?(module, :run), do: String.ends_with?(module, "Step")
  defp implied?(_, _), do: false

  # ------------------------------------------------------------------------------------- The map

  # `Ash.Changeset = Changeset, changeset` and indented under it `name = Changeset::other` or `name - why`
  def read_map do
    __DIR__
    |> Path.join("api_map.txt")
    |> File.stream!()
    |> Enum.map(&String.trim_trailing/1)
    |> Enum.reject(&(&1 == "" or String.starts_with?(&1, "#")))
    |> Enum.reduce([], fn
      "  " <> line, [{module, target, functions} | rest] -> [{module, target, functions ++ [entry(line)]} | rest]
      line, modules ->
        {module, target} = entry(line)
        [{module, target, []} | modules]
    end)
    |> Enum.reverse()
  end

  defp entry(line) do
    case Regex.run(~r/^(\S+(?: \S+)*?) (=|-) (.*)$/, line) do
      [_, name, "=", items] -> {name, {:items, items}}
      [_, name, "-", reason] -> {name, {:reason, reason}}
      nil -> raise("not an entry: #{line}")
    end
  end

  # Items in the text of an entry. Other code is in « »
  def named(text), do: for([_, item] <- Regex.scan(~r/`([^`]+)`/, text), do: item)

  def matches?(pattern, name) do
    pattern |> String.split(" ") |> Enum.any?(fn pattern -> pattern == name or (String.ends_with?(pattern, "*") and String.starts_with?(name, String.trim_trailing(pattern, "*"))) end)
  end

  # `create!` is `create`, and `loading?` is `loading` or `is_loading`
  def variants(name) do
    base = String.trim_trailing(name, "!")
    if String.ends_with?(base, "?"), do: (base = String.trim_trailing(base, "?"); [base, "is_" <> base, "has_" <> base]), else: [base]
  end
end

items = ApiMap.items()
original = ApiMap.original()
map = ApiMap.read_map()
if MapSet.size(items) == 0, do: raise("run `cargo doc --no-deps --workspace --all-features` first")

exists? = fn item -> MapSet.member?(items, item) end

result =
  for {module, names} <- original do
    case Enum.find(map, fn {pattern, _, _} -> ApiMap.matches?(pattern, module) end) do
      nil -> {module, :unknown, names}
      {_, {:reason, reason}, _} -> {module, {:reason, reason}, []}
      {_, {:items, text}, functions} ->
        targets = ApiMap.named(text)
        found =
          for name <- names do
            same = for target <- targets, variant <- ApiMap.variants(name), item = target <> "::" <> variant, exists?.(item), do: item
            entry = fn wildcards? -> Enum.find_value(functions, fn {pattern, value} -> String.contains?(pattern, "*") == wildcards? and Enum.any?([name, String.trim_trailing(name, "!")], fn name -> ApiMap.matches?(pattern, name) end) && value end) end
            {name, entry.(false) || (same != [] && {:same, hd(same)}) || entry.(true) || :unknown}
          end
        {module, {:items, text}, found}
    end
  end

# Every exception has a kind
kinds = Regex.scan(~r/^    (\w+)\(\w+\) = "([\w.]+)"/m, File.read!(ApiMap.root() <> "/crates/ash/src/error/kind.rs")) |> Map.new(fn [_, kind, name] -> {"Ash.Error." <> name, kind} end)
exceptions = for {"Ash.Error." <> _ = module, _} <- original, length(String.split(module, ".")) == 4, do: module

problems =
  [
    {"modules without an entry", for({module, :unknown, _} <- result, do: module)},
    {"functions without an entry", for({module, {:items, _}, found} <- result, {name, :unknown} <- found, do: "#{module}.#{name}")},
    {"exceptions without a kind", exceptions -- Map.keys(kinds)},
    {"items that do not exist",
     for({_, {_, text}, functions} <- map, text <- [text | Enum.map(functions, fn {_, {_, text}} -> text end)], item <- ApiMap.named(text), not exists?.(item), not MapSet.member?(ApiMap.modules(items), item), do: item)}
  ]

for {what, [_ | _] = names} <- problems, do: IO.puts("#{what}: #{names |> Enum.uniq() |> Enum.join(", ")}")
if Enum.any?(problems, &(elem(&1, 1) != [])), do: System.halt(1)

# ------------------------------------------------------------------------------------------ The guide

text = &(&1 |> String.replace("«", "`") |> String.replace("»", "`"))
short = fn item, targets -> if(String.starts_with?(item, hd(targets) <> "::"), do: String.replace_prefix(item, hd(targets) <> "::", ""), else: item) end
code = fn names -> Enum.map_join(names, ", ", &"`#{&1}`") end
table = fn head, rows -> ["| #{Enum.join(head, " | ")} |\n", "|#{String.duplicate(" --- |", length(head))}\n", for(row <- rows, do: "| #{Enum.join(row, " | ")} |\n")] end
describe = fn {:items, items} -> text.(items); {:reason, reason} -> "– " <> text.(reason) end

abbreviate = fn names -> if length(names) > 14, do: "#{code.(Enum.take(names, 3))} and #{length(names) - 3} more", else: code.(names) end

modules =
  for {pattern, target, _} <- map do
    entries = for {module, _, found} <- result, match?({^pattern, _, _}, Enum.find(map, fn {pattern, _, _} -> ApiMap.matches?(pattern, module) end)), do: {module, found}
    targets = ApiMap.named(elem(target, 1))
    same = for {_, found} <- entries, {_, {:same, item}} <- found, uniq: true, do: short.(item, targets)
    [entries |> Enum.map(&elem(&1, 0)) |> abbreviate.(), describe.(target), code.(same)]
  end

# Names with the same counterpart share a row
functions =
  for {module, {:items, _}, found} <- result,
      found = Enum.reject(found, &(match?({_, {:same, _}}, &1) or match?({_, {:reason, "internal"}}, &1) or match?({_, {:reason, "callbacks" <> _}}, &1))),
      target <- found |> Enum.map(&elem(&1, 1)) |> Enum.uniq() do
    ["`#{module}`: #{code.(for {name, ^target} <- found, do: name)}", describe.(target)]
  end

renamed = for {name, kind} <- Enum.sort(kinds), name in exceptions, List.last(String.split(name, ".")) != kind, do: ["`#{name}`", "`ErrorKind::#{kind}`"]

guide = [
  """
  # From Elixir to Rust

  Where the public modules and functions of Ash for Elixir are in this crate. `docs/porting.md` explains how the
  concepts map, and what behaves differently. This file is generated by
  `tools/differential/definitions/api_map.exs`, which checks that everything named here exists.

  Some rules apply everywhere:

  * `read!` and `read` are one function, which returns a `Result`.
  * `embedded?` is `is_embedded`, or `embedded` when the name is not ambiguous.
  * Keyword lists of options are `Opts`, made with `opts! { .. }`. `()` means no options.
  * `use Ash.Resource.Change` and other behaviours are traits to implement.
  * Names of options, actions, types and errors in definitions, `expr!` and texts are those of Elixir.

  ## Modules

  The last column has the functions with the same name. They belong to the first item, unless they say something
  else. What is internal in the original is left out.

  """,
  table.(["Elixir", "Rust", "The same"], Enum.reject(modules, &(hd(&1) == ""))),
  "\n## Functions with another name, or without a counterpart\n\n",
  table.(["Elixir", "Rust"], functions),
  "\n## Errors\n\nThe kind of an exception is named like the last part of its module, except for these:\n\n",
  table.(["Elixir", "Rust"], renamed)
]

path = ApiMap.root() <> "/docs/api-map.md"
File.write!(path, guide)
IO.puts("#{length(original)} modules, #{original |> Enum.map(&length(elem(&1, 1))) |> Enum.sum()} functions: #{path}")
