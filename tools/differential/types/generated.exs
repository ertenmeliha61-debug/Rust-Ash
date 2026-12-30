# mix run generated.exs write <inputs.jsonl> <file> <values per group>
# mix run generated.exs read <file>
#
# Writes what upstream generates for the types and constraints of `generate.exs`, for the test to check that it is valid.
# The other way round, it checks what the test has generated, and prints what is not valid.

Code.require_file("support.exs", __DIR__)

defmodule DiffTypes.Generated do
  import DiffTypes.Codec, only: [decode: 1, encode: 1, errors: 1]

  def main(["write", inputs, file, count]) do
    lines =
      for line <- read(inputs), {:ok, type, constraints} <- [init(line)] do
        values = generate(type, constraints, String.to_integer(count))
        {valid, invalid} = Enum.split_with(values, &valid?(type, &1, constraints))
        for value <- invalid, do: IO.puts("invalid: #{describe(line)} #{inspect(value)}")
        %{type: line["type"], constraints: line["constraints"], values: Enum.map(valid, &encode/1)}
      end

    lines = Enum.reject(lines, &(&1.values == []))
    File.write!(file, Enum.map(lines, &[JSON.encode!(&1), "\n"]))
    IO.puts("#{length(lines)} types, #{lines |> Enum.map(&length(&1.values)) |> Enum.sum()} values")
  end

  def main(["read", file]) do
    lines = read(file)

    invalid =
      for line <- lines, {:ok, type, constraints} <- [init(line)], value <- line["values"] do
        value = decode(value)

        if not valid?(type, value, constraints) do
          IO.puts("invalid: #{describe(line)} #{inspect(value)} #{inspect(cast(type, value, constraints))}")
        end
      end

    IO.puts("#{length(lines)} types, #{length(invalid)} values, #{Enum.count(invalid, & &1)} invalid")
  end

  defp read(file), do: file |> File.stream!() |> Stream.map(&JSON.decode!/1) |> Stream.each(&atoms/1) |> Enum.filter(& &1["type"])
  defp atoms(line), do: Enum.each(line["atoms"] || [], &String.to_atom/1)
  defp describe(line), do: JSON.encode!([line["type"], line["constraints"]])

  defp generate(type, constraints, count) do
    type |> Ash.Type.generator(constraints) |> Enum.take(count)
  rescue
    # No value satisfies the constraints, or the type has no generator.
    _ -> []
  end

  defp valid?(type, value, constraints), do: match?({:ok, _}, cast(type, value, constraints))

  # Embedded resources and typed structs generate their input.
  defp cast(type, value, constraints) do
    with {:ok, casted} <- Ash.Type.cast_input(type, value, constraints),
         {:ok, checked} <- Ash.Type.apply_constraints(type, casted, constraints),
         {:ok, again} <- Ash.Type.cast_input(type, checked, constraints),
         {:ok, again} <- Ash.Type.apply_constraints(type, again, constraints) do
      if Ash.Type.equal?(type, checked, again), do: {:ok, checked}, else: {:error, "changes to #{inspect(again)}"}
    else
      :error -> {:error, "is invalid"}
      {:error, error} -> {:error, errors(error)}
    end
  rescue
    error -> {:error, Exception.message(error)}
  end

  defp init(%{"type" => name, "constraints" => constraints}) do
    type = type(name)
    constraints = if constraints == [], do: [], else: decode(constraints)

    with {:ok, constraints} <- Spark.Options.validate(constraints, Ash.Type.constraints_schema(type)),
         {:ok, constraints} <- Ash.Type.init(type, constraints),
         do: {:ok, type, constraints}
  rescue
    error -> {:error, error}
  end

  defp type(["array", inner]), do: {:array, type(inner)}
  defp type(<<first, _::binary>> = name) when first in ?a..?z, do: Ash.Type.get_type(String.to_atom(name))
  defp type(name), do: Module.concat(DiffTypes, name)
end

DiffTypes.Generated.main(System.argv())
