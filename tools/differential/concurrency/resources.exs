# The resources of the comparison, with the same names as in
# `crates/ash/tests/differential/concurrency/resources.rs`.
#
# All of them have the same attributes and actions. `Account` and `Entry` share a transaction group, `Stock`
# has another one, `Plain` has none, and `Vault` and `Item` are in Mnesia. The actions whose name starts with
# `act` run the operations of the scenario in their hooks.

defmodule Locks.Domain do
  use Ash.Domain, validate_config_inclusion?: false

  resources do
    allow_unregistered? true
  end
end

defmodule Locks.Hasty do
  use Ash.Domain, validate_config_inclusion?: false

  execution do
    timeout 50
  end

  resources do
    allow_unregistered? true
  end
end

defmodule Locks.Notifier do
  use Ash.Notifier

  def notify(%{resource: resource, action: action, data: data} = notification) do
    from = notification.metadata[:from]
    # Generic actions give their result here
    id = if is_struct(data), do: data.id
    entry = [Locks.Encode.name(resource), to_string(action && action.name), id]
    Locks.Worker.log("notified", if(from, do: entry ++ [from], else: entry))
  end
end

defmodule Locks.Program do
  @moduledoc "Runs the operations of the scenario in hooks."
  use Ash.Resource.Change

  alias Ash.Changeset
  alias Locks.Worker

  @impl true
  def change(changeset, _, _) do
    hooks = Worker.hooks(changeset.context)

    changeset
    |> each(hooks["before_transaction"], fn changeset, ops ->
      Changeset.before_transaction(changeset, fn changeset -> hook(ops, changeset, &{:error, &1}) end)
    end)
    |> each(hooks["around_transaction"], fn changeset, ops ->
      Changeset.around_transaction(changeset, fn changeset, callback ->
        with :ok <- Worker.run(ops["before"] || []) do
          result = callback.(changeset)
          with :ok <- Worker.run(ops["after"] || []), do: result
        end
      end)
    end)
    |> each(hooks["before_action"], fn changeset, ops ->
      Changeset.before_action(changeset, fn changeset ->
        changeset = result(changeset, ops)

        case hook(ops, changeset, &Changeset.add_error(changeset, &1)) do
          %{valid?: true} = changeset -> {changeset, sent(changeset, ops, "before_action")}
          changeset -> changeset
        end
      end)
    end)
    |> each(hooks["around_action"], fn changeset, ops ->
      Changeset.around_action(changeset, fn changeset, callback ->
        with :ok <- Worker.run(ops["before"] || []) do
          result = callback.(changeset)
          with :ok <- Worker.run(ops["after"] || []), do: result
        end
      end)
    end)
    |> each(hooks["after_action"], fn changeset, ops ->
      Changeset.after_action(changeset, fn changeset, record ->
        with :ok <- Worker.run(ops), do: with_notifications(record, sent(changeset, ops, "after_action"))
      end)
    end)
    |> each(hooks["after_transaction"], fn changeset, ops ->
      Changeset.after_transaction(changeset, fn changeset, result ->
        if aborted?(result) do
          result
        else
          Worker.log("after_transaction", Locks.Encode.result(result))

          case Worker.run(ops) do
            :ok -> if rescues?(ops), do: rescued(result, changeset), else: result
            error -> error
          end
        end
      end)
    end)
  end

  # Hooks that ask for it make a failed action succeed
  defp rescued({:error, _}, changeset), do: {:ok, struct(changeset.resource, id: 0, name: "rescued")}
  defp rescued(result, _), do: result

  # Mnesia ends a transaction with an exit, and this is what hooks see of one further out. ETS does not run
  # them at all.
  def aborted?({:error, error}), do: is_exception(error) and Exception.message(error) =~ "unknown error: [aborted: "
  def aborted?(_), do: false

  def rescues?(ops), do: Enum.any?(ops, &(&1["op"] == "rescue"))

  def each(subject, nil, _), do: subject
  def each(subject, hooks, add), do: Enum.reduce(hooks, subject, &add.(&2, &1))

  def hook(ops, subject, fail) do
    case Worker.run(ops) do
      :ok -> subject
      {:error, error} -> fail.(error)
    end
  end

  defp result(changeset, ops) do
    case Enum.find(ops, &(&1["op"] == "set_result")) do
      nil -> changeset
      %{"error" => true} -> Changeset.set_result(changeset, {:error, Worker.error("result")})
      _ -> Changeset.set_result(changeset, {:ok, struct(changeset.resource, id: 0, name: "result")})
    end
  end

  def with_notifications(result, []), do: {:ok, result}
  def with_notifications(result, sent), do: {:ok, result, sent}

  def sent(%{resource: resource, action: action}, ops, from) do
    for %{"op" => "notify"} <- ops do
      %Ash.Notifier.Notification{resource: resource, action: action, metadata: %{from: from}}
    end
  end
end

defmodule Locks.QueryProgram do
  @moduledoc "Like `Locks.Program`, for reads and generic actions."
  use Ash.Resource.Preparation

  alias Locks.{Program, Worker}

  @impl true
  def supports(_), do: [Ash.Query, Ash.ActionInput]

  @impl true
  def prepare(%module{} = subject, _, _) do
    hooks = Worker.hooks(subject.context)

    subject
    |> Program.each(hooks["before_transaction"], fn subject, ops ->
      module.before_transaction(subject, fn subject -> Program.hook(ops, subject, &{:error, &1}) end)
    end)
    |> Program.each(hooks["around_transaction"], fn subject, ops ->
      module.around_transaction(subject, fn subject, callback ->
        with :ok <- Worker.run(ops["before"] || []) do
          result = callback.(subject)
          with :ok <- Worker.run(ops["after"] || []), do: result
        end
      end)
    end)
    |> Program.each(hooks["before_action"], fn subject, ops ->
      module.before_action(subject, fn subject ->
        subject = result(subject, ops)

        case Program.hook(ops, subject, &module.add_error(subject, &1)) do
          %{valid?: true} = subject -> {subject, Program.sent(subject, ops, "before_action")}
          subject -> subject
        end
      end)
    end)
    |> Program.each(hooks["authorize_results"], fn subject, ops ->
      if module == Ash.Query do
        module.authorize_results(subject, fn _, records -> with :ok <- Worker.run(ops), do: {:ok, records} end)
      else
        subject
      end
    end)
    |> Program.each(hooks["after_action"], fn subject, ops ->
      module.after_action(subject, fn subject, result ->
        with :ok <- Worker.run(ops), do: Program.with_notifications(result, Program.sent(subject, ops, "after_action"))
      end)
    end)
    |> Program.each(hooks["after_transaction"], fn subject, ops ->
      module.after_transaction(subject, fn subject, result ->
        if Program.aborted?(result) do
          result
        else
          Worker.log("after_transaction", Locks.Encode.result(result))

          case Worker.run(ops) do
            :ok -> if Program.rescues?(ops), do: rescued(result, subject), else: result
            error -> error
          end
        end
      end)
    end)
  end

  defp rescued({:error, _}, %Ash.Query{resource: resource}), do: {:ok, [struct(resource, id: 0, name: "rescued")]}
  defp rescued({:error, _}, _), do: {:ok, 0}
  defp rescued(result, _), do: result

  defp result(%Ash.Query{} = query, ops) do
    case Enum.find(ops, &(&1["op"] == "set_result")) do
      nil -> query
      %{"error" => true} -> Ash.Query.set_result(query, {:error, Worker.error("result")})
      _ -> Ash.Query.set_result(query, {:ok, [struct(query.resource, id: 0, name: "result")]})
    end
  end

  defp result(input, _), do: input
end

defmodule Locks.Run do
  use Ash.Resource.Actions.Implementation

  @impl true
  def run(input, _, _) do
    ops = Locks.Worker.hooks(input.context)["run"] || []

    with :ok <- Locks.Worker.run(ops) do
      sent = Locks.Program.sent(input, ops, "run")
      if sent == [], do: {:ok, 7}, else: {:ok, 7, sent}
    end
  end
end

defmodule Locks.AddUnderLock do
  @moduledoc "Reads the record again with a lock, and adds to what it finds."
  use Ash.Resource.Change

  @impl true
  def change(changeset, _, _) do
    Ash.Changeset.before_action(changeset, fn changeset ->
      by = Ash.Changeset.get_argument(changeset, :by)
      Ash.Changeset.force_change_attribute(changeset, :n, changeset.data.n + by)
    end)
  end
end

defmodule Locks.Common do
  use Spark.Dsl.Fragment, of: Ash.Resource

  attributes do
    attribute :id, :integer, primary_key?: true, allow_nil?: false, public?: true, writable?: true
    attribute :name, :string, public?: true
    attribute :n, :integer, public?: true, default: 0
    attribute :version, :integer, public?: true, default: 1, allow_nil?: false
    attribute :ref, :integer, public?: true
  end

  actions do
    default_accept [:id, :name, :n, :ref]
    defaults [:read]

    read :tx do
      transaction? true
    end

    read :act_read do
      transaction? false
      prepare Locks.QueryProgram
    end

    read :act_read_tx do
      transaction? true
      prepare Locks.QueryProgram
    end

    read :act_read_hasty do
      timeout 50
      prepare Locks.QueryProgram
    end

    create :create do
      primary? true
    end

    create :act_create do
      change Locks.Program
    end

    update :update do
      primary? true
    end

    update :slow_update do
      require_atomic? false
      change fn changeset, _ -> changeset end
    end

    update :bump do
      argument :by, :integer, default: 1
      change atomic_update(:n, expr(n + ^arg(:by)))
    end

    update :slow_bump do
      require_atomic? false
      argument :by, :integer, default: 1
      change atomic_update(:n, expr(n + ^arg(:by)))
      change fn changeset, _ -> changeset end
    end

    update :locked_bump do
      require_atomic? false
      argument :by, :integer, default: 1
      change get_and_lock_for_update()
      change Locks.AddUnderLock
    end

    update :versioned do
      change optimistic_lock(:version)
    end

    update :slow_versioned do
      require_atomic? false
      change optimistic_lock(:version)
      change fn changeset, _ -> changeset end
    end

    update :act_update do
      require_atomic? false
      change Locks.Program
    end

    update :act_touching do
      require_atomic? false
      touches_resources [Locks.Stock]
      change Locks.Program
    end

    update :act_touching_item do
      require_atomic? false
      touches_resources [Locks.Item]
      change Locks.Program
    end

    destroy :destroy do
      primary? true
    end

    destroy :act_destroy do
      require_atomic? false
      change Locks.Program
    end

    action :act_run, :integer do
      transaction? false
      prepare Locks.QueryProgram
      run Locks.Run
    end

    action :act_run_tx, :integer do
      transaction? true
      prepare Locks.QueryProgram
      run Locks.Run
    end
  end
end

defmodule Locks.Account do
  use Ash.Resource, domain: Locks.Domain, data_layer: Ash.DataLayer.Ets, fragments: [Locks.Common], simple_notifiers: [Locks.Notifier]

  ets do
    transaction_group :bank
  end

  identities do
    identity :by_name, [:name]
  end
end

defmodule Locks.Entry do
  use Ash.Resource, domain: Locks.Domain, data_layer: Ash.DataLayer.Ets, fragments: [Locks.Common], simple_notifiers: [Locks.Notifier]

  ets do
    transaction_group :bank
  end

  identities do
    identity :by_name, [:name]
  end
end

defmodule Locks.Stock do
  use Ash.Resource, domain: Locks.Domain, data_layer: Ash.DataLayer.Ets, fragments: [Locks.Common], simple_notifiers: [Locks.Notifier]

  ets do
    transaction_group :shop
  end

  identities do
    identity :by_name, [:name]
  end
end

defmodule Locks.Plain do
  use Ash.Resource, domain: Locks.Domain, data_layer: Ash.DataLayer.Ets, fragments: [Locks.Common], simple_notifiers: [Locks.Notifier]

  identities do
    identity :by_name, [:name], pre_check_with: Locks.Domain
  end
end

defmodule Locks.Vault do
  use Ash.Resource, domain: Locks.Domain, data_layer: Ash.DataLayer.Mnesia, fragments: [Locks.Common], simple_notifiers: [Locks.Notifier]

  identities do
    identity :by_name, [:name], pre_check_with: Locks.Domain
  end
end

defmodule Locks.Item do
  use Ash.Resource, domain: Locks.Domain, data_layer: Ash.DataLayer.Mnesia, fragments: [Locks.Common], simple_notifiers: [Locks.Notifier]

  identities do
    identity :by_name, [:name], pre_check_with: Locks.Domain
  end
end
