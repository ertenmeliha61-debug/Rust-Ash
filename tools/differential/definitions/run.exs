# Writes the files that crates/ash/tests/differential/definitions replays. Run it inside of a compiled
# checkout of the original:
#
#     MIX_ENV=test mix run --no-compile --no-deps-check path/to/run.exs [count] [seed]
#
# `count` is the number of random definitions. The number of the other cases depends on it.
here = __DIR__
for file <- ~w(terms to_rust generate report dump random errors diagrams seeds), do: Code.require_file("#{file}.ex", here)
Logger.configure(level: :none)

{count, seed} =
  case System.argv() do
    [] -> {40, 1}
    [count] -> {String.to_integer(count), 1}
    [count, seed] -> {String.to_integer(count), String.to_integer(seed)}
  end

target = Path.join(here, "../../../crates/ash/tests/differential/definitions") |> Path.expand()
random = Path.join(System.tmp_dir!(), "random_definitions.ex")
File.write!(random, Random.source(count, seed))

# Rust refuses to compile interfaces of actions that do not exist
refused = [Bad.InterfaceNoAction, Bad.InterfaceNoAction2, Bad.InterfaceDomainAction]

# Neither nil, nor false, nor empty lists: the replay leaves them out as well
defmodule Compact do
  def compact(%{} = map), do: for({key, value} <- map, value = compact(value), value != [], into: %{}, do: {key, value})
  def compact(list) when is_list(list), do: Enum.map(list, &compact/1)
  def compact(other), do: other
end

hash = &(:crypto.hash(:sha256, &1) |> Base.encode16(case: :lower) |> binary_part(0, 16))

# The original fails for some of the definitions that its verifiers complain about
manifests = fn
  :resource, module ->
    try do
      Map.new(Dump.manifests(module), fn {key, json} -> {key, hash.(json)} end)
    rescue
      _ -> nil
    end

  _, _ ->
    nil
end

shown = Path.join(here, "cases/shown.ex")
reports = Map.new([Path.join(here, "cases/invalid.ex"), random, shown], &{&1, Report.file(&1)})

for {name, file} <- [{"invalid", Path.join(here, "cases/invalid.ex")}, {"random", random}] do
  {source, modules, skipped} = Generate.rust([file], refused)
  File.write!(Path.join(target, "#{name}.rs"), source)
  IO.puts("#{name}: #{length(modules)} definitions")
  for {module, reason} <- skipped, do: IO.puts("  without #{inspect(module)}: #{reason}")
  translated = MapSet.new(modules, & &1.name)

  lines =
    for {module, kind, result} <- reports[file], module in translated do
      result =
        case result do
          {:error, error} ->
            %{"error" => error}

          report when name == "random" ->
            Map.merge(report, %{"info" => Compact.compact(apply(Dump, kind, [module])), "manifests" => manifests.(kind, module)})

          report ->
            report
        end

      Jason.encode!([inspect(module), result])
    end

  File.write!(Path.join(target, "#{name}.jsonl"), Enum.map(lines, &[&1, "\n"]))
end

{source, _, []} = Generate.rust([shown])
File.write!(Path.join(target, "shown_definitions.rs"), source)
# This module uses their structs
Code.require_file("shown.ex", here)
File.write!(Path.join(target, "shown.jsonl"), count |> Shown.cases(seed) |> Enum.uniq() |> Enum.map(&[Jason.encode!(&1), "\n"]))

# Domains with every resource that can be compiled
resources = for file <- [random, shown], {module, :resource, %{"errors" => _}} <- reports[file], do: module
domains = Path.join(System.tmp_dir!(), "diagram_domains.ex")
File.write!(domains, Diagrams.domains(resources) <> Diagrams.charts(count, seed))
{source, _, []} = Generate.rust([domains, random, shown], [], ["random", "shown_definitions"])
File.write!(Path.join(target, "diagram_domains.rs"), source)
defined = Enum.group_by(Report.file(domains), &elem(&1, 1), &elem(&1, 0))
diagrams = Diagrams.cases(defined.domain, resources, defined.resource, [World.Signals])
File.write!(Path.join(target, "diagrams.jsonl"), Enum.map(diagrams, &[Jason.encode!(&1), "\n"]))

seeded = Path.join(here, "cases/seeded.ex")
{source, _, []} = Generate.rust([seeded])
File.write!(Path.join(target, "seeded_definitions.rs"), source)
Report.file(seeded)
File.write!(Path.join(target, "seeds.jsonl"), Enum.map(Seeds.cases(count * 4, seed) ++ Seeds.generators(), &[Jason.encode!(&1), "\n"]))

errors = Errors.cases(max(div(count, 10), 1), seed)
IO.puts("#{length(errors)} errors of #{errors |> Enum.uniq_by(& &1["error"]) |> length()} kinds")
File.write!(Path.join(target, "errors.jsonl"), Enum.map(errors, &[Jason.encode!(&1), "\n"]))
