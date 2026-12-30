# mix run actions.exs <inputs.jsonl> <results.jsonl>
# Uses the types and constraints of every group for an attribute, arguments and a generic action, and
# writes what the actions do with the values.

Code.require_file("support.exs", __DIR__)

defmodule DiffTypes.Domain do
  use Ash.Domain, validate_config_inclusion?: false

  resources do
    allow_unregistered?(true)
  end
end

defmodule DiffTypes.Actions do
  import DiffTypes.Codec, only: [decode: 1, encode: 1, errors: 1]

  def group(%{"atoms" => atoms}, _) do
    Enum.each(atoms, &String.to_atom/1)
    nil
  end

  def group(%{"type" => type, "constraints" => constraints} = group, index) do
    case define(:"Elixir.DiffTypes.Thing#{index}", type(type), constraints) do
      {:ok, resource} ->
        case safe(fn -> Ash.create!(resource, %{}, action: :create) end) do
          # ETS can not write `nil` for nested lists.
          %{raise: _} ->
            %{unusable: true}

          first ->
            {results, _} = Enum.map_reduce(group["values"] || [], first, &value(resource, decode(&1), &2))
            %{values: results}
        end

      :error ->
        %{invalid: true}
    end
  end

  def group(_, _), do: %{invalid: true}

  defp type(["array", inner]), do: {:array, type(inner)}
  defp type(<<first, _::binary>> = name) when first in ?a..?z, do: String.to_atom(name)
  defp type(name), do: Module.concat(DiffTypes, name)

  defp define(name, type, constraints) do
    constraints = if constraints == [], do: [], else: decode(constraints)

    contents =
      quote do
        use Ash.Resource,
          domain: DiffTypes.Domain,
          validate_domain_inclusion?: false,
          data_layer: Ash.DataLayer.Ets

        ets do
          private?(true)
        end

        attributes do
          uuid_primary_key(:id)

          attribute :value, unquote(Macro.escape(type)) do
            public?(true)
            constraints(unquote(Macro.escape(constraints)))
          end
        end

        actions do
          default_accept([:value])
          defaults([:read, :create, :update])

          create :from_argument do
            accept([])
            argument(:given, unquote(Macro.escape(type)), constraints: unquote(Macro.escape(constraints)))
            change(set_attribute(:value, arg(:given)))
          end

          update :one_by_one do
            require_atomic?(false)
          end

          action :echo, unquote(Macro.escape(type)) do
            constraints(unquote(Macro.escape(constraints)))
            allow_nil?(true)
            argument(:given, unquote(Macro.escape(type)), constraints: unquote(Macro.escape(constraints)))
            run(fn input, _ -> {:ok, input.arguments[:given]} end)
          end
        end
      end

    Module.create(name, contents, Macro.Env.location(__ENV__))
    {:ok, name}
  rescue
    _ -> :error
  end

  # Creates a record, and updates the last one that worked.
  defp value(resource, value, previous) do
    created = safe(fn -> Ash.create(resource, %{value: value}, action: :create) end)

    stored =
      with {:ok, record} <- created do
        safe(fn -> Ash.get(resource, record.id) end)
      end

    results = %{
      create: result(created),
      stored: result(stored),
      argument: result(safe(fn -> Ash.create(resource, %{given: value}, action: :from_argument) end)),
      update: safe(fn -> update(previous, value) end),
      atomic: safe(fn -> atomic(resource, previous, value) end),
      echo:
        safe(fn -> resource |> Ash.ActionInput.for_action(:echo, %{given: value}) |> Ash.run_action() end)
        |> result()
    }

    results = if results.stored == results.create, do: Map.delete(results, :stored), else: results

    previous =
      if match?({:ok, %{value: value}} when not is_nil(value), stored), do: elem(stored, 1), else: previous

    {results, previous}
  end

  defp update(record, value) do
    changeset = Ash.Changeset.for_update(record, :one_by_one, %{value: value})

    %{
      changed: Ash.Changeset.changing_attribute?(changeset, :value),
      result: changeset |> Ash.update() |> result()
    }
  end

  defp atomic(resource, record, value) do
    result =
      resource
      |> Ash.Query.filter_input(%{id: record.id})
      |> Ash.bulk_update(:update, %{value: value},
        strategy: :atomic,
        return_records?: true,
        return_errors?: true
      )

    case result do
      %{status: :success, records: [record]} -> result({:ok, record})
      %{errors: errors} -> %{error: errors |> List.wrap() |> Enum.flat_map(&full/1)}
    end
  after
    # Puts the old value back, unless it was not valid.
    safe(fn -> Ash.Seed.update!(record, %{value: record.value}) end)
  end

  defp result({:ok, %{__struct__: module, value: value} = record}) when is_map_key(record, :__meta__) do
    if module |> Module.split() |> List.last() |> String.starts_with?("Thing"),
      do: encode(value),
      else: encode(record)
  end

  defp result({:ok, value}), do: encode(value)

  defp result({:error, error}) do
    class = error.__struct__ |> Module.split() |> List.last()
    %{error: full(error), class: class}
  end

  defp result(raised), do: raised

  defp full(%{errors: errors}), do: Enum.flat_map(errors, &errors/1)
  defp full(error), do: errors(error)

  defp safe(fun) do
    fun.()
  rescue
    error -> %{raise: error.__struct__ |> inspect()}
  catch
    kind, _ -> %{raise: to_string(kind)}
  end
end

[inputs, results] = System.argv()
Logger.configure(level: :error)

# Maps in a defined order, and no lists of numbers as text.
Inspect.Opts.default_inspect_fun(fn term, opts ->
  Inspect.inspect(term, %{opts | charlists: :as_lists, limit: :infinity, custom_options: [sort_maps: true]})
end)

Code.compiler_options(ignore_module_conflict: true)

lines =
  inputs
  |> File.stream!()
  |> Stream.with_index()
  |> Task.async_stream(
    fn {line, index} -> line |> Jason.decode!() |> DiffTypes.Actions.group(index) |> Jason.encode!() end,
    timeout: :infinity,
    max_concurrency: 4
  )
  |> Enum.map(fn {:ok, line} -> line end)

File.write!(results, lines |> tl() |> Enum.map(&[&1, "\n"]))
