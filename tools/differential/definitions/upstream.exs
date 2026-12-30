# Compares the definitions in the tests of the original. Run it inside of its compiled checkout, before the test
# `definitions::reports::upstream_definitions`:
#
#     MIX_ENV=test mix run --no-compile --no-deps-check path/to/upstream.exs [pattern for files in test, such as actions/*]
#
# With RAW=1, what introspection says is written as it is, instead of a hash, to see what differs. MANIFESTS can name a
# folder for all manifests, on both sides.
#
here = __DIR__
for file <- ~w(terms to_rust generate report dump), do: Code.require_file("#{file}.ex", here)
Logger.configure(level: :none)
# Whether a module has a function is only known when it is loaded
{:ok, modules} = :application.get_key(:ash, :modules)
Enum.each(modules, &Code.ensure_loaded/1)
patterns = if System.argv() == [], do: ["**/*"], else: System.argv()

# Different on purpose: decimals compare by value
different = [Ash.Test.Type.SimpleEqualityComparableTest.DecimalKeyResource]
target = Path.join(here, "../../../crates/ash/tests/differential/definitions") |> Path.expand()

# Modules that do not exist: nothing uses them
missing = [
  {"", "Ash.Test.Actions.BulkCreateTest.Domain", "Ash.Test.Domain"},
  {"", "Ash.Test.Actions.BulkUpdateTest.Domain", "Ash.Test.Domain"},
  {"atomic_set_test", ":post, Post", ":post, Ash.Test.Actions.AtomicSetTest.Post"},
  {"multitenancy_test", ":post, Post", ":post, Ash.Actions.MultitenancyTest.Post"},
  {"changing_test", ":post, Post", ":post, Ash.Test.Resource.Validation.ChangingTest.Post"},
  {"aggregates_test", ", Like", ", Ash.Test.Resource.AggregatesTest.Like"},
  {"aggregates_test", ", Pants", ", Ash.Test.Resource.AggregatesTest.Pants"},
  {"generator_test", "domain(Ash.Test.GeneratorTest.Category)", ""},
  {"code_interface_test", "[[invalid: :load]]", "[invalid: :load]"},
  {"destroy_test", "Ash.Test.Actions.UpdateTest.Post", "Ash.Test.Actions.DestroyTest.Post"},
  {"relate_actor_test", "Ash.Test.Resource.Changes.RelateActorEmbeddedTest", "Ash.Test.Resource.Changes.RelateActorTest"}
]

temporary = Path.join(System.tmp_dir!(), "upstream_definitions")
File.rm_rf!(temporary)

prepare = fn file ->
  source = File.read!(file)
  copy = Path.join(temporary, file)
  File.mkdir_p!(Path.dirname(copy))

  source =
    for {name, wrong, right} <- missing, file =~ name, reduce: source do
      source -> String.replace(source, wrong, right)
    end

  File.write!(copy, source)
  copy
end

support = "test/support/**/*.ex" |> Path.wildcard() |> Enum.map(prepare)
tests = patterns |> Enum.flat_map(&Path.wildcard("test/#{&1}.exs")) |> Enum.uniq() |> Enum.map(prepare)

defmodule Compact do
  # Functions of the tests have no names in Rust, and datetimes no precision
  def compact(%{"tuple" => ["Ash.T" <> _, _, []]}), do: "function/0"
  def compact("&Ash.T" <> _), do: "function/0"
  def compact(text) when is_binary(text), do: String.replace_suffix(text, ".000000Z", "Z")
  def compact(%{} = map), do: for({key, value} <- map, value = compact(value), value != [], into: %{}, do: {key, value})
  def compact(list) when is_list(list), do: Enum.map(list, &compact/1)
  def compact(other), do: other

  # Objects with more than 32 fields have no order
  def sorted(%{} = map), do: ["{", map |> Enum.sort() |> Enum.map(fn {key, value} -> [Jason.encode!(key), ":", sorted(value)] end) |> Enum.intersperse(","), "}"]
  def sorted(list) when is_list(list), do: ["[", list |> Enum.map(&sorted/1) |> Enum.intersperse(","), "]"]
  # Modules that do not exist
  def sorted("Elixir." <> name), do: Jason.encode!(name)
  def sorted(other), do: Jason.encode!(other)
end

hash = &(:crypto.hash(:sha256, &1) |> Base.encode16(case: :lower) |> binary_part(0, 16))

lines = fn file, translated ->
  for {module, kind, result} <- Report.file(file), module in translated do
    result =
      case result do
        {:error, error} ->
          %{"error" => error}

        report ->
          manifests =
            try do
              if kind == :resource do
                Map.new(Dump.manifests(module), fn {key, json} ->
                  # To see what differs
                  if folder = System.get_env("MANIFESTS"), do: File.write!("#{folder}/#{inspect(module)}.#{key}.json", json)
                  {key, json |> Jason.decode!() |> Compact.sorted() |> hash.()}
                end)
              end
            rescue
              _ -> nil
            end

          info =
            try do
              Compact.compact(apply(Dump, kind, [module]))
            rescue
              _ -> nil
            end

          info = if info && !System.get_env("RAW"), do: info |> Compact.sorted() |> hash.(), else: info
          Map.merge(report, %{"info" => info, "manifests" => manifests})
      end

    Jason.encode!([inspect(module), result])
  end
end

{source, modules, skipped} = Generate.rust(support)
for {module, reason} <- skipped, do: IO.puts("without #{inspect(module)}: #{String.slice(reason, 0, 150)}")
known = MapSet.new(modules, & &1.name)
supported = Enum.flat_map(support, &lines.(&1, known))
IO.puts("support: #{length(supported)}")

results =
  for {test, index} <- Enum.with_index(tests), names = test |> File.read!() |> Code.string_to_quoted!() |> ToRust.modules() |> MapSet.new(& &1.name) do
    {source, modules, skipped} = Generate.rust([test | support], different, ["support_definitions"])
    for {module, reason} <- skipped, module in names, do: IO.puts("without #{inspect(module)}: #{String.slice(reason, 0, 150)}")
    translated = MapSet.new(modules, & &1.name) |> MapSet.intersection(names)
    lines = if Enum.any?(modules, &(&1.name in names and ToRust.kind(&1) in [:resource, :domain])), do: lines.(test, translated), else: []
    IO.puts("#{length(lines)} in #{Path.relative_to(test, temporary)}")
    {index, source, lines}
  end
  |> Enum.reject(fn {_, _, lines} -> lines == [] end)

file = """
// Generated from the tests of the original by tools/differential/definitions/upstream.exs.
use super::support;
pub mod support_definitions {
#{source}
}
#{Enum.map_join(results, "\n", fn {index, source, _} -> "mod t#{index} {\n#{source}\n}" end)}
pub fn definitions() -> Vec<support::Definition> {
    let mut all = support_definitions::definitions();
#{Enum.map_join(results, "\n", fn {index, _, _} -> "    all.extend(t#{index}::definitions());" end)}
    all
}
"""

File.write!(Path.join(target, "upstream.rs"), file)
File.write!(Path.join(target, "upstream.jsonl"), Enum.map(supported ++ Enum.flat_map(results, &elem(&1, 2)), &[&1, "\n"]))
