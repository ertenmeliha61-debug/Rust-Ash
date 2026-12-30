# Random reactors whose steps run at the same time, traced: every span with the one around it, in whatever process
# it was, what the steps know of the actor and tenant, notifications, results and tables.
#
#     mix run --no-compile --no-deps-check async.exs <seed> <count> <file.json> [<bytes>]

Code.require_file("support.exs", __DIR__)

defmodule Async.Log do
  use Agent
  def start, do: Agent.start_link(fn -> [] end, name: __MODULE__)
  def add(entry), do: Agent.update(__MODULE__, &[entry | &1])
  def take, do: Agent.get_and_update(__MODULE__, &{Enum.reverse(&1), []})
end

# Every span with an id, and the id of the one around it.
defmodule Async.Tracer do
  use Ash.Tracer

  def start_span(type, name) do
    id = System.unique_integer([:positive])
    type = if is_list(type), do: Enum.map_join(type, ":", &to_string/1), else: to_string(type)
    Async.Log.add({:span, id, current(), type, to_string(name)})
    set_span_context([id | get_span_context()])
  end

  def stop_span, do: set_span_context(tl(get_span_context()))
  def set_error(error), do: Async.Log.add({:error, current(), Support.clean(Exception.message(error))})
  def set_error(error, _), do: set_error(error)
  def set_handled_error(_, _), do: Async.Log.add({:error, current(), "handled"})
  def set_metadata(_, _), do: :ok
  def get_span_context, do: Process.get(:spans, [])
  def set_span_context(spans) do
    Process.put(:spans, spans)
    :ok
  end
  def current, do: List.first(get_span_context())
end

defmodule Async.Notifier do
  use Ash.Notifier
  def notify(%{action: action, data: data}), do: Async.Log.add({:entry, ["notify", to_string(action.name), data.id]})
end

defmodule Async.Domain do
  use Ash.Domain, validate_config_inclusion?: false
  resources do
    allow_unregistered? true
  end
end

defmodule Async.Post do
  use Ash.Resource, domain: Async.Domain, data_layer: Ash.DataLayer.Ets, notifiers: [Async.Notifier]

  ets do
    transaction_group :async
  end

  multitenancy do
    strategy :attribute
    attribute :org
    global? true
  end

  attributes do
    attribute :id, :string, primary_key?: true, allow_nil?: false, public?: true
    attribute :title, :string, allow_nil?: false, public?: true
    attribute :owner, :string, public?: true
    attribute :org, :string, public?: true
  end

  actions do
    default_accept :*
    defaults [:read, :destroy, create: :*]

    create :as_actor do
      change set_attribute(:owner, actor(:name))
    end

    create :with_another do
      change fn changeset, context ->
        Ash.Changeset.after_action(changeset, fn _, post ->
          # Not a part of the notifications of the reactor
          {another, _} = Ash.create!(__MODULE__, %{id: post.id <> "+", title: "another"}, Ash.Context.to_opts(context, return_notifications?: true))
          {:ok, %{post | title: post.title <> " and " <> another.id}}
        end)
      end
    end

    update :rename do
      accept [:title]
      require_atomic? false
    end

    destroy :remove do
      argument :changeset, :struct, constraints: [instance_of: Ash.Changeset]
      require_atomic? false
    end

    action :greet, :string do
      argument :id, :string
      run fn input, context -> {:ok, "hello #{context.actor && context.actor.name} from #{input.tenant} #{input.arguments.id}"} end
    end

    action :break, :string do
      run fn _, _ -> {:error, "it is broken"} end
    end
  end
end

defmodule Async.Build do
  require Ash.Tracer
  alias Ash.Reactor.Dsl
  alias Reactor.{Builder, Dsl.WaitFor}
  alias Reactor.Template.{Element, Result, Value}

  defp atom(nil), do: nil
  defp atom(name), do: String.to_atom(name)
  def template(["result", name | path]), do: %Result{name: atom(name), sub_path: Enum.map(path, &atom/1)}
  def template(["element", name | path]), do: %Element{name: atom(name), sub_path: Enum.map(path, &atom/1)}
  def template(["value", value]), do: %Value{value: value(value)}
  def value(map) when is_map(map), do: Map.new(map, fn {k, v} -> {atom(k), value(v)} end)
  def value(list) when is_list(list), do: Enum.map(list, &value/1)
  def value(value), do: value

  defp waits(spec), do: Enum.map(spec["wait_for"] || [], &%WaitFor{names: [atom(&1)]})

  defp common(spec) do
    %{
      name: atom(spec["name"]), resource: Async.Post, domain: Async.Domain, action: atom(spec["action"]), async?: spec["async"], wait_for: waits(spec),
      actor: spec["actor"] && %Dsl.Actor{source: template(spec["actor"])}, tenant: spec["tenant"] && %Dsl.Tenant{source: template(spec["tenant"])}
    }
  end
  defp inputs(%{"inputs" => inputs}) when inputs != %{}, do: [%Dsl.Inputs{template: Map.new(inputs, fn {k, source} -> {atom(k), template(source)} end)}]
  defp inputs(_), do: []

  def entity(%{"kind" => "create"} = spec), do: struct(Dsl.Create, common(spec)) |> struct(%{inputs: inputs(spec), undo: if(spec["undo"], do: :always, else: :never), undo_action: spec["undo"] && :remove})
  def entity(%{"kind" => "update"} = spec), do: struct(Dsl.Update, common(spec)) |> struct(%{inputs: inputs(spec), initial: template(spec["initial"])})
  def entity(%{"kind" => "read"} = spec), do: struct(Dsl.Get, common(spec)) |> struct(%{inputs: [], by: Map.new(spec["by"], fn {k, source} -> {atom(k), template(source)} end), fail_on_not_found?: true})
  def entity(%{"kind" => "action"} = spec), do: struct(Dsl.Action, common(spec)) |> struct(%{inputs: inputs(spec)})

  def entity(%{"kind" => "step"} = spec) do
    %Reactor.Dsl.Step{
      name: atom(spec["name"]), async?: spec["async"],
      arguments: Enum.map(spec["args"] || %{}, fn {name, source} -> %Reactor.Dsl.Argument{name: atom(name), source: template(source)} end) ++ waits(spec),
      run: fn arguments, context ->
        Ash.Tracer.span :custom, "in #{spec["name"]}", Async.Tracer do
          Async.Log.add({:entry, ["step", spec["name"], context[:actor] && context.actor.name, context[:tenant], context[:color]]})
          # An action that is called without a step
          if spec["reads"], do: Ash.read!(Async.Post, authorize?: false)
        end

        if spec["fail"], do: {:error, "changed my mind"}, else: {:ok, map_size(arguments)}
      end
    }
  end

  def entity(%{"kind" => "map"} = spec), do: %Reactor.Dsl.Map{name: atom(spec["name"]), source: template(spec["source"]), steps: Enum.map(spec["steps"], &entity/1), return: atom(spec["return"]), batch_size: spec["batch_size"], allow_async?: spec["async"]}
  def entity(%{"kind" => "transaction"} = spec), do: %Dsl.Transaction{name: atom(spec["name"]), resources: [Async.Post], wait_for: waits(spec), steps: Enum.map(spec["steps"], &entity/1)}

  def reactor(spec) do
    entities = Enum.map(spec["steps"], &entity/1)

    with {:ok, reactor} <- Reactor.Utils.reduce_while_ok(entities, Builder.new(:main), &Reactor.Dsl.Build.build/2) do
      reactor = %{reactor | return: atom(spec["return"])}
      reactor = Enum.reduce([Ash.Reactor.Notifications, Ash.Reactor.Tracer], reactor, &Builder.add_middleware!(&2, &1))
      Reactor.Planner.plan(reactor)
    end
  end
end

defmodule Async.Generate do
  defp chance(percent), do: :rand.uniform(100) <= percent
  defp pick(list), do: Enum.random(list)

  def test(index) do
    state = %{posts: [], all: [], n: 0, depth: 0}
    {steps, state} = Enum.map_reduce(1..(:rand.uniform(6) + 2), state, fn _, state -> step(%{state | n: state.n + 1}) end)
    # A map that runs asynchronously fails in the original when no other step needs its result
    maps = for %{"kind" => "map", "name" => name} <- steps, do: %{"kind" => "step", "name" => name <> "after", "async" => true, "args" => %{"given" => ["result", name]}, "wait_for" => []}
    {steps, state} = {steps ++ maps, %{state | all: Enum.map(maps, & &1["name"]) ++ state.all}}
    # What else happened before a failure would depend on time, so it happens in the end
    last = %{"kind" => "step", "name" => "@last", "async" => chance(70), "wait_for" => state.all, "fail" => true}
    failing = if chance(50), do: last, else: Map.merge(last, %{"kind" => "action", "action" => "break", "fail" => nil})
    steps = if chance(25), do: steps ++ [failing], else: steps

    %{
      "id" => index,
      "reactor" => Support.rename(%{"steps" => Enum.shuffle(steps), "return" => pick(steps)["name"]}, "s"),
      "context" => %{"actor" => if(chance(60), do: %{"name" => "Ada"}), "tenant" => if(chance(40), do: "home"), "color" => if(chance(40), do: "red")},
      "outer" => pick([nil, "span", "span"]),
      "max_concurrency" => pick([1, 2, 8, 8]), "async" => chance(90)
    }
  end

  defp step(state) do
    kinds = ["create", "create", "create", "step", "step", "action"] ++ if(state.posts != [], do: ["update", "read"], else: []) ++ if(state.depth == 0, do: ["map", "transaction"], else: [])
    make(pick(kinds), "@#{<<?a + state.n>>}#{state.depth}", state)
  end
  defp done(spec, state), do: {Map.merge(%{"async" => chance(85), "wait_for" => if(state.all != [] and chance(30), do: [pick(state.all)], else: [])}, spec), %{state | all: [spec["name"] | state.all]}}
  defp caller(spec) do
    spec = if chance(12), do: Map.put(spec, "actor", ["value", %{"name" => "Bob"}]), else: spec
    if chance(12), do: Map.put(spec, "tenant", ["value", "work"]), else: spec
  end

  defp make("create", name, state) do
    spec = %{"kind" => "create", "name" => name, "action" => pick(["create", "as_actor", "with_another"]), "inputs" => %{"id" => ["value", name], "title" => ["value", "title"]}, "undo" => chance(50)}
    # Not for another tenant, where a later update would not find it
    {spec, state} = done(caller(spec) |> Map.delete("tenant"), state)
    {spec, %{state | posts: [name | state.posts]}}
  end
  # Each one once, since the last one of several updates would win.
  defp make("update", name, state) do
    [post | posts] = state.posts
    done(%{"kind" => "update", "name" => name, "action" => "rename", "initial" => ["result", post], "inputs" => %{"title" => ["value", "renamed"]}}, %{state | posts: posts})
  end
  defp make("read", name, state), do: done(%{"kind" => "action", "name" => name, "action" => "greet", "inputs" => %{"id" => ["result", pick(state.posts), "id"]}} |> caller(), state)
  defp make("action", name, state), do: done(caller(%{"kind" => "action", "name" => name, "action" => "greet", "inputs" => %{"id" => ["value", "x"]}}), state)
  defp make("step", name, state) do
    args = if state.all != [] and chance(50), do: %{"given" => ["result", pick(state.all)]}, else: %{}
    done(%{"kind" => "step", "name" => name, "args" => args, "reads" => chance(40)}, state)
  end
  defp make("map", name, state) do
    items = for n <- 1..:rand.uniform(4), do: %{"id" => "#{name}#{n}"}
    inner = [%{"kind" => "create", "name" => name <> "i", "async" => chance(85), "action" => "create", "inputs" => %{"id" => ["element", name, "id"], "title" => ["value", "item"]}, "wait_for" => []}]
    # The last step is the result, since others may not run any more when something fails
    inner = if chance(50), do: inner ++ [%{"kind" => "step", "name" => name <> "j", "async" => chance(85), "args" => %{"post" => ["result", name <> "i"]}, "wait_for" => []}], else: inner
    done(%{"kind" => "map", "name" => name, "source" => ["value", items], "steps" => inner, "return" => List.last(inner)["name"], "batch_size" => pick([1, 2, 100])}, state) |> then(fn {spec, state} -> {Map.delete(spec, "wait_for"), state} end)
  end
  defp make("transaction", name, state) do
    {steps, _} = Enum.map_reduce(1..:rand.uniform(3), %{state | n: 0, depth: 1}, fn _, inner -> step(%{inner | n: inner.n + 1}) |> then(fn {spec, inner} -> {spec |> Map.put("name", name <> spec["name"]) |> own_id(name), %{inner | all: [], posts: []}} end) end)
    done(%{"kind" => "transaction", "name" => name, "steps" => steps}, state)
  end
  defp own_id(%{"kind" => "create", "inputs" => inputs} = spec, name), do: %{spec | "inputs" => %{inputs | "id" => ["value", name <> spec["name"]]}}
  defp own_id(spec, _), do: spec
end

defmodule Async.Run do
  require Ash.Tracer

  def run(test) do
    Ash.DataLayer.Ets.stop(Async.Post)
    Async.Log.take()
    context = test["context"] |> Map.reject(fn {_, v} -> is_nil(v) end) |> Async.Build.value()
    {:ok, reactor} = Async.Build.reactor(test["reactor"])
    run = fn -> Reactor.run(reactor, %{}, context, async?: test["async"], max_concurrency: test["max_concurrency"]) end

    result =
      if test["outer"] do
        Ash.Tracer.span :custom, "outer", Async.Tracer do
          run.()
        end
      else
        run.()
      end

    log = Async.Log.take()

    report =
      case result do
        {:ok, value} -> %{"ok" => value(value)}
        {:error, error} -> %{"error" => Support.error(error)}
      end

    posts = Async.Post |> Ash.read!() |> Enum.map(&value/1) |> Enum.sort_by(& &1["id"])
    spans = Enum.group_by(for(entry <- log, elem(entry, 0) == :span, do: entry), &elem(&1, 2))
    errors = Enum.group_by(for(entry <- log, elem(entry, 0) == :error, do: entry), &elem(&1, 1), &elem(&1, 2))
    Map.merge(report, %{"posts" => posts, "log" => Enum.sort(for({:entry, entry} <- log, do: entry)), "spans" => tree(nil, spans, errors)})
  end

  # What happens at the same time has no order.
  defp tree(parent, spans, errors) do
    Enum.map(spans[parent] || [], fn {_, id, _, type, name} -> [type, name, Enum.sort(errors[id] || []), tree(id, spans, errors)] end) |> Enum.sort()
  end

  def value(%Async.Post{} = post), do: post |> Map.take([:id, :title, :owner, :org]) |> Map.new(fn {k, v} -> {to_string(k), v} end)
  def value(list) when is_list(list), do: Enum.map(list, &value/1)
  def value(map) when is_map(map) and not is_struct(map), do: Map.new(map, fn {k, v} -> {to_string(k), value(v)} end)
  def value(value), do: value
end

{count, file, limit} = Support.arguments()
Support.prepare()
Application.put_env(:ash, :tracer, [Async.Tracer])
Async.Log.start()
Support.write(file, for(index <- 1..count, do: Support.recorded(Async.Generate.test(index), &Async.Run.run/1)), %{}, limit)
