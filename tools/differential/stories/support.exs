# What the worlds are made of. The counterpart of `support.rs`, next to the test.

defmodule Q.Support.Fun do

  # What a record of `Org` stands for
  def org_to_tenant(%{id: id}, resource) do
    if Ash.Resource.Info.multitenancy_strategy(resource) == :context, do: "t#{id}", else: id
  end

  def parse_owner(tenant), do: "o#{tenant}"

  def owner_to_tenant("o" <> tenant) do
    case Integer.parse(tenant) do
      {id, ""} -> id
      _ -> tenant
    end
  end

  def owner_to_tenant(_), do: nil

  def tenant_name(%{id: id}), do: "org #{id}"
  def tenant_name(nil), do: nil
  def tenant_name(tenant), do: "#{tenant}"

  def after_hook(_changeset, record, _context), do: {:ok, record}
end

defmodule Q.Support.SeenAsOf do
  @moduledoc "What time a calculation in Elixir is asked for."
  use Ash.Resource.Calculation

  @impl true
  def calculate(records, _, context),
    do: Enum.map(records, fn _ -> context.source_context[:shared][:as_of] end)
end

defmodule Q.Support.Touch do
  use Ash.Resource.Change

  @impl true
  def temporal_safe?(opts), do: opts[:safe]

  @impl true
  def change(changeset, _, _), do: changeset

  @impl true
  def atomic(_, _, _), do: :ok
end

defmodule Q.Support.Check do
  use Ash.Resource.Validation

  @impl true
  def temporal_safe?(opts), do: opts[:safe]

  @impl true
  def validate(_, _, _), do: :ok
end

defmodule Q.Support.Seen do
  @moduledoc "Notes what time a query or action is about."
  use Ash.Resource.Preparation

  @impl true
  def supports(_), do: [Ash.Query, Ash.ActionInput]

  @impl true
  def temporal_safe?(opts), do: opts[:safe]

  @impl true
  def prepare(subject, _, _) do
    Process.put(:seen, Process.get(:seen, []) ++ [[subject.as_of, subject.context[:shared][:as_of]]])
    subject
  end
end

defmodule Q.Support.Reveal do
  @moduledoc "What an action knows of the time."
  use Ash.Resource.Actions.Implementation

  @impl true
  def run(input, _, context), do: {:ok, [input.as_of, context.as_of, input.context[:shared][:as_of]]}
end

defmodule Q.Support.SeenTenant do
  @moduledoc "What tenant a calculation in Elixir is asked for."
  use Ash.Resource.Calculation

  @impl true
  def calculate(records, _, context),
    do: Enum.map(records, fn _ -> Q.Support.Fun.tenant_name(context.tenant) end)
end

defmodule Q.Support.RevealTenant do
  use Ash.Resource.Actions.Implementation

  @impl true
  def run(input, _, context),
    do: {:ok, Enum.map([input.tenant, input.to_tenant, context.tenant], &Q.Support.Fun.tenant_name/1)}
end

defmodule Q.Support.Upper do
  @moduledoc "Loads a field, and writes it in capitals."
  use Ash.Resource.Calculation

  @impl true
  def load(_, opts, _), do: [opts[:field]]

  @impl true
  def calculate(records, opts, _) do
    Enum.map(records, fn record ->
      case Map.get(record, opts[:field]) do
        text when is_binary(text) -> String.upcase(text)
        _ -> nil
      end
    end)
  end
end

defmodule Q.Support.Path do
  @moduledoc "Loads something on a value, and returns it."
  use Ash.Resource.Calculation

  @impl true
  def load(_, opts, _), do: nested(opts[:path])

  defp nested([last]), do: [last]
  defp nested([name | rest]), do: [{name, nested(rest)}]

  @impl true
  def calculate(records, opts, _), do: Enum.map(records, &get(&1, opts[:path]))

  defp get(value, []), do: value
  defp get(nil, _), do: nil
  defp get(list, path) when is_list(list), do: Enum.map(list, &get(&1, path))
  defp get(%Ash.Union{type: type, value: value}, [type | rest]), do: get(value, rest)
  defp get(%Ash.Union{}, _), do: nil
  defp get(value, [name | rest]), do: value |> Map.get(name) |> get(rest)
end

defmodule Q.Support.Find do
  @moduledoc "Returns records, and values that contain them."
  use Ash.Resource.Calculation

  @impl true
  def load(_, opts, _), do: if(opts[:kind] == :boss, do: [:boss_id], else: [:owner_id, :part])

  @impl true
  def calculate(records, opts, context) do
    Enum.map(records, fn record ->
      case opts[:kind] do
        :boss -> owner(record.boss_id, context)
        :one -> owner(record.owner_id, context)
        :many -> [owner(record.owner_id, context), owner(1, context)] |> Enum.reject(&is_nil/1)
        :map -> %{owner: owner(record.owner_id, context), part: part(record)}
        :union -> union(record, context)
      end
    end)
  end

  defp union(record, context) do
    case rem(record.id, 3) do
      0 -> %Ash.Union{type: :owner, value: owner(record.owner_id, context)}
      1 -> record.part && %Ash.Union{type: :part, value: part(record)}
      2 -> %Ash.Union{type: :number, value: record.id}
    end
  end

  # Without what others have loaded on it
  defp part(%{part: nil}), do: nil
  defp part(%{part: part}), do: struct(Q.Loads.Part, Map.take(part, ~w(key name count owner_id screw kind)a))

  def owner(nil, _), do: nil

  def owner(id, context) do
    Q.Loads.Owner |> Ash.get!(id, error?: false, authorize?: false, tenant: context.tenant)
  end
end

defmodule Q.Support.FindOne do
  use Ash.Resource.Actions.Implementation

  @impl true
  def run(input, _, context), do: {:ok, Q.Support.Find.owner(input.arguments[:id], context)}
end

defmodule Q.Support.Wrap do
  @moduledoc "A type of our own that can load. A value knows who has loaded what."
  use Ash.Type

  @impl true
  def storage_type(_), do: :map

  @impl true
  def cast_input(nil, _), do: {:ok, nil}
  def cast_input(value, _) when is_integer(value), do: {:ok, %{value: value}}
  def cast_input(%{value: _} = value, _), do: {:ok, value}
  def cast_input(_, _), do: :error

  @impl true
  def cast_stored(value, constraints), do: cast_input(value, constraints)

  @impl true
  def dump_to_native(value, _), do: {:ok, value}

  @impl true
  def load(values, load, _, context) do
    if Enum.any?(names(load), &(&1 == :fail)) do
      {:error, Ash.Error.Query.InvalidLoad.exception(load: :fail)}
    else
      {:ok, Enum.map(values, fn value -> Enum.reduce(names(load), value, &Map.put(&2, &1, "#{&1} of #{value.value} for #{context[:actor][:id]}")) end)}
    end
  end

  defp names(load), do: load |> List.wrap() |> Enum.map(&if(is_tuple(&1), do: elem(&1, 0), else: &1))

  @impl true
  def loaded?(value, [name], _, _), do: Map.has_key?(value, name)
  def loaded?(_, _, _, _), do: false

  @impl true
  def merge_load(left, right, _, _), do: {:ok, Enum.uniq(List.wrap(left) ++ List.wrap(right))}

  @impl true
  def can_load?(_), do: true
end
