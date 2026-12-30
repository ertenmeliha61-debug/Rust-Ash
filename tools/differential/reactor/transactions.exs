# Random reactors on data layers with transactions: steps for transactions inside of each other, actions with
# hooks that fail, roll back, raise or run other actions, and undoing. What every hook sees, which
# notifications are sent, and what is stored in the end.
#
#     mix run --no-compile --no-deps-check transactions.exs <seed> <count> <file.json> [<bytes>]

Code.require_file("support.exs", __DIR__)

defmodule Tx.Log do
  use Agent
  def start, do: Agent.start_link(fn -> [] end, name: __MODULE__)
  def add(entry), do: Agent.update(__MODULE__, &[entry | &1])
  def take, do: Agent.get_and_update(__MODULE__, &{Enum.reverse(&1), []})
end

defmodule Tx.Notifier do
  use Ash.Notifier

  def notify(%{resource: resource, action: action, data: data}) do
    Tx.Log.add(["notify", Tx.short(resource), to_string(action.name), data.id, Ash.DataLayer.in_transaction?(resource)])
    :ok
  end
end

defmodule Tx.Domain do
  use Ash.Domain, validate_config_inclusion?: false
  resources do
    allow_unregistered? true
  end
end

defmodule Tx do
  def short(resource), do: resource |> Module.split() |> List.last()
  def note(resource), do: resource |> Module.split() |> List.replace_at(-1, "Note") |> Module.concat()

  # Only possible inside of a transaction.
  def roll_back(resource) do
    if Ash.DataLayer.in_transaction?(resource), do: Ash.DataLayer.rollback(resource, "rolled back"), else: {:error, "there is no transaction"}
  end

  # Counts the records, and leaves a note.
  def count(input) do
    Tx.Log.add(["action", to_string(input.action.name), Ash.DataLayer.in_transaction?(input.resource)])
    {_, notifications} = Ash.create!(Tx.note(input.resource), %{id: input.arguments.id, text: "count"}, return_notifications?: true)
    count = length(Ash.read!(input.resource))

    case input.arguments[:fail] do
      nil -> {:ok, count, notifications}
      "error" -> {:error, "count"}
      "raise" -> raise "count"
      "rollback" -> roll_back(input.resource)
    end
  end
end

# Hooks that log when they run, and do what the argument `script` says.
defmodule Tx.Script do
  use Ash.Resource.Change

  def change(changeset, _, _) do
    script = Ash.Changeset.get_argument(changeset, :script) || %{}
    name = to_string(changeset.action.name)
    log = fn hook, id, more -> Tx.Log.add(["hook", hook, name, id, Ash.DataLayer.in_transaction?(changeset.resource)] ++ more) end
    id = Ash.Changeset.get_attribute(changeset, :id)

    changeset
    |> Ash.Changeset.before_transaction(fn changeset ->
      log.("before_transaction", id, [])
      before(script[:before_transaction], changeset, "before_transaction")
    end)
    |> Ash.Changeset.around_transaction(fn changeset, callback ->
      log.("around_transaction", id, ["start"])
      result = callback.(changeset)
      # An error inside of another transaction ends that one, without coming back here
      if elem(result, 0) == :ok, do: log.("around_transaction", id, ["ok"])
      result
    end)
    |> Ash.Changeset.before_action(fn changeset ->
      log.("before_action", id, [])
      before(script[:before_action], changeset, "before_action")
    end)
    |> Ash.Changeset.after_action(fn changeset, record ->
      log.("after_action", record.id, [])

      case script[:after_action] do
        nil -> {:ok, record}
        "error" -> {:error, "after_action"}
        "raise" -> raise "after_action"
        "rollback" -> Tx.roll_back(changeset.resource)
        "nested" ->
          {_, notifications} = note!(changeset, "after_action", return_notifications?: true)
          {:ok, record, notifications}
        "nested_failure" ->
          # The error of an action inside of the transaction is ignored here, and rolls it back anyway
          Ash.create(Tx.note(changeset.resource), %{id: nil, text: "after_action"}, return_notifications?: true)
          {:ok, record}
      end
    end)
    |> Ash.Changeset.after_transaction(fn changeset, result ->
      log.("after_transaction", id, [to_string(elem(result, 0))])

      case {script[:after_transaction], result} do
        {"error", {:ok, _}} -> {:error, "after_transaction"}
        {"raise", _} -> raise "after_transaction"
        {"recover", {:error, _}} -> {:ok, struct(changeset.data, id: id, title: "recovered", score: 0)}
        {"nested", _} ->
          note!(changeset, "after_transaction", [])
          result
        {"rename", {:ok, record}} -> {:ok, %{record | title: "renamed"}}
        _ -> result
      end
    end)
  end

  defp before(nil, changeset, _), do: changeset
  defp before("error", changeset, hook), do: Ash.Changeset.add_error(changeset, hook)
  defp before("raise", _, hook), do: raise(hook)
  defp before("rollback", changeset, hook) do
    {:error, _} = Tx.roll_back(changeset.resource)
    before("error", changeset, hook)
  end
  defp before("nested", changeset, hook) do
    {_, _} = note!(changeset, hook, return_notifications?: true)
    changeset
  end

  defp note!(changeset, hook, opts) do
    # The same record can be written several times
    count = Process.get(:tx_notes, 0) + 1
    Process.put(:tx_notes, count)
    id = "#{Ash.Changeset.get_attribute(changeset, :id)}-#{hook}-#{count}"
    Ash.create!(Tx.note(changeset.resource), %{id: id, text: hook}, opts)
  end
end

defmodule Tx.Resources do
  defmacro define(layer) do
    [post, note] = for name <- [:Post, :Note], do: Module.concat([Tx, Macro.expand(layer, __CALLER__) |> Module.split() |> List.last(), name])
    data_layer = Macro.expand(layer, __CALLER__)

    section = fn table ->
      if data_layer == Ash.DataLayer.Ets do
        quote do
          ets do
            private? true
            transaction_group :tx
          end
        end
      else
        quote do
          mnesia do
            table unquote(table)
          end
        end
      end
    end

    quote do
      defmodule unquote(note) do
        use Ash.Resource, domain: Tx.Domain, data_layer: unquote(data_layer), notifiers: [Tx.Notifier], primary_read_warning?: false
        unquote(section.(:tx_notes))

        attributes do
          attribute :id, :string, primary_key?: true, allow_nil?: false, public?: true
          attribute :text, :string, public?: true
        end

        actions do
          default_accept :*
          defaults [:read, :destroy, create: :*]
        end
      end

      defmodule unquote(post) do
        use Ash.Resource, domain: Tx.Domain, data_layer: unquote(data_layer), notifiers: [Tx.Notifier], primary_read_warning?: false
        unquote(section.(:tx_posts))

        attributes do
          attribute :id, :string, primary_key?: true, allow_nil?: false, public?: true
          attribute :title, :string, allow_nil?: false, public?: true
          attribute :score, :integer, default: 0, public?: true
        end

        actions do
          default_accept :*

          read :read do
            primary? true
            prepare build(sort: [id: :asc])
          end

          create :create do
            primary? true
            argument :script, :map
            change Tx.Script
          end

          create :create_alone do
            transaction? false
            argument :script, :map
            change Tx.Script
          end

          create :restore do
            accept []
            argument :record, :struct, constraints: [instance_of: __MODULE__]

            change fn changeset, _ ->
              record = Ash.Changeset.get_argument(changeset, :record)
              Enum.reduce([:id, :title, :score], changeset, &Ash.Changeset.force_change_attribute(&2, &1, Map.get(record, &1)))
            end

            change Tx.Script
          end

          update :update do
            primary? true
            require_atomic? false
            argument :script, :map
            change Tx.Script
          end

          update :update_alone do
            transaction? false
            require_atomic? false
            argument :script, :map
            change Tx.Script
          end

          update :revert do
            accept []
            require_atomic? false
            argument :changeset, :struct, constraints: [instance_of: Ash.Changeset]

            change fn changeset, _ ->
              original = Ash.Changeset.get_argument(changeset, :changeset)
              Enum.reduce([:title, :score], changeset, &Ash.Changeset.force_change_attribute(&2, &1, Map.get(original.data, &1)))
            end

            change Tx.Script
          end

          update :fail_to_revert do
            accept []
            require_atomic? false
            argument :changeset, :struct, constraints: [instance_of: Ash.Changeset]
            validate attribute_equals(:title, "nothing has this title")
          end

          destroy :destroy do
            primary? true
            require_atomic? false
            argument :script, :map
            change Tx.Script
          end

          destroy :remove do
            require_atomic? false
            argument :changeset, :struct, constraints: [instance_of: Ash.Changeset]
            change Tx.Script
          end

          action :count, :integer do
            transaction? true
            argument :id, :string
            argument :fail, :string
            run fn input, _ -> Tx.count(input) end
          end

          action :count_alone, :integer do
            argument :id, :string
            argument :fail, :string
            run fn input, _ -> Tx.count(input) end
          end

          action :uncount do
            transaction? true
            argument :result_to_undo, :integer
            run fn input, _ ->
              Tx.Log.add(["action", "uncount", input.arguments.result_to_undo, Ash.DataLayer.in_transaction?(input.resource)])
              :ok
            end
          end
        end
      end
    end
  end
end

defmodule Tx.Defined do
  require Tx.Resources
  Tx.Resources.define(Ash.DataLayer.Ets)
  Tx.Resources.define(Ash.DataLayer.Mnesia)
end

defmodule Tx.Report do
  def value(nil), do: nil
  def value(%Ash.BulkResult{} = result) do
    %{"status" => to_string(result.status), "error_count" => result.error_count, "records" => value(result.records), "errors" => length(List.wrap(result.errors))}
  end
  def value(%_{id: id, title: title, score: score}), do: %{"id" => id, "title" => title, "score" => score}
  def value(%_{id: id, text: text}), do: %{"id" => id, "text" => text}
  def value(map) when is_map(map) and not is_struct(map), do: Map.new(map, fn {k, v} -> {to_string(k), value(v)} end)
  def value(list) when is_list(list), do: Enum.map(list, &value/1)
  def value(value) when is_atom(value) and value not in [true, false], do: ":#{value}"
  def value(value) when is_struct(value), do: "..."
  def value(value), do: value

  def table(resource), do: resource |> Ash.read!() |> Enum.map(&value/1) |> Enum.sort_by(& &1["id"])
end

defmodule Tx.Build do
  alias Ash.Reactor.Dsl
  alias Reactor.{Builder, Dsl.WaitFor}
  alias Reactor.Template.{Input, Result, Value}

  defp atom(nil), do: nil
  defp atom(name), do: String.to_atom(name)
  def template(["input", name | path]), do: %Input{name: atom(name), sub_path: Enum.map(path, &atom/1)}
  def template(["result", name | path]), do: %Result{name: atom(name), sub_path: Enum.map(path, &atom/1)}
  def template(["value", value]), do: %Value{value: value(value)}
  def value(map) when is_map(map), do: Map.new(map, fn {k, v} -> {atom(k), value(v)} end)
  def value(list) when is_list(list), do: Enum.map(list, &value/1)
  def value(value), do: value

  def resource(layer, name \\ :Post), do: Module.concat([Tx, layer, name])

  defp common(spec, layer) do
    %{
      name: atom(spec["name"]), resource: resource(layer), domain: Tx.Domain, action: atom(spec["action"]), async?: false,
      wait_for: Enum.map(spec["wait_for"] || [], &%WaitFor{names: [atom(&1)]}),
      undo: atom(spec["undo"] || "never"), undo_action: atom(spec["undo_action"]), actor: nil, tenant: nil
    }
  end

  defp inputs(%{"inputs" => inputs}) when inputs == %{}, do: []
  defp inputs(spec), do: [%Dsl.Inputs{template: Map.new(spec["inputs"] || %{}, fn {k, source} -> {atom(k), template(source)} end)}]

  def entity(%{"kind" => "create"} = spec, layer), do: struct(Dsl.Create, common(spec, layer)) |> struct(%{inputs: inputs(spec), load: nil})
  def entity(%{"kind" => "update"} = spec, layer), do: struct(Dsl.Update, common(spec, layer)) |> struct(%{inputs: inputs(spec), initial: template(spec["initial"]), load: nil})
  def entity(%{"kind" => "destroy"} = spec, layer), do: struct(Dsl.Destroy, common(spec, layer)) |> struct(%{inputs: inputs(spec), initial: template(spec["initial"]), return_destroyed?: spec["return_destroyed"]})
  def entity(%{"kind" => "action"} = spec, layer), do: struct(Dsl.Action, common(spec, layer)) |> struct(%{inputs: inputs(spec)})
  def entity(%{"kind" => "read"} = spec, layer), do: struct(Dsl.Read, common(spec, layer) |> Map.drop([:undo, :undo_action])) |> struct(%{inputs: []})

  def entity(%{"kind" => "bulk_create"} = spec, layer) do
    options = Map.new(spec["options"], fn {k, v} -> {atom(k), if(k in ["success_state", "transaction"], do: v && atom(v), else: if(k == "select", do: Enum.map(v, &atom/1), else: v))} end)
    struct(Dsl.BulkCreate, common(spec, layer) |> Map.drop([:undo, :undo_action])) |> struct(%{initial: template(spec["initial"]), load: nil}) |> struct(options)
  end

  def entity(%{"kind" => "transaction"} = spec, layer) do
    %Dsl.Transaction{
      name: atom(spec["name"]), resources: Enum.map(spec["resources"], &resource(layer, atom(&1))), return: atom(spec["return"]),
      wait_for: Enum.map(spec["wait_for"] || [], &%WaitFor{names: [atom(&1)]}), steps: Enum.map(spec["steps"], &entity(&1, layer))
    }
  end

  def entity(%{"kind" => "step"} = spec, layer) do
    log = fn event -> Tx.Log.add([event, spec["name"], Ash.DataLayer.in_transaction?(resource(layer))]) end
    fails = :counters.new(1, [])

    %Reactor.Dsl.Step{
      name: atom(spec["name"]),
      async?: false,
      max_retries: spec["max_retries"] || :infinity,
      arguments: Enum.map(spec["args"] || %{}, fn {name, source} -> %Reactor.Dsl.Argument{name: atom(name), source: template(source)} end) ++ Enum.map(spec["wait_for"] || [], &%WaitFor{names: [atom(&1)]}),
      run: fn arguments, _ ->
        log.("run")
        :counters.add(fails, 1, 1)
        case spec["fail"] do
          nil -> {:ok, arguments}
          "error" -> {:error, "changed my mind"}
          "raise" -> raise "it broke"
          "once" -> if :counters.get(fails, 1) == 1, do: {:error, "changed my mind"}, else: {:ok, arguments}
        end
      end,
      compensate: spec["compensate"] && fn _, _, _ ->
        log.("compensate")
        case spec["compensate"] do
          "ok" -> :ok
          "retry" -> :retry
          "continue" -> {:continue, 7}
        end
      end,
      undo: spec["undo"] && fn _, _, _ -> log.("undo"); if(spec["undo"] == "error", do: {:error, "it stays"}, else: :ok) end
    }
  end

  def reactor(spec, layer) do
    entities = Enum.map(spec["steps"], &entity(&1, layer))

    with {:ok, reactor} <- Reactor.Utils.reduce_while_ok(entities, Builder.new(:main), &Reactor.Dsl.Build.build/2) do
      reactor = %{reactor | return: atom(spec["return"])}
      Reactor.Planner.plan(Builder.add_middleware!(reactor, Ash.Reactor.Notifications))
    end
  end
end

defmodule Tx.Generate do
  defp chance(percent), do: :rand.uniform(100) <= percent
  defp pick(list), do: Enum.random(list)

  def test(index) do
    layer = pick(["Ets", "Mnesia"])
    # Updates of the original write the whole record with Mnesia, also what a hook changed in it
    Process.put(:rename, layer == "Ets")
    state = %{posts: [], all: [], ids: Enum.map(1..60, &"n#{&1}"), n: 0, depth: 0}
    {steps, state} = steps(state, :rand.uniform(5) + 1)
    steps = if chance(45), do: steps ++ [failing("@z", state)], else: steps

    %{
      "id" => index, "layer" => layer,
      "reactor" => Support.rename(%{"steps" => Enum.shuffle(steps), "return" => pick(steps)["name"]}, "s"),
      # The whole reactor inside of a transaction, or of an action
      "within" => if(chance(25), do: "transaction")
    }
  end

  # Within a number of bytes, only tests that have a step which the ones before did not have, in the same place.
  def select(tests, :infinity), do: tests
  def select(tests, limit) do
    {selected, _, _} =
      Enum.reduce(tests, {[], MapSet.new(), 0}, fn test, {selected, seen, size} ->
        steps = MapSet.new(places(test["reactor"]["steps"], [test["layer"], test["within"]]))
        bytes = byte_size(Jason.encode!(test))
        if size + bytes > limit or MapSet.subset?(steps, seen), do: {selected, seen, size}, else: {[test | selected], MapSet.union(seen, steps), size + bytes}
      end)

    Enum.reverse(selected)
  end
  defp places(steps, place) do
    Enum.flat_map(steps, fn step ->
      script = with ["value", script] <- step["inputs"]["script"], do: script
      [{place, step["kind"], script, step["undo"], step["fail"], step["compensate"], step["options"]["transaction"]} | places(step["steps"] || [], [step["kind"] | place])]
    end)
  end

  defp failing(name, state) do
    %{"kind" => "step", "name" => name, "fail" => pick(["error", "error", "error", "raise"]), "wait_for" => Enum.take_random(state.all, pick([1, 2, 5, 9, 9]))}
  end

  defp steps(state, count), do: Enum.map_reduce(1..count, state, fn _, state -> step(%{state | n: state.n + 1}) end)
  defp step(state) do
    name = "@#{<<?a + div(state.n, 26), ?a + rem(state.n, 26)>>}"
    kinds = List.duplicate("create", 4) ++ ["action", "bulk_create", "step", "step", "read"] ++ if(state.posts != [], do: List.duplicate("update", 3) ++ List.duplicate("destroy", 2), else: []) ++
      if(state.depth < 2, do: List.duplicate("transaction", 4), else: [])
    make(pick(kinds), name, state)
  end

  defp take_id(%{ids: [id | ids]} = state), do: {id, %{state | ids: ids}}
  defp done(spec, state), do: {spec, %{state | all: [spec["name"] | state.all]}}
  defp waits(state), do: if(state.all != [] and chance(40), do: [pick(state.all)], else: [])

  defp script do
    if chance(45) do
      script = Map.new(1..pick([1, 1, 1, 2]), fn _ ->
        pick([
          {"before_transaction", pick(["error", "raise", "nested"])}, {"before_action", pick(["error", "raise", "nested", "rollback"])},
          {"after_action", pick(["error", "raise", "nested", "nested", "rollback", "nested_failure"])},
          {"after_action", pick(["nested", "nested", "nested"])},
          {"after_transaction", pick(["error", "error", "raise", recover(), "nested", rename()])}, {"after_transaction", pick(["error", "nested", "nested", rename()])}
        ])
      end)

      # Which of two errors is reported depends on whether the first one ends a transaction
      if script["after_transaction"] == "raise", do: Map.take(script, ["after_transaction"]), else: script
    end
  end

  # The original crashes when a hook makes up for the error of an update, or for any with Mnesia
  defp recover, do: if(Process.get(:rename), do: "recover", else: "error")
  defp without_recovery(%{"script" => ["value", %{"after_transaction" => "recover"} = script]} = inputs), do: %{inputs | "script" => ["value", %{script | "after_transaction" => "error"}]}
  defp without_recovery(inputs), do: inputs
  defp rename, do: if(Process.get(:rename), do: "rename", else: "nested")
  defp with_script(inputs), do: if(script = script(), do: Map.put(inputs, "script", ["value", script]), else: inputs)

  defp undo(spec, actions) do
    case pick(["never", "always", "always", "outside_transaction", "outside_transaction"]) do
      "never" -> spec
      mode -> Map.merge(spec, %{"undo" => mode, "undo_action" => pick(actions)})
    end
  end

  defp make("create", name, state) do
    {id, state} = take_id(state)
    title = if chance(4), do: nil, else: "title #{id}"
    spec = %{"kind" => "create", "name" => name, "action" => pick(["create", "create", "create", "create_alone"]), "inputs" => with_script(%{"id" => ["value", id], "title" => ["value", title]}), "wait_for" => waits(state)}
    {spec, state} = done(undo(spec, ["remove", "remove", "remove", "fail_to_revert"]), state)
    {spec, %{state | posts: [name | state.posts]}}
  end

  defp make("update", name, state) do
    spec = %{"kind" => "update", "name" => name, "action" => pick(["update", "update", "update_alone"]), "initial" => ["result", pick(state.posts)], "inputs" => without_recovery(with_script(%{"score" => ["value", :rand.uniform(9)]})), "wait_for" => waits(state)}
    {spec, state} = done(undo(spec, ["revert", "revert", "revert", "fail_to_revert"]), state)
    {spec, %{state | posts: [name | state.posts]}}
  end

  defp make("destroy", name, state) do
    spec = %{"kind" => "destroy", "name" => name, "action" => "destroy", "initial" => ["result", pick(state.posts)], "inputs" => without_recovery(with_script(%{})), "return_destroyed" => true, "wait_for" => waits(state)}
    done(undo(spec, ["restore"]), state)
  end

  defp make("action", name, state) do
    {id, state} = take_id(state)
    fail = if chance(25), do: %{"fail" => ["value", pick(["error", "raise", "rollback"])]}, else: %{}
    spec = %{"kind" => "action", "name" => name, "action" => pick(["count", "count", "count_alone"]), "inputs" => Map.merge(%{"id" => ["value", id]}, fail), "wait_for" => waits(state)}
    done(undo(spec, ["uncount"]), state)
  end

  defp make("read", name, state), do: done(%{"kind" => "read", "name" => name, "action" => "read", "wait_for" => waits(state)}, state)

  defp make("bulk_create", name, state) do
    {items, state} = Enum.map_reduce(1..:rand.uniform(3), state, fn _, state ->
      {id, state} = take_id(state)
      item = %{"id" => id, "title" => if(chance(6), do: nil, else: "title #{id}")}
      # Batches run the hooks around their transaction another way
      {if(chance(20), do: Map.put(item, "script", %{"after_action" => pick(["error", "nested"])}), else: item), state}
    end)
    options = %{"select" => ~w(id title score), "return_records?" => true, "return_errors?" => true, "notify?" => true, "sorted?" => true, "success_state" => pick(["success", "partial_success"]), "stop_on_error?" => chance(40), "transaction" => pick(["all", "batch", "batch", false])}
    done(%{"kind" => "bulk_create", "name" => name, "action" => "create", "initial" => ["value", items], "wait_for" => waits(state), "options" => options}, state)
  end

  defp make("step", name, state) do
    fail = if chance(30), do: %{"fail" => pick(["error", "error", "raise", "once", "once", "once"]), "compensate" => pick([nil, "ok", "retry", "retry", "continue"]), "max_retries" => pick([0, 1, 2])}, else: %{}
    args = if state.all != [] and chance(60), do: %{"given" => ["result", pick(state.all)]}, else: %{}
    done(Map.merge(%{"kind" => "step", "name" => name, "args" => args, "wait_for" => waits(state), "undo" => pick([nil, "ok", "ok", "ok", "error"])}, fail), state)
  end

  defp make("transaction", name, state) do
    # Steps inside can use the results of steps outside, but not the other way round
    waits = waits(state)
    {steps, inner} = steps(%{state | depth: state.depth + 1}, :rand.uniform(4))
    steps = if chance(25), do: steps ++ [failing(name <> "z", inner)], else: steps
    return = if chance(50), do: pick(steps)["name"]
    # The original returns the last step, in the order they are written
    spec = %{"kind" => "transaction", "name" => name, "resources" => pick([["Post"], ["Post"], ["Post", "Note"], ["Note"]]), "return" => return, "steps" => steps, "wait_for" => waits}
    state = %{state | ids: inner.ids, n: inner.n}
    done(spec, state)
  end
end

defmodule Tx.Run do
  alias Tx.Build

  def run(test) do
    layer = String.to_atom(test["layer"])
    post = Build.resource(layer)
    note = Build.resource(layer, :Note)
    for resource <- [post, note], do: clear(layer, resource)
    Tx.Log.take()
    Process.delete(:tx_notes)

    result =
      case Build.reactor(test["reactor"], layer) do
        {:ok, reactor} -> within(test["within"], post, fn -> attempt(fn -> Reactor.run(reactor, %{}, %{}, async?: false) end) end)
        {:error, error} -> {:invalid, error}
      end

    # The port sends no notifications of actions that undo something, since the ones of the steps are dropped
    log = Enum.reject(Tx.Log.take(), &(hd(&1) == "notify" and Enum.at(&1, 2) in ~w(revert restore remove uncount)))

    report =
      case result do
        {:ok, value} -> %{"ok" => Tx.Report.value(value)}
        {_, error} -> %{"errors" => error |> Support.error() |> leaves()}
      end

    Map.merge(report, %{"log" => log, "posts" => Tx.Report.table(post), "notes" => Tx.Report.table(note), "in_transaction" => Ash.DataLayer.in_transaction?(post)})
  end

  # What went wrong, without the errors around it. Those depend on what the data layer does with errors, which
  # may turn all of them into a text.
  defp leaves(%{"errors" => [_ | _] = errors}), do: Enum.flat_map(errors, &leaves/1)
  defp leaves(%{"text" => "%Reactor.Error." <> dump}), do: found(dump)
  defp leaves(%{"text" => "#Ash.Changeset<" <> dump}), do: found(dump)
  # Whether a text is an unknown error or an invalid change depends on the data layer, too
  defp leaves(error), do: [%{"text" => error["text"] |> String.replace("** (RuntimeError) ", "") |> String.replace(~r/\A"([\w ]+)"\z/, "\\1") |> String.replace(~r/ of Tx\.\w+\.\w+/, "") |> String.replace(~r/ matching: .*/s, "")}]

  defp found(dump) do
    texts = ~w(before_transaction before_action after_action after_transaction count) ++ ["it broke", "it stays", "changed my mind", "rolled back", "there is no transaction"]
    found = for text <- texts, dump =~ ~s("#{text}") or dump =~ "RuntimeError) #{text}", do: text
    kinds = for {kind, name} <- [{"Required", "required"}, {"InvalidAttribute", "invalid"}, {"StaleRecord", "stale"}, {"NotFound", "not found"}], dump =~ ~r/%Ash\.Error\.\w+\.#{kind}\{/, do: name
    kinds = if dump =~ "Record not found", do: ["not found" | kinds], else: kinds
    kinds = if dump =~ "has already been taken", do: ["id: has already been taken" | kinds], else: kinds
    [%{"found" => found ++ kinds}]
  end

  defp clear(:Ets, resource), do: Ash.DataLayer.Ets.stop(resource)
  defp clear(:Mnesia, resource), do: :mnesia.clear_table(Ash.DataLayer.Mnesia.Info.table(resource))

  defp attempt(run) do
    run.()
  rescue
    error -> {:raised, error}
  end

  defp within(nil, _, run), do: run.()

  defp within("transaction", resource, run) do
    attempt(fn ->
      Ash.DataLayer.transaction(resource, fn ->
        case run.() do
          {:ok, value} -> value
          {_, error} -> Ash.DataLayer.rollback(resource, error)
        end
      end)
    end)
  end
end

{count, file, limit} = Support.arguments()
Support.prepare()
Ash.DataLayer.Mnesia.start(Tx.Domain, [Tx.Mnesia.Post, Tx.Mnesia.Note])
Tx.Log.start()
tests = for index <- 1..count, do: Support.recorded(Tx.Generate.test(index), &Tx.Run.run/1)
Support.write(file, Tx.Generate.select(tests, limit))
