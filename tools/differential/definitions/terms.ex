# Values as JSON, without losing what kind of value they are.
defmodule Terms do
  def encode(value) when is_nil(value) or is_boolean(value) or is_integer(value) or is_binary(value), do: value
  def encode(value) when is_float(value), do: %{"float" => value}

  def encode(value) when is_atom(value) do
    if match?("Elixir." <> _, Atom.to_string(value)), do: %{"module" => inspect(value)}, else: %{"atom" => Atom.to_string(value)}
  end

  def encode(list) when is_list(list) do
    if list != [] and Keyword.keyword?(list), do: %{"keyword" => pairs(list)}, else: Enum.map(list, &encode/1)
  end

  def encode(tuple) when is_tuple(tuple), do: %{"tuple" => tuple |> Tuple.to_list() |> Enum.map(&encode/1)}
  def encode(%Decimal{} = value), do: %{"decimal" => to_string(value)}
  def encode(%Date{} = value), do: %{"date" => to_string(value)}
  def encode(%DateTime{} = value), do: %{"datetime" => DateTime.to_iso8601(value)}
  def encode(%Ash.CiString{} = value), do: %{"ci" => to_string(value)}
  def encode(%{__struct__: struct, name: name}) when struct in [Ash.Resource.Actions.Read], do: encode(name)
  def encode(%struct{__meta__: _} = record), do: %{"record" => [inspect(struct), record |> Map.take(Enum.to_list(Ash.Resource.Info.attribute_names(struct))) |> Enum.reject(fn {_, value} -> is_nil(value) or match?(%Ash.NotLoaded{}, value) end) |> pairs()]}
  def encode(%{__struct__: _} = value), do: raise("#{inspect(value)} has no JSON form")
  def encode(%{} = map), do: %{"map" => map |> Enum.map(fn {key, value} -> [encode(key), encode(value)] end) |> Enum.sort_by(&Jason.encode!/1)}

  defp pairs(pairs), do: Enum.map(pairs, fn {key, value} -> [to_string(key), encode(value)] end)
end
