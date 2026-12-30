# What the scripts have in common.

defmodule Support do
  # Reactor documents that steps are undone in the reverse order of their completion, but does it in
  # the order of their completion. The port does what is documented, so everything else can only be
  # compared after changing that line.
  def prepare(names \\ Enum.map(1..60, &name("s", &1))) do
    Code.put_compiler_option(:ignore_module_conflict, true)
    patch("executor.ex", &String.replace(&1, "Enum.reverse(reactor.undo)", "reactor.undo"))

    # The messages of two errors fail because of fields that do not exist
    patch("error/invalid/undo_retries_exceeded.ex", &String.replace(&1, "error.step.name", "error.step"))

    patch("error/invalid/argument_subpath_error.ex", fn source ->
      source
      |> String.replace("error.argument.subpath", "error.argument.source.sub_path")
      |> String.replace("\#{error.reason}.", "\#{error.message}")
      |> String.replace(~r/\n\n    ## `step`:.*?    \"\"\"\n/s, "\n    \"\"\"\n")
    end)

    Inspect.Opts.default_inspect_fun(&Inspect.inspect(&1, %{&2 | charlists: :as_lists}))
    Logger.configure(level: :none)
    # Steps that are ready at the same time start in the order of their atoms, which are numbered when
    # the runtime sees them for the first time.
    Enum.each(names, &String.to_atom/1)
  end

  defp patch(file, change) do
    path = "deps/reactor/lib/reactor/#{file}"
    source = File.read!(path)
    patched = change.(source)
    if patched == source, do: raise("nothing to patch in #{path}")
    Code.compile_string(patched, path)
  end

  def name(prefix, n), do: prefix <> String.pad_leading(to_string(n), 2, "0")

  # Gives the steps names in the order of the source, in place of the ones that start with an `@`.
  def rename(spec, prefix) do
    names = spec["steps"] |> names() |> Enum.with_index(1) |> Map.new(fn {old, n} -> {old, name(prefix, n)} end)
    replace(spec, names)
  end

  defp names(steps), do: Enum.flat_map(steps, &[&1["name"] | names(&1["steps"] || [])])
  defp replace(term, names) when is_map(term), do: Map.new(term, fn {k, v} -> {k, replace(v, names)} end)
  defp replace(term, names) when is_list(term), do: Enum.map(term, &replace(&1, names))
  defp replace(term, names) when is_binary(term), do: Map.get(names, term, term)
  defp replace(term, _), do: term

  # The test as the other side reads it, with what happens here.
  def recorded(test, run) do
    test = test |> Jason.encode!() |> Jason.decode!()
    Map.put(test, "expected", run.(test))
  end

  # `<seed> <count> <file> [<bytes>]`
  def arguments do
    [seed, count, file | limit] = System.argv()
    :rand.seed(:exsss, String.to_integer(seed))
    {String.to_integer(count), file, if(limit == [], do: :infinity, else: String.to_integer(hd(limit)))}
  end

  # With a limit in bytes, only tests are kept that show something that the ones before them did not.
  def write(file, tests, more \\ %{}, limit \\ :infinity) do
    lines = tests |> select(limit) |> Enum.map(&Jason.encode!/1)
    more = Enum.map_join(more, "", fn {key, value} -> ~s("#{key}": #{Jason.encode!(value)},\n) end)
    File.write!(file, ~s({#{more}"cases": [\n#{Enum.join(lines, ",\n")}\n]}\n))
    IO.puts("#{length(lines)} cases")
  end

  defp select(tests, :infinity), do: tests

  defp select(tests, limit) do
    {selected, _, _} =
      Enum.reduce(tests, {[], MapSet.new(), 0}, fn test, {selected, seen, size} ->
        shown = MapSet.new(shown(test, ""))
        bytes = byte_size(Jason.encode!(test))

        if size + bytes <= limit and not MapSet.subset?(shown, seen) do
          {[test | selected], MapSet.union(seen, shown), size + bytes}
        else
          {selected, seen, size}
        end
      end)

    Enum.reverse(selected)
  end

  defp shown(map, _) when is_map(map), do: Enum.flat_map(map, fn {key, value} -> shown(value, key) end)
  defp shown(list, key) when is_list(list), do: Enum.flat_map(list, &shown(&1, key))
  defp shown(value, key), do: [key <> ": " <> (value |> inspect() |> String.replace(~r/\d+/, "9"))]

  def error(%RuntimeError{message: text}), do: error(text)
  # A bulk step without errors to return fails with the whole result
  def error(%Ash.BulkResult{errors: nil}), do: %{"text" => "hidden"}
  def error(%Ash.Error.Unknown.UnknownError{error: text}) when is_binary(text), do: error(text)

  def error([%{__exception__: true} | _] = errors), do: errors |> Ash.Error.to_error_class() |> error()

  # Errors that a type returned for a list of values, last one first
  def error([{:index, _} | _] = error), do: error([error])

  def error([[{_, _} | _] | _] = errors) do
    errors =
      for error <- Enum.reverse(errors) do
        fields = Keyword.take(error, [:field, :value]) ++ [message: error[:message] || "is invalid", path: [error[:index]], vars: error]
        Ash.Error.Changes.InvalidAttribute.exception(fields)
      end

    if length(errors) == 1, do: error(hd(errors)), else: error(errors)
  end

  # An error as data: its name, its fields that are comparable, and the errors inside of it.
  def error(error) when is_exception(error) do
    inner =
      cond do
        is_list(Map.get(error, :errors)) -> error.errors
        is_struct(Map.get(error, :error), Ash.BulkResult) and error.error.errors not in [nil, []] -> [Ash.Error.to_error_class(error.error.errors)]
        cause = Map.get(error, :error) -> [cause]
        true -> []
      end

    step = Map.get(error, :step)
    step = if is_map(step), do: Map.get(step, :name), else: step
    # Classes of errors have the name that Ash gives them
    name = String.replace(inspect(error.__struct__), ~r/^Reactor(\.Error\.\w+)$/, "Ash\\1")

    %{"error" => name, "errors" => Enum.map(inner, &error/1)}
    |> put("step", step && inspect(sort_inputs(step)))
    |> put("field", field(Map.get(error, :field)))
    # The path of a class is also in front of the paths of its errors
    |> put("path", if(name =~ ~r/^Ash\.Error\.\w+\./, do: Enum.map(List.wrap(Map.get(error, :path)), &to_string/1)))
    |> put("text", if(inner == [], do: clean(message(error))))
  end

  def error(text) when is_binary(text), do: %{"text" => text}
  def error(other), do: %{"text" => inspect(other)}

  # The keys of a map have no order of their own.
  defp sort_inputs({:__input__, step, keys}) when is_list(keys), do: {:__input__, step, Enum.sort(keys)}
  defp sort_inputs(name) when is_tuple(name), do: name |> Tuple.to_list() |> Enum.map(&sort_inputs/1) |> List.to_tuple()
  defp sort_inputs(name), do: name

  # The error itself, without what was going on when it happened.
  defp message(error), do: Exception.message(if(Map.has_key?(error, :bread_crumbs), do: %{error | bread_crumbs: []}, else: error))
  defp field(nil), do: nil
  defp field(field) when is_atom(field) or is_binary(field), do: to_string(field)
  defp field(field), do: inspect(field)
  defp put(map, _, nil), do: map
  defp put(map, _, []), do: map
  defp put(map, key, value), do: Map.put(map, key, value)

  # Without the dump of the step, and stacktraces. The order of valid inputs depends on hashes.
  def clean(text) do
    text =
      case String.split(text, "Valid Inputs:\n\n") do
        [start, inputs] -> start <> "Valid Inputs:\n\n" <> (inputs |> String.split("\n") |> Enum.sort() |> Enum.join("\n"))
        _ -> text
      end

    text
    |> String.replace("does not implement `atomic/3`", "does not implement `atomic`")
    # A policy whose checks did not decide is marked as if it had been filtered
    |> String.replace("Policy | 🔎:", "Policy | ⛔:")
    |> String.replace(~r/\{:_actor, (:\w+)\}/, "^actor(\\1)")
    |> String.replace(~r/\b(Steps)\.(?=[A-Z])/, "")
    |> String.replace(~r/## `(step|argument)`:\n\n.*$/m, "")
    |> String.replace("** (RuntimeError) ", "")
    |> String.replace(~r/^  \(.*\) .*:\d+: .*\n?/m, "")
    |> String.replace(~r/^  .*\.exs?:\d+: .*\n?/m, "")
    |> String.replace(~r/^  :\w+\..*\n?/m, "")
    |> String.replace(~r/\n\s*\n(\s*\n)*/, "\n\n")
    |> String.replace(~r/[ \t]+$/m, "")
    |> String.trim()
  end
end
