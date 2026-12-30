# elixir generate.exs <seed> <groups> <values per group> [<type> ..] > inputs.jsonl
# Groups of inputs: a type with constraints, and values that are nearly valid for it. The same
# arguments always give the same inputs.

defmodule DiffTypes.Generate do
  @names ~w(a b c x y name title amount day color)
  @atoms @names ++
           ~w(red green dark_blue blue small large nope active archived string integer address person
              point radius left right level currency total items street zip home others kind born
              lower upper bounds empty start end year month week hour minute second microsecond
              tag type value text number box money person_a other arbitrary infinity)

  # The tags of values that are structs in Elixir.
  @structs ~w(date time ndt dt dur dec ci range u vec)

  @texts [
    "",
    " ",
    "  a  ",
    "\n",
    "\u00a0",
    "\u200b",
    "a",
    "ab",
    "abc",
    "ABC",
    "Hello World",
    "héllo",
    "ß",
    "ẞ",
    "İstanbul",
    "ΑΣ",
    "ǅ",
    "👨‍👩‍👧‍👦",
    "e\u0301",
    "\u0000",
    "a\tb",
    "\"q\"",
    "\\",
    "%{min}",
    "\#{x}",
    "\u0085x\u0085",
    "\uFEFFx",
    "\u2028x",
    "\e[0m",
    "\u007f",
    "a@b",
    "ada@example.com",
    "a@b.c",
    "123",
    "12345",
    "true",
    "false",
    "1",
    "0",
    "TRUE",
    "nil",
    "null",
    "yes",
    "red",
    "RED",
    "Green",
    "dark_blue",
    "small",
    "LARGE",
    "X-Large",
    "Small",
    "NaN",
    "Infinity",
    "-Infinity",
    "inf",
    "nan",
    "1e3",
    "1E-2",
    "1.",
    ".5",
    "+1",
    "-0",
    "-0.0",
    "1_000",
    "0x1F",
    "1,5",
    " 1",
    "1 ",
    "１",
    "1.50",
    "00012",
    "1e400",
    "1.0e400",
    "1e",
    "--1",
    "9223372036854775808",
    "0.1234567890123456789012345678901234567890",
    "{}",
    "[]",
    "[1,2]",
    "{\"a\":1,\"x\":2.5,\"name\":\"n\"}",
    "{\"x\":1,\"y\":-1}",
    "{\"left\":1}",
    "{\"name\":\"\",\"level\":9}",
    "{",
    "{\"level\":1.0}",
    "AP8B",
    "AP8B_g",
    "AP8B_g==",
    "AP8B/g==",
    "YWJj",
    "YWJj\n",
    "YQ",
    "YQ==",
    "Y",
    "[1,5)",
    "zz_unknown",
    "start",
    "end"
  ]
  def texts, do: @texts

  def atoms,
    do:
      @atoms ++
        Enum.map(0..9, &to_string/1) ++
        Enum.reject(@texts, &(&1 =~ "zz_")) ++
        [
          "",
          " ",
          "true",
          "false",
          "nil",
          "RED",
          "Red",
          "ß",
          "Small",
          "NaN",
          "[)",
          "[]",
          "()",
          "(]",
          "aa",
          "aaa",
          "aaaa",
          "aaaaa"
        ] ++ ~w(+ - * / . < > = ! & | ^ @ %)

  # Random choices

  def one_of(list), do: Enum.at(list, :rand.uniform(length(list)) - 1)
  def chance(percent), do: :rand.uniform(100) <= percent
  def int(range), do: Enum.random(range)
  def some(list, max), do: list |> Enum.shuffle() |> Enum.take(:rand.uniform(max + 1) - 1)
  defp times(range, fun), do: for(_ <- 1..int(range)//1, do: fun.())

  # Values of every kind, in the encoding of `DiffTypes.Codec`

  def a(name), do: %{"a" => to_string(name)}

  def kw(pairs),
    do: if(pairs == [], do: [], else: %{"kw" => Enum.map(pairs, fn {k, v} -> [to_string(k), v] end)})

  def map(pairs), do: %{"m" => pairs |> Enum.uniq_by(&elem(&1, 0)) |> Enum.map(&Tuple.to_list/1)}
  def tuple(items), do: %{"t" => items}
  def dec(coef, exp), do: %{"dec" => [to_string(coef), exp]}
  def type(name), do: if(name =~ ~r/^[A-Z]/, do: %{"type" => name}, else: a(name))
  def big(int), do: if(abs(int) < 9_007_199_254_740_992, do: int, else: %{"int" => to_string(int)})

  def dur(units \\ %{}) do
    order = ~w(year month week day hour minute second usec precision)a
    %{"dur" => Enum.map(order, &Map.get(units, &1, 0))}
  end

  def integer do
    case int(1..12) do
      1 -> 0
      2 -> big(int(-9_223_372_036_854_775_808..9_223_372_036_854_775_807))
      3 -> big(one_of([9_223_372_036_854_775_807, 9_223_372_036_854_775_808, 18_446_744_073_709_551_615]))
      4 -> one_of([-2_147_483_648, 2_147_483_647, 2_147_483_648, 9999, 10000, 128, 255, 256])
      _ -> int(-12..12)
    end
  end

  def float do
    case int(1..10) do
      1 -> one_of([0.0, -0.0, 1.0e16, 1.0e15, 1.0e-5, 1.0e22, 123_456_789.125])
      2 -> one_of([1.0e300, -1.0e300, 1.0e-300, 5.0e-324, 1.7976931348623157e308])
      3 -> :rand.normal() * 1000
      4 -> int(-10..10) * 1.0
      _ -> int(-100..100) / 8
    end
  end

  def decimal do
    case int(1..10) do
      1 -> dec(int(-9..9), int(-40..40))
      2 -> dec(int(1..10) * 1_000_000_000_000_000_000_000_000_000 + int(0..99), int(-30..3))
      3 -> dec(int(-5..5), 0)
      4 -> dec(int(-12..12) * 10, int(-4..1))
      _ -> dec(int(-2000..2000), int(-3..0))
    end
  end

  def date_text do
    case int(1..10) do
      1 ->
        one_of([
          "2024-02-29",
          "2023-02-29",
          "0000-01-01",
          "-0001-12-31",
          "9999-12-31",
          "10000-01-01",
          "+2024-01-01",
          "2024-1-1",
          "20240101",
          "2024-13-01",
          "2024-02-30",
          "24-01-01",
          " 2024-01-01",
          "2024-01-01 ",
          "2024/01/01",
          "2024-W01-1",
          "2024-061"
        ])

      _ ->
        "#{one_of([2023, 2024, 2025, 1999])}-#{pad(int(1..12))}-#{pad(int(1..28))}"
    end
  end

  def time_text do
    case int(1..8) do
      1 ->
        one_of([
          "24:00:00",
          "23:59:60",
          "23:59:59.999999",
          "23:59:59.9999999",
          "12:00",
          "12",
          "12:00:00Z",
          "T12:00:00",
          "12:00:00+02:00",
          "12:00:00,5",
          "12:00:00.",
          "120000",
          "1:00:00",
          "12:00:0",
          "12:60:00",
          "12:00:00 ",
          "12:00:00.1234567890"
        ])

      2 ->
        "#{pad(int(0..23))}:#{pad(int(0..59))}:#{pad(int(0..59))}.#{int(0..999_999)}"

      3 ->
        "#{pad(int(0..23))}:#{pad(int(0..59))}"

      _ ->
        "#{pad(int(0..23))}:#{pad(int(0..59))}:#{pad(int(0..59))}"
    end
  end

  def datetime_text do
    offset =
      one_of([
        "",
        "",
        "Z",
        "Z",
        "+00:00",
        "-00:00",
        "+02:00",
        "-0530",
        "+02",
        "z",
        " Z",
        "+24:00",
        "-23:59",
        "+1:00",
        "[Europe/Berlin]",
        "+02:00[Europe/Berlin]",
        "UTC"
      ])

    date_text() <> one_of(["T", "T", "T", " ", "t", "_", ""]) <> time_text() <> offset
  end

  defp pad(int), do: String.pad_leading(to_string(int), 2, "0")

  defp valid(fun, parse) do
    text = fun.()
    if match?({:ok, _}, parse.(text)) or match?({:ok, _, _}, parse.(text)), do: text, else: valid(fun, parse)
  end

  def date, do: %{"date" => valid(&date_text/0, &Date.from_iso8601/1)}
  def time, do: %{"time" => valid(&time_text/0, &Time.from_iso8601/1)}
  def naive, do: %{"ndt" => valid(&datetime_text/0, &NaiveDateTime.from_iso8601/1)}

  def datetime do
    text =
      valid(&datetime_text/0, fn text ->
        with {:ok, datetime, _} <- DateTime.from_iso8601(text),
             true <- datetime.year in 0..9999,
             do: {:ok, datetime}
      end)

    {:ok, datetime, _} = DateTime.from_iso8601(text)
    %{"dt" => DateTime.to_iso8601(datetime)}
  end

  def duration do
    units = ~w(year month week day hour minute second)a |> some(3) |> Map.new(&{&1, int(-20..40)})

    units =
      if chance(30),
        do:
          Map.merge(
            units,
            one_of([
              %{usec: 1, precision: 6},
              %{usec: 500_000, precision: 1},
              %{usec: 1_500_000, precision: 3},
              %{usec: -250_000, precision: 2},
              %{precision: one_of([0, 3, 6])}
            ])
          ),
        else: units

    dur(units)
  end

  def duration_text do
    case int(1..6) do
      1 ->
        one_of([
          "P1Y2M3W4DT5H6M7.8S",
          "PT",
          "P",
          "P1",
          "PT1.5H",
          "P-1D",
          "-P1D",
          "-P-1D",
          "+P1D",
          "PT0S",
          "PT0.000001S",
          "PT1,5S",
          "p1d",
          "P1D ",
          "P1DT",
          "P1Y1Y",
          "P1D1Y",
          "PT-1.5S",
          "P1.5D",
          "PT1S1M",
          "P99999999999Y",
          "PT.5S",
          "PT1.1234567S",
          "PT+1S",
          "P1W2D",
          "1 day",
          "PT5.S"
        ])

      _ ->
        "P#{int(0..14)}#{one_of(["D", "W", "M", "Y"])}" <>
          one_of(["", "T#{int(0..90)}M", "T#{int(0..30)}H#{int(0..90)}S", "T#{int(0..3)}.#{int(0..9999)}S"])
    end
  end

  def uuid(version \\ nil) do
    version = version || one_of([1, 4, 4, 4, 7, 7, 5, 6, 0, 15])
    hex = fn count -> for(_ <- 1..count, into: "", do: one_of(~w(0 1 2 3 4 5 6 7 8 9 a b c d e f))) end
    variant = if chance(85), do: one_of(~w(8 9 a b)), else: one_of(~w(0 c f))

    "#{hex.(8)}-#{hex.(4)}-#{Integer.to_string(version, 16) |> String.downcase()}#{hex.(3)}-#{variant}#{hex.(3)}-#{hex.(12)}"
  end

  def uuid_like do
    uuid = uuid()

    case int(1..12) do
      1 -> String.upcase(uuid)
      2 -> " #{uuid}\n"
      3 -> String.replace(uuid, "-", "")
      4 -> binary(uuid)
      5 -> "{#{uuid}}"
      6 -> String.replace(uuid, ~r/^./, "g")
      7 -> %{"ci" => String.upcase(uuid)}
      8 -> String.slice(uuid, 0..-2//1)
      9 -> one_of(["abcdefghabcdefgh", "0123456789abcdef", "", "abcdefgh@bcdefgh"])
      _ -> uuid
    end
  end

  # A string when the bytes happen to be one.
  defp binary(uuid) do
    bytes = uuid |> String.replace("-", "") |> Base.decode16!(case: :mixed)
    bytes(bytes)
  end

  def bytes(bytes),
    do: if(String.valid?(bytes), do: bytes, else: %{"b" => Base.encode16(bytes, case: :lower)})

  def random_bytes, do: 0..8 |> int() |> then(&for(_ <- 1..&1//1, into: <<>>, do: <<int(0..255)>>)) |> bytes()

  def text do
    case int(1..20) do
      1 -> date_text()
      2 -> time_text()
      3 -> datetime_text()
      4 -> duration_text()
      5 -> uuid()
      6 -> to_string(int(-20..120))
      7 -> "#{int(-20..120)}.#{int(0..99)}"
      8 -> String.duplicate(one_of(["a", "é", "ab ", "👍🏽"]), int(1..20))
      9 -> one_of(@texts) <> one_of(@texts)
      _ -> one_of(@texts)
    end
  end

  def scalar do
    case int(1..22) do
      n when n <= 5 ->
        text()

      6 ->
        nil

      7 ->
        chance(50)

      n when n in 8..10 ->
        integer()

      n when n in 11..12 ->
        float()

      n when n in 13..14 ->
        decimal()

      15 ->
        a(one_of(@atoms))

      16 ->
        date()

      17 ->
        one_of([time(), naive()])

      18 ->
        datetime()

      19 ->
        duration()

      20 ->
        %{"ci" => text()}

      21 ->
        random_bytes()

      22 ->
        one_of([
          %{"u" => [one_of(@names), 1]},
          %{"vec" => [1.0, 2.5]},
          type("Ash.Type.String"),
          range("integer")
        ])
    end
  end

  def anything(depth \\ 2)
  def anything(0), do: scalar()

  def anything(depth) do
    # Structs inside of maps and lists would be cast by accident, see `unlike/1`.
    item = fn -> anything_but(anything(depth - 1), @structs) end

    case int(1..12) do
      1 -> times(0..3, item)
      2 -> map(times(0..3, fn -> {one_of(@names), item.()} end))
      3 -> map(times(0..3, fn -> {a(one_of(@names)), item.()} end))
      4 -> kw(times(1..3, fn -> {one_of(@names), item.()} end))
      5 -> tuple(times(0..3, item))
      _ -> scalar()
    end
  end

  # Maps have at most one atom as a key, since Elixir does not define the order of several ones.
  defp comparable(0), do: scalar()

  defp comparable(depth) do
    case int(1..9) do
      1 -> times(0..3, fn -> comparable(depth - 1) end)
      2 -> map(times(0..3, fn -> {one_of([text(), int(0..3)]), comparable(depth - 1)} end))
      3 -> map([{a(one_of(@names)), comparable(depth - 1)}])
      4 -> kw(times(1..3, fn -> {one_of(@names), comparable(depth - 1)} end))
      5 -> tuple(times(0..3, fn -> comparable(depth - 1) end))
      _ -> scalar()
    end
  end

  # Ranges

  defp bound("integer"), do: one_of([int(-5..15), int(-5..15), nil, to_string(int(0..9))])
  defp bound("date"), do: one_of([date(), date(), date_text(), nil])
  defp bound("naive_datetime"), do: one_of([naive(), naive(), datetime_text(), nil])
  defp bound(_), do: one_of([datetime(), datetime(), datetime_text(), nil])

  def range(inner),
    do: %{"range" => [bound(inner), bound(inner), one_of(["[)", "[)", "[]", "()", "(]"]), chance(5)]}

  defp range_like(inner) do
    lower = if chance(4), do: a(one_of(["start", "end"])), else: bound(inner)
    upper = if chance(4), do: a(one_of(["start", "end"])), else: bound(inner)

    bounds =
      one_of(["[)", "[)", "[]", "()", "(]", a("[)"), a("[]"), a("()"), a("(]"), nil, "[[", a("nope"), 1])

    case int(1..10) do
      n when n <= 3 -> range(inner)
      4 -> tuple([lower, upper])
      5 -> tuple([lower, upper, bounds])
      6 -> map([{a("lower"), lower}, {a("upper"), upper}, {a("bounds"), bounds}] |> some(3))
      7 -> map([{"empty", chance(80)}, {"lower", lower}] |> some(2))
      8 -> [lower, upper]
      9 -> map([{"empty?", chance(50)}, {"lower", lower}])
      _ -> map([{"lower", lower}, {"upper", upper}, {"bounds", bounds}])
    end
  end

  # Types with random valid constraints

  @scalars ~w(string string integer integer float decimal decimal boolean atom date time time_usec datetime
              datetime utc_datetime utc_datetime_usec naive_datetime uuid uuid_v7 binary
              ci_string ci_string duration duration duration_name vector range range range)
  @custom ~w(Color Size Email WorkEmail Percent Point Shape Pair Settings Money Invoice Address Person)
  @composites ~w(map keyword tuple struct union)

  def random_type(depth) do
    case int(1..20) do
      n when n <= 9 -> one_of(@scalars)
      n when n <= 13 -> one_of(@custom)
      n when n <= 17 and depth > 0 -> one_of(@composites)
      n when n <= 19 and depth > 0 -> ["array", random_type(depth - 1)]
      _ when depth > 0 -> one_of(["encrypted", "hmac"])
      _ -> one_of(@scalars)
    end
  end

  def type_value(["array", inner]), do: tuple([a("array"), type_value(inner)])
  def type_value(name), do: type(name)

  defp optional(pairs), do: Enum.filter(pairs, fn _ -> chance(35) end)

  @doc "Constraints as pairs, and a way to look at them again for `near/3`."
  def constraints(type, depth \\ 2)

  def constraints(["array", inner], depth) do
    optional([
      {"min_length", int(0..3)},
      {"max_length", int(0..4)},
      {"nil_items?", chance(50)},
      {"remove_nil_items?", chance(50)},
      {"empty_values", one_of([["", "none"], [nil], [""], []])}
    ]) ++ items(constraints(inner, depth))
  end

  def constraints(type, _) when type in ["string", "ci_string"] do
    casing = if type == "ci_string", do: [{"casing", one_of([a("lower"), a("upper"), nil])}], else: []

    optional(
      [
        {"max_length", int(0..12)},
        {"min_length", int(0..5)},
        {"length_count", one_of([a("graphemes"), a("codepoints"), a("bytes")])},
        {"match", one_of(["^a", "^[0-9]+$", "@", "[a-z]", %{"regex" => ["^A", "i"]}, tuple(["b", "i"])])},
        {"trim?", chance(40)},
        {"allow_empty?", chance(70)}
      ] ++ casing
    )
    |> Enum.shuffle()
  end

  def constraints(type, _) when type in ["float", "decimal"] do
    bound = fn ->
      one_of([int(-10..10), int(-10..10), one_of(["1.5", "-3"]), one_of([1.5, -2.25]), dec(int(-50..50), -1)])
    end

    bound =
      if type == "decimal",
        do: bound,
        else: fn -> one_of([int(-10..10), one_of(["1.5", "-3"]), one_of([1.5, -2.25])]) end

    digits =
      if type == "decimal",
        do: [
          {"precision", one_of([a("arbitrary"), int(1..5)])},
          {"scale", one_of([a("arbitrary"), int(0..3)])}
        ],
        else: []

    optional(
      [{"max", bound.()}, {"min", bound.()}, {"greater_than", bound.()}, {"less_than", bound.()}] ++ digits
    )
    |> Enum.shuffle()
  end

  def constraints("integer", _), do: optional([{"max", int(-3..9)}, {"min", int(-9..5)}]) |> Enum.shuffle()

  def constraints("atom", _),
    do:
      optional([
        {"one_of", one_of([[a("red"), a("green"), a("blue")], [a("a")], ["a", "red"]])},
        {"unsafe_to_atom?", chance(50)}
      ])

  def constraints(type, _) when type in ["time", "time_usec"], do: optional([{"precision", precision()}])

  def constraints(type, _) when type in ["datetime", "utc_datetime", "utc_datetime_usec"] do
    optional([
      {"precision", precision()},
      {"cast_dates_as", one_of([a("start_of_day"), a("error")])},
      {"timezone", a("utc")}
    ])
    |> Enum.shuffle()
  end

  def constraints("uuid_v7", _), do: optional([{"strict?", chance(70)}])

  def constraints("duration", _) do
    units = ~w(year month week day hour minute second microsecond)

    optional([
      {"signs", one_of([a("positive"), [a("positive"), a("zero")], [a("negative")], a("zero"), []])},
      {"units",
       one_of([
         a("year_month"),
         a("day_time"),
         a(one_of(units -- ["microsecond"])),
         (units -- ["microsecond"]) |> some(5) |> Enum.map(&a/1)
       ])}
    ])
  end

  def constraints("vector", _), do: optional([{"dimensions", int(0..4)}])

  def constraints("range", _) do
    inner = one_of(~w(integer date naive_datetime datetime utc_datetime utc_datetime_usec Percent))

    base =
      %{"Percent" => "integer", "utc_datetime" => "datetime", "utc_datetime_usec" => "datetime"}[inner] ||
        inner

    inner_constraints =
      case inner do
        "integer" -> constraints("integer")
        "datetime" -> optional([{"precision", precision()}])
        _ -> []
      end

    resolution =
      if base == "integer",
        do: int(1..5),
        else:
          one_of([
            dur(%{day: int(1..3)}),
            dur(%{week: int(1..2)}),
            dur(%{month: int(1..4)}),
            "P1D",
            dur(%{hour: int(1..36)}),
            dur(%{minute: 15})
          ])

    anchor =
      cond do
        base == "integer" -> int(-4..4)
        base == "datetime" and chance(50) -> zoned()
        true -> bound(base)
      end

    edge = fn required ->
      kw(optional([{"required?", chance(60)}, {"inclusive?", required}, {"limit", bound(base)}]))
    end

    [{"inner_type", type(inner)}] ++
      optional([{"inner_constraints", kw(inner_constraints)}]) ++
      optional([{"allow_empty?", chance(80)}]) ++
      if(chance(30), do: [{"lower", edge.(chance(80))}], else: []) ++
      if(chance(30), do: [{"upper", edge.(chance(20))}], else: []) ++
      if(chance(30), do: [{"resolution", resolution}] ++ optional([{"anchor", anchor}]), else: [])
  end

  def constraints(type, depth) when type in ["map", "keyword", "tuple"] do
    least = if type == "keyword", do: 1, else: 0
    fields = if type == "map" and chance(15), do: [], else: [{"fields", fields(depth, least..4)}]
    fields ++ if(type == "map", do: optional([{"preserve_nil_values?", chance(70)}]), else: [])
  end

  def constraints("struct", depth) do
    case int(1..4) do
      1 ->
        [{"instance_of", type("Plain")}]

      2 ->
        [{"instance_of", type("Address")}]

      _ ->
        [{"instance_of", type("Plain")}, {"fields", fields(depth, 0..3, ~w(a b c))}] ++
          optional([{"preserve_nil_values?", true}])
    end
  end

  def constraints("union", depth) do
    tagged = chance(50)
    names = Enum.shuffle(~w(text number box money person_a point))

    types =
      names
      |> Enum.take(int(1..4))
      |> Enum.map(fn name ->
        type = if tagged, do: one_of(~w(Address Person map map Money Point)), else: random_type(depth - 1)
        config = [{"type", type_value(type)}] ++ present("constraints", constraints(type, depth - 1))

        tag =
          if tagged and chance(90),
            do:
              [{"tag", a("kind")}, {"tag_value", one_of([a(name), name, a("address"), a("person"), 1])}] ++
                optional([{"cast_tag?", chance(40)}]),
            else: []

        {name, kw(config ++ tag)}
      end)

    storage =
      if tagged, do: optional([{"storage", one_of([a("map_with_tag"), a("type_and_value")])}]), else: []

    [{"types", kw(types)}] ++ storage
  end

  def constraints(type, depth) when type in ["encrypted", "hmac"] do
    # The order of keys in the JSON of maps is not defined, so their hashes can not be compared.
    maps = if type == "hmac", do: [], else: ["map", "Money", "Address"]

    inner =
      one_of(
        [
          "string",
          "integer",
          "date",
          "binary",
          "Color",
          "utc_datetime_usec",
          "decimal",
          "float",
          "time",
          "ci_string",
          "uuid",
          "atom",
          ["array", "integer"],
          ["array", "string"]
        ] ++ maps
      )

    keys =
      if type == "hmac",
        do: [{"key", %{"fun" => one_of(~w(hmac1 hmac2 hmac3))}}],
        else: [{"keys", %{"fun" => one_of(~w(keys1 keys2 keys3 keys4 keys5))}}]

    keys ++ [{"inner_type", type_value(inner)}] ++ present("inner_constraints", constraints(inner, depth - 1))
  end

  def constraints("Percent", _), do: optional([{"max", int(10..90)}])
  def constraints("Email", _), do: optional([{"min_length", int(3..9)}, {"trim?", false}])
  def constraints(_type, _), do: []

  defp precision, do: one_of([a("second"), a("microsecond")])
  defp items([]), do: []
  defp items(constraints), do: [{"items", kw(constraints)}]
  defp present(_name, []), do: []
  defp present(name, constraints), do: [{name, kw(constraints)}]

  defp fields(depth, count, names \\ @names) do
    names
    |> Enum.shuffle()
    |> Enum.take(int(count))
    |> Enum.map(fn name ->
      type = random_type(depth - 1)

      {name,
       kw(
         [{"type", type_value(type)}] ++
           present("constraints", constraints(type, depth - 1)) ++
           optional([{"allow_nil?", chance(20)}]) ++
           if(chance(5), do: [{"description", "Text"}], else: [])
       )}
    end)
    |> kw()
  end

  # Values that are nearly valid

  def near(type, constraints, depth \\ 3) do
    case int(1..100) do
      n when n <= 6 -> {type, constraints} |> unlike() |> anything_but()
      n when n <= 9 -> nil
      10 -> anything_but("", unlike({type, constraints}))
      _ -> value(type, Map.new(constraints), depth)
    end
  end

  # Values that upstream handles by accident: structs such as dates have fields and can be cast to
  # maps, and it never applies the `empty_values` of lists to strings.
  defp unlike({type, constraints}) when type in ["encrypted", "hmac"],
    do: constraints |> Map.new() |> Map.get("inner_type") |> type_name() |> unlike()

  defp unlike({type, _}), do: unlike(type)
  defp unlike(["array", _]), do: [:empty | @structs]

  defp unlike(type)
       when type in ~w(map keyword tuple struct union Money Invoice Address Person Point Shape Pair Settings),
       do: @structs

  defp unlike(_), do: []

  defp anything_but(value \\ :none, unlike)
  defp anything_but(:none, unlike), do: anything_but(anything(), unlike)

  defp anything_but(value, unlike) do
    unwanted =
      (value in ["", "none"] and :empty in unlike) or
        (is_map(value) and Enum.any?(Map.keys(value), &(&1 in unlike)))

    if unwanted, do: anything_but(:none, unlike), else: value
  end

  defp value(["array", inner], constraints, depth) do
    items = pairs(constraints["items"])
    item = fn -> near(inner, items, depth - 1) end

    case int(1..12) do
      1 -> map(times(0..3, fn -> {item.(), one_of([int(0..5), to_string(int(0..5))])} end))
      2 -> map(times(0..3, fn -> {to_string(int(0..3)), item.()} end))
      3 -> anything_but(item.(), unlike(["array", inner]))
      _ -> times(0..4, item)
    end
  end

  defp value(type, _, _) when type in ["string", "ci_string", "Email", "WorkEmail"] do
    case int(1..10) do
      1 -> a(one_of(@atoms))
      2 -> %{"ci" => text()}
      3 -> one_of([int(1..100), 1.5, ~w(a b), ~c"abc", ["a", ["b"]]])
      _ -> text()
    end
  end

  defp value(type, _, _) when type in ["integer", "Percent"],
    do: one_of([int(-12..12), int(-12..12), integer(), to_string(int(-12..12)), text(), float(), decimal()])

  defp value("float", _, _),
    do:
      one_of([
        float(),
        float(),
        int(-12..12),
        text(),
        "#{int(-12..12)}.#{int(0..99)}",
        decimal(),
        "#{int(1..9)}e#{int(-3..3)}"
      ])

  defp value("decimal", _, _),
    do:
      one_of([
        decimal(),
        decimal(),
        int(-12..12),
        float(),
        text(),
        "#{int(-12..12)}.#{int(0..9999)}",
        "#{int(1..99)}e#{int(-30..30)}"
      ])

  defp value("boolean", _, _),
    do: one_of([true, false, "true", "false", "1", "0", 1, 0, "TRUE", "on", a("yes"), "", "t"])

  defp value("atom", _, _), do: one_of([a(one_of(@atoms)), one_of(@atoms), text(), true, 1])

  defp value(type, _, _) when type in ["Color", "Size", "duration_name"],
    do:
      one_of([
        a(one_of(@atoms)),
        one_of(@atoms),
        one_of(~w(red GREEN dark_blue true small LARGE x-large X-LARGE day DAY millisecond)),
        a(one_of(~w(red green dark_blue day month))),
        text(),
        true,
        %{"ci" => "Red"},
        1,
        ~c"red"
      ])

  defp value("date", _, _),
    do:
      one_of([date(), date_text(), date_text(), datetime_text(), naive(), datetime(), date_map(), date_map()])

  defp value(type, _, _) when type in ["time", "time_usec"],
    do:
      one_of([
        time(),
        time(),
        time_text(),
        time_text(),
        datetime_text(),
        naive(),
        datetime(),
        time_map(),
        time_map()
      ])

  defp value(type, _, _) when type in ["datetime", "utc_datetime", "utc_datetime_usec", "naive_datetime"],
    do:
      one_of([
        datetime(),
        naive(),
        datetime_text(),
        datetime_text(),
        datetime_text(),
        date(),
        date_text(),
        time(),
        datetime_map(),
        datetime_map(),
        date_map()
      ])

  defp value(type, _, _) when type in ["uuid", "uuid_v7"], do: uuid_like()

  defp value(type, _, _) when type in ["binary", "url_encoded_binary"],
    do:
      one_of([
        random_bytes(),
        random_bytes(),
        text(),
        one_of(["AP8B", "AP8B_g", "AP8B_g==", "AP8B/g=="]),
        %{"ci" => "a"},
        a("red")
      ])

  defp value("duration", _, _),
    do:
      one_of([
        duration(),
        duration(),
        duration_text(),
        duration_text(),
        int(1..5),
        map([{"day", 1}]),
        map([{a("day"), 1}])
      ])

  defp value("vector", _, _),
    do:
      one_of([
        times(0..4, fn -> int(-900..900) / 7 end),
        times(0..4, fn -> int(-5..5) end),
        %{"vec" => times(0..4, fn -> int(-40..40) / 8 end)},
        "abc",
        times(1..3, &scalar/0)
      ])

  defp value("range", constraints, _) do
    inner = constraints["inner_type"]
    name = if inner, do: inner |> Map.values() |> hd(), else: "integer"
    range_like(%{"Percent" => "integer"}[name] || name)
  end

  defp value(type, constraints, depth) when type in ["map", "keyword", "struct"] do
    fields = pairs(constraints["fields"])
    keep = fn _ -> chance(85) end
    pairs = fields |> Enum.filter(keep) |> Enum.map(fn {name, config} -> {name, field(config, depth)} end)
    extra = if chance(15), do: [{one_of(@names), scalar()}], else: []
    plain = constraints["instance_of"] == type("Plain")

    cond do
      type == "keyword" and chance(40) -> kw(pairs ++ extra)
      type == "struct" and plain and chance(40) -> %{"s" => ["Plain", pairs |> Enum.map(&Tuple.to_list/1)]}
      type == "struct" and not plain -> value("Address", %{}, depth)
      true -> named(pairs ++ extra)
    end
  end

  defp value("tuple", constraints, depth) do
    fields = pairs(constraints["fields"])

    case int(1..4) do
      1 -> named(Enum.map(fields, fn {name, config} -> {name, field(config, depth)} end))
      2 -> fields |> Enum.map(fn {_, config} -> field(config, depth) end) |> Enum.drop(int(0..1)) |> tuple()
      _ -> fields |> Enum.map(fn {_, config} -> field(config, depth) end) |> tuple()
    end
  end

  defp value("union", constraints, depth) do
    types = pairs(constraints["types"])

    if types == [] do
      anything()
    else
      {name, config} = one_of(types)
      config = Map.new(pairs(config))
      type = type_name(config["type"])
      value = near(type, pairs(config["constraints"]), depth - 1)
      tag = config["tag_value"] || a("address")

      value =
        case value do
          %{"m" => pairs} when is_map_key(config, "tag") ->
            if chance(90) do
              key = if chance(50), do: a("kind"), else: "kind"
              tag = if chance(40) and is_map(tag), do: tag["a"], else: tag
              %{"m" => [[key, tag] | Enum.reject(pairs, fn [k, _] -> k in ["kind", a("kind")] end)]}
            else
              value
            end

          value ->
            value
        end

      case int(1..12) do
        1 ->
          %{"u" => [name, value]}

        2 ->
          map([{"type", one_of([name, a(name), "nope"])}, {"value", value}])

        3 ->
          map([{"_union_type", one_of([name, name, "nope"])}, {"_union_value", value}])

        4 ->
          case value do
            %{"m" => pairs} -> %{"m" => [["_union_type", name] | pairs]}
            _ -> %{"u" => [one_of(["nope", name]), value]}
          end

        _ ->
          value
      end
    end
  end

  defp value(type, constraints, depth) when type in ["encrypted", "hmac"],
    do: value(type_name(constraints["inner_type"]), Map.new(pairs(constraints["inner_constraints"])), depth)

  defp value("Point", _, _),
    do: named(some([{"x", number()}, {"y", number()}], 2) ++ optional([{"x", number()}]))

  defp value("Shape", _, depth),
    do:
      one_of([
        int(-3..3),
        "7",
        value("Point", %{}, depth),
        %{"u" => ["radius", int(1..5)]},
        %{"u" => ["point", value("Point", %{}, depth)]},
        "x"
      ])

  defp value("Pair", _, _),
    do:
      one_of([
        tuple([int(1..5), text()]),
        tuple([text(), nil]),
        tuple([nil, "a"]),
        named([{"left", int(1..9)}]),
        tuple([1]),
        named([{"right", 5}, {"left", "8"}])
      ])

  defp value("Settings", _, _),
    do:
      one_of([
        kw([{"level", int(1..8)}, {"name", text()}]),
        named(some([{"level", int(1..8)}, {"name", text()}], 2)),
        "{\"name\":\"n\",\"level\":\"3\"}"
      ])

  defp value("Money", _, _) do
    pairs =
      Enum.filter(
        [
          {"amount", one_of([number(), decimal(), int(1..9), nil])},
          {"currency", one_of(["USD", "EURO", " ", nil, a("red")])},
          {"day", one_of([date(), date_text(), nil])}
        ],
        fn _ -> chance(75) end
      )

    if chance(15),
      do: %{"s" => ["Money", [["amount", dec(int(1..99), -1)], ["currency", "CHF"]]]},
      else: named(pairs)
  end

  defp value("Invoice", _, depth) do
    [
      {"total", near("Money", [], depth - 1)},
      {"items", near(["array", "Money"], [], depth - 1)},
      {"color", near("Color", [], 0)},
      {"paid?", near("boolean", [], 0)}
    ]
    |> Enum.filter(fn _ -> chance(70) end)
    |> named()
  end

  defp value("Address", _, _) do
    [
      {"street", one_of(["Main St", "Main St", " a ", "", nil, 5])},
      {"zip", one_of(["123", "12a", nil, 99])},
      {"color", near("Color", [], 0)},
      {"kind", one_of([a("address"), "address", "other", "nope", nil])}
    ]
    |> Enum.filter(fn _ -> chance(75) end)
    |> named()
  end

  defp value("Person", _, depth) do
    [
      {"name", one_of(["Ada", "Ada", "", nil, 1])},
      {"born", near("date", [], 0)},
      {"home", near("Address", [], depth - 1)},
      {"others", near(["array", "Address"], [], depth - 1)},
      {"kind", one_of([a("person"), "person", "zz_unknown"])},
      {"extra", 1}
    ]
    |> Enum.filter(fn {name, _} -> chance(if(name == "extra", do: 3, else: 60)) end)
    |> named()
  end

  defp value("term", _, _), do: anything()

  defp number, do: one_of([int(-5..9), float(), "#{int(0..9)}.5", text()])

  defp field(config, depth) do
    config = Map.new(pairs(config))
    near(type_name(config["type"]), pairs(config["constraints"]), depth - 1)
  end

  # Keys are atoms, strings, or a mix.
  defp named(pairs) do
    case int(1..5) do
      n when n <= 2 -> map(Enum.map(pairs, fn {name, value} -> {name, value} end))
      n when n <= 4 -> map(Enum.map(pairs, fn {name, value} -> {a(name), value} end))
      _ -> map(Enum.map(pairs, fn {name, value} -> {one_of([a(name), name]), value} end))
    end
  end

  defp type_name(%{"a" => name}), do: name
  defp type_name(%{"type" => name}), do: name
  defp type_name(%{"t" => [_, inner]}), do: ["array", type_name(inner)]
  defp type_name(_), do: "string"

  defp pairs(%{"kw" => pairs}), do: Enum.map(pairs, &List.to_tuple/1)
  defp pairs(_), do: []

  defp part(range), do: one_of([int(range), int(range), to_string(int(range)), nil, "", 99, "x", -1, "07"])

  defp parts(ranges) do
    ranges
    |> Enum.filter(fn _ -> chance(93) end)
    |> Enum.map(fn {name, range} -> {name, if(chance(70), do: int(range), else: part(range))} end)
  end

  defp date_map, do: named(parts([{"year", 2000..2030}, {"month", 1..12}, {"day", 1..29}]))

  defp time_parts,
    do:
      parts(
        [{"hour", 0..23}, {"minute", 0..59}] ++
          optional([{"second", 0..59}, {"second", 0..59}, {"microsecond", 0..999_999}])
      )

  defp time_map, do: named(time_parts())

  defp datetime_map do
    zone = if chance(10), do: [{"time_zone", one_of(["Etc/UTC", "UTC"])}, {"utc_offset", 0}], else: []
    named(parts([{"year", 2000..2030}, {"month", 1..12}, {"day", 1..29}]) ++ time_parts() ++ zone)
  end

  # The start of a day, mostly, in summer and in winter time.
  defp zoned do
    day =
      one_of([
        "2025-06-22T22",
        "2025-01-31T23",
        "2024-03-30T23",
        "2024-10-26T22",
        "2025-07-01T07",
        "1999-12-27T23"
      ])

    %{"dtz" => ["#{day}:00:00.000000Z", "Europe/Berlin"]}
  end

  # Constraints that are not valid

  def break(constraints) do
    case int(1..4) do
      1 ->
        List.insert_at(constraints, int(0..length(constraints)), {one_of(["nope", "maximum", "fields"]), 1})

      2 when constraints != [] ->
        List.delete_at(constraints, int(0..(length(constraints) - 1)))

      _ when constraints != [] ->
        List.update_at(constraints, int(0..(length(constraints) - 1)), fn {name, _} -> {name, anything(1)} end)

      _ ->
        [{one_of(["max", "min", "precision", "trim?", "dimensions"]), anything(1)}]
    end
  end

  def random_group(values, types) do
    type = if types == [], do: random_type(2), else: one_of(types)
    constraints = constraints(type)

    if chance(88) do
      group(type, constraints, values)
    else
      group = %{
        type: type,
        constraints: kw(break(constraints)),
        values: times(1..2, fn -> near(type, constraints) end)
      }

      if skip = skip(type, constraints), do: Map.put(group, :skip, skip), else: group
    end
  end

  def group(type, constraints, values) do
    values = for _ <- 1..values, do: near(type, constraints)
    last = length(values) - 1

    group = %{
      type: type,
      constraints: kw(constraints),
      values: values,
      pairs: times(1..4, fn -> [int(0..last), int(0..last)] end)
    }

    group = if chance(60), do: Map.put(group, :atomics, atomics(type, constraints)), else: group
    if skip = skip(type, constraints), do: Map.put(group, :skip, skip), else: group
  end

  # Terms are stored in the format of Erlang, and encrypted values are different every time.
  defp skip("term", _),
    do:
      ~w(stored from_embedded untrusted raw_native raw_embedded native embedded json native_back embedded_back)

  defp skip("url_encoded_binary", _), do: ~w(from_embedded untrusted raw_embedded embedded json embedded_back)
  defp skip(["array", inner], constraints), do: skip(inner, constraints)

  defp skip(type, constraints) do
    if [type, kw(constraints)] |> JSON.encode!() |> String.contains?("encrypted"),
      do: ~w(native embedded json raw_native raw_embedded)
  end

  defp atomics(["array", inner], constraints),
    do: ["ref", %{"list" => ["ref", "ref"]}, near(["array", inner], constraints)]

  defp atomics(type, constraints), do: ["ref", near(type, constraints)]

  def main([seed, groups, values | types]) do
    [seed, groups, values] = Enum.map([seed, groups, values], &String.to_integer/1)
    :rand.seed(:exsss, {seed, 1, 2})
    line = fn group -> IO.puts(JSON.encode!(group)) end
    line.(%{atoms: atoms()})

    # Every type as it is, once.
    for type <-
          ~w(string integer float decimal boolean atom date time time_usec datetime utc_datetime utc_datetime_usec
                   naive_datetime uuid uuid_v7 binary url_encoded_binary ci_string duration duration_name vector term map
                   Color Size Email WorkEmail Percent Point Shape Pair Settings Money Invoice Address Person) do
      line.(group(type, [], 2 * values))
      line.(group(["array", type], [], values))
    end

    for _ <- 1..groups, do: line.(random_group(values, types))

    for _ <- 1..div(groups, 20)//1, do: line.(%{compare: for(_ <- 1..24, do: comparable(2))})

    decimals = fn ->
      one_of([
        text(),
        "#{int(-999..999)}.#{int(0..999)}",
        "#{int(1..99999)}e#{int(-40..40)}",
        int(-99..99),
        float(),
        float(),
        "#{int(1..9)}#{String.duplicate("0", int(0..30))}#{int(0..9)}.#{int(0..9)}"
      ])
    end

    for _ <- 1..div(groups, 20)//1, do: line.(%{decimal: for(_ <- 1..20, do: [decimals.(), decimals.()])})
  end
end

DiffTypes.Generate.main(System.argv())
