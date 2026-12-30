# mix run crypto.exs write <results.jsonl>
# Encrypts and hashes values with every cipher and algorithm, for Rust to read.
#
# mix run crypto.exs read <encrypted by Rust.jsonl>
# Decrypts what Rust has encrypted, and prints what is different.

Code.require_file("support.exs", __DIR__)

defmodule DiffTypes.Crypto do
  alias DiffTypes.Codec

  @values [
    {"string", [], ["", " ", "123-45-6789", "Grüße 👋", String.duplicate("long ", 1000)]},
    {"binary", [], [<<>>, <<0, 255, 1>>, "text"]},
    {"ci_string", [], ["Hello"]},
    {"integer", [], [0, -5, 9_007_199_254_740_991]},
    {"float", [], [1.5, 100_000.0, 1.0e22, 0.1, -2.0e-7]},
    {"boolean", [], [true, false]},
    {"decimal", [], ["1.50", "94e5", "-0.00000001", "1e30"]},
    {"date", [], ["2024-02-29"]},
    {"time", [], ["10:20:30"]},
    {"time_usec", [], ["10:20:30", "10:20:30.5"]},
    {"utc_datetime", [], ["2024-02-29T10:20:30Z"]},
    {"utc_datetime_usec", [], ["2024-02-29T10:20:30Z", "2024-02-29T10:20:30.123Z"]},
    {"uuid", [], ["a7cec9ba-15de-4c56-99e4-c2abc91a2209"]},
    {"duration", [], ["P1DT2.5S"]},
    {"atom", [], ["red"]},
    {"Color", [], ["dark_blue"]},
    {["array", "integer"], [], [[1, 2, 3], []]},
    {["array", "string"], [], [["a\"b\\c/d", "\u0001\u001f\u007f\n\t\b\f\r", "é\u2028"]]},
    {["array", "float"], [], [[1.0e5, 123_456.0, 1.0e-5]]},
    {"range", [inner_type: :date], [%{"lower" => "2024-01-01", "upper" => nil}]},
    {"map", [], [%{"key" => [1, %{"nested" => nil}]}]},
    {"Money", [], [%{"amount" => "9.90", "day" => "2024-01-01"}]},
    {"vector", [], []}
  ]
  @keys ~w(keys1 keys2 keys3 keys4 keys5)
  @hmacs ~w(hmac1 hmac2 hmac3)

  def write(path) do
    lines =
      for {type, constraints, values} <- @values, value <- values do
        inner = [inner_type: type(type), inner_constraints: constraints]
        {:ok, cast} = Ash.Type.cast_input(type(type), value, init(type(type), constraints))

        encrypted =
          Map.new(@keys, fn keys ->
            constraints = init(Ash.Type.Encrypted, [keys: function(keys)] ++ inner)
            {:ok, native} = Ash.Type.dump_to_native(Ash.Type.Encrypted, cast, constraints)
            {:ok, embedded} = Ash.Type.dump_to_embedded(Ash.Type.Encrypted, cast, constraints)
            {keys, [Base.encode16(native, case: :lower), embedded]}
          end)

        hashes =
          Map.new(@hmacs, fn key ->
            constraints = init(Ash.Type.HMAC, [key: function(key)] ++ inner)
            {:ok, hash} = Ash.Type.dump_to_native(Ash.Type.HMAC, cast, constraints)
            {key, Base.encode16(hash, case: :lower)}
          end)

        %{
          type: type,
          constraints: Codec.encode(constraints),
          value: Codec.encode(cast),
          encrypted: encrypted,
          hashes: hashes
        }
        |> Jason.encode!()
      end

    File.write!(path, Enum.map(lines, &[&1, "\n"]))
  end

  def read(path) do
    results =
      for line <- File.stream!(path) do
        %{"type" => type, "constraints" => constraints, "value" => value, "encrypted" => encrypted} =
          Jason.decode!(line)

        inner = [inner_type: type(type), inner_constraints: Codec.decode(constraints)]

        for {keys, [native, embedded]} <- encrypted do
          constraints = init(Ash.Type.Encrypted, [keys: function(keys)] ++ inner)
          native = Base.decode16!(native, case: :lower)

          for result <- [
                Ash.Type.cast_stored(Ash.Type.Encrypted, native, constraints),
                Ash.Type.cast_from_embedded(Ash.Type.Encrypted, embedded, constraints)
              ] do
            expected = Codec.decode(value)

            with {:ok, decrypted} <- result,
                 true <-
                   Codec.encode(decrypted) == Codec.encode(expected) or
                     Ash.Type.equal?(type(type), decrypted, expected, inner[:inner_constraints]) do
              :ok
            else
              other -> IO.inspect({type, keys, value, other}, label: "different")
            end
          end
        end
      end

    results = List.flatten(results)
    IO.puts("#{Enum.count(results, &(&1 == :ok))} of #{length(results)} values are the same")
  end

  defp function(name), do: {DiffTypes.Keys, String.to_atom(name), []}

  defp type(["array", inner]), do: {:array, type(inner)}
  defp type(<<c, _::binary>> = name) when c in ?a..?z, do: Ash.Type.get_type(String.to_atom(name))
  defp type(name), do: Module.concat(DiffTypes, name)

  defp init(type, constraints) do
    {:ok, constraints} = Ash.Type.init(type, constraints)
    constraints
  end
end

case System.argv() do
  ["write", path] -> DiffTypes.Crypto.write(path)
  ["read", path] -> DiffTypes.Crypto.read(path)
end
