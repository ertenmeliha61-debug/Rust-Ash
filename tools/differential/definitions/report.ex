# Defines modules one after the other, and collects what the original has to say about them.
defmodule Report do
  @doc """
  Defines every module of a file. Returns `{name, kind, result}` for resources and domains, where the
  result is an error, or what the verifiers found.
  """
  def file(path) do
    Code.put_compiler_option(:ignore_module_conflict, true)
    modules = path |> File.read!() |> Code.string_to_quoted!() |> ToRust.modules()
    # Tests themselves
    modules = Enum.reject(modules, &List.keymember?(&1.uses, ExUnit.Case, 0))

    # Spark keeps its state in the process, also after an error
    defined = Enum.map(modules, fn module -> {module, isolated(fn -> define(module, path) end)} end)

    for {%{name: name} = module, result} <- defined, kind = ToRust.kind(module), kind in [:resource, :domain] do
      {name, kind, isolated(fn -> with({:ok, warnings} <- result, do: verify(name, kind, warnings)) end)}
    end
  end

  defp isolated(function), do: function |> Task.async() |> Task.await(:infinity)

  defp define(module, path) do
    aliases = for {short, full} <- module.aliases, Module.concat([short]) != full, do: {:alias, [], [full, [as: {:__aliases__, [alias: false], [short]}]]}
    ast = {:defmodule, [], [module.name, [do: {:__block__, [], aliases ++ module.imports ++ module.body}]]}
    Application.put_env(:ash, :verifying, module.name)

    {result, diagnostics} =
      Code.with_diagnostics(fn ->
        try do
          Code.eval_quoted(ast, [], file: path)
          :ok
        rescue
          error -> {:error, error(error, module.name)}
        end
      end)

    logged = for %{severity: :error, message: message} <- diagnostics, do: message

    case result do
      :ok -> {:ok, transformer_warnings(diagnostics)}
      # Errors in expressions of the definition are only logged
      {:error, [module, path, message]} -> {:error, [module, path, if(message =~ "errors have been logged", do: Enum.join(logged, "\n"), else: message)]}
    end
  end

  # The compiler also runs the verifiers, whose warnings are collected later
  defp transformer_warnings(diagnostics) do
    for %{message: "[" <> _ = message} <- diagnostics, message =~ "It is not necessary to allow nil inputs", do: clean(message)
  end

  defp verify(module, kind, warnings) do
    dsl = module.spark_dsl_config()
    parent = if kind == :resource, do: Ash.Resource, else: Ash.Domain

    results =
      for verifier <- module |> Spark.extensions() |> Enum.flat_map(& &1.verifiers()) |> Enum.uniq() do
        {result, diagnostics} =
          Code.with_diagnostics(fn ->
            try do
              verifier.verify(dsl)
            rescue
              error -> {:error, error}
            end
          end)

        own = Enum.map(diagnostics, & &1.message)

        case result do
          {:error, errors} -> {errors |> List.wrap() |> Enum.map(&error(&1, module)), own}
          {:warn, warnings} -> {[], own ++ (warnings |> List.wrap() |> Enum.map(fn {message, _} -> message; message -> message end))}
          _ -> {[], own}
        end
      end

    {_, diagnostics} = Code.with_diagnostics(fn -> parent.verify(module, module.persisted(:opts, []) || []) end)
    found = Enum.flat_map(results, &elem(&1, 1)) ++ Enum.map(diagnostics, & &1.message)

    %{
      "errors" => Enum.flat_map(results, &elem(&1, 0)),
      "warnings" => warnings ++ (found |> Enum.map(&clean/1) |> Enum.flat_map(&without_hooks/1))
    }
  end

  # In the port these do not prevent atomic updates, as documented
  @hooks ["Ash.Resource.Change.AfterAction", "Ash.Resource.Change.AfterTransaction"]
  defp without_hooks(warning) do
    with [_, names] <- Regex.run(~r/because the changes `\[(.*?)\]` cannot/, warning) do
      case String.split(names, ", ") -- (@hooks ++ @hooks ++ @hooks) do
        [] -> []
        rest -> [String.replace(warning, names, Enum.join(rest, ", "))]
      end
    else
      nil -> [warning]
    end
  end

  @doc "The parts of an error"
  def error(%Spark.Error.DslError{} = error, module) do
    message = if is_binary(error.message), do: error.message, else: if(is_exception(error.message), do: Exception.message(error.message), else: inspect(error.message))
    message = clean(message)

    # Problems of interfaces have their path in the message
    case {error.path, Regex.run(~r/^code_interface -> (\S+):\n  /, message)} do
      {[], [prefix, name]} -> [inspect(error.module || module), ["code_interface", name], message |> String.replace_prefix(prefix, "") |> String.replace("\n" <> prefix, "\n")]
      _ -> [inspect(error.module || module), Enum.map(error.path || [], &path/1), message]
    end
  end

  def error(error, module) when is_binary(error), do: [inspect(module), [], clean(error)]
  def error(error, module), do: [inspect(module), [], clean(Exception.message(error))]

  defp path(item) when is_atom(item) or is_binary(item), do: item |> to_string() |> String.replace_prefix("Elixir.", "")
  defp path(item), do: inspect(item)

  # What is about Elixir, and how the port says it
  @wording [
    {"only works with Elixir calculations (module-based or function-based)", "only works with Rust calculations (type-based or function-based)"},
    {"convert this to an Elixir calculation module.", "convert this to a type that implements `Calculation`."},
    {"to `use Ash.Resource`. For example:\n\n    use Ash.Resource,\n      primary_read_warning?: false", "to the header of the resource."},
    {"2. Their `storage_type/1` callback returns", "2. Their `storage_type` returns"},
    {~r/add it to your config like so:\n+config :ash, :compatible_foreign_key_types,\n  \[\n    \{(.*), (.*)\}\n  \]/, "add `\\1` and `\\2` to `compatible_foreign_key_types` in the configuration."},
    {" If you are using `ash_postgres`,\nmake sure you have a version that includes through relationship support.", ""},
    {"has a through path.\n    Relationships", "has a through path.\nRelationships"},
    {"Ash.Policy.Authorizer was found in extensions, but not in `authorizers`.\nPlease add it to the `authorizers` list, *not* the `extensions` list,", "Policies were defined, but `PolicyAuthorizer` was not found in `authorizers`.\nPlease add it to the `authorizers` list,"},
    {"For example:\n\nuse Ash.Resource,\n  authorizers: [Ash.Policy.Authorizer]", "For example:\n\n    authorizers: [PolicyAuthorizer]"},
    {~r/Ash.Notifier.PubSub was found in extensions, but not in `notifiers` for (.*)\.\nPlease add it to the `notifiers` list, \*not\* the `extensions` list,/, "Publications were defined, but `PubSub` was not found in `notifiers` for \\1.\nPlease add it to the `notifiers` list,"},
    {"For example:\n\nuse Ash.Resource,\n  notifiers: [Ash.Notifier.PubSub]", "For example:\n\n    notifiers: [PubSub]"},
    {"with `for: Ash.Notifier.PubSub`", "with `for`"},
    {"add the `Ash.Policy.Authorizer` authorizer", "add the `PolicyAuthorizer` authorizer"},
    {"      # configure the relationship", "      // configure the relationship"}
  ]

  # Without stacktraces and the places of definitions
  defp clean(message) do
    message = Enum.reduce(@wording, message, fn {original, port}, message -> String.replace(message, original, port) end)

    message
    |> String.replace(~r/\n    (\(.*\) )?\S*\.exs?:\d+: .*/, "")
    |> String.replace("** (Spark.Options.ValidationError) ", "")
    |> String.replace(~r/ ?defined in [^ ]*:\d+:?( \(.*\))?/, "")
    # Code in hints
    |> String.replace(~r/ do\n/, " {\n")
    |> String.replace(~r/^( *)end$/m, "\\1}")
    |> String.replace(~r/ :\n  /, ":\n  ")
    |> String.trim()
  end
end
