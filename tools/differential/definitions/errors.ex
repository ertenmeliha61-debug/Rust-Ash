# Messages of all exceptions, for random fields, and of classes of them.
defmodule Errors do
  @hidden [:__struct__, :__exception__, :splode, :bread_crumbs, :vars, :path, :stacktrace, :class]
  # Made of structs that only exist in the original
  @skipped [Ash.Error.Forbidden.Policy, Ash.Error.Load.InvalidQuery]

  def cases(count, seed) do
    :rand.seed(:exsss, {seed, 7, 7})
    {:ok, modules} = :application.get_key(:ash, :modules)

    # `did_you_mean` is calculated
    kinds =
      for module <- modules, match?(["Ash", "Error", _, _ | _], Module.split(module)), module not in @skipped, Code.ensure_loaded?(module), function_exported?(module, :exception, 1) do
        {module, Map.keys(struct(module)) -- [:did_you_mean | @hidden]}
      end

    single = for {module, fields} <- Enum.sort(kinds), _ <- 1..max(1, if(fields == [], do: 1, else: count)), do: single(module, fields)
    classes = for _ <- 1..(count * 10), do: class(kinds)
    Enum.reject(single ++ classes, &is_nil/1)
  end

  defp pick(list), do: Enum.random(list)
  defp chance(percent), do: :rand.uniform(100) <= percent

  @required [Ash.Error.Changes.Required, Ash.Error.Query.Required]

  defp input(module, fields) do
    given = for field <- fields, field in [:type, :inputs] or module in @required or chance(80), do: {field, value(field, module)}
    vars = if chance(40), do: [vars: Enum.take_random([max: 5, min: "a", list: [1, 2]], 2)], else: []
    path = if chance(40), do: [path: pick([[:a], [:a, 1], ["b", 0, :c], [[:x, 1], :y]])], else: []
    crumbs = if chance(20), do: [bread_crumbs: pick([["Doing a"], ["Doing a", "Doing b"]])], else: []
    {module, given, vars ++ path ++ crumbs}
  end

  # Hints that show code, and the address for bugs of the original
  @wording [
    {~r/ at:\n\nhttps:\S+title=/, "."},
    {~r/ in `config.exs` or set (.*) \(at both compile time and run time\)/, " in the configuration or set \\1"},
    {"mix ash.codegen", "cargo ash codegen"},
    {":timer.seconds(60)", "60_000"},
    {"    @impl true\n    def temporal_safe?(_opts), do: true", "    fn temporal_safe(&self) -> bool {\n        true\n    }"},
    {~r/Move the logic into a module (\w+) that declares `temporal_safe\?\/1`.\n\nSee the .*\nhttps:.*/, "Move the logic into a \\1 that implements `temporal_safe`."}
  ]

  # The port has every bread crumb on its own line, says them once, and has fewer empty lines
  defp clean(text, errors) do
    if text =~ "while retrieving Exception.message/1", do: raise("no message")

    # Messages do not end with an empty line
    text =
      Enum.reduce(errors, text <> "\n", fn error, text ->
        message = Exception.message(%{error | bread_crumbs: []})
        if String.ends_with?(message, "\n"), do: String.replace(text, message <> "\n", String.trim_trailing(message, "\n") <> "\n"), else: text
      end)

    text = String.replace(text, inspect(Ash.Resource.Info.action(World.Author, :read)), ":read")
    text = String.replace(text, "\n  :the_trace.end/0", "")
    text = String.trim(text, "\n")
    text = Enum.reduce(@wording, text, fn {from, to}, text -> String.replace(text, from, to) end)
    text = Regex.replace(~r/^  (> (?:Doing|Outside).*)$/m, text, fn _, crumbs -> crumbs |> String.split(~r/(?=> (?:Doing|Outside))/, trim: true) |> Enum.map_join("\n", &"  #{&1}") end)
    text = Regex.replace(~r/(Bread Crumbs:\n(?:  > .*\n)+\n)\* \1/, text, "* \\1")
    Regex.replace(~r/(Bread Crumbs:\n(?:  > .*\n)+\n)\n/, text, "\\1")
  end

  # A line instead of the stack trace, which is removed from the text again
  @trace [{:the_trace, :end, 0, []}]
  defp exception({module, given, options}), do: module.exception(given ++ options ++ [stacktrace: @trace])

  defp encode({module, given, options}) do
    %{
      "error" => inspect(module),
      "fields" => Enum.map(given, fn {name, value} -> [to_string(name), Terms.encode(value)] end),
      "vars" => Enum.map(options[:vars] || [], fn {name, value} -> [to_string(name), Terms.encode(value)] end),
      "path" => Terms.encode(options[:path] || []),
      "bread_crumbs" => options[:bread_crumbs] || []
    }
  end

  # The most severe class is the first one, like in the descriptions. Here the order is that of a map
  @headers ["Forbidden Error", "Invalid Error", "Framework Error", "Unknown Error"]
  defp sort_classes(text) do
    {crumbs, classes} =
      case String.split(text, ~r/(?:^|\n\n)(?=(?:#{Enum.join(@headers, "|")})\n\n)/) do
        ["" | classes] -> {[], classes}
        ["Bread Crumbs" <> _ = crumbs | classes] -> {[crumbs], classes}
        classes -> {[], classes}
      end

    Enum.join(crumbs ++ Enum.sort_by(classes, fn text -> Enum.find_index(@headers, &String.starts_with?(text, &1)) end), "\n\n")
  end

  defp single(module, fields) do
    input = input(module, fields)
    error = exception(input)
    Map.put(encode(input), "message", clean(Exception.message(error), [error]))
  rescue
    # Some messages can not be made of every value
    _ -> nil
  end

  defp class(kinds) do
    inputs = for _ <- 1..:rand.uniform(5), {module, fields} = pick(kinds), do: input(module, fields)
    crumbs = if chance(40), do: [bread_crumbs: pick(["Doing it", ["Doing it", "Outside"]])], else: []
    error = Ash.Error.to_error_class(Enum.map(inputs, &exception/1), crumbs)

    %{
      "errors" => Enum.map(inputs, &encode/1),
      "bread_crumbs" => List.wrap(crumbs[:bread_crumbs]),
      "class" => inspect(error.__struct__),
      "message" => error |> Exception.message() |> clean(error.errors) |> sort_classes(),
      "descriptions" => clean(Ash.Error.error_descriptions(error), error.errors)
    }
  rescue
    _ -> nil
  end

  @resources [World.Author, World.Comment]
  @texts ["is invalid", "must be less than %{max}", "at least %{min}, not %{list} or %{max}", "with \"quotes\" and\nlines", "%{unknown}"]
  @values [nil, true, 5, -1.5, "text", "", :atom, [1, :two], [], [a: 1], {:a, 1}, Decimal.new("1.50"), ~D[2024-01-31], ~U[2024-01-31 10:00:00.123456Z], %{"a" => 1}, %{a: %{b: [1]}}]

  defp value(name, module) do
    case name do
      _ when name in [:message, :heading, :reason, :not_stream_reason, :not_atomic_reason, :not_atomic_batches_reason, :footer] -> pick([nil | @texts])
      _ when name in [:resource, :destination] -> pick(@resources)
      :domain -> World.Domain
      :action when module in [Ash.Error.Invalid.ActionRequiresPagination, Ash.Error.Invalid.NonStreamableAction] -> Ash.Resource.Info.action(World.Author, :read)
      :action -> pick([:create, :read, :by_age, :nothing])
      :fields -> pick([nil, [], :name, [:name], [:name, :age]])
      :field when module == Ash.Error.Query.InvalidFilterReference -> pick([:name, "name"])
      :field when module in @required -> pick([:name, :age])
      :field -> pick([nil, :name, "name", :nothing])
      :relationship -> pick([:comments, "nothing"])
      :attribute -> pick([:name, "nothing"])
      :identity -> pick([:unique_name, :nothing])
      :as_of -> pick([~D[2024-01-31], ~U[2024-01-31 10:00:00Z], :now])
      :type when module in [Ash.Error.Changes.Required, Ash.Error.Query.Required] -> pick([:attribute, :argument, :relationship])
      :type when module == Ash.Error.Query.AggregatesNotSupported -> pick([:aggregate, :query_aggregate, nil])
      :type when module in [Ash.Error.Unknown.InvalidCastedValue, Ash.Error.Unknown.InvalidStoredValue, Ash.Error.Query.UnsupportedPredicate] -> pick([Ash.Type.String, :string])
      :type when module == Ash.Error.Framework.NotTemporalSafe -> pick(["change", "validation", "preparation"])
      :type -> pick([:create, :read, :update, :destroy, :action])
      :types -> pick([[:read], [:create, :update]])
      :module -> World.Change
      :change -> World.Change
      :expectation -> pick([:read, :create])
      :action_type -> pick([:create, :update])
      :requested_strategies -> pick([[:atomic], [:atomic_batches, :stream]])
      :subject -> pick([Ash.Query, Ash.Changeset])
      :flag -> pick([:a_flag, :another_flag?])
      :name -> pick(["World.Author.read", "a name"])
      :timeout -> pick([5, 60_000])
      :count -> pick([2, 101])
      :at_least? -> pick([true, false, nil])
      :query -> nil
      :input -> pick([:nam, "nam", :agee, "nothing"])
      :inputs -> pick([[:name, "name", :age, "age"], []])
      :calculation -> pick([:shout, "shout", nil])
      :key -> pick([:after, :before, nil, "name"])
      :operator -> pick([:<>, "nothing"])
      :function -> pick([:nothing, "nothing"])
      :arity -> pick([nil, 1, 2])
      :could_be_calculation? -> pick([true, false, nil])
      :when -> pick([nil, "loading a relationship"])
      :load_path -> pick([nil, [], [:a], [:a, :b]])
      :primary_key -> pick([nil, %{id: "x"}, %{a: 1}, "abc", 5])
      :limit -> pick([-1, "a", nil])
      :offset -> pick([-1, "a"])
      :page -> pick([5, "a", [limit: "x"]])
      :sort -> pick([:name, "name", [name: :asc], [{"a", :desc}]])
      :order -> pick([:up, "down"])
      :load -> pick([:name, "nothing", [:a, b: [:c]]])
      :feature -> pick([:count, "sum"])
      :lock_type -> pick([:for_update, "FOR SHARE"])
      :filter -> pick([nil, [name: "x"], %{name: "x"}])
      :context -> pick([nil, :a, "in a"])
      :constraints -> pick([nil, [], [max: 5]])
      :error -> pick([nil, "went wrong", :failed, {:a, "b"}, [1]])
      :authorizer -> pick([World.Check, "World.Check"])
      :source -> pick([nil, "World.Author.read", :somewhere])
      :sortable_fields -> pick([nil, [:name]])
      _ when name in [:simple_equality?, :nil_check?, :for_bulk_update, :for_bulk_destroy, :explain, :required?] -> pick([true, false, nil])
      :has_value? -> true
      :private_vars -> nil
      :diff -> pick([nil, %{"a.ex" => "content"}])
      :option -> pick([:actor, :tenant])
      _ -> pick(@values)
    end
  end
end
