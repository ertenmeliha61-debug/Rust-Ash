# What the resources of the comparison are made of: changes, validations and so on that log what
# happens, with the same names as in `crates/ash/tests/differential/writes/support.rs`.

defmodule Diff.State do
  @moduledoc "The log and the counter of the running scenario."
  def start do
    :ets.new(:diff_state, [:named_table, :public, :ordered_set])
    reset(1)
  end

  def reset(next_id) do
    :ets.delete_all_objects(:diff_state)
    :ets.insert(:diff_state, {:next_id, next_id})
  end

  def set_next_id(next_id), do: :ets.insert(:diff_state, {:next_id, next_id})
  def next_id, do: :ets.update_counter(:diff_state, :next_id, 1) - 1

  def log(entry) do
    position = :ets.update_counter(:diff_state, :position, 1, {:position, 0})
    :ets.insert(:diff_state, {{:log, position}, entry})
    :ok
  end

  def take_log do
    entries = :ets.match(:diff_state, {{:log, :_}, :"$1"}) |> List.flatten() |> Enum.map(& &1)
    :ets.match_delete(:diff_state, {{:log, :_}, :_})
    entries
  end
end

defmodule Diff.Entry do
  @moduledoc "An entry of the log. Wrapped, so that lists of them can be flattened."
  defstruct [:value]
end

defmodule Diff.Fun do
  @moduledoc "Functions that the definitions refer to."
  def next_id, do: Diff.State.next_id()
  def upcase(nil), do: nil
  def upcase(value), do: String.upcase(to_string(value))
  def double(nil), do: nil
  def double(value), do: value * 2
  def fixed_name, do: "fixed"
  def seven, do: 7
  def touched, do: "touched"

  def log(parts), do: Diff.State.log(%Diff.Entry{value: parts})

  @doc "How a changeset is written to the log: its id, and whether it is valid."
  def id(%Ash.Changeset{} = changeset) do
    [key | _] = Ash.Resource.Info.primary_key(changeset.resource)

    id =
      case {Map.fetch(changeset.attributes, key), changeset.data} do
        {{:ok, id}, _} -> id
        {_, %Ash.Changeset.OriginalDataNotAvailable{}} -> "?"
        {_, data} -> Map.get(data, key)
      end

    if changeset.valid?, do: id, else: "#{if is_nil(id), do: "nil", else: id}!"
  end

  def id(%{} = record) do
    [key | _] = Ash.Resource.Info.primary_key(record.__struct__)
    Map.get(record, key)
  end

  @doc "Whether the scenario asks for this to fail."
  def fails?(%{context: %{spec: %{"fail" => %{} = fail}}} = changeset, what) do
    hits?(fail[what], id_of(changeset))
  end

  def fails?(_, _), do: false

  def notifies?(%{context: %{spec: %{"notify" => list}}}, what), do: what in list
  def notifies?(_, _), do: false
  def sets?(%{context: %{spec: %{"set" => list}}}, what), do: what in list
  def sets?(_, _), do: false

  def hits?(nil, _), do: false
  def hits?("all", _), do: true
  def hits?(ids, id), do: id in ids

  def id_of(changeset) do
    [key | _] = Ash.Resource.Info.primary_key(changeset.resource)

    case changeset.data do
      %Ash.Changeset.OriginalDataNotAvailable{} -> nil
      data -> Map.get(changeset.attributes, key) || Map.get(data, key)
    end
  end

  def notification(changeset, what) do
    Ash.Notifier.Notification.new(changeset.resource,
      action: changeset.action,
      metadata: %{from: what}
    )
  end

  def error(what) do
    Ash.Error.Changes.InvalidAttribute.exception(field: :name, message: what <> " failed")
  end

  # Callbacks of the builtin changes for hooks
  def on_before_action(changeset, _context) do
    log(["before_action()", id(changeset)])
    changeset
  end

  def on_after_action(changeset, record, _context) do
    log(["after_action()", id(record)])
    if fails?(changeset, "after_action()"), do: {:error, error("after_action()")}, else: {:ok, record}
  end

  def on_before_transaction(changeset, _context) do
    log(["before_transaction()", id(changeset)])
    changeset
  end

  def on_after_transaction(_changeset, result, _context) do
    log(["after_transaction()", elem(result, 0) == :ok])
    result
  end

  # Handled errors can go through this again without changing.
  def handle_error(changeset, error) do
    case error do
      %{field: :qty} -> :ignore
      %{field: :name} -> Ash.Error.Changes.Required.exception(field: :name, type: :argument, resource: changeset.resource)
      error -> error
    end
  end

  def atomics(nil), do: nil
end

defmodule Diff.Recorder do
  use Ash.Notifier

  def notify(notification) do
    Diff.State.log({:notification, notification})
    :ok
  end
end

defmodule Diff.OtherRecorder do
  use Ash.Notifier

  def notify(notification) do
    Diff.State.log({:other_notification, notification})
    :ok
  end
end

# ------------------------------------------------------------------------------------- changes

defmodule Diff.Single do
  use Ash.Resource.Change

  def change(changeset, opts, context) do
    Diff.Fun.log(["change", opts[:tag], Diff.Fun.id(changeset), context.bulk?])

    if Diff.Fun.fails?(changeset, "change"),
      do: Ash.Changeset.add_error(changeset, Diff.Fun.error("change")),
      else: changeset
  end
end

defmodule Diff.BatchCallbacks do
  @moduledoc "The callbacks that several changes share."
  def batch_change(changesets, opts, _context) do
    Diff.Fun.log(["batch_change", opts[:tag], Enum.map(changesets, &Diff.Fun.id/1)])

    Enum.map(changesets, fn changeset ->
      if Diff.Fun.fails?(changeset, "batch_change"),
        do: Ash.Changeset.add_error(changeset, Diff.Fun.error("batch_change")),
        else: changeset
    end)
  end

  def before_batch(changesets, opts, _context) do
    if changesets != [], do: Diff.Fun.log(["before_batch", opts[:tag], Enum.map(changesets, &Diff.Fun.id/1)])

    Enum.flat_map(changesets, fn changeset ->
      changeset =
        if Diff.Fun.sets?(changeset, "before_batch"),
          do: Ash.Changeset.force_change_attribute(changeset, :internal, "before_batch"),
          else: changeset

      changeset =
        if Diff.Fun.fails?(changeset, "before_batch"),
          do: Ash.Changeset.add_error(changeset, Diff.Fun.error("before_batch")),
          else: changeset

      if Diff.Fun.notifies?(changeset, "before_batch"),
        do: [changeset, Diff.Fun.notification(changeset, "before_batch")],
        else: [changeset]
    end)
  end

  def after_batch(changesets_and_results, opts, _context) do
    # The original also calls this without any records, see `docs/porting.md`
    ids = Enum.map(changesets_and_results, fn {_, record} -> Diff.Fun.id(record) end)
    if ids != [], do: Diff.Fun.log(["after_batch", opts[:tag], ids])

    Enum.flat_map(changesets_and_results, fn {changeset, record} ->
      record =
        if Diff.Fun.sets?(changeset, "after_batch"),
          do: %{record | internal: "after_batch"},
          else: record

      result =
        if Diff.Fun.fails?(changeset, "after_batch"),
          do: {:error, Diff.Fun.error("after_batch")},
          else: {:ok, record}

      if Diff.Fun.notifies?(changeset, "after_batch"),
        do: [result, Diff.Fun.notification(changeset, "after_batch")],
        else: [result]
    end)
  end

  def atomic(changeset, opts, _context) do
    Diff.Fun.log(["atomic", opts[:tag], Diff.Fun.id(changeset)])
  end
end

defmodule Diff.Batch do
  use Ash.Resource.Change
  defdelegate batch_change(changesets, opts, context), to: Diff.BatchCallbacks
  defdelegate before_batch(changesets, opts, context), to: Diff.BatchCallbacks
  defdelegate after_batch(results, opts, context), to: Diff.BatchCallbacks
end

defmodule Diff.All do
  use Ash.Resource.Change
  defdelegate change(changeset, opts, context), to: Diff.Single
  defdelegate batch_change(changesets, opts, context), to: Diff.BatchCallbacks
  defdelegate before_batch(changesets, opts, context), to: Diff.BatchCallbacks
  defdelegate after_batch(results, opts, context), to: Diff.BatchCallbacks

  def atomic(changeset, opts, context) do
    Diff.BatchCallbacks.atomic(changeset, opts, context)
    :ok
  end
end

defmodule Diff.AfterBatch do
  @moduledoc "Only has an atomic form and `after_batch`."
  use Ash.Resource.Change
  defdelegate change(changeset, opts, context), to: Diff.Single
  defdelegate after_batch(results, opts, context), to: Diff.BatchCallbacks

  def atomic(changeset, opts, context) do
    Diff.BatchCallbacks.atomic(changeset, opts, context)
    {:ok, changeset}
  end
end

defmodule Diff.NoBatch do
  @moduledoc "Has batch callbacks, but does not want them."
  use Ash.Resource.Change
  defdelegate change(changeset, opts, context), to: Diff.Single
  defdelegate batch_change(changesets, opts, context), to: Diff.BatchCallbacks
  defdelegate before_batch(changesets, opts, context), to: Diff.BatchCallbacks
  defdelegate after_batch(results, opts, context), to: Diff.BatchCallbacks

  def batch_callbacks?(_, _, _), do: false

  def atomic(changeset, opts, context) do
    Diff.BatchCallbacks.atomic(changeset, opts, context)
    :ok
  end
end

defmodule Diff.Atomic do
  @moduledoc "Only has an atomic form."
  use Ash.Resource.Change

  def atomic(changeset, opts, context) do
    Diff.BatchCallbacks.atomic(changeset, opts, context)

    case opts[:tag] do
      "set" -> {:atomic, %{qty: expr(qty + 1)}}
      "both" -> [{:atomic_set, %{internal: expr("a" <> "b")}}, {:atomic, %{internal: expr("c")}}]
      "raw" -> {:atomic, %{qty: {:atomic, expr(3 + 4)}}}
      "error" -> {:error, Diff.Fun.error("atomic")}
      _ -> :ok
    end
  end
end

defmodule Diff.NotAtomic do
  use Ash.Resource.Change
  defdelegate change(changeset, opts, context), to: Diff.Single

  def atomic(changeset, opts, context) do
    Diff.BatchCallbacks.atomic(changeset, opts, context)
    {:not_atomic, "it says no"}
  end
end

defmodule Diff.Hooks do
  @moduledoc "Adds every kind of hook."
  use Ash.Resource.Change
  alias Ash.Changeset
  import Diff.Fun

  def change(changeset, opts, _) do
    log(["hooks", opts[:tag], id(changeset)])
    add(changeset, opts[:tag])
  end

  def add(changeset, tag) do
    changeset
    |> Changeset.around_transaction(fn changeset, callback ->
      log(["around_transaction start", tag, id(changeset)])
      result = callback.(changeset)
      log(["around_transaction end", tag, elem(result, 0) == :ok])
      result
    end)
    |> before_transaction(tag)
    |> before_action(tag)
    |> Changeset.around_action(fn changeset, callback ->
      log(["around_action start", tag, id(changeset)])
      result = callback.(changeset)
      # Errors of the data layer are thrown past this in a transaction, see `docs/porting.md`
      if elem(result, 0) == :ok, do: log(["around_action end", tag])
      result
    end)
    |> after_action(tag)
    |> after_transaction(tag)
  end

  def before_transaction(changeset, tag) do
    Changeset.before_transaction(changeset, fn changeset ->
      log(["before_transaction", tag, id(changeset)])

      if fails?(changeset, "before_transaction"),
        do: Changeset.add_error(changeset, error("before_transaction")),
        else: changeset
    end)
  end

  def before_action(changeset, tag) do
    Changeset.before_action(changeset, fn changeset ->
      log(["before_action", tag, id(changeset)])

      changeset =
        if sets?(changeset, "before_action"),
          do: Changeset.force_change_attribute(changeset, :internal, "before_action"),
          else: changeset

      cond do
        fails?(changeset, "before_action") ->
          Changeset.add_error(changeset, error("before_action"))

        notifies?(changeset, "before_action") ->
          {changeset, %{notifications: [notification(changeset, "before_action")]}}

        true ->
          changeset
      end
    end)
  end

  def after_action(changeset, tag) do
    Changeset.after_action(changeset, fn changeset, record ->
      log(["after_action", tag, id(record)])

      record =
        if sets?(changeset, "after_action"), do: %{record | internal: "after_action"}, else: record

      cond do
        fails?(changeset, "after_action") -> {:error, error("after_action")}
        notifies?(changeset, "after_action") -> {:ok, record, [notification(changeset, "after_action")]}
        true -> {:ok, record}
      end
    end)
  end

  def after_transaction(changeset, tag) do
    Changeset.after_transaction(changeset, fn changeset, result ->
      log(["after_transaction", tag, elem(result, 0) == :ok, id(changeset)])

      cond do
        fails?(changeset, "after_transaction") -> {:error, error("after_transaction")}
        sets?(changeset, "recover") and match?({:error, _}, result) -> recover(changeset)
        true -> result
      end
    end)
  end

  defp recover(%{data: %Ash.Changeset.OriginalDataNotAvailable{}} = changeset),
    do: {:ok, struct(changeset.resource, id: 0, name: "recovered")}

  defp recover(changeset), do: {:ok, %{changeset.data | name: "recovered"}}
end

defmodule Diff.LateHooks do
  @moduledoc "Hooks that atomic updates can have, too."
  use Ash.Resource.Change
  import Diff.Fun

  def change(changeset, opts, _) do
    log(["late hooks", opts[:tag], id(changeset)])

    changeset
    |> Diff.Hooks.after_action(opts[:tag])
    |> Diff.Hooks.after_transaction(opts[:tag])
  end

  def atomic(changeset, opts, context), do: {:ok, change(changeset, opts, context)}
end

defmodule Diff.EarlyHooks do
  @moduledoc "Hooks before the action, as the atomic form of a change."
  use Ash.Resource.Change
  import Diff.Fun

  def change(changeset, opts, _) do
    log(["early hooks", opts[:tag], id(changeset)])

    changeset
    |> Diff.Hooks.before_transaction(opts[:tag])
    |> Diff.Hooks.before_action(opts[:tag])
  end

  def atomic(changeset, opts, context), do: {:ok, change(changeset, opts, context)}
end

defmodule Diff.Manage do
  @moduledoc "Manages relationships as the scenario says."
  use Ash.Resource.Change

  def change(changeset, _, _) do
    changeset.context[:spec]["manage"]
    |> List.wrap()
    |> Enum.reduce(changeset, fn [name, value, opts], changeset ->
      Ash.Changeset.manage_relationship(changeset, name, value, opts)
    end)
  end
end

# --------------------------------------------------------------------------------- validations

defmodule Diff.Check do
  use Ash.Resource.Validation

  def validate(changeset, opts, _context) do
    Diff.Fun.log(["validate", opts[:tag], Diff.Fun.id(changeset)])

    if Diff.Fun.fails?(changeset, "validate"),
      do: {:error, field: :name, message: "validate failed for %{what}", what: opts[:tag]},
      else: :ok
  end
end

defmodule Diff.CheckBatch do
  use Ash.Resource.Validation
  defdelegate validate(changeset, opts, context), to: Diff.Check

  def batch_validate(changesets, opts, _context) do
    Diff.Fun.log(["batch_validate", opts[:tag], Enum.map(changesets, &Diff.Fun.id/1)])

    Enum.map(changesets, fn changeset ->
      if Diff.Fun.fails?(changeset, "batch_validate"),
        do: Ash.Changeset.add_error(changeset, Diff.Fun.error("batch_validate")),
        else: changeset
    end)
  end

  def atomic(changeset, opts, _context) do
    Diff.Fun.log(["atomic validation", opts[:tag], Diff.Fun.id(changeset)])
    :ok
  end
end

defmodule Diff.CheckAtomic do
  @moduledoc "Only has an atomic form."
  use Ash.Resource.Validation

  def atomic(changeset, opts, _context) do
    Diff.Fun.log(["atomic validation", opts[:tag], Diff.Fun.id(changeset)])

    {:atomic, [:qty], expr(^atomic_ref(:qty) > 40),
     expr(
       error(Ash.Error.Changes.InvalidAttribute, %{
         field: :qty,
         value: ^atomic_ref(:qty),
         message: "too much: %{max}",
         vars: %{max: 40}
       })
     )}
  end
end

# ------------------------------------------------------------------------------ manual actions

defmodule Diff.ManualCreate do
  use Ash.Resource.ManualCreate

  def create(changeset, opts, _context) do
    Diff.Fun.log(["manual create", opts[:tag], Diff.Fun.id(changeset)])

    if Diff.Fun.fails?(changeset, "manual"),
      do: {:error, Diff.Fun.error("manual")},
      else: Ash.DataLayer.create(changeset.resource, changeset)
  end
end

defmodule Diff.ManualUpdate do
  use Ash.Resource.ManualUpdate

  def update(changeset, opts, _context) do
    Diff.Fun.log(["manual update", opts[:tag], Diff.Fun.id(changeset)])

    if Diff.Fun.fails?(changeset, "manual"),
      do: {:error, Diff.Fun.error("manual")},
      else: Diff.ManualBulk.update(changeset)
  end
end

defmodule Diff.ManualDestroy do
  use Ash.Resource.ManualDestroy

  def destroy(changeset, opts, _context) do
    Diff.Fun.log(["manual destroy", opts[:tag], Diff.Fun.id(changeset)])

    if Diff.Fun.fails?(changeset, "manual") do
      {:error, Diff.Fun.error("manual")}
    else
      with :ok <- Ash.DataLayer.destroy(changeset.resource, changeset), do: {:ok, changeset.data}
    end
  end
end

defmodule Diff.ManualBulk do
  @moduledoc "What the bulk forms of the manual actions have in common."
  def update(changeset) do
    with {:error, error} when is_binary(error) <- Ash.DataLayer.update(changeset.resource, changeset),
         do: {:error, Ash.Error.to_ash_error(error)}
  end

  def run(changesets, opts, what, fun) do
    Diff.Fun.log(["manual bulk " <> what, opts[:tag], Enum.map(changesets, &Diff.Fun.id/1)])

    Enum.map(changesets, fn changeset ->
      if Diff.Fun.fails?(changeset, "manual") do
        {:error, Diff.Fun.error("manual")}
      else
        case fun.(changeset) do
          {:ok, record} -> {:ok, Ash.Actions.Helpers.Bulk.put_metadata(record, changeset)}
          {:error, error} -> {:error, error}
        end
      end
    end)
  end
end

defmodule Diff.ManualBulkCreate do
  use Ash.Resource.ManualCreate
  defdelegate create(changeset, opts, context), to: Diff.ManualCreate

  def bulk_create(changesets, opts, _context) do
    Diff.ManualBulk.run(Enum.to_list(changesets), opts, "create", fn changeset ->
      Ash.DataLayer.create(changeset.resource, changeset)
    end)
  end
end

defmodule Diff.ManualBulkUpdate do
  use Ash.Resource.ManualUpdate
  defdelegate update(changeset, opts, context), to: Diff.ManualUpdate

  def bulk_update(changesets, opts, _context) do
    Diff.ManualBulk.run(Enum.to_list(changesets), opts, "update", &Diff.ManualBulk.update/1)
  end
end

defmodule Diff.ManualBulkDestroy do
  use Ash.Resource.ManualDestroy
  defdelegate destroy(changeset, opts, context), to: Diff.ManualDestroy

  def bulk_destroy(changesets, opts, _context) do
    Diff.ManualBulk.run(Enum.to_list(changesets), opts, "destroy", fn changeset ->
      with :ok <- Ash.DataLayer.destroy(changeset.resource, changeset), do: {:ok, changeset.data}
    end)
  end
end

# ---------------------------------------------------------------------------- generic actions

defmodule Diff.InputHooks do
  @moduledoc "Adds every kind of hook to the input of a generic action."
  use Ash.Resource.Preparation
  alias Ash.ActionInput
  import Diff.Fun, only: [log: 1, error: 1, notifies?: 2]

  def supports(_), do: [ActionInput]

  def prepare(input, opts, _) do
    tag = opts[:tag]

    input
    |> ActionInput.around_transaction(fn input, callback ->
      log(["around_transaction start", tag])
      result = callback.(input)
      log(["around_transaction end", tag, not match?({:error, _}, result)])
      result
    end)
    |> ActionInput.before_transaction(&add_error(&1, "before_transaction", tag))
    |> ActionInput.before_action(fn input ->
      input = add_error(input, "before_action", tag)

      if notifies?(input, "before_action"),
        do: {input, %{notifications: [notification(input, "before_action")]}},
        else: input
    end)
    |> ActionInput.after_action(fn input, result ->
      log(["after_action", tag])

      cond do
        fails?(input, "after_action", tag) -> {:error, error("after_action")}
        notifies?(input, "after_action") -> {:ok, result, [notification(input, "after_action")]}
        true -> {:ok, result}
      end
    end)
    |> ActionInput.after_transaction(fn input, result ->
      log(["after_transaction", tag, not match?({:error, _}, result)])
      if fails?(input, "after_transaction", tag), do: {:error, error("after_transaction")}, else: result
    end)
  end

  defp add_error(input, point, tag) do
    log([point, tag])
    if fails?(input, point, tag), do: ActionInput.add_error(input, error(point)), else: input
  end

  defp fails?(%{context: %{spec: %{"fail" => %{} = fail}}}, point, tag), do: tag in List.wrap(fail[point])
  defp fails?(_, _, _), do: false

  defp notification(input, what) do
    %Ash.Notifier.Notification{resource: input.resource, for: [Diff.Recorder], metadata: %{from: what}}
  end
end

defmodule Diff.Echo do
  @moduledoc "Returns what the action was given."
  use Ash.Resource.Actions.Implementation

  def run(input, opts, _context) do
    Diff.Fun.log(["run", opts[:tag]])

    if opts[:tag] == "writes" do
      group = Ash.Resource.Info.relationship(input.resource, :group).destination
      Ash.create!(group, %{title: "made #{Diff.Fun.next_id()}"})
    end

    notifications = [
      %Ash.Notifier.Notification{resource: input.resource, for: [Diff.Recorder], metadata: %{from: "run"}}
    ]

    case {input.arguments[:mode], opts[:tag]} do
      {:error, _} -> {:error, Diff.Fun.error("run")}
      {:text_error, _} -> {:error, "just a text"}
      {:notify, "effect"} -> {:ok, nil, notifications}
      {_, "effect"} -> :ok
      {:notify, _} -> {:ok, input.arguments[:value], notifications}
      _ -> {:ok, input.arguments[:value]}
    end
  end
end
