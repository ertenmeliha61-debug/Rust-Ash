# Random reactors, as data that both sides can build, with everything that happens when they run.
#
#     mix run --no-compile --no-deps-check engine.exs <seed> <count> <file.json> [<bytes>]
#
# The file has a list of reactors that others compose and recurse, and the cases with their results.

Code.require_file("support.exs", __DIR__)

defmodule Fuzz.State do
  use Agent
  def start, do: Agent.start_link(fn -> reset_state(%{}) end, name: __MODULE__)
  defp reset_state(script), do: %{script: script, counts: %{}, log: []}
  def reset(script), do: Agent.update(__MODULE__, fn _ -> reset_state(script) end)
  def log(entry), do: Agent.update(__MODULE__, &%{&1 | log: [entry | &1.log]})
  def take_log, do: Agent.get_and_update(__MODULE__, &{Enum.reverse(&1.log), %{&1 | log: []}})
  def script, do: Agent.get(__MODULE__, & &1.script)

  # How often this was called before.
  def count(key) do
    Agent.get_and_update(__MODULE__, fn state ->
      count = Map.get(state.counts, key, 0)
      {count, %{state | counts: Map.put(state.counts, key, count + 1)}}
    end)
  end
end

defmodule Fuzz.Steps do
  alias Fuzz.State

  # `:a`, `{:compose, :a}` or `{Reactor.Step.Map, :m, :a, 0}`
  def base({Reactor.Step.Map, _map, step, _index}), do: base(step)
  def base({:compose, step}), do: base(step)
  def base(name) when is_atom(name), do: to_string(name)
  def base(name), do: inspect(name)
  defp index({Reactor.Step.Map, _map, _step, index}), do: index
  defp index(_), do: 0

  # What the script says about this call of a function of a step.
  def behaviour(callback, name) do
    outcomes = get_in(State.script(), [base(name), callback]) || []
    count = State.count({callback, name}) + index(name)
    Enum.at(outcomes, count) || List.last(outcomes) || ["ok", 1]
  end

  def run(arguments, context) do
    name = context.current_step.name
    State.log(["run", inspect(name), json(arguments), context.current_try, json(context.retries_remaining)])
    outcome(behaviour("run", name), arguments)
  end

  def compensate(reason, arguments, context) do
    name = context.current_step.name
    State.log(["compensate", inspect(name), text(reason), json(arguments)])

    case behaviour("compensate", name) do
      ["ok", _] -> :ok
      ["continue", n] -> {:continue, n}
      ["retry", nil] -> :retry
      ["retry", reason] -> {:retry, reason}
      ["error", reason] -> {:error, reason}
      ["raise", reason] -> raise reason
    end
  end

  def undo(value, arguments, context) do
    name = context.current_step.name
    State.log(["undo", inspect(name), json(value), json(arguments), context.current_try])

    case behaviour("undo", name) do
      ["ok", _] -> :ok
      ["retry", nil] -> :retry
      ["retry", reason] -> {:retry, reason}
      ["error", reason] -> {:error, reason}
    end
  end

  def backoff(reason, arguments, context) do
    State.log(["backoff", inspect(context.current_step.name), text(reason), json(arguments)])
    1
  end

  def guard(number, arguments, context) do
    name = context.current_step.name
    State.log(["guard", number, inspect(name), json(arguments)])

    case behaviour("guard#{number}", name) do
      ["ok", _] -> :cont
      ["raise", reason] -> raise reason
      ["skip", outcome] -> {:halt, outcome(outcome, arguments)}
    end
  end

  def where(number, arguments, context) do
    name = context.current_step.name
    State.log(["where", number, inspect(name), json(arguments)])
    behaviour("guard#{number}", name) |> hd() == "ok"
  end

  def transform(value, key) do
    State.log(["transform", key, json(value)])

    case behaviour("transform", String.to_atom(key)) do
      ["ok", n] -> if is_map(value), do: Map.put(value, :zchanged, n), else: [value, n]
      ["raise", reason] -> raise reason
      ["error", _] -> value
    end
  end

  def before_all(arguments, context, steps) do
    name = context.current_step.name
    State.log(["before_all", inspect(name), json(arguments)])

    case behaviour("before", name) do
      ["ok", n] -> {:ok, Map.put(arguments, :added, n), Map.put(context, :factor, n), steps}
      ["error", reason] -> {:error, reason}
      ["raise", reason] -> raise reason
    end
  end

  def after_all(results, name) do
    State.log(["after_all", name, json(results)])
    outcome(behaviour("after", String.to_atom(name)), results)
  end

  def around(arguments, context, steps, callback) do
    name = context.current_step.name
    State.log(["around", inspect(name), json(arguments)])

    with {:ok, results} <- callback.(arguments, context, steps) do
      State.log(["around_done", inspect(name), json(results)])
      outcome(behaviour("after", name), results)
    end
  end

  def matches?(value, name, limit) do
    State.log(["matches", name, limit, json(value)])
    sum(value) > limit
  end

  def exit?(result, name) do
    State.log(["exit", name, json(result)])
    hd(behaviour("exit", String.to_atom(name))) == "ok"
  end

  defp outcome(["ok", n], arguments), do: {:ok, sum(arguments) + n}
  defp outcome(["map", n], arguments), do: {:ok, %{n: sum(arguments) + n}}
  defp outcome(["steps", n, name, specs], arguments) do
    new_steps = Enum.map(specs, &new_step(&1, name))
    {:ok, sum(arguments) + n, new_steps}
  end
  defp outcome(["list", n], arguments), do: {:ok, Enum.map(1..n//1, &(&1 + sum(arguments)))}
  defp outcome(["error", reason], _), do: {:error, reason}
  defp outcome(["raise", reason], _), do: raise(reason)
  defp outcome(["retry", nil], _), do: :retry
  defp outcome(["retry", reason], _), do: {:retry, reason}
  defp outcome(["halt", n], _), do: {:halt, n}

  # Steps that are added by another step need a reference of their own, or they replace each other.
  defp new_step(spec, _name) do
    name = String.to_atom(spec["name"])
    arguments = Enum.map(spec["args"], &Fuzz.Build.engine_argument/1)
    options = Fuzz.Build.anon(spec)
    step = Reactor.Builder.new_step!(name, {Reactor.Step.AnonFn, options}, arguments, async?: spec["async"], max_retries: spec["max_retries"] || :infinity)
    %{step | ref: name}
  end

  def sum(n) when is_integer(n), do: n
  def sum(list) when is_list(list), do: list |> Enum.map(&sum/1) |> Enum.sum()
  def sum(map) when is_map(map), do: map |> Map.values() |> sum()
  def sum(_), do: 0

  def text(nil), do: nil
  def text(reason) when is_binary(reason), do: reason
  def text(reason) when is_exception(reason), do: Fuzz.Report.clean(Exception.message(reason))
  def text(reason), do: inspect(reason)

  def json(value) when is_struct(value), do: "..."
  def json(value) when is_map(value), do: Map.new(value, fn {k, v} -> {if(is_atom(k), do: to_string(k), else: inspect(k)), json(v)} end)
  def json(value) when is_list(value), do: Enum.map(value, &json/1)
  def json(value) when is_tuple(value) or is_function(value), do: "..."
  def json(:infinity), do: nil
  def json(value), do: value
end

defmodule Fuzz.First do
  use Reactor.Middleware
  def init(context), do: Fuzz.Watch.init("first", context)
  def complete(result, _), do: Fuzz.Watch.complete("first", result)
  def error(error, _), do: Fuzz.Watch.error("first", error)
  def halt(context), do: Fuzz.Watch.halt("first", context)
  def event(event, step, context), do: Fuzz.Watch.event("first", event, step, context)
end

defmodule Fuzz.Second do
  use Reactor.Middleware
  def init(context), do: Fuzz.Watch.init("second", context)
  def complete(result, _), do: Fuzz.Watch.complete("second", result)
  def error(error, _), do: Fuzz.Watch.error("second", error)
  def halt(context), do: Fuzz.Watch.halt("second", context)
end

defmodule Fuzz.Watch do
  alias Fuzz.{State, Steps}

  defp says(name, callback, done) do
    State.log([callback, name])

    case Steps.behaviour(callback, String.to_atom(name)) do
      ["ok", _] -> done.()
      ["error", reason] -> {:error, reason}
    end
  end

  def init(name, context), do: says(name, "init", fn -> {:ok, Map.update(context, :runs, 1, &(&1 + 1))} end)
  def complete(name, result), do: says(name, "complete", fn -> {:ok, [result, 1]} end)
  def error(name, _error), do: says(name, "error", fn -> :ok end)
  def halt(name, context), do: says(name, "halt", fn -> {:ok, context} end)

  def event(name, event, step, _context) do
    {kind, payload} =
      case event do
        {kind, payload} -> {kind, payload}
        {kind, _guard, payload} -> {kind, payload}
        kind -> {kind, nil}
      end

    payload =
      cond do
        kind in [:process_start, :process_terminate, :guard_pass] -> nil
        internal?(step) -> nil
        kind in [:run_error, :undo_error, :compensate_start, :compensate_error] -> Steps.text(Map.get(payload, :error, "..."))
        kind == :guard_fail -> guard_result(payload)
        true -> Steps.json(payload)
      end

    if kind not in [:process_start, :process_terminate], do: State.log(["event", name, to_string(kind), inspect(step.name), payload])
    :ok
  end

  defp guard_result({:ok, value}), do: ["ok", Steps.json(value)]
  defp guard_result({:ok, value, _}), do: ["ok", Steps.json(value)]
  defp guard_result({kind, reason}), do: [to_string(kind), Steps.text(reason)]
  defp guard_result(kind), do: [to_string(kind), nil]

  # What these steps get and return only matters for the reactor.
  defp internal?(%{impl: {Reactor.Step.AnonFn, options}}), do: is_tuple(options[:run])
  defp internal?(%{impl: {module, _}}), do: module in [Reactor.Step.Map, Reactor.Step.Compose, Reactor.Step.Switch, Reactor.Step.Recurse, Reactor.Step.ReturnArgument]
  defp internal?(%{impl: module}), do: module in [Reactor.Step.Fail]
end

defmodule Fuzz.Build do
  alias Reactor.{Argument, Builder, Dsl}
  alias Reactor.Template.{Element, Input, Result, Value}

  def template(["input", name | path]), do: %Input{name: atom(name), sub_path: keys(path)}
  def template(["result", name | path]), do: %Result{name: atom(name), sub_path: keys(path)}
  def template(["element", name | path]), do: %Element{name: atom(name), sub_path: keys(path)}
  def template(["value", value]), do: %Value{value: value(value)}
  defp keys(path), do: Enum.map(path, &atom/1)
  defp atom(name), do: String.to_atom(name)
  def value(map) when is_map(map), do: Map.new(map, fn {k, v} -> {atom(k), value(v)} end)
  def value(other), do: other

  def anon(spec) do
    [
      run: &Fuzz.Steps.run/2,
      compensate: if(spec["compensate"], do: &Fuzz.Steps.compensate/3),
      undo: if(spec["undo"], do: &Fuzz.Steps.undo/3),
      backoff: if(spec["backoff"], do: &Fuzz.Steps.backoff/3)
    ]
  end

  def argument(spec) do
    transform = if key = spec["transform"], do: &Fuzz.Steps.transform(&1, key)
    %Dsl.Argument{name: atom(spec["name"]), source: template(spec["source"]), transform: transform}
  end

  def engine_argument(spec),
    do: %Argument{name: atom(spec["name"]), source: template(spec["source"])}

  defp arguments(spec) do
    waits = Enum.map(spec["wait_for"] || [], &%Dsl.WaitFor{names: [atom(&1)]})
    Enum.map(spec["args"] || [], &argument/1) ++ waits
  end

  defp guards(spec) do
    (spec["guards"] || [])
    |> Enum.with_index()
    |> Enum.map(fn
      {"guard", index} -> %Dsl.Guard{fun: &Fuzz.Steps.guard(index, &1, &2)}
      {"where", index} -> %Dsl.Where{predicate: &Fuzz.Steps.where(index, &1, &2)}
    end)
  end

  defp transform_all(spec), do: if(key = spec["transform"], do: &Fuzz.Steps.transform(&1, key))

  def entity(%{"kind" => "step"} = spec) do
    [run: run, compensate: compensate, undo: undo, backoff: backoff] = anon(spec)

    %Dsl.Step{
      name: atom(spec["name"]),
      arguments: arguments(spec),
      guards: guards(spec),
      async?: spec["async"],
      max_retries: spec["max_retries"] || :infinity,
      transform: transform_all(spec),
      run: run,
      compensate: compensate,
      undo: undo,
      backoff: backoff
    }
  end

  def entity(%{"kind" => "collect"} = spec),
    do: %Dsl.Collect{name: atom(spec["name"]), arguments: arguments(spec), guards: guards(spec), transform: transform_all(spec)}

  def entity(%{"kind" => "flunk"} = spec),
    do: %Dsl.Flunk{name: atom(spec["name"]), arguments: arguments(spec), guards: guards(spec), message: spec["message"]}

  def entity(%{"kind" => "compose"} = spec) do
    %Dsl.Compose{
      name: atom(spec["name"]),
      arguments: arguments(spec),
      guards: guards(spec),
      reactor: Module.concat(Fuzz.Reactors, spec["reactor"]),
      support_undo?: spec["support_undo"],
      allow_async?: spec["allow_async"],
      async?: spec["async"]
    }
  end

  def entity(%{"kind" => "recurse"} = spec) do
    name = spec["name"]

    %Dsl.Recurse{
      name: atom(name),
      arguments: arguments(spec),
      guards: guards(spec),
      reactor: Module.concat(Fuzz.Reactors, spec["reactor"]),
      max_iterations: spec["max_iterations"],
      exit_condition: if(spec["exit"], do: &Fuzz.Steps.exit?(&1, name)),
      async?: true
    }
  end

  def entity(%{"kind" => "map"} = spec) do
    %Dsl.Map{
      name: atom(spec["name"]),
      arguments: arguments(spec),
      guards: guards(spec),
      source: template(spec["source"]),
      steps: Enum.map(spec["steps"], &entity/1),
      return: atom(spec["return"]),
      batch_size: spec["batch_size"],
      allow_async?: spec["allow_async"]
    }
  end

  def entity(%{"kind" => "switch"} = spec) do
    name = spec["name"]

    %Dsl.Switch{
      name: atom(name),
      on: template(spec["on"]),
      allow_async?: spec["allow_async"],
      matches:
        Enum.map(spec["matches"], fn branch ->
          limit = branch["limit"]
          %Dsl.Switch.Match{predicate: &Fuzz.Steps.matches?(&1, name, limit), steps: Enum.map(branch["steps"], &entity/1), return: branch["return"] && atom(branch["return"])}
        end),
      default:
        if branch = spec["default"] do
          %Dsl.Switch.Default{steps: Enum.map(branch["steps"], &entity/1), return: branch["return"] && atom(branch["return"])}
        end
    }
  end

  def entity(%{"kind" => "group"} = spec) do
    name = spec["name"]

    %Dsl.Group{
      name: atom(name),
      arguments: arguments(spec),
      guards: guards(spec),
      before_all: &Fuzz.Steps.before_all/3,
      after_all: &Fuzz.Steps.after_all(&1, name),
      steps: Enum.map(spec["steps"], &entity/1),
      allow_async?: spec["allow_async"]
    }
  end

  def entity(%{"kind" => "around"} = spec) do
    %Dsl.Around{
      name: atom(spec["name"]),
      arguments: arguments(spec),
      guards: guards(spec),
      fun: &Fuzz.Steps.around/4,
      steps: Enum.map(spec["steps"], &entity/1),
      allow_async?: spec["allow_async"]
    }
  end

  def input(spec) do
    transform = if key = spec["transform"], do: &Fuzz.Steps.transform(&1, key)
    %Dsl.Input{name: atom(spec["name"]), transform: transform}
  end

  def middleware("first"), do: Fuzz.First
  def middleware("second"), do: Fuzz.Second

  # What `Reactor.Info.to_struct/1` and the transformer do for a module.
  def reactor(spec) do
    entities = Enum.map(spec["inputs"], &input/1) ++ Enum.map(spec["steps"], &entity/1)

    with {:ok, reactor} <- Reactor.Utils.reduce_while_ok(entities, Builder.new(:main), &Dsl.Build.build/2) do
      reactor = %{reactor | return: atom(spec["return"])}
      reactor = Enum.reduce(spec["middleware"], reactor, &Builder.add_middleware!(&2, middleware(&1)))
      Reactor.Planner.plan(reactor)
    end
  end

  # Composed reactors have to be modules. The entities of the DSL are replaced by the built ones.
  def compile(spec) do
    module = Module.concat(Fuzz.Reactors, spec["name"])

    Code.eval_quoted(
      quote do
        defmodule unquote(module) do
          use Reactor
          unquote_splicing(Enum.map(spec["inputs"], &quote(do: input(unquote(atom(&1["name"]))))))

          middlewares do
            unquote_splicing(Enum.map(spec["middleware"], &quote(do: middleware(unquote(middleware(&1))))))
          end

          unquote_splicing(Enum.map(spec["steps"], &step_source/1))
          return unquote(atom(spec["return"]))
        end
      end
    )
  end

  defp step_source(%{"kind" => "step"} = spec) do
    quote do
      step unquote(atom(spec["name"])) do
        unquote_splicing(Enum.map(spec["args"], fn argument ->
          quote do: argument(unquote(atom(argument["name"])), unquote(Macro.escape(template(argument["source"]))))
        end))
        unquote_splicing(Enum.map(spec["wait_for"], &quote(do: wait_for(unquote(atom(&1))))))
        run &Fuzz.Steps.run/2
        unquote_splicing(if spec["compensate"], do: [quote(do: compensate(&Fuzz.Steps.compensate/3))], else: [])
        unquote_splicing(if spec["undo"], do: [quote(do: undo(&Fuzz.Steps.undo/3))], else: [])
        max_retries unquote(spec["max_retries"] || :infinity)
        async? unquote(spec["async"])
      end
    end
  end

  defp step_source(%{"kind" => "collect"} = spec) do
    quote do
      collect unquote(atom(spec["name"])) do
        unquote_splicing(Enum.map(spec["args"], fn argument ->
          quote do: argument(unquote(atom(argument["name"])), unquote(Macro.escape(template(argument["source"]))))
        end))
      end
    end
  end

  defp step_source(%{"kind" => "compose"} = spec) do
    quote do
      compose unquote(atom(spec["name"])), unquote(Module.concat(Fuzz.Reactors, spec["reactor"])) do
        unquote_splicing(Enum.map(spec["args"], fn argument ->
          quote do: argument(unquote(atom(argument["name"])), unquote(Macro.escape(template(argument["source"]))))
        end))
        support_undo? unquote(spec["support_undo"])
        allow_async? unquote(spec["allow_async"])
        async? unquote(spec["async"])
      end
    end
  end
end

defmodule Fuzz.Report do
  alias Fuzz.Steps

  def error(error) do
    case error do
      %{__struct__: module, errors: errors} when module in [Reactor.Error.Invalid, Reactor.Error.Unknown, Reactor.Error.Internal, Reactor.Error.Validation] ->
        %{"class" => module |> Module.split() |> List.last(), "errors" => Enum.map(errors, &error/1)}

      %{__exception__: true} ->
        step = Map.get(error, :step)
        step = if is_map(step), do: step.name, else: step
        %{"error" => inspect(error.__struct__), "step" => step && inspect(step), "text" => clean(Exception.message(error))}

      other ->
        %{"raw" => Steps.text(other)}
    end
  end

  # Without the dump of the step, and stacktraces.
  def clean(text) do
    text
    |> String.replace(~r/## `(step|argument|retry_count_)`:\n\n.*$/m, "")
    |> String.replace("** (RuntimeError) ", "")
    |> String.replace(~r/^  \(.*\) .*:\d+: .*\n?/m, "")
    |> String.replace(~r/^  .*\.exs?:\d+: .*\n?/m, "")
    |> String.replace(~r/^  :\w+\..*\n?/m, "")
    |> String.replace(~r/\n\s*\n(\s*\n)*/, "\n\n")
    |> String.replace(~r/[ \t]+$/m, "")
    |> String.trim()
  end
end

defmodule Fuzz.Run do
  alias Fuzz.{Build, Report, State, Steps}

  def run(%{"reactor" => spec, "script" => script, "inputs" => inputs} = test) do
    State.reset(script)

    case Build.reactor(spec) do
      {:ok, reactor} ->
        options = [async?: test["async"]] ++ if(n = test["max_iterations"], do: [max_iterations: n], else: [])
        go(reactor, Build.value(inputs), options ++ [fully_reversible?: test["undo"]], test["resume"], [])

      {:error, error} ->
        [%{"invalid" => Report.error(error)}]
    end
  end

  def diagram(test) do
    {:ok, reactor} = Build.reactor(test["reactor"])
    {:ok, text} = Reactor.Mermaid.to_mermaid(reactor, output: :binary)
    # The step that returns the result of a branch has the same id as the switch, and the message of
    # `flunk` is not an argument in the port
    text
    |> String.replace("Fuzz.Reactors.", ":")
    |> String.split("\n")
    |> Enum.map(&String.trim/1)
    |> Enum.reject(&(&1 == "" or &1 =~ "ReturnArgument" or &1 =~ "|message|" or &1 =~ "value_flunked"))
  rescue
    # Diagrams of groups fail when a step does not have a simple name
    _ -> nil
  end

  defp go(reactor, inputs, options, resume, done) do
    result = try do Reactor.run(reactor, inputs, %{}, options) rescue error -> {:raised, error} end
    log = State.take_log()

    case result do
      {:ok, value} -> done ++ [%{"log" => log, "ok" => Steps.json(value)}]
      {:ok, value, reactor} -> done ++ [%{"log" => log, "ok" => Steps.json(value)}, undo(reactor)]
      {:error, error} -> done ++ [%{"log" => log, "error" => Report.error(error)}]
      {:raised, error} -> done ++ [%{"log" => log, "raised" => Report.error(error)}]
      {:halted, reactor} when resume > 0 -> go(reactor, inputs, options, resume - 1, done ++ [%{"log" => log, "halted" => true}])
      {:halted, _} -> done ++ [%{"log" => log, "halted" => true}]
    end
  end

  defp undo(reactor) do
    result = Reactor.undo(reactor, %{}, [])
    log = State.take_log()

    case result do
      :ok -> %{"log" => log, "ok" => "undone"}
      {:error, error} -> %{"log" => log, "error" => Report.error(error)}
    end
  end
end

defmodule Fuzz.Generate do
  # What the generator avoids, because the original does not do there what it documents:
  # transforms of arguments that are values, elements or transformed inputs, transforms inside of
  # groups, steps that are undone inside of a group before a later step fails, switches inside of
  # maps, reactors that halt inside of others, and recursion without a maximum.

  defp chance(percent), do: :rand.uniform(100) <= percent
  defp pick(list), do: Enum.random(list)
  defp number, do: :rand.uniform(20) - 5
  @reasons ["oh no", "it broke", "too bad"]

  # Names that are replaced later, when the order of the steps is known.
  def names(prefix), do: for(a <- ?a..?z, do: "@" <> prefix <> <<a>>) |> Enum.shuffle()

  # Steps that are ready at the same time start in the order of their atoms, which are numbered when
  # the runtime sees them for the first time. That is the order of the source, as long as no other
  # module uses the same names. So the names are given in the order of the source.
  # The names of steps, also of the ones inside of the reactors that others compose and recurse.
  def names do
    prefixes = ["s" | Enum.map(1..14, &"c#{&1}_")] ++ Enum.map(1..6, &"r#{&1}_")
    for prefix <- prefixes, n <- 1..40, suffix <- ["", "a", "b"], do: Support.name(prefix, n) <> suffix
  end

  defp rename(term, steps, prefix) do
    names =
      steps
      |> names_in_order()
      |> Enum.with_index(1)
      |> Map.new(fn {name, n} -> {name, Support.name(prefix, n)} end)

    replace(term, names)
  end

  defp names_in_order(steps), do: Enum.flat_map(steps, &[&1["name"] | names_in_order(children(&1))])

  defp replace(term, names) when is_map(term) do
    Map.new(term, fn {key, value} -> {Map.get(names, key, key), replace(value, names)} end)
  end

  defp replace(term, names) when is_list(term), do: Enum.map(term, &replace(&1, names))
  defp replace(term, names) when is_binary(term), do: Map.get(names, term, term)
  defp replace(term, _), do: term

  # -- Reactors that others run

  def pool do
    composed = Enum.reduce(1..14, [], fn index, pool -> pool ++ [inner("C#{index}", pool, true)] end)
    recursed = for index <- 1..6, do: inner("R#{index}", [], false)
    {composed, recursed}
  end

  defp inner(name, pool, undo?) do
    prefix = String.downcase(name)
    inputs = if undo?, do: Enum.take(["n", "m"], :rand.uniform(2)), else: ["n"]
    state = %{names: names(prefix), sources: Enum.map(inputs, &{["input", &1], :int}), undo: undo?, plain: true, kinds: []}

    {steps, state} =
      Enum.map_reduce(1..:rand.uniform(4), state, fn _, state ->
        if pool != [] and chance(15) do
          compose(state, pool)
        else
          step(state)
        end
      end)

    # The result of a recursed reactor is its next input
    {steps, return} =
      if undo? do
        {steps, List.last(steps)["name"]}
      else
        [last | _] = state.names
        {source, _} = pick(state.sources)
        {steps ++ [%{"kind" => "collect", "name" => last, "args" => [%{"name" => "n", "source" => source}]}], last}
      end

    steps = Enum.shuffle(steps)
    reactor = %{"name" => name, "inputs" => Enum.map(inputs, &%{"name" => &1}), "steps" => steps, "return" => return, "middleware" => if(chance(20), do: ["first"], else: [])}
    rename(reactor, steps, prefix <> "_")
  end

  # -- Steps

  defp take_name(%{names: [name | names]} = state), do: {name, %{state | names: names}}
  defp add_source(state, name, type), do: %{state | sources: [{["result", name], type} | state.sources]}

  defp source(state, path?) do
    cond do
      state.sources == [] or chance(15) -> ["value", pick([number(), [number(), number()], %{"n" => number()}])]
      true ->
        {source, type} = pick(state.sources)
        cond do
          type == :map and path? and chance(60) -> source ++ ["n"]
          true -> source
        end
    end
  end

  defp args(state, max \\ 3) do
    count = :rand.uniform(max + 1) - 1

    for name <- Enum.take(["x", "y", "z"], count) do
      source = source(state, true)
      can_transform = not state.plain and hd(source) == "result" or (hd(source) == "input" and Enum.at(source, 1) not in Map.get(state, :transformed, []) and not state.plain)
      transform = if can_transform and chance(12), do: %{"transform" => "t#{:rand.uniform(1000)}"}, else: %{}
      # Only one of them, because the order in which arguments are looked at depends on the kind of step
      source = if name == "x" and hd(source) != "value" and length(source) == 2 and chance(1), do: source ++ ["missing"], else: source
      # A path of a transformed input is lost
      source = if hd(source) == "input" and Enum.at(source, 1) in Map.get(state, :transformed, []), do: Enum.take(source, 2), else: source
      Map.merge(%{"name" => name, "source" => source}, transform)
    end
  end

  defp waits(state) do
    names = for {["result", name], _} <- state.sources, do: name
    if names != [] and chance(25), do: [pick(names)], else: []
  end

  defp guards(state), do: if(state.plain, do: [], else: (if chance(12), do: Enum.take_random(["guard", "where"], :rand.uniform(2)), else: []))

  defp step(state) do
    {name, next} = take_name(state)
    compensate = chance(35)

    step = %{
      "kind" => "step",
      "name" => name,
      "args" => args(state),
      "wait_for" => waits(state),
      "guards" => guards(state),
      "async" => chance(80),
      "compensate" => compensate,
      "undo" => state.undo and chance(60),
      "backoff" => compensate and chance(20) and not state.plain,
      "max_retries" => if(compensate, do: :rand.uniform(4) - 1, else: pick([nil, nil, 0, 1, 2]))
    }

    step = if not state.plain and chance(8), do: Map.put(step, "transform", "t#{:rand.uniform(1000)}"), else: step
    type = pick([:int, :int, :map])
    {step, next |> add_source(name, type) |> Map.update(:types, %{name => type}, &Map.put(&1, name, type))}
  end

  defp compose(state, pool) do
    {name, next} = take_name(state)
    inner = pick(pool)
    args = for input <- inner["inputs"], do: %{"name" => input["name"], "source" => source(%{state | sources: Enum.filter(state.sources, &(elem(&1, 1) == :int))}, false)}

    {%{"kind" => "compose", "name" => name, "reactor" => inner["name"], "args" => args, "guards" => guards(state), "support_undo" => chance(80), "allow_async" => chance(80), "async" => chance(90)},
     add_source(next, name, :any)}
  end

  # Steps inside of others get the raw value of an input that is transformed
  defp without_transformed(state) do
    %{state | sources: Enum.reject(state.sources, fn {source, _} -> hd(source) == "input" and Enum.at(source, 1) in Map.get(state, :transformed, []) end)}
  end

  defp container(kind, state, pool) do
    {name, state} = take_name(state)
    all = state.sources
    {spec, state} = contents(kind, name, without_transformed(state), pool)
    {spec, %{state | sources: [hd(state.sources) | all]}}
  end

  defp contents(kind, name, state, pool) do

    case kind do
      "map" ->
        lists = for {source, :list} <- state.sources, do: source
        list = pick([["value", Enum.map(1..:rand.uniform(4)//1, fn _ -> number() end)], ["value", []] | lists ++ lists ++ lists])
        outer = if chance(50), do: Enum.take_random(state.sources, 2), else: []
        inner = %{state | sources: [{["element", name], :any} | outer]}
        {steps, inner} = Enum.map_reduce(1..:rand.uniform(3), inner, fn _, inner ->
          cond do
            pool != [] and chance(8) -> compose(%{inner | sources: Enum.filter(inner.sources, &(elem(&1, 1) == :int))}, pool) |> then(fn {step, next} -> {step, %{next | sources: next.sources ++ inner.sources}} end)
            true -> step(inner)
          end
        end)
        steps = without_element_transforms(steps)
        composes = Enum.any?(steps, &(&1["kind"] == "compose"))
        args = if composes, do: [], else: args(state, 1) |> Enum.map(&Map.put(&1, "name", "extra"))
        spec = %{"kind" => "map", "name" => name, "source" => list, "args" => args, "guards" => guards(state), "steps" => Enum.shuffle(steps), "return" => pick(steps)["name"], "batch_size" => pick([1, 2, 100]), "allow_async" => chance(30)}
        {spec, %{state | names: inner.names} |> put_types(inner) |> add_source(name, :list)}

      "switch" ->
        {branches, state} = Enum.map_reduce(1..:rand.uniform(2), state, fn _, state -> branch(state) end)
        {default, state} = if chance(50), do: branch(state), else: {nil, state}
        spec = %{"kind" => "switch", "name" => name, "on" => source(state, false), "matches" => Enum.map(branches, &Map.put(&1, "limit", number())), "default" => default, "allow_async" => chance(80)}
        {spec, add_source(state, name, :any)}

      kind when kind in ["group", "around"] ->
        args = args(state, 2)
        inputs = for {["input", _], _} = source <- state.sources, do: source
        inner = %{state | sources: Enum.map(args, &{["input", &1["name"]], :any}) ++ inputs, plain: true, undo: state.undo and state.kinds == []}
        {steps, inner} = Enum.map_reduce(1..:rand.uniform(3), inner, fn _, inner -> step(inner) end)
        # The order of steps that are ready at the same time is the reverse one there
        steps = Enum.zip_with([nil | steps], steps, fn previous, step -> if previous, do: Map.put(step, "wait_for", [previous["name"]]), else: step end)
        spec = %{"kind" => kind, "name" => name, "args" => args, "guards" => guards(state), "steps" => Enum.shuffle(steps), "allow_async" => chance(50)}
        {spec, %{state | names: inner.names} |> put_types(inner) |> add_source(name, :int)}
    end
  end

  defp put_types(state, inner), do: Map.put(state, :types, Map.merge(Map.get(state, :types, %{}), Map.get(inner, :types, %{})))

  # The transform of an element is ignored
  defp without_element_transforms(steps) do
    Enum.map(steps, fn step ->
      Map.update!(step, "args", fn args -> Enum.map(args, &if(hd(&1["source"]) == "element", do: Map.delete(&1, "transform"), else: &1)) end)
    end)
  end

  defp branch(state) do
    {steps, inner} = Enum.map_reduce(1..:rand.uniform(2), state, fn _, inner -> step(inner) end)
    {%{"steps" => Enum.shuffle(steps), "return" => if(chance(70), do: pick(steps)["name"])}, %{state | names: inner.names} |> put_types(inner)}
  end

  defp recurse(state, pool) do
    {name, next} = take_name(state)
    inner = pick(pool)
    ints = Enum.filter(state.sources, &(elem(&1, 1) == :int))
    spec = %{"kind" => "recurse", "name" => name, "reactor" => inner["name"], "args" => [%{"name" => "n", "source" => source(%{state | sources: ints}, false)}], "guards" => guards(state), "max_iterations" => :rand.uniform(4), "exit" => chance(50)}
    {spec, add_source(next, name, :map)}
  end

  defp helper("collect", state) do
    {name, next} = take_name(state)
    {%{"kind" => "collect", "name" => name, "args" => args(state), "wait_for" => waits(state), "guards" => guards(state)}, add_source(next, name, :any)}
  end

  defp helper("flunk", state) do
    {name, next} = take_name(state)
    # Guards of these steps also get the message
    {%{"kind" => "flunk", "name" => name, "args" => args(state), "wait_for" => waits(state), "guards" => [], "message" => "flunked"}, add_source(next, name, :any)}
  end

  # -- Cases

  # With more than 32 steps in the plan, the order depends on hashes.
  defp size(steps, factor) do
    Enum.sum_by(steps, fn step ->
      transforms = Enum.count(step["args"] || [], & &1["transform"]) + if(step["transform"], do: 1, else: 0)
      inner = if step["kind"] == "map", do: factor * min(4, step["batch_size"]), else: if(step["kind"] == "switch", do: factor, else: 0)
      factor * (1 + transforms) + if(inner > 0, do: size(children(step), inner), else: 0)
    end)
  end

  def small_test(pool, index) do
    test = test(pool, index)
    if size(test["reactor"]["steps"], 1) + 3 > 30, do: small_test(pool, index), else: test
  end

  def test({composed, recursed}, index) do
    inputs =
      Enum.take([{"in1", :int, number()}, {"in2", :list, Enum.map(1..3, fn _ -> number() end)}, {"in3", :map, %{"n" => number()}}], :rand.uniform(4) - 1)

    transformed = for {name, _, _} <- inputs, chance(15), do: name
    sources = for {name, type, _} <- inputs, do: {["input", name], if(name in transformed, do: :any, else: type)}
    lonely = chance(6)
    state = %{names: names(""), sources: sources, transformed: transformed, undo: true, plain: false, kinds: [], types: %{}}
    count = if lonely, do: 1, else: :rand.uniform(6)

    {steps, state} =
      Enum.map_reduce(1..count, state, fn _, state ->
        kind = if lonely, do: pick(["group", "around"]), else: pick(List.duplicate("step", 12) ++ ["compose", "compose", "map", "map", "switch", "switch", "group", "around", "recurse", "collect"] ++ if(chance(10), do: ["flunk"], else: []))
        state = %{state | kinds: if(lonely, do: [], else: [kind])}

        case kind do
          "step" -> step(state)
          "compose" -> compose(state, composed)
          "recurse" -> recurse(state, recursed)
          kind when kind in ["collect", "flunk"] -> helper(kind, state)
          kind -> container(kind, state, composed)
        end
      end)

    reactor = %{
      "inputs" => for({name, _, _} <- inputs, do: if(name in transformed, do: %{"name" => name, "transform" => name}, else: %{"name" => name})),
      "middleware" => pick([[], ["first"], ["first", "second"]]),
      "steps" => steps |> Enum.shuffle() |> with_one_delay(),
      "return" => pick(steps)["name"]
    }

    async = rem(index, 5) == 0
    trouble = if async, do: 0, else: pick([0, 6, 12, 25])

    # Whether a delay is over when an iteration starts depends on the speed of the machine
    delays = Jason.encode!(reactor) =~ ~s("backoff":true)
    dynamic = if not lonely and chance(12), do: pick_dynamic(reactor["steps"])

    test = %{
      "id" => index,
      "async" => async,
      "inputs" => Map.new(inputs, fn {name, _, value} -> {name, value} end),
      "reactor" => reactor,
      "script" => script(reactor, composed ++ recursed, Map.get(state, :types, %{}), trouble, lonely, dynamic),
      "max_iterations" => if(not async and not delays and chance(20), do: :rand.uniform(12)),
      "resume" => 40,
      "undo" => not lonely and not async and chance(40)
    }

    test = rename(test, reactor["steps"], "s")
    # The steps that a step adds come right after it
    if dynamic do
      parent = Enum.at(names_in_order(test["reactor"]["steps"]), Enum.find_index(names_in_order(reactor["steps"]), &(&1 == dynamic)))
      replace(test, %{"@one" => parent <> "a", "@two" => parent <> "b"})
    else
      test
    end
  end

  # Which of several steps goes on first depends on how long everything else takes.
  defp with_one_delay(steps) do
    delayed = Enum.find(steps, & &1["backoff"])
    without = without_delays(steps)
    if delayed, do: Enum.map(without, &if(&1["name"] == delayed["name"], do: delayed, else: &1)), else: without
  end

  defp without_delays(term) when is_map(term), do: Map.new(term, fn {key, value} -> {key, if(key == "backoff", do: false, else: without_delays(value))} end)
  defp without_delays(term) when is_list(term), do: Enum.map(term, &without_delays/1)
  defp without_delays(term), do: term

  defp pick_dynamic(steps) do
    case Enum.filter(steps, &(&1["kind"] == "step" and &1["guards"] == [])) do
      [] -> nil
      steps -> pick(steps)["name"]
    end
  end

  # What every function returns, in the order of the calls.
  defp script(reactor, pool, types, trouble, lonely, dynamic) do
    used = used(reactor["steps"], pool)
    top = script_steps(reactor["steps"], types, trouble, lonely, true)
    inner = for reactor <- pool, reactor["name"] in used, step <- script_steps(reactor["steps"], types, trouble, false, false), do: step
    transforms = for key <- transforms(reactor), do: {key, %{"transform" => [if(chance(div(if(lonely, do: 0, else: trouble), 3)), do: pick([["raise", pick(@reasons)], ["error", nil]]), else: ["ok", number()])]}}
    middleware = for name <- ["first", "second"], do: {name, Map.new(["init", "complete", "error", "halt"], &{&1, [if(chance(div(trouble, 8)), do: ["error", pick(@reasons)], else: ["ok", 0])]})}
    script = Map.new(top ++ inner ++ transforms ++ middleware)
    if dynamic, do: add_dynamic(script, dynamic), else: script
  end

  defp used(steps, pool) do
    Enum.flat_map(steps, fn step ->
      own = if name = step["reactor"], do: [name | used(Enum.find(pool, &(&1["name"] == name))["steps"], pool)], else: []
      own ++ used(children(step), pool)
    end)
  end

  defp children(step) do
    branches = List.wrap(step["matches"]) ++ List.wrap(step["default"])
    List.wrap(step["steps"]) ++ Enum.flat_map(branches, & &1["steps"])
  end

  defp transforms(reactor) do
    found = fn found, value ->
      cond do
        is_map(value) -> List.wrap(value["transform"]) ++ Enum.flat_map(Map.values(value), &found.(found, &1))
        is_list(value) -> Enum.flat_map(value, &found.(found, &1))
        true -> []
      end
    end

    found.(found, reactor)
  end

  defp script_steps(steps, types, trouble, lonely, halt?) do
    Enum.flat_map(steps, fn step ->
      container = step["kind"] in ["group", "around"]
      [{step["name"], script_step(step, types, trouble, lonely, halt?)} | script_steps(children(step), types, trouble, lonely, halt? and not container)]
    end)
  end

  defp success(name, types), do: if(types[name] == :map, do: ["map", number()], else: ["ok", number()])

  defp script_step(step, types, trouble, lonely, halt?) do
    done = success(step["name"], types)
    max = step["max_retries"]

    run =
      cond do
        not chance(trouble) -> [done]
        true ->
          bad = [["error", pick(@reasons)], ["raise", pick(@reasons)], ["retry", nil], ["retry", pick(@reasons)]]
          halts = if halt?, do: [["halt", number()]], else: []
          tries = for _ <- 1..:rand.uniform(4), do: pick(bad ++ halts)
          last = if max == nil or chance(40), do: done, else: pick(bad)
          tries = if max == nil, do: Enum.reject(tries, &(hd(&1) == "retry")) ++ Enum.take(Enum.filter(tries, &(hd(&1) == "retry")), 2), else: tries
          tries ++ [last]
      end

    compensate = for _ <- 1..3, do: pick([["ok", 0], ["ok", 0], ["continue", number()], ["retry", nil], ["retry", nil], ["retry", pick(@reasons)], ["error", pick(@reasons)], ["raise", pick(@reasons)]])
    undo = if chance(20), do: Enum.map(1..3, fn _ -> pick([["ok", 0], ["retry", nil], ["retry", "again"], ["error", pick(@reasons)]]) end), else: [["ok", 0]]
    # A step that was skipped to be tried again is not undone, even when it ran later
    undoable = step["undo"] || step["kind"] == "compose"
    skip = fn -> ["skip", pick([["ok", number()], ["error", pick(@reasons)], ["retry", nil], ["halt", number()]] |> Enum.reject(&((hd(&1) == "halt" and not halt?) or (hd(&1) == "retry" and undoable))))] end
    # The guards of a step that composes run twice, and have to say the same
    again = if step["kind"] == "compose", do: [], else: [["ok", 0]]
    guard = fn -> if chance(max(trouble, 20)), do: [pick([skip.(), skip.(), ["raise", pick(@reasons)]]) | again], else: [["ok", 0]] end
    trouble = if lonely, do: 0, else: trouble
    after_ = if chance(trouble), do: [pick([["error", pick(@reasons)], ["raise", pick(@reasons)]])], else: [["ok", number()]]
    before = if chance(div(trouble, 2)), do: [pick([["error", pick(@reasons)], ["raise", pick(@reasons)]])], else: [["ok", number()]]
    exit = Enum.map(1..4, fn _ -> pick([["ok", 0], ["no", 0], ["no", 0]]) end)

    %{"run" => run, "compensate" => compensate, "undo" => undo, "guard0" => guard.(), "guard1" => guard.(), "after" => after_, "before" => before, "exit" => exit}
    |> Map.take(called(step))
  end

  # The functions that a step calls. The others are left out to keep the file small.
  defp called(step) do
    guards = Enum.with_index(step["guards"] || [], fn _, index -> "guard#{index}" end)

    own =
      case step["kind"] do
        "step" -> ["run" | for(name <- ["compensate", "undo"], step[name], do: name)]
        "group" -> ["before", "after"]
        "around" -> ["after"]
        "recurse" -> ["exit"]
        _ -> []
      end

    guards ++ own
  end

  # Lets a step add others.
  defp add_dynamic(script, step) do
    {first, second} = {"@one", "@two"}
    new = fn name, sources -> %{"name" => name, "args" => Enum.map(Enum.with_index(sources), fn {source, index} -> %{"name" => "d#{index}", "source" => source} end), "async" => true, "max_retries" => 0, "compensate" => false, "undo" => chance(50), "backoff" => false} end
    one = new.(first, [["value", number()]])
    two = new.(second, [["result", first]])
    again = new.(step, [["result", first], ["value", number()]])
    added = pick([[one], [one, two], [one, again], [two, one, again]])

    script
    |> Map.put(step, Map.put(script[step], "run", [["steps", number(), step, added], ["ok", number()]]))
    |> Map.put(first, %{"run" => [["ok", number()]], "undo" => [["ok", 0]]})
    |> Map.put(second, %{"run" => [if(chance(30), do: ["error", "added"], else: ["ok", number()])], "undo" => [["ok", 0]]})
  end
end

{count, file, limit} = Support.arguments()
Support.prepare(Fuzz.Generate.names())
Fuzz.State.start()
{composed, recursed} = pool = Fuzz.Generate.pool()
Enum.each(composed ++ recursed, &Fuzz.Build.compile/1)

cases =
  for index <- 1..count do
    test = pool |> Fuzz.Generate.small_test(index) |> Support.recorded(&Fuzz.Run.run/1)
    if rem(index, 4) == 0, do: Map.put(test, "diagram", Fuzz.Run.diagram(test)), else: test
  end
  # A map that runs asynchronously fails when no other step needs its result
  |> Enum.reject(&(&1["async"] and Jason.encode!(&1["expected"]) =~ "MissingResultError"))
  # The port has another message for sources that are not lists
  |> Enum.reject(&(Jason.encode!(&1["expected"]) =~ "Iter.IntoIterable"))

Support.write(file, cases, %{"reactors" => composed ++ recursed}, limit)
