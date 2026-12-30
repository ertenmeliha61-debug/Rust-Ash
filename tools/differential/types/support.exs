# The types that both sides define (the Rust ones are in `crates/ash/tests/differential/types/`), and
# the encoding of values as JSON.

defmodule DiffTypes.Keys do
  def keys1, do: [key("v1", :aes_256_gcm, 1, 32)]
  def keys2, do: [key("v2", :aes_128_gcm, 2, 16), key("v1", :aes_256_gcm, 1, 32)]
  def keys3, do: [key("chacha", :chacha20_poly1305, 3, 32), key("v1", :aes_256_gcm, 1, 32)]
  def keys4, do: [key("ccm", :aes_256_ccm, 4, 32)]
  def keys5, do: [key("gcm192", :aes_192_gcm, 5, 24)]
  def hmac1, do: %{algorithm: :sha256, key: :binary.copy(<<7>>, 32)}
  def hmac2, do: %{algorithm: :sha512, key: :binary.copy(<<8>>, 64)}
  def hmac3, do: %{algorithm: :sha384, key: :binary.copy(<<9>>, 100)}

  defp key(tag, cipher, byte, size),
    do: %{tag: tag, cipher: cipher, key: :binary.copy(<<byte>>, size)}
end

defmodule DiffTypes.Color do
  use Ash.Type.Enum,
    values: [
      :red,
      green: "Like grass",
      dark_blue: [label: "Navy", description: "Almost black"],
      other: nil
    ]
end

defmodule DiffTypes.Size do
  use Ash.Type.Enum, values: ["Small", "LARGE", "x-large"]
end

defmodule DiffTypes.Email do
  use Ash.Type.NewType, subtype_of: :string, constraints: [match: ~r/@/, max_length: 12]
end

defmodule DiffTypes.WorkEmail do
  use Ash.Type.NewType, subtype_of: DiffTypes.Email, constraints: [min_length: 5]
end

defmodule DiffTypes.Percent do
  use Ash.Type.NewType, subtype_of: :integer, constraints: [min: 0, max: 100]
end

defmodule DiffTypes.Point do
  use Ash.Type.NewType,
    subtype_of: :map,
    constraints: [
      fields: [x: [type: :float, allow_nil?: false], y: [type: :float, constraints: [min: 0]]]
    ]
end

defmodule DiffTypes.Shape do
  use Ash.Type.NewType,
    subtype_of: :union,
    constraints: [types: [point: [type: DiffTypes.Point], radius: [type: :integer]]]
end

defmodule DiffTypes.Pair do
  use Ash.Type.NewType,
    subtype_of: :tuple,
    constraints: [fields: [left: [type: :integer, allow_nil?: false], right: [type: :string]]]
end

defmodule DiffTypes.Settings do
  use Ash.Type.NewType,
    subtype_of: :keyword,
    constraints: [
      fields: [
        level: [type: :integer, constraints: [max: 5]],
        name: [type: :string, allow_nil?: false]
      ]
    ]
end

defmodule DiffTypes.Money do
  use Ash.TypedStruct

  typed_struct do
    field(:amount, :decimal, allow_nil?: false)
    field(:currency, :string, default: "EUR", constraints: [max_length: 3])
    field(:day, :date)
  end
end

defmodule DiffTypes.Invoice do
  use Ash.TypedStruct

  typed_struct do
    field(:total, DiffTypes.Money, allow_nil?: false)
    field(:items, {:array, DiffTypes.Money})
    field(:color, DiffTypes.Color)
    field(:paid?, :boolean, default: false)
  end
end

defmodule DiffTypes.Plain do
  defstruct [:a, :b, c: 1]
end

defmodule DiffTypes.Address do
  use Ash.Resource, data_layer: :embedded, domain: nil

  attributes do
    attribute(:street, :string, allow_nil?: false, public?: true)
    attribute(:zip, :string, public?: true, constraints: [match: ~r/^[0-9]+$/])
    attribute(:color, DiffTypes.Color, public?: true)
    attribute(:kind, :atom, public?: true, constraints: [one_of: [:address, :other]])
  end
end

defmodule DiffTypes.Person do
  use Ash.Resource, data_layer: :embedded, domain: nil

  attributes do
    attribute(:name, :string, allow_nil?: false, public?: true)
    attribute(:born, :date, public?: true)
    attribute(:home, DiffTypes.Address, public?: true)
    attribute(:others, {:array, DiffTypes.Address}, public?: true, default: [])
    attribute(:kind, :atom, public?: true, default: :person)
  end
end

defmodule DiffTypes.Codec do
  @moduledoc """
  Values as JSON. `null`, booleans, numbers, strings and lists are themselves; everything else is an
  object with a single key that says what it is.
  """

  def decode(value) when is_nil(value) or is_boolean(value) or is_number(value) or is_binary(value),
    do: value

  def decode(list) when is_list(list), do: Enum.map(list, &decode/1)

  def decode(object) when map_size(object) == 1 do
    [{tag, value}] = Map.to_list(object)
    decode(tag, value)
  end

  defp decode("a", name), do: String.to_atom(name)
  defp decode("int", text), do: String.to_integer(text)
  defp decode("b", hex), do: Base.decode16!(hex, case: :lower)
  defp decode("m", pairs), do: Map.new(pairs, fn [key, value] -> {decode(key), decode(value)} end)

  defp decode("kw", pairs),
    do: Enum.map(pairs, fn [key, value] -> {String.to_atom(key), decode(value)} end)

  defp decode("t", items), do: items |> Enum.map(&decode/1) |> List.to_tuple()
  defp decode("dec", [coef, exp]), do: decimal(String.to_integer(coef), exp)
  defp decode("date", text), do: Date.from_iso8601!(text)
  defp decode("time", text), do: text |> Time.from_iso8601!() |> precise()
  defp decode("ndt", text), do: text |> NaiveDateTime.from_iso8601!() |> precise()

  defp decode("dt", text) do
    {:ok, datetime, 0} = DateTime.from_iso8601(text)
    precise(datetime)
  end

  defp decode("dtz", [text, zone]),
    do: DateTime.shift_zone!(decode("dt", text), zone, Tz.TimeZoneDatabase)

  defp decode("dur", [year, month, week, day, hour, minute, second, usec, precision]) do
    %Duration{
      year: year,
      month: month,
      week: week,
      day: day,
      hour: hour,
      minute: minute,
      second: second,
      microsecond: {usec, precision}
    }
  end

  defp decode("ci", text), do: Ash.CiString.new(text)
  defp decode("u", [type, value]), do: %Ash.Union{type: String.to_atom(type), value: decode(value)}

  defp decode("range", [lower, upper, bounds, empty?]) do
    %Ash.Range{
      lower: decode(lower),
      upper: decode(upper),
      bounds: String.to_atom(bounds),
      empty?: empty?
    }
  end

  defp decode("vec", floats) do
    {:ok, vector} = Ash.Vector.new(floats)
    vector
  end

  defp decode("s", [name, fields]),
    do: struct!(module(name), Enum.map(fields, fn [key, value] -> {String.to_atom(key), decode(value)} end))

  defp decode("type", name), do: module(name)
  defp decode("regex", [source, flags]), do: Regex.compile!(source, flags)
  defp decode("fun", name), do: {DiffTypes.Keys, String.to_atom(name), []}

  defp decimal(coef, exp) when coef < 0, do: %Decimal{sign: -1, coef: -coef, exp: exp}
  defp decimal(coef, exp), do: %Decimal{sign: 1, coef: coef, exp: exp}

  # Rust has no precision of its own for times: it is microseconds as soon as there are any.
  defp precise(%{microsecond: {0, _}} = value), do: %{value | microsecond: {0, 0}}
  defp precise(%{microsecond: {usec, _}} = value), do: %{value | microsecond: {usec, 6}}

  defp module("Ash." <> _ = name), do: Module.concat([name])
  defp module(name), do: Module.concat(DiffTypes, name)

  def encode(value) when is_nil(value) or is_boolean(value), do: value

  def encode(value) when is_integer(value) do
    if abs(value) < 9_007_199_254_740_992, do: value, else: %{int: Integer.to_string(value)}
  end

  def encode(value) when is_float(value), do: value

  def encode(value) when is_atom(value) do
    case Atom.to_string(value) do
      "Elixir." <> name -> %{type: String.trim_leading(name, "DiffTypes.")}
      name -> %{a: name}
    end
  end

  def encode(value) when is_binary(value) do
    if String.valid?(value),
      do: String.trim_leading(value, "Elixir."),
      else: %{b: Base.encode16(value, case: :lower)}
  end

  def encode([]), do: []

  def encode(value) when is_list(value) do
    if Keyword.keyword?(value) do
      %{kw: Enum.map(value, fn {key, value} -> [Atom.to_string(key), encode(value)] end)}
    else
      Enum.map(value, &encode/1)
    end
  end

  def encode({DiffTypes.Keys, name, []}), do: %{fun: Atom.to_string(name)}

  def encode({Spark.Regex, :cache, [source, flags]}),
    do: %{regex: [String.replace_invalid(source), flags(flags)]}

  def encode(value) when is_tuple(value), do: %{t: value |> Tuple.to_list() |> Enum.map(&encode/1)}
  def encode(value) when is_function(value), do: %{fun: inspect(value)}

  def encode(%Decimal{sign: sign, coef: coef, exp: exp}) do
    # Rust has no negative zero.
    sign = if sign < 0 and coef != 0, do: "-", else: ""
    %{dec: ["#{sign}#{coef}", exp]}
  end

  def encode(%Date{} = date), do: %{date: Date.to_iso8601(date)}
  def encode(%Time{} = time), do: %{time: time |> microseconds() |> Time.to_iso8601()}

  def encode(%NaiveDateTime{} = value),
    do: %{ndt: value |> microseconds() |> NaiveDateTime.to_iso8601()}

  def encode(%DateTime{time_zone: "Etc/UTC"} = value),
    do: %{dt: value |> microseconds() |> DateTime.to_iso8601()}

  def encode(%DateTime{time_zone: zone} = value) do
    utc = DateTime.shift_zone!(value, "Etc/UTC", Tz.TimeZoneDatabase)
    %{dtz: [utc |> microseconds() |> DateTime.to_iso8601(), zone]}
  end

  def encode(%Duration{microsecond: {usec, precision}} = d),
    do: %{dur: [d.year, d.month, d.week, d.day, d.hour, d.minute, d.second, usec, precision]}

  def encode(%Ash.CiString{} = value), do: %{ci: value |> Ash.CiString.value() |> encode()}
  def encode(%Ash.Union{type: type, value: value}), do: %{u: [to_string(type), encode(value)]}

  def encode(%Ash.Range{} = range),
    do: %{range: [encode(range.lower), encode(range.upper), to_string(range.bounds), range.empty?]}

  def encode(%Ash.Vector{} = vector), do: %{vec: Ash.Vector.to_list(vector)}
  def encode(%Ash.HMAC{hash: hash}), do: %{hmac: Base.encode16(hash, case: :lower)}

  def encode(%Ash.Encrypted{ciphertext: ciphertext}),
    do: %{enc: Base.encode16(ciphertext, case: :lower)}

  def encode(%Regex{} = regex),
    do: %{regex: [regex |> Regex.source() |> String.replace_invalid(), regex.opts |> flags()]}

  def encode(%struct{} = value) do
    fields =
      if Ash.Resource.Info.resource?(struct),
        do: struct |> Ash.Resource.Info.attributes() |> Enum.map(& &1.name),
        else: value |> Map.from_struct() |> Map.keys() |> Enum.sort()

    name = struct |> inspect() |> String.trim_leading("DiffTypes.")
    %{s: [name, Enum.map(Enum.sort(fields), &[Atom.to_string(&1), encode(Map.get(value, &1))])]}
  end

  def encode(value) when is_map(value) do
    pairs = Enum.map(value, fn {key, value} -> [encode(key), encode(value)] end)
    %{m: Enum.sort_by(pairs, fn [key, _] -> Jason.encode!(key) end)}
  end

  defp flags(opts) when is_binary(opts), do: opts
  defp flags(opts), do: Enum.map_join(opts, &flag/1)
  defp flag(:caseless), do: "i"
  defp flag(:unicode), do: "u"
  defp flag(_), do: ""

  defp microseconds(%{microsecond: {usec, _}} = value), do: %{value | microsecond: {usec, 6}}

  @doc "The message, field, path and variables of every error."
  def errors(:error), do: errors("is invalid")

  def errors(error) do
    error
    |> List.wrap()
    |> Ash.Helpers.flatten_preserving_keywords()
    |> join_loose_pairs()
    |> Enum.map(&error/1)
  end

  # `errors ++ [message: .., min: ..]` leaves pairs in a list of errors.
  defp join_loose_pairs(errors) do
    {pairs, errors} = Enum.split_with(errors, &match?({key, _} when is_atom(key), &1))
    if pairs == [], do: errors, else: errors ++ [pairs]
  end

  # Atoms are not shown to anyone, except inside of other types.
  @hidden ~w(invalid_vector invalid_duration invalid_format invalid_date_component invalid_time_component)

  defp error(message) when is_atom(message), do: %{message: "is invalid"}
  defp error(message) when is_binary(message), do: %{message: text(message)}

  defp error(vars) when is_list(vars) do
    # Without a message, it is the one of a plain `:error`.
    {message, vars} = Keyword.pop(vars, :message)
    error = if vars == [], do: %{}, else: %{vars: vars(vars)}

    if message in @hidden,
      do: Map.merge(error, %{message: "is invalid", hidden: true}),
      else: Map.put(error, :message, if(message, do: text(message), else: "is invalid"))
  end

  defp error(error) when is_exception(error) do
    error = Ash.Error.to_ash_error(error)
    kind = error.__struct__ |> Module.split() |> List.last()
    base = %{kind: kind, path: encode(error.path)}

    case error do
      %{errors: errors} ->
        Map.put(base, :errors, Enum.map(errors, &error/1))

      _ ->
        fields = Map.take(error, [:field, :fields, :value])
        fields = for {name, value} <- fields, value != nil, do: {name, encode(value)}
        error = %{error | path: [], bread_crumbs: []}
        # The errors of typed structs say `Value: nil` for every value.
        error =
          if Map.has_key?(error, :has_value?) and is_nil(error.value),
            do: %{error | has_value?: false},
            else: error

        base
        |> Map.merge(Map.new(fields))
        |> Map.put(:text, error |> Exception.message() |> text() |> String.trim())
    end
  end

  defp error(other), do: %{message: inspect(other)}

  defp text(text) do
    text
    |> String.replace_invalid()
    |> String.replace(~r/: (:invalid_[a-z_]+|"invalid_[a-z_]+")/, ": \"is invalid\"")
    |> String.replace(~r/: invalid_[a-z_]+/, ": is invalid")
    |> String.replace("DiffTypes.", "")
    |> String.replace(~r/Thing\d+/, "Thing")
    |> String.replace(~r/ +"""}"?\s*$/, "")
  end

  defp vars(vars),
    do: vars |> Enum.sort_by(&elem(&1, 0)) |> Enum.map(fn {k, v} -> [to_string(k), encode(v)] end)
end
