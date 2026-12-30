# Writes the Rust source of all definitions in a list of files.
defmodule Generate do
  @doc """
  Returns `{source, definitions, skipped}`. Definitions that refer to skipped ones are skipped as well.
  `imports` are modules that have the definitions of the other `files`, whose source is left out.
  """
  def rust(files, skip \\ [], imports \\ []) do
    all =
      for file <- files, module <- file |> File.read!() |> Code.string_to_quoted!() |> ToRust.modules(),
          do: Map.put(module, :file, file)

    all = Enum.uniq_by(all, & &1.name)
    bodies = Map.new(all, &{&1.name, &1.body})
    Process.put(:uses, Map.new(all, &{&1.name, &1.uses}))
    modules = Enum.reject(all, &(ToRust.kind(&1) == :other or &1.name in skip))
    settle(modules, bodies, [], {imports, if(imports == [], do: files, else: [hd(files)])})
  end

  defp settle(modules, bodies, skipped, output) do
    known = Map.new(modules, &{&1.name, ToRust.kind(&1)})

    results =
      for module <- modules do
        try do
          {:ok, module, ToRust.definition(module, known, bodies, Process.get(:uses))}
        rescue
          error in ToRust.Unsupported -> {:error, module, error.message}
        end
      end

    case for {:error, module, message} <- results, do: {module.name, message} do
      [] -> {source(results, output), modules, skipped}
      errors -> settle(for({:ok, module, _} <- results, do: module), bodies, skipped ++ errors, output)
    end
  end

  defp source(results, {imports, files}) do
    results = for {:ok, %{file: file}, _} = result <- results, file in files, do: result

    entries =
      for {:ok, module, _} <- results, ToRust.kind(module) in [:resource, :domain] do
        kind = if ToRust.kind(module) == :resource, do: "Resource", else: "Domain"
        ident = ToRust.ident(module.name)
        "        Definition::#{kind}(\"#{inspect(module.name)}\", #{ident}::try_#{String.downcase(kind)}),\n"
      end

    """
    // Generated from the definitions in Elixir by tools/differential/definitions.
    use ash::prelude::*;
    use super::support::{self, Definition};
    #{Enum.map(imports, &"use super::#{&1}::*;\n")}
    pub fn definitions() -> Vec<Definition> {
        vec![
    #{entries}    ]
    }

    #{Enum.map_join(results, "\n", fn {:ok, _, source} -> source end)}
    """
  end
end
