# Writes random inputs, see tools/differential/README.md.
#
#     elixir generate.exs SEED COUNT OUTPUT [OP,OP..]

defmodule Diff.Generate do
  @fields %{
    str: ~w(str str2 must),
    ci: ~w(ci),
    int: ~w(int int2 small),
    flt: ~w(flt),
    dec: ~w(dec),
    bool: ~w(bool),
    atm: ~w(atm status size),
    date: ~w(date),
    time: ~w(time),
    dt: ~w(dt dtu),
    ndt: ~w(ndt),
    dur: ~w(dur),
    map: ~w(map fields),
    meta: ~w(meta),
    strs: ~w(tags),
    ints: ~w(nums),
    atms: ~w(atoms)
  }
  @other_fields ~w(uid bin trm uni name hidden secret unfilterable simple unsortable id nope
                   parent owner children friends)
  @calculations %{
    str: ~w(shout glue nested off),
    int: ~w(sum double),
    bool: ~w(positive always)
  }
  @aggregates %{
    str: ~w(child_name),
    int: ~w(child_count child_sum child_max live_children),
    bool: ~w(has_child),
    strs: ~w(child_names)
  }
  @paths [["parent"], ["children"], ["parent", "parent"], ["first_child"], ["grandchildren"]]
  @types Map.keys(@fields)
  @scalars ~w(str ci int flt dec bool atm date time dt ndt dur)a
  @comparable ~w(str ci int flt dec atm date time dt ndt)a

  # Randomness

  def pick(items) when is_list(items), do: Enum.at(items, :rand.uniform(length(items)) - 1)
  def chance(percent), do: :rand.uniform(100) <= percent
  def upto(count), do: :rand.uniform(count + 1) - 1

  defp weighted(choices) do
    choices |> Enum.flat_map(fn {weight, item} -> List.duplicate(item, weight) end) |> pick()
  end

  # Values

  def value(:str), do: pick(["a", "b", "A", "ab", "abc", "Abc", "", " ", " a", "1", "foo", "true", "é", "2024-01-31", "live", "a,b", "a b"])
  def value(:ci), do: %{"ci" => pick(["a", "b", "Foo", "aB", ""])}
  # Lists of small numbers would be shown as text
  def value(:int), do: pick([0, 1, 2, 3, -1, -7, 5, 20, 142, 200])
  def value(:flt), do: %{"f" => pick(~w(0.0 1.0 1.5 -1.5 2.0 0.1 3.14159 10.0 1.0e10 2.5))}
  def value(:dec), do: %{"d" => pick(~w(0 1 1.25 -1.5 2 0.1 3.14159 10 1E+2 1E-3 2.5))}
  def value(:bool), do: pick([true, false])
  def value(:atm), do: %{"a" => pick(~w(live draft gone big tiny foo a))}
  def value(:date), do: %{"date" => pick(~w(2024-01-31 2024-02-01 2024-02-29 2023-12-31 1999-01-01))}
  def value(:time), do: %{"time" => pick(~w(10:00:00 00:00:00 23:59:59 10:00:00.500000 09:30:00))}

  def value(:dt),
    do: %{"dt" => pick(~w(2024-01-31T00:00:00Z 2024-01-31T10:00:00Z 2024-01-31T10:00:00.123456Z 2024-02-01T00:00:00.000000Z 1999-01-01T00:00:00Z))}

  def value(:ndt),
    do: %{"ndt" => pick(~w(2024-01-31T00:00:00 2024-01-31T10:00:00 2024-01-31T10:00:00.123456 1999-01-01T00:00:00))}

  def value(:dur),
    do: %{"dur" => pick([[0, 0, 0, 1, 0, 0, 0, 0, 0], [0, 1, 0, 0, 0, 0, 0, 0, 0], [0, 0, 1, 0, 0, 0, 0, 0, 0], [0, 0, 0, 0, 1, 0, 0, 0, 0], [1, 2, 0, -3, 0, 0, 5, 500_000, 6], [0, 0, 0, 0, 0, 0, 0, 0, 0], [0, 0, 0, 0, 25, 0, 0, 0, 0]])}

  def value(:map),
    do: pick([%{"m" => []}, %{"m" => [[%{"a" => "a"}, 1]]}, %{"m" => [[%{"a" => "b"}, "x"]]}, %{"m" => [["a", 1]]}, %{"m" => [["b", %{"m" => [["c", 2]]}]]}])

  def value(:meta), do: %{"meta" => %{"label" => pick(["a", "b", nil]), "rank" => pick([1, 2, nil])}}
  def value(:strs), do: list(:str)
  def value(:ints), do: list(:int)
  def value(:atms), do: list(:atm)
  def value(:any), do: value(pick(@types))
  def list(type), do: for(_ <- 1..if(chance(2), do: 12, else: upto(3))//1, do: value(type))

  # The same value in another form that may or may not be cast to the type
  defp sloppy(:int), do: pick(["1", "2", "x", "", %{"f" => "1.0"}, %{"f" => "1.5"}, %{"d" => "1"}, "1.5"])
  defp sloppy(:flt), do: pick([1, "1.5", "x", %{"d" => "1.5"}, ""])
  defp sloppy(:dec), do: pick([1, "1.5", "x", %{"f" => "1.5"}, ""])
  defp sloppy(:str), do: pick([1, %{"a" => "a"}, %{"ci" => "A"}, %{"f" => "1.0"}, true])
  defp sloppy(:ci), do: pick(["a", "FOO", 1, %{"a" => "foo"}])
  defp sloppy(:atm), do: pick(["live", "LIVE", "nope", "foo", 1, ""])
  defp sloppy(:bool), do: pick(["true", "false", 1, "x", %{"a" => "live"}])
  defp sloppy(:date), do: pick(["2024-01-31", "2024-02-30", "x", value(:dt), value(:ndt), ""])
  defp sloppy(:time), do: pick(["10:00:00", "10:00", "x", value(:dt)])
  defp sloppy(:dt), do: pick(["2024-01-31T10:00:00Z", "2024-01-31", "2024-01-31T10:00:00", value(:date), value(:ndt), "x", ""])
  defp sloppy(:ndt), do: pick(["2024-01-31T10:00:00", value(:date), value(:dt), "x"])
  defp sloppy(:dur), do: pick(["P1D", "PT1H", "x", 1])
  defp sloppy(:map), do: pick(["{}", [], "x", %{"kw" => [["a", 1]]}])
  defp sloppy(:meta), do: pick([%{"m" => [[%{"a" => "label"}, "a"]]}, %{"m" => [["label", "a"]]}, "x"])
  defp sloppy(:strs), do: pick([[1, 2], ["a", 1], "a", list(:atm), %{"m" => [["0", "a"]]}, [nil]])
  defp sloppy(:ints), do: pick([["1", 2], ["x"], 1, list(:flt), [nil, 1]])
  defp sloppy(:atms), do: pick([["live"], ["nope"], "live", [1]])
  defp sloppy(_), do: value(:any)

  def literal(type) do
    case :rand.uniform(100) do
      n when n <= 84 -> value(type)
      n when n <= 89 -> nil
      n when n <= 97 -> sloppy(type)
      _ -> value(:any)
    end
  end

  # Expressions

  def field(type) do
    names = Map.get(@fields, type, ["str"])

    cond do
      chance(6) and Map.has_key?(@calculations, type) -> ref([], pick(@calculations[type]))
      chance(6) and Map.has_key?(@aggregates, type) -> ref([], pick(@aggregates[type]))
      type == :str and chance(4) -> ref(["owner"], "name")
      type == :str and chance(3) -> ref(["friends"], "name")
      type == :int and chance(4) -> ref(["owner"], "age")
      type == :date and chance(4) -> ref(["owner"], "born")
      type == :bool and chance(3) -> ref(pick(@paths), pick(["always", "positive", "has_child"]))
      chance(10) -> ref(pick(@paths), pick(names))
      chance(1) -> ref([], pick(@other_fields))
      chance(1) -> ref(pick([["nope"], ["keeper"], ["parent", "nope"]]), pick(["nope", "name"]))
      true -> ref([], pick(names))
    end
  end

  defp ref(path, name), do: %{"ref" => [path, name]}
  defp call(name, args), do: %{"call" => [name, args]}
  defp op(name, left, right), do: %{"op" => [name, left, right]}

  def expr(type, depth) when depth <= 0 do
    if chance(65), do: field(type), else: literal(type)
  end

  def expr(type, depth) do
    if chance(2), do: do_expr(pick(@types), depth), else: do_expr(type, depth)
  end

  defp do_expr(:bool, depth), do: bool(depth)

  defp do_expr(type, depth) do
    d = depth - 1

    generic = [
      {5, fn -> field(type) end},
      {2, fn -> literal(type) end},
      {1, fn -> %{"if" => [expr(:bool, d), expr(type, d), expr(type, d)]} end},
      {1, fn -> op("||", expr(type, d), expr(type, d)) end}
    ]

    specific =
      case type do
        :str ->
          [
            {2, fn -> op("<>", expr(pick([:str, :str, :str, :ci, :int]), d), expr(:str, d)) end},
            {1, fn -> call("string_downcase", [expr(:str, d)]) end},
            {1, fn -> call("string_trim", [expr(:str, d)]) end},
            {1, fn -> call("string_join", [[expr(:str, d), expr(:str, d)]]) end},
            {1, fn -> call("string_join", [[expr(:str, d), expr(:str, d)], pick([", ", "", " "])]) end},
            {1, fn -> call("at", [expr(:strs, d), pick([0, 1, -1, 5])]) end},
            {1, fn -> call("type", [expr(pick(@scalars), d), %{"type" => "string"}]) end},
            {1, fn -> %{"get" => [ref([], pick(["map", "fields"])), [pick(["b", "a", %{"a" => "b"}])]]} end},
            {1, fn -> %{"get" => [ref([], "meta"), [pick([%{"a" => "label"}, "label", %{"a" => "hidden"}])]]} end},
            {1, fn -> %{"call" => ["glue", [%{"kw" => [["by", literal(:str)]]}]]} end}
          ]

        :ci ->
          [
            {1, fn -> op("<>", expr(:ci, d), expr(:str, d)) end},
            {1, fn -> call("string_downcase", [expr(:ci, d)]) end},
            {1, fn -> call("type", [expr(:str, d), %{"type" => "ci_string"}]) end}
          ]

        :int ->
          [
            {3, fn -> op(pick(~w(+ - *)), expr(:int, d), expr(:int, d)) end},
            {1, fn -> op("-", expr(:date, d), expr(:date, d)) end},
            {1, fn -> op("-", expr(:dt, d), expr(:dt, d)) end},
            {1, fn -> call("string_length", [expr(:str, d)]) end},
            {1, fn -> call("length", [expr(pick([:strs, :ints]), d)]) end},
            {1, fn -> call("rem", [expr(:int, d), expr(:int, d)]) end},
            {1, fn -> call("count_nils", [[expr(:int, d), expr(:str, d)]]) end},
            {1, fn -> call("string_position", [expr(:str, d), expr(:str, d)]) end},
            {1, fn -> call("-", [expr(:int, d)]) end},
            {1, fn -> call("at", [expr(:ints, d), pick([0, 1, -1])]) end},
            {1, fn -> %{"call" => ["plus", [%{"kw" => [["n", literal(:int)]]}]]} end},
            {1, fn -> %{"get" => [ref([], pick(["map", "fields"])), [pick([%{"a" => "a"}, "a"])]]} end}
          ]

        :flt ->
          [
            {2, fn -> op("/", expr(:int, d), expr(:int, d)) end},
            {2, fn -> op(pick(~w(+ - * /)), expr(:flt, d), expr(pick([:flt, :int]), d)) end},
            {1, fn -> call("round", [expr(:flt, d), pick([0, 1, 2])]) end},
            {1, fn -> call("round", [expr(:flt, d)]) end}
          ]

        :dec ->
          [
            {2, fn -> op(pick(~w(+ - * /)), expr(:dec, d), expr(pick([:dec, :int, :flt]), d)) end},
            {1, fn -> call("round", [expr(:dec, d), pick([0, 1, 2])]) end}
          ]

        :date ->
          [
            {2, fn -> op(pick(~w(+ -)), expr(:date, d), expr(:dur, d)) end},
            {1, fn -> call("date_add", [expr(:date, d), pick([1, -1, 30]), %{"a" => pick(~w(day month year week))}]) end},
            {1, fn -> call("type", [expr(:str, d), %{"type" => "date"}]) end}
          ]

        :time ->
          [{2, fn -> op(pick(~w(+ -)), expr(:time, d), expr(:dur, d)) end}]

        :dt ->
          [
            {2, fn -> op(pick(~w(+ -)), expr(:dt, d), expr(:dur, d)) end},
            {1, fn -> call("datetime_add", [expr(:dt, d), pick([1, -1, 30]), %{"a" => pick(~w(day hour minute second month))}]) end},
            {1, fn -> call("start_of_day", [expr(pick([:dt, :date]), d)]) end}
          ]

        :ndt ->
          [
            {2, fn -> op(pick(~w(+ -)), expr(:ndt, d), expr(:dur, d)) end},
            {1, fn -> call("datetime_add", [expr(:ndt, d), pick([1, -1, 30]), %{"a" => pick(~w(day hour minute second month))}]) end}
          ]

        :dur ->
          [
            {2, fn -> op(pick(~w(+ -)), expr(:dur, d), expr(:dur, d)) end},
            {1, fn -> op("*", expr(:dur, d), expr(:int, d)) end}
          ]

        :strs ->
          [
            {1, fn -> call("string_split", [expr(:str, d)]) end},
            {1, fn -> call("string_split", [expr(:str, d), pick([",", " ", ""])]) end},
            {1, fn -> [expr(:str, d), expr(:str, d)] end}
          ]

        :ints ->
          [{2, fn -> [expr(:int, d), expr(:int, d)] end}]

        _ ->
          []
      end

    weighted(generic ++ specific).()
  end

  defp bool(depth) do
    d = depth - 1

    weighted([
      {8, fn -> comparison(d) end},
      {3, fn -> %{"and" => [bool(d), bool(d)]} end},
      {3, fn -> %{"or" => [bool(d), bool(d)]} end},
      {2, fn -> %{"not" => bool(d)} end},
      {2, fn -> call("is_nil", [expr(pick(@types), d)]) end},
      {2, fn -> membership(d) end},
      {1, fn -> field(:bool) end},
      {1, fn -> literal(:bool) end},
      {1, fn -> op("&&", bool(d), bool(d)) end},
      {1, fn -> op("||", bool(d), bool(d)) end},
      {1, fn -> op("is_nil", expr(pick(@types), d), pick([true, false])) end},
      {2, fn -> call(pick(~w(contains string_starts_with string_ends_with)), [expr(pick([:str, :str, :ci]), d), expr(pick([:str, :str, :ci]), d)]) end},
      {1, fn -> call(pick(~w(is_distinct_from is_not_distinct_from)), (fn t -> [expr(t, d), expr(t, d)] end).(pick(@types))) end},
      {1, fn -> call("has", [expr(:strs, d), expr(:str, d)]) end},
      {1, fn -> call("intersects", [expr(:strs, d), expr(:strs, d)]) end},
      {1, fn -> %{"if" => [bool(d), bool(d), bool(d)]} end},
      {1, fn -> %{"if" => [bool(d), bool(d)]} end},
      {2, fn -> exists(d) end}
    ]).()
  end

  defp comparison(depth) do
    type = pick(@comparable)
    left = if chance(75), do: field(type), else: expr(type, depth)
    right = if chance(75), do: literal(type), else: expr(type, depth)
    {left, right} = if chance(10), do: {right, left}, else: {left, right}
    op(pick(~w(== == != < <= > >=)), left, right)
  end

  defp membership(depth) do
    {item, list} = pick([{:str, :strs}, {:int, :ints}, {:atm, :atms}])

    case :rand.uniform(6) do
      1 -> op("has", expr(list, 0), expr(item, depth))
      2 -> op("overlaps", expr(list, 0), literal(list))
      3 -> op("in", expr(item, depth), expr(list, depth))
      _ -> (fn t -> op("in", field(t), for(_ <- 1..upto(4)//1, do: literal(t))) end).(pick(@comparable))
    end
  end

  defp exists(depth) do
    inner = if chance(20), do: with_parent(depth), else: bool(depth)

    case :rand.uniform(10) do
      1 -> %{"exists" => [pick(@paths), inner, pick(@paths)]}
      2 -> %{"exists" => [["owner"], op("==", ref([], "name"), literal(:str))]}
      3 -> %{"exists" => [["friends"], op(">", ref([], "age"), literal(:int))]}
      4 -> %{"exists" => [pick([["nope"], ["children", "nope"], ["=="]]), inner]}
      _ -> %{"exists" => [pick(@paths), inner]}
    end
  end

  defp with_parent(depth) do
    type = pick(@comparable)
    op(pick(~w(== != <)), field(type), %{"parent" => expr(type, depth)})
  end

  # Statements

  @predicates ~w(eq == equals not_eq != not_equals in is_nil less_than lt < gt greater_than > gte lte
                 less_than_or_equal greater_than_or_equal contains has overlaps string_starts_with
                 string_ends_with intersects is_distinct_from is_not_distinct_from length plus nope fragment)

  defp key(name, style) do
    case style do
      :atom -> %{"a" => name}
      :string -> name
      :mixed -> if chance(50), do: name, else: %{"a" => name}
    end
  end

  defp container(entries, style) do
    if style == :keyword,
      do: %{"kw" => Enum.map(entries, fn {name, value} -> [name, value] end)},
      else: %{"m" => entries |> Enum.uniq_by(&elem(&1, 0)) |> Enum.map(fn {name, value} -> [key(name, style), value] end)}
  end

  def statement(style, resource, depth) do
    count = if ordered?(style), do: weighted([{6, 1}, {4, 2}, {1, 3}, {1, 0}]), else: 1
    container(for(_ <- 1..count//1, do: entry(style, resource, depth)), style)
  end

  # The order of atoms in maps is not defined
  defp ordered?(style), do: style in [:keyword, :string]

  defp entry(style, resource, depth) do
    weighted([
      {12, fn -> field_entry(style, resource, depth) end},
      {if(depth > 0, do: 2, else: 0), fn -> {pick(["and", "or", "or"]), joined(style, resource, depth - 1)} end},
      {if(depth > 0, do: 2, else: 0), fn -> {"not", statement(style, resource, depth - 1)} end},
      {if(depth > 0, do: 3, else: 0), fn -> relationship(style, resource, depth - 1) end},
      {if(style == :keyword, do: 1, else: 0), fn -> {"is_nil", key(pick(~w(str int nope)), pick([:atom, :string]))} end},
      {if(style == :keyword, do: 1, else: 0), fn -> function_entry() end},
      {1, fn -> calculation_entry(style) end}
    ]).()
  end

  defp joined(style, resource, depth) do
    items = for(_ <- 1..upto(3)//1, do: statement(style, resource, depth))

    case :rand.uniform(8) do
      1 -> %{"m" => items |> Enum.with_index() |> Enum.map(fn {item, i} -> [to_string(i), item] end)}
      2 -> %{"m" => items |> Enum.with_index() |> Enum.map(fn {item, i} -> [i, item] end)}
      3 -> statement(style, resource, depth)
      _ -> items
    end
  end

  defp function_entry do
    pick([
      {"contains", %{"t" => [ref([], "str"), literal(:str)]}},
      {"has", %{"t" => [ref([], "tags"), literal(:str)]}},
      {"glue", %{"t" => [%{"kw" => [["by", literal(:str)]]}, literal(:str)]}},
      {"plus", %{"t" => [%{"m" => [[%{"a" => "n"}, literal(:int)]]}, %{"kw" => [["gt", 1]]}]}},
      {"str", %{"t" => [%{"a" => "eq"}, "a"]}},
      {"nope", %{"t" => [1, 2]}},
      {"fragment", %{"t" => ["?", 1]}},
      {"fragment", "x"}
    ])
  end

  defp calculation_entry(style) do
    pick([
      {"glue", container([{"input", container([{"by", literal(:str)}], style)}, {"eq", literal(:str)}], style)},
      {"plus", container([{"input", container([{"n", literal(:int)}], style)}, {"gt", literal(:int)}], style)},
      {"plus", literal(:int)},
      {"plus", container([{"input", literal(:any)}, {"eq", 1}], style)},
      {"shout", literal(:str)},
      {"positive", literal(:bool)},
      {"positive", %{"m" => []}},
      {"whisper", "a"}
    ])
  end

  defp relationship(style, "Owner", depth), do: {"things", statement(style, "Thing", depth)}

  defp relationship(style, _resource, depth) do
    case :rand.uniform(9) do
      1 -> {pick(~w(owner friends)), statement(style, "Owner", depth)}
      2 -> {pick(~w(owner parent)), pick([uuid(), "x", 1, nil])}
      3 -> {pick(~w(owner parent children)), predicates(style, :uid)}
      4 -> {pick(~w(keeper locked nope)), statement(style, "Owner", depth)}
      _ -> {pick(~w(parent children grandchildren first_child)), statement(style, "Thing", depth)}
    end
  end

  defp uuid, do: pick(["4f0ea1b5-8b0e-4a37-93d5-32a0c0cb9b1a", "4F0EA1B5-8B0E-4A37-93D5-32A0C0CB9B1A", "11111111-1111-4111-8111-111111111111"])

  defp field_entry(style, "Owner", _depth) do
    {name, type} = pick([{"name", :str}, {"age", :int}, {"born", :date}, {"private", :str}, {"greeting", :str}, {"nope", :str}])
    {name, field_value(style, type)}
  end

  defp field_entry(style, _resource, _depth) do
    if chance(8) do
      {pick(@other_fields), field_value(style, pick([:str, :int]))}
    else
      type = pick(@types)
      names = @fields[type] ++ Map.get(@aggregates, type, [])
      {pick(names), field_value(style, type)}
    end
  end

  defp field_value(style, type) do
    if chance(35), do: literal(type), else: predicates(style, type)
  end

  defp predicates(style, type) do
    count = if ordered?(style), do: weighted([{8, 1}, {3, 2}, {1, 0}]), else: 1
    container(for(_ <- 1..count//1, do: predicate(style, type)), style)
  end

  defp predicate(style, type) do
    literal = fn
      :uid -> pick([uuid(), nil, "x"])
      type -> literal(type)
    end

    case :rand.uniform(12) do
      1 -> {"not", if(chance(70), do: predicates(style, type), else: literal.(type))}
      2 -> {"is_nil", pick([true, false, true, false, "true", nil])}
      # Cast embedded resources are not in sets that they are equal to
      3 -> {"in", for(_ <- 1..upto(4)//1, do: if(type == :meta, do: value(:meta), else: literal.(type)))}
      4 -> {pick(@predicates), literal.(type)}
      5 when type in [:map, :meta] -> {"at_path", [pick([%{"a" => "a"}, "a", %{"a" => "label"}, "label", %{"a" => "hidden"}])]}
      _ when type in [:str, :ci] -> {pick(~w(eq contains not_eq string_starts_with lt gte)), literal.(type)}
      _ when type in [:strs, :ints, :atms] -> pick([{"has", value(:str)}, {"overlaps", literal.(type)}, {"eq", literal.(type)}])
      _ -> {pick(~w(eq eq not_eq lt lte gt gte)), literal.(type)}
    end
  end

  def filter(depth) do
    if chance(50),
      do: bool(depth),
      else: statement(pick([:keyword, :keyword, :atom, :string, :mixed]), "Thing", depth)
  end

  # Filters whose relation to each other is interesting
  defp related_filter(depth) do
    field = fn -> pick([{"int", :int}, {"int", :int}, {"int2", :int}, {"str", :str}, {"date", :date}, {"flt", :flt}, {"status", :atm}, {"dec", :dec}, {"ci", :ci}]) end

    if depth <= 0 or chance(35) do
      {name, type} = field.()
      small = fn -> if type == :int, do: pick([1, 2, 3]), else: value(type) end

      case :rand.uniform(12) do
        n when n <= 4 -> op("==", ref([], name), small.())
        n when n <= 6 -> op(pick(~w(< <= > >= !=)), ref([], name), small.())
        n when n <= 9 -> op("in", ref([], name), for(_ <- 1..(upto(2) + 1)//1, do: small.()))
        10 -> call("is_nil", [ref([], name)])
        11 -> pick([op("has", ref([], "tags"), pick(["a", "b"])), op("overlaps", ref([], "tags"), pick([["a"], ["a", "b"], ["b", "c"]])), field(:bool), call("contains", [ref([], "str"), pick(["a", "b"])])])
        12 -> pick([op("==", ref(["parent"], "id"), uuid()), op("==", ref([], "parent_id"), uuid()), op("==", ref([], "int"), ref([], "int2")), %{"exists" => [["children"], op("==", ref([], "int"), small.())]}, op("==", ref([], "int"), nil), op("<", ref([], "int"), ref([], "int2")), true, false])
      end
    else
      weighted([
        {4, fn -> %{"and" => [related_filter(depth - 1), related_filter(depth - 1)]} end},
        {4, fn -> %{"or" => [related_filter(depth - 1), related_filter(depth - 1)]} end},
        {2, fn -> %{"not" => related_filter(depth - 1)} end}
      ]).()
    end
  end

  # Records

  def record(depth) do
    fields =
      for {type, names} <- @fields, name <- names, chance(80), into: %{} do
        {name, if(chance(10), do: nil, else: value(field_type(name, type)))}
      end

    fields = Map.put(fields, "id", uuid())

    fields =
      if chance(30),
        do: Map.merge(fields, %{"shout" => value(:str), "child_count" => value(:int), "always" => value(:bool), "child_sum" => pick([nil, 3])}),
        else: fields

    related =
      if depth > 0 do
        children = for(_ <- 1..upto(2)//1, do: %{"record" => ["Thing", record(depth - 1)]})
        parent = pick([nil, %{"record" => ["Thing", record(depth - 1)]}])

        %{
          "children" => children,
          "parent" => parent,
          "first_child" => List.first(children),
          "owner" => pick([nil, %{"record" => ["Owner", %{"name" => value(:str), "age" => value(:int), "born" => value(:date)}]}]),
          "friends" => for(_ <- 1..upto(2)//1, do: %{"record" => ["Owner", %{"name" => value(:str), "age" => value(:int)}]})
        }
        |> Enum.filter(fn _ -> chance(80) end)
        |> Map.new()
      else
        %{}
      end

    Map.merge(fields, related)
  end

  defp field_type(_, type), do: type

  # Cases

  @operators ~w(== != < <= > >= in is_nil has overlaps + - * / <> && ||)
  @functions [
    {"contains", [:str, :str]}, {"at", [:strs, :int]}, {"count_nils", [:strs]},
    {"date_add", [:date, :int, :unit]}, {"date_add", [:date, :dur]}, {"datetime_add", [:dt, :int, :unit]},
    {"datetime_add", [:dt, :dur]}, {"get_path", [:map, :key]}, {"has", [:strs, :str]},
    {"if", [:bool, :str, :str]}, {"intersects", [:strs, :strs]}, {"is_distinct_from", [:str, :str]},
    {"is_not_distinct_from", [:int, :int]}, {"is_nil", [:any]}, {"length", [:strs]}, {"-", [:int]},
    {"rem", [:int, :int]}, {"round", [:flt]}, {"round", [:flt, :int]}, {"round", [:dec, :int]},
    {"start_of_day", [:dt]}, {"start_of_day", [:date, :zone]}, {"string_downcase", [:str]},
    {"string_ends_with", [:str, :str]}, {"string_starts_with", [:str, :str]}, {"string_join", [:strs]},
    {"string_join", [:strs, :str]}, {"string_length", [:str]}, {"string_position", [:str, :str]},
    {"string_split", [:str]}, {"string_split", [:str, :str]}, {"string_split", [:str, :str, :split]},
    {"string_trim", [:str]}, {"type", [:any, :type]}, {"range_lower", [:range]}, {"range_upper", [:range]},
    {"range_contains", [:range, :int]}, {"range_contains", [:range, :range]}, {"range_overlaps", [:range, :range]},
    {"range_adjacent", [:range, :range]}, {"nope", [:any]}
  ]
  # Functions whose results depend on the time
  @moments [{"now", []}, {"today", []}, {"ago", [:int, :unit]}, {"ago", [:dur]}, {"from_now", [:int, :unit]}, {"from_now", [:dur]}]
  @type_names ~w(string integer float decimal boolean atom date time utc_datetime utc_datetime_usec naive_datetime duration ci_string map uuid)

  defp argument(:unit), do: %{"a" => pick(~w(day month year week hour minute second millisecond microsecond nope))}
  defp argument(:key), do: pick([%{"a" => "a"}, "a", "b", ["b", "c"], [], 0])
  defp argument(:zone), do: pick(["Etc/UTC", "Europe/Berlin", "America/New_York", "Nope/Zone"])
  defp argument(:split), do: %{"kw" => [["trim?", pick([true, false])]]}
  defp argument(:type), do: %{"type" => pick(@type_names ++ [["integer"], ["string"]])}
  defp argument(:any), do: if(chance(20), do: nil, else: value(:any))

  defp argument(:range) do
    {type, bounds} = {pick([:int, :int, :date]), pick(~w([\) [] \(] \(\)))}
    [a, b] = Enum.sort([value(type), value(type)])
    if chance(5), do: nil, else: %{"range" => [pick([a, a, a, nil]), pick([b, b, b, nil]), bounds]}
  end

  defp argument(type), do: if(chance(6), do: value(:any), else: literal(type))

  # Any function and operator, also with fields of the wrong type
  defp loose_call(functions) do
    argument = fn
      type when type in [:unit, :key, :zone, :split, :range] -> if chance(90), do: argument(type), else: field(pick(@types))
      :type -> argument(:type)
      :any -> if chance(70), do: field(pick(@types)), else: argument(:any)
      type ->
        case :rand.uniform(10) do
          n when n <= 4 -> field(type)
          n when n <= 6 -> field(pick(@types))
          7 -> value(:any)
          _ -> literal(type)
        end
    end

    case :rand.uniform(10) do
      n when n <= 5 ->
        {name, types} = pick(functions)
        types = if chance(3) and types != [], do: tl(types), else: types
        call(name, Enum.map(types, argument))

      n when n <= 8 ->
        name = pick(@operators)
        {left, right} = operands(name)
        op(name, argument.(left), argument.(right))

      _ ->
        inline_aggregate()
    end
  end

  defp inline_aggregate do
    path = pick([ref([], "children"), ref(["parent"], "children"), ref(["children"], "owner"), ref([], "friends"), ref([], pick(["nope", "locked", "str"]))])
    field = if chance(80), do: [["field", %{"a" => pick(~w(str int flt date tags nope shout))}]], else: []

    options =
      for option <- [
            ["default", pick([1, "a"])], ["uniq?", true], ["include_nil?", true],
            ["query", %{"kw" => [["filter", comparison(1)]]}], ["nope", 1]
          ],
          chance(20),
          do: option

    options = Enum.reject(options, fn [name, _] -> name == "nope" and chance(70) end)
    name = pick(~w(count first sum list max min avg))
    field = if name == "count", do: [], else: field
    options = field ++ options
    call(name, if(options == [], do: [path], else: [path, %{"kw" => options}]))
  end

  defp any_expr(functions \\ @functions),
    do: if(chance(20), do: loose_call(functions), else: expr(pick([:bool, :bool | @types]), upto(3)))

  def input("apply") do
    if chance(55) do
      name = pick(@operators)
      {left, right} = operands(name)
      %{"op" => "apply", "operator" => name, "args" => [argument(left), argument(right)]}
    else
      {name, types} = pick(@functions)
      types = if chance(3), do: tl(types), else: types
      %{"op" => "apply", "function" => name, "args" => Enum.map(types, &argument/1)}
    end
  end

  def input("types") do
    operators = @operators -- ~w(has overlaps)
    known = if chance(20), do: %{"known" => pick(@type_names)}, else: %{}
    arg = fn type -> if chance(60), do: field(type), else: expr(type, 1) end

    if chance(55) do
      name = pick(operators)
      {left, right} = operands(name)
      Map.merge(known, %{"op" => "types", "operator" => name, "args" => [arg.(left), arg.(right)]})
    else
      {name, types} = pick(Enum.reject(@functions, fn {name, types} -> name in ["type", "nope"] or :range in types end))

      args =
        Enum.map(types, fn
          type when type in [:unit, :key, :zone, :split] -> argument(type)
          :any -> arg.(pick(@types))
          type -> arg.(type)
        end)

      Map.merge(known, %{"op" => "types", "function" => name, "args" => args})
    end
  end

  def input("hydrate"),
    do: %{"op" => "hydrate", "expr" => any_expr(@functions ++ @moments), "public" => chance(30)}

  def input("eval") do
    %{"op" => "eval", "expr" => any_expr(), "record" => upto(19)}
    |> then(&if chance(30), do: Map.put(&1, "unknown", true), else: &1)
    |> then(&if chance(10), do: Map.put(&1, "parent", upto(19)), else: &1)
    |> then(&if chance(5), do: Map.delete(&1, "record"), else: &1)
  end

  def input("fill") do
    template = fn ->
      pick([
        %{"actor" => [%{"a" => pick(~w(name age id nope))}]}, %{"actor" => [%{"a" => "roles"}, %{"a" => "main"}]},
        %{"actor" => [%{"a" => "_primary_key"}]},
        %{"arg" => pick(~w(x y z))}, %{"context" => [%{"a" => pick(~w(x shared))}]},
        %{"context" => [%{"a" => "shared"}, %{"a" => "x"}]}, %{"context" => ["x"]}, %{"tenant" => true},
        %{"tref" => [[], "str"]}, %{"tref" => [["parent"], "int"]}, field(:str)
      ])
    end

    expr =
      pick([
        fn -> op(pick(~w(== in <)), field(:str), template.()) end,
        fn -> %{"and" => [op("==", field(:int), template.()), op("!=", template.(), field(:str))]} end,
        fn -> call("contains", [field(:str), template.()]) end,
        fn -> %{"exists" => [["children"], op("==", field(:int), template.())]} end,
        fn -> [template.(), literal(:int), template.()] end,
        fn -> %{"m" => [[%{"a" => "k"}, template.()], ["l", template.()]]} end,
        fn -> template.() end,
        fn -> %{"if" => [template.(), template.(), template.()]} end
      ]).()

    actor = pick([nil, 0, 1, %{"m" => [[%{"a" => "name"}, "Ann"], [%{"a" => "age"}, 7], [%{"a" => "roles"}, %{"m" => [[%{"a" => "main"}, "boss"]]}]]}])

    %{
      "op" => "fill",
      "expr" => expr,
      "actor" => actor,
      "args" => pick([%{"m" => []}, %{"m" => [[%{"a" => "x"}, literal(:int)], ["y", literal(:str)]]}]),
      "context" => pick([%{"m" => []}, %{"m" => [[%{"a" => "x"}, literal(:int)], [%{"a" => "shared"}, %{"m" => [[%{"a" => "x"}, "s"]]}]]}]),
      "tenant" => pick([nil, "org", %{"a" => "t"}, 3])
    }
  end

  def input("parse") do
    filter =
      cond do
        chance(80) -> statement(pick([:keyword, :keyword, :atom, :string, :string, :mixed]), "Thing", 2)
        chance(60) -> bool(2)
        true -> pick([nil, true, false, [], %{"m" => []}, 1, "x", [true, statement(:string, "Thing", 1)], [statement(:keyword, "Thing", 1), bool(1)]])
      end

    %{"op" => "parse", "filter" => filter, "public" => chance(60)}
  end

  def input("inspect"),
    do: %{"op" => "inspect", "filter" => pick([fn -> filter(2) end, fn -> related_filter(3) end]).(), "fields" => ["str", "int", "status"]}

  def input("subset") do
    left = related_filter(upto(2))

    right =
      pick([
        fn -> related_filter(upto(2)) end,
        fn -> related_filter(upto(3)) end,
        fn -> %{"and" => [left, related_filter(1)]} end,
        fn -> %{"or" => [left, related_filter(1)]} end,
        fn -> left end
      ]).()

    {left, right} = if chance(50), do: {left, right}, else: {right, left}
    %{"op" => "subset", "left" => left, "right" => right}
  end

  def input("combine"),
    do: %{"op" => "combine", "left" => related_filter(upto(3)), "right" => related_filter(upto(3))}

  def input("get_filter") do
    if chance(50) do
      id = pick([uuid(), "x", nil, 1, %{"m" => [[%{"a" => "id"}, uuid()]]}, %{"kw" => [["id", uuid()]]}, %{"m" => [["id", uuid()]]}, %{"m" => []}, %{"m" => [[%{"a" => "name"}, "x"]]}, %{"kw" => [["name", "x"], ["id", "x"]]}, %{"m" => [[%{"a" => "name"}, nil]]}, %{"record" => ["Owner", %{"id" => uuid(), "name" => "x"}]}])
      %{"op" => "get_filter", "resource" => "Owner", "id" => id}
    else
      id = pick([1, nil, %{"m" => [["a", pick([1, "1", "x"])], ["b", literal(:str)]]}, %{"kw" => [["a", 1], ["b", "x"]]}, %{"m" => [["a", "2"], ["b", "x"]]}, %{"kw" => [["a", 1]]}, %{"record" => ["Compound", %{"a" => 1, "b" => "x"}]}])
      %{"op" => "get_filter", "resource" => "Compound", "id" => id}
    end
  end

  def input("sort") do
    names = ~w(str int date dur map meta tags ci shout glue plus child_count child_name hidden whisper unsortable nope parent owner children double
               parent.str owner.name owner.greeting children.str parent.nope nope.str parent.parent.int parent.child_count owner.private keeper.name friends.name)

    orders = ~w(asc desc asc_nils_last asc_nils_first desc_nils_first desc_nils_last nope)
    string = fn -> pick(["", "", "-", "+", "++", "--", " "]) <> pick(names) end

    item = fn ->
      name = pick(names)

      pick([
        fn -> string.() end,
        fn -> %{"a" => name} end,
        fn -> %{"t" => [%{"a" => name}, %{"a" => pick(orders)}]} end,
        fn -> %{"t" => [name, %{"a" => pick(orders)}]} end,
        fn -> %{"t" => [name, pick(orders)]} end,
        fn -> %{"t" => [%{"a" => "glue"}, %{"t" => [%{"m" => [[%{"a" => "by"}, literal(:str)]]}, %{"a" => pick(orders)}]}]} end,
        fn -> %{"t" => [%{"a" => "plus"}, %{"t" => [%{"m" => [[pick(["n", %{"a" => "n"}]), literal(:int)]]}, %{"a" => pick(orders)}]}]} end,
        fn -> %{"t" => [%{"a" => "glue"}, %{"t" => [%{"a" => pick(orders)}, %{"m" => [[%{"a" => "by"}, "x"]]}]}]} end
      ]).()
    end

    sort =
      pick([
        fn -> Enum.map_join(1..(upto(2) + 1), pick([",", ", "]), fn _ -> string.() end) end,
        fn -> for(_ <- 1..(upto(2) + 1), do: item.()) end,
        fn -> %{"a" => pick(names)} end,
        fn -> %{"kw" => [[pick(Enum.reject(names, &(&1 =~ "."))), %{"a" => pick(orders)}]]} end,
        fn -> pick(["", [], ",", "str,", 1]) end
      ]).()

    %{"op" => "sort", "sort" => sort, "public" => chance(75)}
  end

  def input("solve"), do: %{"op" => "solve", "formula" => formula(5, pick([2, 3, 4, 5, 6]))}
  def input("scenarios"), do: %{"op" => "scenarios", "formula" => formula(4, pick([2, 3, 4]))}

  defp formula(depth, variables) do
    case if(depth == 0, do: 1, else: :rand.uniform(10)) do
      n when n <= 2 -> if chance(4), do: chance(50), else: :rand.uniform(variables)
      n when n <= 4 -> ["not", formula(depth - 1, variables)]
      n when n <= 7 -> ["and", formula(depth - 1, variables), formula(depth - 1, variables)]
      _ -> ["or", formula(depth - 1, variables), formula(depth - 1, variables)]
    end
  end

  defp operands(name) do
    case name do
      n when n in ~w(== != < <= > >=) -> (fn t -> {t, t} end).(pick([:map, :strs | @scalars]))
      "in" -> pick([{:str, :strs}, {:int, :ints}, {:atm, :atms}])
      "is_nil" -> {:any, :bool}
      "has" -> pick([{:strs, :str}, {:ints, :int}])
      "overlaps" -> pick([{:strs, :strs}, {:ints, :ints}])
      "<>" -> {pick([:str, :ci]), pick([:str, :ci, :int])}
      n when n in ~w(&& ||) -> {pick(@scalars), pick(@scalars)}
      "*" -> pick([{:int, :int}, {:dec, :int}, {:flt, :dec}, {:dur, :int}, {:int, :dur}, {:flt, :flt}])
      "/" -> {pick([:int, :flt, :dec]), pick([:int, :flt, :dec])}
      _ -> pick([{:int, :int}, {:int, :flt}, {:dec, :int}, {:flt, :dec}, {:dec, :dec}, {:date, :dur}, {:dt, :dur}, {:ndt, :dur}, {:time, :dur}, {:dur, :dur}, {:dur, :date}, {:date, :date}, {:dt, :dt}, {:time, :time}, {:date, :int}])
    end
  end

  @weights [
    {8, "hydrate"}, {10, "eval"}, {10, "apply"}, {4, "types"}, {3, "fill"}, {12, "parse"},
    {4, "inspect"}, {8, "subset"}, {4, "combine"}, {1, "get_filter"}, {4, "sort"}, {2, "solve"}, {1, "scenarios"}
  ]

  def run([seed, count, output | ops]) do
    :rand.seed(:exsss, {String.to_integer(seed), 0, 0})

    ops =
      case ops do
        [ops] -> ops |> String.split(",") |> Enum.map(&{1, &1})
        [] -> @weights
      end

    records = for _ <- 0..19, do: ["Thing", record(2)]
    inputs = for _ <- 1..String.to_integer(count), do: ops |> weighted() |> input()
    lines = [%{"op" => "records", "records" => records} | inputs]
    File.write!(output, Enum.map(lines, &[JSON.encode!(&1), "\n"]))
  end
end

Diff.Generate.run(System.argv())
