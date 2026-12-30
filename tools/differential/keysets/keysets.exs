# Pages by keysets that were changed, or read with another configuration than they were made with:
# `keysets.exs <seed> <count> <file>`. The first line of the file has the records, and every other line a request
# and what the original did.

defmodule Keysets.Size do
  use Ash.Type.Enum, values: [:s, :m, :l]
end

defmodule Keysets.Fields do
  use Spark.Dsl.Fragment, of: Ash.Resource

  attributes do
    attribute :id, :integer, primary_key?: true, allow_nil?: false, public?: true
    attribute :name, :string, public?: true
    attribute :nick, :ci_string, public?: true
    attribute :n, :integer, public?: true, allow_nil?: false
    attribute :price, :decimal, public?: true
    attribute :speed, :float, public?: true
    attribute :day, :date, public?: true
    attribute :at, :utc_datetime_usec, public?: true
    attribute :seen, :utc_datetime, public?: true
    attribute :local, :naive_datetime, public?: true
    attribute :clock, :time, public?: true
    attribute :kind, :atom, public?: true, constraints: [one_of: [:small, :big]]
    attribute :size, Keysets.Size, public?: true
    attribute :active, :boolean, public?: true
    attribute :ref, :uuid, public?: true
    attribute :tags, {:array, :string}, public?: true
    attribute :data, :map, public?: true
    attribute :raw, :url_encoded_binary, public?: true
    attribute :token, :string, public?: true, sensitive?: true
    attribute :hidden, :string
    attribute :parent_id, :integer, public?: true
  end

  calculations do
    calculate :label, :string, expr(name <> "!"), public?: true
    calculate :private_label, :string, expr(hidden <> "!")

    calculate :plus, :integer, expr(n + ^arg(:by)) do
      public? true
      argument :by, :integer, default: 1
    end
  end

  actions do
    create :create do
      primary? true
      accept [:*, :hidden]
    end

    read :read do
      primary? true
      pagination keyset?: true, required?: false, countable: true
    end

    read :pages do
      pagination keyset?: true, offset?: true, default_limit: 3, max_page_size: 5
    end
  end
end

defmodule Keysets.Item do
  use Ash.Resource, domain: Keysets.Domain, data_layer: Ash.DataLayer.Ets, fragments: [Keysets.Fields]

  relationships do
    has_many :children, __MODULE__, destination_attribute: :parent_id, public?: true
  end

  aggregates do
    count :child_count, :children, public?: true
    max :child_max, :children, :n, public?: true
  end
end

defmodule Keysets.Guarded do
  use Ash.Resource, domain: Keysets.Domain, data_layer: Ash.DataLayer.Ets, authorizers: [Ash.Policy.Authorizer], fragments: [Keysets.Fields]

  relationships do
    has_many :children, __MODULE__, destination_attribute: :parent_id, public?: true
  end

  aggregates do
    count :child_count, :children, public?: true
    max :child_max, :children, :n, public?: true
  end

  policies do
    policy always() do
      authorize_if always()
    end
  end

  field_policies do
    private_fields :include

    field_policy [:name, :hidden] do
      authorize_if expr(n > 2)
    end

    field_policy :* do
      authorize_if always()
    end
  end
end

defmodule Keysets.Domain do
  use Ash.Domain, validate_config_inclusion?: false

  resources do
    resource Keysets.Item
    resource Keysets.Guarded
  end
end

defmodule Keysets.Make do
  @names ["a", "b", "B", "", "ä", "日本", "a b", nil]
  @fields ~w(name nick n price speed day at seen local clock kind size active ref tags token hidden parent_id label private_label plus child_count child_max id)
  @orders ~w(asc desc asc_nils_first desc_nils_last asc_nils_last desc_nils_first)

  defp chance(percent), do: :rand.uniform(100) <= percent
  defp pick(list), do: Enum.random(list)
  defp maybe(value), do: if(chance(20), do: nil, else: value)

  def record(id) do
    %{
      id: id,
      name: pick(@names),
      nick: maybe(pick(~w(x Y z))),
      n: pick(0..4),
      price: maybe(pick(~w(1 2.50 -3 100.001))),
      speed: maybe(pick([1.5, -2.25, 100.0, 123_456_789.5, 0.1])),
      day: maybe(pick(~w(2024-01-31 2024-02-01 1999-12-31))),
      at: maybe(pick(~w(2024-01-31T10:00:00.000001Z 2024-01-31T10:00:00.000002Z 2023-01-01T00:00:00.000000Z))),
      seen: maybe(pick(~w(2024-01-31T10:00:00Z 2023-01-01T00:00:00Z))),
      local: maybe(pick(~w(2024-01-31T10:00:00 2023-01-01T00:00:00))),
      clock: maybe(pick(~w(10:00:00 23:59:59))),
      kind: maybe(pick(~w(small big))),
      size: maybe(pick(~w(s m l))),
      active: maybe(pick([true, false])),
      ref: maybe(pick(~w(0b6d1f0e-3c5e-4a37-9a3f-111111111111 1b6d1f0e-3c5e-4a37-9a3f-222222222222))),
      tags: maybe(pick([[], ["a"], ["a", "b"], ["b"]])),
      data: maybe(pick([%{"a" => 1}, %{"a" => 2, "b" => [1]}])),
      raw: maybe(pick(~w(AQI AQM))),
      token: maybe(pick(~w(t1 t2 t3))),
      hidden: maybe(pick(~w(h1 h2 h3))),
      parent_id: maybe(pick(1..10))
    }
  end

  def request(count) do
    guarded? = chance(12)
    signed? = guarded? or chance(50)
    made = if signed?, do: pick(~w(one two)), else: nil
    # The keysets of hidden fields are different on purpose when nobody signs them
    others = if guarded?, do: ["two", "one", "three"], else: [nil, "one", "two", "", String.duplicate("long", 50)]
    sort = sort()
    json? = not signed?

    %{
      r: if(guarded?, do: "Guarded", else: "Item"),
      a: pick(~w(read read pages)),
      sort: sort,
      made: made,
      index: pick(0..(count - 1)),
      change: if(chance(20), do: ["none"], else: change(json?, sort, count)),
      used: if(chance(15), do: pick(others), else: made),
      size: if(chance(10), do: pick([-1, 0, 1, -1000]), else: nil),
      then: if(chance(15), do: sort(), else: sort),
      page: page(),
      redact: chance(30)
    }
  end

  defp page do
    page = %{pick(~w(after after before)) => true, "limit" => pick(1..12)}
    page = if chance(4), do: Map.merge(page, %{"after" => true, "before" => true}), else: page
    page = if chance(5), do: Map.delete(page, "limit"), else: page
    page = if chance(5), do: Map.put(page, "offset", 1), else: page
    if chance(10), do: Map.put(page, "count", true), else: page
  end

  defp sort do
    fields = Enum.take_random(@fields ++ (if chance(10), do: ~w(data raw), else: []), pick([1, 1, 1, 2, 2, 3]))
    fields = for field <- fields, do: [field, pick(@orders)]
    fields = if chance(8), do: fields ++ [[pick(["expr", "typed_expr", "hidden_expr"]), "asc"]], else: fields
    if chance(15), do: fields, else: Enum.uniq_by(fields ++ [["id", "asc"]], &hd/1)
  end

  # How a keyset is changed
  defp change(true, sort, count) do
    if chance(65), do: forged(sort, count), else: damaged(12)
  end

  defp change(false, sort, count) do
    if chance(15), do: forged(sort, count), else: damaged(9)
  end

  # The bytes of signed keysets are different on every run, so what the last ones do to them is, too
  defp damaged(count) do
    case :rand.uniform(count) do
      1 -> ["bit", pick(0..40), pick(0..7)]
      2 -> ["bit", pick(-40..-1), pick(0..7)]
      3 -> ["cut", pick(1..8)]
      4 -> ["cut_front", pick(1..8)]
      5 -> ["append", pick(["=", "A", "AAAA", " ", "\n", "\0", "é"])]
      6 -> ["prepend", pick(["=", "A", "AAAA", " ", "\n"])]
      7 -> ["twice"]
      8 -> ["nested"]
      9 -> ["mix", pick(0..9)]
      10 -> ["bare"]
      11 -> ["url"]
      12 -> ["last", pick(1..3)]
    end
  end

  defp forged(sort, count) do
    case :rand.uniform(10) do
      1 -> ["text", pick(["", " ", "null", "[1]", "[]", "~", "=", "====", "é", String.duplicate("A", 12_000)])]
      n when n in 2..3 -> ["json", odd()]
      n when n in 4..5 -> ["json", JSON.encode!(%{ref: ref(count)})]
      _ -> ["json", "[" <> Enum.map_join(sort, ",", fn [field, _] -> value(field) end) <> "]"]
    end
  end

  defp ref(count) do
    pick([[pick(1..count)], [pick(1..count)], [count + 5], ["1"], ["x"], [nil], [], [1, 2], [1.0], [[1]], [true], [%{}]])
  end

  defp odd do
    pick([
      "null", "1", "\"a\"", "{}", "[]", "[[]]", "[[1]]", "[{}]", "{\"ref\":1}", "{\"ref\":null}", "{\"ref\":{}}",
      "{\"ref\":[1],\"x\":1}", "{\"Ref\":[1]}", "[1", "[1,]", "[1] ", " [1]", "[1]x", "[01]", "[1e400]",
      "[NaN]", "[1,1]", "[\"\\ud800\"]", "[\"\\u0000\"]", "[\"\\u0061\"]", "[\"\\x\"]", "[\"a\nb\"]", "[-0]", "[-0.0]", "[1.0]", "[1e2]", "[1E+2]",
      "[99999999999999999999999999999999]", "[0.1234567890123456789]", "['a']", "[true,false]", "/**/[1]", "",
      String.duplicate("[", 100) <> String.duplicate("]", 100),
      "[\"" <> String.duplicate("a", 9000) <> "\"]"
    ])
  end

  @any ["null", "1", "\"1\"", "1.5", "\"\"", "true", "\"true\"", "[]", "[1]", "{}", "{\"a\":1}", "\"a\"", "-1", "\"~nil\"", "\" a \"", "1e3", "\"nil\"", "\"\\u0000\""]
  @values %{
    "n" => ["2", "\"2\"", "\" 2\"", "2.0", "2.5", "\"2.0\"", "\"+2\"", "\"0x2\"", "\"-1\""],
    "id" => ["2", "\"2\"", "\" 2\"", "2.0", "\"2a\""],
    "price" => ["1", "1.0", "\"1.0\"", "\"1e2\"", "\"NaN\"", "\"Infinity\"", "\"-inf\"", "\"1.\"", "\".5\"", "2.5", "\"2.500\"", "\"abc\"", "\"1_000\""],
    "speed" => ["1", "1.5", "\"1.5\"", "\"1\"", "\"1.5x\"", "\"1e20\"", "1e20", "\"NaN\"", "-2.25", "\".5\"", "\"1.\""],
    "day" => ["\"2024-01-31\"", "\"2024-02-30\"", "\"2024-1-31\"", "\"2024-01-31T10:00:00Z\"", "\"20240131\"", "20240131", "\"-0001-01-01\"", "\" 2024-01-31\""],
    "at" => ["\"2024-01-31T10:00:00.000001Z\"", "\"2024-01-31T10:00:00Z\"", "\"2024-01-31 10:00:00Z\"", "\"2024-01-31T12:00:00.000001+02:00\"", "\"2024-01-31T10:00:00\"", "\"2024-01-31\"", "\"2024-01-31T25:00:00Z\"", "1706695200", "\"2024-01-31T10:00:00.1234567Z\"", "\"2024-01-31T10:00Z\""],
    "clock" => ["\"10:00:00\"", "\"10:00\"", "\"10:00:00.5\"", "\"24:00:00\"", "\"10:00:00Z\"", "36000", "\"T10:00:00\""],
    "kind" => ["\"small\"", "\"big\"", "\"Small\"", "\"id\"", "\"never_seen_atom_x\"", "\":small\""],
    "size" => ["\"s\"", "\"S\"", "\"m\"", "\"xl\"", "\"small\""],
    "active" => ["true", "false", "\"true\"", "\"false\"", "0", "1", "\"True\"", "\"on\""],
    "ref" => ["\"0b6d1f0e-3c5e-4a37-9a3f-111111111111\"", "\"0B6D1F0E-3C5E-4A37-9A3F-111111111111\"", "\"0b6d1f0e3c5e4a379a3f111111111111\"", "\"0b6d1f0e-3c5e-4a37-9a3f\"", "\"{0b6d1f0e-3c5e-4a37-9a3f-111111111111}\"", "\"aaaaaaaaaaaaaaaa\""],
    "tags" => ["[]", "[\"a\"]", "[\"a\",\"b\"]", "[null]", "[1]", "[[\"a\"]]", "\"a\"", "[\"\"]", "[\" a \"]", "{\"0\":\"a\"}"],
    "nick" => ["\"x\"", "\"X\"", "\" x \"", "\"\"", "1", "{\"string\":\"x\"}"]
  }
  @same %{"seen" => "at", "local" => "at", "parent_id" => "n", "plus" => "n", "child_count" => "n", "child_max" => "n", "expr" => "n", "typed_expr" => "n"}

  defp value(field) do
    own = @values[@same[field] || field] || ["\"a\"", "\"b\"", "\" a \"", "\"\"", "\"日本\"", "\"a!\"", "1"]
    if chance(75), do: pick(own), else: pick(@any)
  end
end

defmodule Keysets.Run do
  require Ash.Sort

  def run(request, all) do
    resource = Module.concat(Keysets, request.r)
    query = fn sort -> resource |> Ash.Query.for_read(String.to_atom(request.a), %{}, authorize?: request.r == "Guarded") |> sort(sort) end
    configure(request.made, nil, request.redact)

    case attempt(fn -> Ash.read(query.(request.sort), page: [limit: 5]) end) do
      {:ok, _} ->
        made = Ash.read!(query.(request.sort), page: [limit: if(request.a == "pages", do: 5, else: all)]).results
        keyset = fn index -> Enum.at(made, rem(index, length(made))).__metadata__.keyset end
        first = keyset.(request.index)
        changed = change(request.change, first, keyset)
        size = if request.size, do: max(byte_size(changed) + request.size, 0)
        configure(request.used, size, request.redact)

        page =
          Enum.map(request.page, fn
            {key, true} when key in ["after", "before"] -> {String.to_atom(key), changed}
            {key, value} -> {String.to_atom(key), value}
          end)

        result = attempt(fn -> Ash.read(query.(request.then), page: page) end)
        shown = if request.made, do: %{}, else: %{keyset: with({:ok, text} <- Base.decode64(first), do: text)}
        Map.merge(shown, %{page: encode(result, changed)})

      error ->
        %{page: encode(error, nil)}
    end
  end

  defp configure(secret, size, redact) do
    Application.put_env(:ash, :keyset_signing_secret, secret)
    Application.put_env(:ash, :redact_sensitive_values_in_errors?, redact)
    if size, do: Application.put_env(:ash, :max_keyset_byte_size, size), else: Application.delete_env(:ash, :max_keyset_byte_size)
  end

  defp attempt(fun) do
    fun.()
  rescue
    error -> {:raised, error}
  end

  defp sort(query, sort) do
    Ash.Query.sort(query, Enum.map(sort, fn
      ["expr", order] -> {Ash.Sort.expr_sort(n * 2), String.to_atom(order)}
      ["typed_expr", order] -> {Ash.Sort.expr_sort(n * 2, :integer), String.to_atom(order)}
      ["hidden_expr", order] -> {Ash.Sort.expr_sort(hidden <> "x", :string), String.to_atom(order)}
      [field, order] -> {String.to_atom(field), String.to_atom(order)}
    end))
  end

  defp change(["none"], keyset, _), do: keyset
  defp change(["text", text], _, _), do: text
  defp change(["json", text], _, _), do: Base.encode64(text)
  defp change(["append", text], keyset, _), do: keyset <> text
  defp change(["prepend", text], keyset, _), do: text <> keyset
  defp change(["cut", count], keyset, _), do: String.slice(keyset, 0, max(String.length(keyset) - count, 0))
  defp change(["cut_front", count], keyset, _), do: String.slice(keyset, count, String.length(keyset))
  defp change(["bare"], keyset, _), do: String.trim_trailing(keyset, "=")
  defp change(["url"], keyset, _), do: keyset |> String.replace("+", "-") |> String.replace("/", "_") |> String.replace("A", "-")
  defp change(["twice"], keyset, _), do: keyset <> keyset
  defp change(["nested"], keyset, _), do: Base.encode64(keyset)

  # The bits that the last character has too many
  defp change(["last", by], keyset, _) do
    {text, padding} = String.split_at(keyset, String.length(String.trim_trailing(keyset, "=")) - 1)
    <<last, rest::binary>> = padding
    alphabet = Enum.concat([?A..?Z, ?a..?z, ?0..?9, [?+, ?/]])
    index = Enum.find_index(alphabet, &(&1 == last))
    text <> <<Enum.at(alphabet, rem(index + by, 64))>> <> rest
  end

  defp change(["bit", at, bit], keyset, _) do
    bytes = :binary.bin_to_list(Base.decode64!(keyset))
    at = rem(at, length(bytes))
    bytes |> List.update_at(at, &Bitwise.bxor(&1, Bitwise.bsl(1, bit))) |> :binary.list_to_bin() |> Base.encode64()
  end

  defp change(["mix", other], keyset, keysets) do
    other = Base.decode64!(keysets.(other))
    bytes = Base.decode64!(keyset)
    half = div(min(byte_size(bytes), byte_size(other)), 2)
    Base.encode64(binary_part(bytes, 0, half) <> binary_part(other, half, byte_size(other) - half))
  end

  defp encode({:ok, %Ash.Page.Keyset{} = page}, _), do: Map.merge(%{ids: ids(page.results), more: page.more?}, if(page.count, do: %{count: page.count}, else: %{}))
  defp encode({:ok, %Ash.Page.Offset{} = page}, _), do: %{ids: ids(page.results), offset: page.offset}
  defp encode({:ok, results}, _) when is_list(results), do: %{ids: ids(results)}
  defp encode({:error, error}, keyset), do: %{error: error |> Ash.Error.to_error_class() |> Map.get(:errors) |> Enum.map(&describe(&1, keyset))}

  defp encode({:raised, error}, keyset) do
    errors = if is_list(Map.get(error, :errors)), do: error.errors, else: [error]
    message = Exception.message(error)

    cond do
      message =~ ":keyset_signing_secret must be a non-empty string" -> %{raised: "secret"}
      message =~ "Cannot build a keyset" -> %{raised: Regex.run(~r/Cannot build a keyset.*/, message) |> hd()}
      true -> %{raised: Enum.map(errors, &describe(&1, keyset))}
    end
  end

  defp ids(records), do: Enum.map(records, & &1.id)

  defp describe(%Ash.Error.Page.InvalidKeyset{} = error, keyset) do
    value = cond do
      error.value == keyset -> "keyset"
      is_binary(error.value) -> error.value
      true -> inspect(error.value)
    end

    ["InvalidKeyset", value, error.key && to_string(error.key)]
  end

  defp describe(%Ash.Error.Query.InvalidPage{}, _), do: ["InvalidPage"]
  defp describe(%Ash.Error.Unknown.UnknownError{error: error}, keyset) when is_binary(error), do: ["UnknownError", short(error, keyset)]
  defp describe(error, keyset), do: [error.__struct__ |> Module.split() |> List.last(), short(Exception.message(error), keyset)]

  defp short(text, keyset) do
    text = if keyset in [nil, ""], do: text, else: String.replace(text, keyset, "KEYSET")
    text |> String.split("\n") |> hd() |> String.slice(0, 300)
  end
end

[seed, count, file] = System.argv()
:rand.seed(:exsss, String.to_integer(seed))
count = String.to_integer(count)
Logger.configure(level: :error)
records = for id <- 1..10, do: Keysets.Make.record(id)

for record <- records, resource <- [Keysets.Item, Keysets.Guarded] do
  Ash.create!(resource, record, authorize?: false)
end

lines =
  Stream.map(1..count, fn _ ->
    request = Keysets.Make.request(length(records))
    JSON.encode!(%{request: request, result: Keysets.Run.run(request, length(records))}) <> "\n"
  end)

[JSON.encode!(records) <> "\n"] |> Stream.concat(lines) |> Enum.into(File.stream!(file))
