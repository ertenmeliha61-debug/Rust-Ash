# Random calls of actions, with the spans and telemetry events that they cause.
#
#     mix run --no-compile --no-deps-check tracing.exs <seed> <count> <file.json> [<bytes>]

Code.require_file("support.exs", __DIR__)
Code.require_file("encode.exs", __DIR__)

defmodule Trace.Tracer do
  use Ash.Tracer
  def start_span(type, name), do: Log.add(["start", type(type), name])
  def stop_span, do: Log.add(["stop"])
  def set_metadata(type, metadata), do: Log.add(["metadata", metadata(type, metadata)])

  # Hooks have the actor as their tenant
  def metadata(type, metadata) when type in [:before_transaction, :before_action, :after_action, :after_transaction], do: metadata |> Map.delete(:tenant) |> Encode.value()
  # An aggregate can be a name, a tuple or a struct
  def metadata(_, %{aggregates: aggregates} = metadata) do
    names = for aggregate <- aggregates, do: inspect(if(is_tuple(aggregate), do: elem(aggregate, 0), else: aggregate.name))
    metadata |> Encode.value() |> Map.put(":aggregates", names)
  end

  def metadata(_, metadata), do: Encode.value(metadata)
  def set_error(error), do: Log.add(["error", Encode.raised(error)])
  def set_error(error, _), do: Log.add(["error", Encode.raised(error)])
  def set_handled_error(error, _), do: Log.add(["handled", error |> Support.error() |> Encode.sort_errors()])
  def get_span_context, do: :ok
  def set_span_context(_), do: :ok
  def type(type) when is_list(type), do: Enum.map_join(type, ":", &to_string/1)
  def type(type), do: to_string(type)
end

# Only sees some of the spans
defmodule Trace.Actions do
  use Ash.Tracer
  def trace_type?(type), do: type in [:action, :bulk_create, :bulk_update, :bulk_destroy]
  def start_span(type, name), do: Log.add(["actions start", Trace.Tracer.type(type), name])
  def stop_span, do: Log.add(["actions stop"])
  def set_metadata(_type, _), do: :ok
  def set_error(_), do: Log.add(["actions error"])
  def get_span_context, do: :ok
  def set_span_context(_), do: :ok
end

defmodule Trace.Domain do
  use Ash.Domain, validate_config_inclusion?: false
  resources do
    allow_unregistered? true
  end
end

defmodule Trace.Other do
  use Ash.Domain, validate_config_inclusion?: false
  domain do
  end
  execution do
    trace_name "elsewhere"
  end
  resources do
    allow_unregistered? true
  end
end

defmodule Trace.Notifier do
  use Ash.Notifier
  def notify(_), do: :ok
end

defmodule Trace.Checked do
  use Ash.Policy.Check
  def describe(_), do: "is checked"
  def type, do: :manual
  def strict_check(_, _, _), do: {:ok, :unknown}
  def check(_actor, records, _, _), do: Enum.reject(records, &(&1.title == "hidden"))
end

defmodule Trace.Change do
  use Ash.Resource.Change

  def change(changeset, _, _), do: if(changeset.arguments[:fail] == "change", do: Ash.Changeset.add_error(changeset, field: :title, message: "is refused"), else: changeset)
  def atomic(_, _, _), do: :ok
end

defmodule Trace.Slow do
  use Ash.Resource.Calculation
  def load(_, _, _), do: [:title]
  def calculate(records, _, _), do: Enum.map(records, &String.length(to_string(&1.title)))
end

defmodule Trace.Nested do
  use Ash.Resource.Calculation
  def load(_, _, _), do: [:title, :slow]
  def calculate(records, _, _), do: Enum.map(records, &"#{&1.title}#{&1.slow}")
end

defmodule Trace.Hooks do
  def changeset(changeset, _) do
    fail = changeset.arguments[:fail]

    changeset
    |> Ash.Changeset.before_transaction(&if(fail == "before_transaction", do: Ash.Changeset.add_error(&1, "stopped before"), else: &1))
    |> Ash.Changeset.before_action(&if(fail == "before_action", do: Ash.Changeset.add_error(&1, "stopped"), else: &1))
    |> Ash.Changeset.after_action(fn _, record -> if fail == "after_action", do: {:error, "too late"}, else: {:ok, record} end)
    |> Ash.Changeset.after_action(fn _, record -> if fail == "raise", do: raise("it broke"), else: {:ok, record} end)
    |> Ash.Changeset.after_transaction(fn _, result -> if fail == "after_transaction", do: {:error, "far too late"}, else: result end)
  end

  def query(query, _) do
    fail = query.arguments[:fail]

    query
    |> Ash.Query.before_transaction(& &1)
    |> Ash.Query.before_action(&if(fail == "before_action", do: Ash.Query.add_error(&1, "stopped"), else: &1))
    |> Ash.Query.after_action(fn _, records -> if fail == "after_action", do: {:error, "too late"}, else: {:ok, records} end)
    |> Ash.Query.after_transaction(fn _, result -> result end)
  end

  def input(input, _) do
    fail = input.arguments[:fail]

    input
    |> Ash.ActionInput.before_transaction(& &1)
    |> Ash.ActionInput.before_action(&if(fail == "before_action", do: Ash.ActionInput.add_error(&1, "stopped"), else: &1))
    |> Ash.ActionInput.after_action(fn _, result -> if fail == "after_action", do: {:error, "too late"}, else: {:ok, result} end)
    |> Ash.ActionInput.after_transaction(fn _, result -> result end)
  end
end

defmodule Trace.InputHooks do
  use Ash.Resource.Preparation
  def supports(_), do: [Ash.ActionInput]
  def prepare(input, _, context), do: Trace.Hooks.input(input, context)
end

defmodule Trace.Author do
  use Ash.Resource, domain: Trace.Other, data_layer: Ash.DataLayer.Ets

  ets do
    private? true
  end

  resource do
    short_name :writer
  end

  attributes do
    attribute :id, :string, primary_key?: true, allow_nil?: false, public?: true
    attribute :name, :string, public?: true
  end

  relationships do
    has_many :posts, Trace.Post, public?: true
  end

  aggregates do
    count :post_count, :posts, public?: true
  end

  calculations do
    calculate :shout, :string, expr(name <> "!"), public?: true
  end

  actions do
    default_accept :*
    defaults [:read, create: :*, update: :*]
  end
end

defmodule Trace.Post do
  use Ash.Resource, domain: Trace.Domain, data_layer: Ash.DataLayer.Ets, notifiers: [Trace.Notifier], authorizers: [Ash.Policy.Authorizer]

  ets do
    private? true
  end

  resource do
    trace_name "blog post"
  end

  multitenancy do
    strategy :attribute
    attribute :org
    global? true
  end

  attributes do
    attribute :id, :string, primary_key?: true, allow_nil?: false, public?: true
    attribute :title, :string, public?: true
    attribute :score, :integer, public?: true, default: 1
    attribute :org, :string, public?: true
  end

  relationships do
    belongs_to :author, Trace.Author, public?: true, attribute_type: :string, attribute_writable?: true
  end

  calculations do
    calculate :label, :string, expr(title <> "."), public?: true
    calculate :slow, :integer, Trace.Slow, public?: true
    calculate :nested, :string, Trace.Nested, public?: true
  end

  changes do
    change Trace.Change
  end

  validations do
    validate present(:title), on: [:create]
  end

  preparations do
    prepare build(sort: [id: :asc])
  end

  policies do
    policy action(:strict) do
      authorize_if expr(score < 50)
    end

    policy action(:checked) do
      authorize_if Trace.Checked
    end

    policy action([:edit, :drop]) do
      authorize_if expr(score < 50)
      authorize_if actor_attribute_equals(:name, "Root")
    end

    policy action([:create, :guarded]) do
      authorize_if actor_present()
    end

    policy always() do
      authorize_if always()
    end
  end

  actions do
    default_accept :*
    defaults [:read, create: :*, update: :*]

    create :write do
      argument :fail, :string
      argument :writer, :map
      validate compare(:score, less_than: 100), where: [present(:score)]
      change set_attribute(:org, "home"), where: [attribute_equals(:title, "one")]
      change &Trace.Hooks.changeset/2
      change manage_relationship(:writer, :author, type: :create)
    end

    create :put do
      upsert? true
      upsert_fields [:title]
    end

    update :edit do
      require_atomic? false
      argument :fail, :string
      validate match(:title, ~r/^[a-z ]*$/)
      change &Trace.Hooks.changeset/2
    end

    update :bump do
      accept []
      change atomic_update(:score, expr(score + 1))
      validate compare(:score, less_than: 40)
    end

    destroy :destroy do
      primary? true
    end

    destroy :drop do
      require_atomic? false
      argument :fail, :string
      change &Trace.Hooks.changeset/2
    end

    read :strict

    read :checked

    read :hooked do
      argument :fail, :string
      argument :least, :integer, default: 0
      validate argument_does_not_equal(:least, 13)
      filter expr(score >= ^arg(:least))
      prepare &Trace.Hooks.query/2
      pagination offset?: true, countable: true, required?: false
    end

    action :guarded, :string do
      argument :fail, :string
      validate argument_does_not_equal(:fail, "validation")
      prepare Trace.InputHooks
      run fn input, _ -> if input.arguments[:fail] == "run", do: {:error, "no result"}, else: {:ok, "result"} end
    end

    action :broken do
      run fn _, _ -> raise "it broke" end
    end
  end
end

defmodule Generator do
  defp pick(list), do: Enum.random(list)
  defp chance(percent), do: :rand.uniform(100) <= percent
  defp maybe(map, percent, key, value), do: if(chance(percent), do: Map.put(map, key, value.()), else: map)

  defp opts do
    %{}
    |> maybe(60, "actor", fn -> %{"name" => pick(["Ann", "Root"])} end)
    |> maybe(15, "tenant", fn -> pick(["home", "away"]) end)
    |> maybe(40, "authorize?", fn -> chance(60) end)
  end

  defp values do
    %{} |> maybe(85, "title", fn -> pick(["one", "two", "three", "hidden", "One"]) end) |> maybe(50, "score", fn -> pick([1, 39, 40, 60, 100, "x"]) end) |> maybe(20, "author_id", fn -> pick(["a1", "a9"]) end)
  end

  defp failing(input, kinds), do: maybe(input, 30, "fail", fn -> pick(kinds) end)
  @hooks ~w(change before_transaction before_action after_action raise after_transaction)
  # The original computes calculations in the order of their atoms
  defp loads, do: pick([[":label"], [":slow"], [":nested"], [":author"], [":author", ":nested"], %{"author" => [":shout", ":post_count"]}, %{"author" => [":posts"]}, [":id"]])

  # Without authorization, the port does not build a query to load nothing on what was written
  defp authorized(opts), do: if(opts["authorize?"] == false, do: Map.delete(opts, "authorize?"), else: opts)

  defp bulk(opts, kind) do
    opts
    |> authorized()
    |> Map.merge(%{"return_errors?" => true, "return_records?" => chance(50), "notify?" => chance(50)})
    |> maybe(30, "batch_size", fn -> pick([1, 2]) end)
    |> maybe(30, "stop_on_error?", fn -> true end)
    |> then(&if(kind != :create, do: maybe(&1, 60, "strategy", fn -> pick([[":atomic"], [":atomic_batches"], [":stream"], [":atomic", ":stream"], [":atomic_batches", ":stream"]]) end), else: &1))
  end

  defp op(ids) do
    opts = opts()

    case pick(~w(create create update update destroy read read read_one get load load run bulk_create bulk_update bulk_update bulk_destroy count aggregate calculate author)) do
      "create" ->
        action = pick(~w(create write write put))
        input = values() |> Map.put("id", pick(["n1", "n2", "p1"]))
        input = if action == "write", do: input |> failing(@hooks) |> maybe(20, "writer", fn -> %{"id" => "w1", "name" => "Eve"} end), else: input
        # The original creates the author even when a hook has made the changeset invalid
        input = if input["fail"] == "before_action", do: Map.delete(input, "writer"), else: input
        %{"op" => "create", "action" => action, "input" => input, "opts" => maybe(opts, 15, "load", &loads/0)}

      "update" ->
        action = pick(~w(update edit edit bump))
        input = if action == "bump", do: %{}, else: values()
        input = if action == "edit", do: failing(input, @hooks), else: input
        opts = if action == "edit", do: opts, else: authorized(opts)
        %{"op" => "update", "id" => pick(ids), "action" => action, "input" => input, "opts" => maybe(opts, 15, "load", &loads/0)}

      "destroy" ->
        action = pick(~w(destroy drop drop))
        %{"op" => "destroy", "id" => pick(ids), "action" => action, "input" => if(action == "drop", do: failing(%{}, @hooks), else: %{}), "opts" => maybe(opts, 20, "return_destroyed?", fn -> true end)}

      "read" ->
        action = pick(~w(read strict checked hooked hooked))
        input = if action == "hooked", do: %{} |> failing(~w(before_action after_action)) |> maybe(30, "least", fn -> pick([2, 13, "x"]) end), else: %{}
        opts = maybe(opts, 40, "load", &loads/0)
        opts = if action == "hooked", do: maybe(opts, 40, "page", fn -> pick([%{"limit" => 1}, %{"limit" => 1, "count" => true}, %{"offset" => 1, "limit" => 5}]) end), else: opts
        %{"op" => "read", "action" => action, "input" => input, "opts" => opts}

      "read_one" -> %{"op" => "read_one", "action" => pick(~w(read strict)), "id" => pick(ids ++ ["p9"]), "opts" => opts}
      "get" -> %{"op" => "get", "id" => pick(ids ++ ["p9"]), "opts" => maybe(opts, 30, "load", &loads/0)}
      "load" -> %{"op" => "load", "what" => loads(), "opts" => opts}
      "run" -> %{"op" => "run", "action" => pick(~w(guarded guarded guarded broken)), "input" => %{}, "opts" => opts} |> then(&if(&1["action"] == "guarded", do: Map.put(&1, "input", failing(%{}, ~w(validation before_action after_action run))), else: &1))
      "bulk_create" ->
        action = pick(~w(create write put))
        inputs = for n <- 1..pick([1, 2, 3]), do: values() |> Map.put("id", "b#{n}") |> then(&if(action == "write", do: failing(&1, @hooks -- ["raise"]), else: &1))
        %{"op" => "bulk_create", "action" => action, "input" => inputs, "opts" => bulk(opts, :create)}

      "bulk_update" ->
        action = pick(~w(update edit bump))
        input = if action == "bump", do: %{}, else: values()
        %{"op" => "bulk_update", "action" => action, "input" => if(action == "edit", do: failing(input, @hooks -- ["raise"]), else: input), "opts" => bulk(opts, :update)}

      "bulk_destroy" -> %{"op" => "bulk_destroy", "action" => pick(~w(destroy drop)), "input" => %{}, "opts" => bulk(opts, :destroy)}
      "count" -> %{"op" => "count", "opts" => opts}
      "aggregate" -> %{"op" => "aggregate", "opts" => opts}
      "calculate" -> %{"op" => "calculate", "name" => pick(["label", "slow", "nested"]), "id" => pick(ids), "opts" => opts}
      "author" -> %{"op" => "author", "input" => %{"id" => "a5", "name" => "Zoe"}, "opts" => opts |> Map.drop(["tenant"]) |> maybe(50, "load", fn -> pick([[":shout"], [":posts"], %{"posts" => [":label", ":nested"]}]) end)}
    end
    # The tracer is given when the action runs, or already when its input is put together
    |> Map.put("early", chance(60))
    |> Map.put("tracers", pick([1, 1, 1, 2]))
  end

  def case(id) do
    posts = for n <- 1..pick([1, 2, 3]), do: %{"id" => "p#{n}", "title" => pick(["one", "two", "hidden"]), "score" => pick([1, 39, 60]), "author_id" => pick(["a1", nil]), "org" => pick(["home", nil])}
    %{"id" => id, "posts" => posts, "ops" => for(_ <- 1..pick([1, 1, 2]), do: op(Enum.map(posts, & &1["id"])))}
  end
end

defmodule Runner do
  @kinds [:start, :stop]
  @events [[:changeset], [:query], [:validation], [:change], [:preparation], [:calculation], [:before_transaction], [:before_action], [:after_action], [:after_transaction], [:notifier]] ++
            for(phase <- [:run_checks, :authorize_related, :runtime_check], do: [:authorization, phase]) ++
            for(domain <- [:domain, :other], event <- [:create, :read, :update, :destroy, :action, :bulk_create, :bulk_update, :bulk_destroy, :aggregate], do: [domain, event])

  def attach do
    events = for event <- @events, kind <- @kinds, do: [:ash | event] ++ [kind]
    :telemetry.attach_many("tracing", events, fn event, _, metadata, _ -> if Process.get(:tracing), do: Log.add(["event", Enum.map_join(event, ".", &to_string/1), if(List.last(event) == :start, do: Trace.Tracer.metadata(Enum.at(event, 1), metadata))]) end, nil)
  end

  def run(test) do
    # Private tables belong to a process
    fn ->
      Ash.Seed.seed!(Trace.Author, %{id: "a1", name: "Ada"})
      for post <- test["posts"], do: Ash.Seed.seed!(Trace.Post, Map.new(post, fn {name, value} -> {String.to_atom(name), value} end))
      Log.take()
      results = for op <- test["ops"], do: traced(op)
      Encode.number_ids(results)
    end
    |> Task.async()
    |> Task.await(:infinity)
  end

  defp traced(op) do
    tracer = if op["tracers"] == 2, do: [Trace.Tracer, Trace.Actions], else: Trace.Tracer
    # What an action needs is prepared without looking
    run = op(op, tracer)
    Log.take()
    Process.put(:tracing, true)
    result = Encode.result(run)
    Process.delete(:tracing)
    {events, spans} = Enum.split_with(Log.take(), &(hd(&1) == "event"))
    {spans, events} = if op["op"] in ["bulk_update", "bulk_destroy"], do: {spans |> batches("domain:blog post.#{op["action"]}") |> Enum.reject(&(&1 == nil)), batch_events(events)}, else: {spans, events}
    %{"result" => outcome(result), "spans" => spans, "events" => Enum.map(events, &tl/1)}
  end

  # As documented, every batch has a span of the type `bulk_batch` in the port, and no event of its own. The
  # original has that when it goes through the records. Atomic batches are actions or bulk destroys there.
  defp batches(spans, action) do
    {spans, _} =
      Enum.map_reduce(spans, {[], []}, fn entry, {open, open_actions} ->
        case entry do
          ["start", type, name] -> if(name == action and batch?(type, open), do: {["start", "bulk_batch", name], {["bulk_batch" | open], open_actions}}, else: {entry, {[type | open], open_actions}})
          ["stop"] -> {entry, {tl(open), open_actions}}
          ["actions start", type, name] -> if(name == action and batch?(type, open_actions), do: {nil, {open, [nil | open_actions]}}, else: {entry, {open, [type | open_actions]}})
          ["actions stop"] -> {if(hd(open_actions), do: entry), {open, tl(open_actions)}}
          _ -> {entry, {open, open_actions}}
        end
      end)

    spans
  end

  defp batch?("action", ["bulk_update" | _]), do: true
  defp batch?("bulk_destroy", ["bulk_destroy", "bulk_destroy" | _]), do: true
  defp batch?(_, _), do: false

  defp batch_events(events) do
    {events, _} =
      Enum.flat_map_reduce(events, [], fn [_, name, _] = event, open ->
        [kind | rest] = name |> String.split(".") |> Enum.reverse()
        type = hd(rest)

        cond do
          kind == "stop" -> {if(hd(open), do: [event], else: []), tl(open)}
          batch?(type, open) -> {[], [nil | open]}
          true -> {[event], [type | open]}
        end
      end)

    events
  end

  # Results are part of other comparisons
  defp outcome(%{"ok" => %{"status" => status, "error_count" => count}}), do: "#{status} #{count}"
  defp outcome(%{"ok" => _}), do: "ok"
  defp outcome(%{"returned" => _}), do: "ok"
  defp outcome(%{"error" => _}), do: "error"
  defp outcome(%{"raised" => _}), do: "raised"
  defp outcome(other), do: other

  defp get(id), do: Trace.Post |> Ash.read!(authorize?: false) |> Enum.find(&(&1.id == id))
  @late [:load, :page, :return_destroyed?, :return_errors?, :return_records?, :notify?, :batch_size, :stop_on_error?, :strategy]

  defp op(op, tracer) do
    opts = op["opts"] |> Encode.term() |> Map.new(fn {key, value} -> {key, if(key in [:page, :load] and is_map(value), do: Map.to_list(value), else: value)} end) |> Map.to_list()
    {late, subject} = Keyword.split(opts, @late)
    subject = if op["early"], do: [tracer: tracer] ++ subject, else: subject
    late = [tracer: tracer] ++ late
    record = op["id"] && get(op["id"])
    action = op["action"] && String.to_atom(op["action"])

    case op["op"] do
      "create" -> fn -> Trace.Post |> Ash.Changeset.for_create(action, op["input"], subject) |> Ash.create(late) end
      "update" -> fn -> if(record, do: record |> Ash.Changeset.for_update(action, op["input"], subject) |> Ash.update(late), else: :ok) end
      "destroy" -> fn -> if(record, do: record |> Ash.Changeset.for_destroy(action, op["input"], subject) |> Ash.destroy(late), else: :ok) end
      "read" -> fn -> Trace.Post |> Ash.Query.for_read(action, op["input"], subject) |> Ash.read(late) end
      "read_one" -> fn -> Trace.Post |> Ash.Query.for_read(action, %{}, subject) |> Ash.Query.do_filter(id: op["id"]) |> Ash.read_one(late) end
      "get" -> fn -> Ash.get(Trace.Post, op["id"], [tracer: tracer] ++ opts) end
      "load" -> records = Ash.read!(Trace.Post, authorize?: false); fn -> Ash.load(records, what(op["what"]), [tracer: tracer] ++ opts) end
      "run" -> fn -> Trace.Post |> Ash.ActionInput.for_action(action, op["input"], subject) |> Ash.run_action(late) end
      "bulk_create" -> fn -> {:ok, Ash.bulk_create(op["input"], Trace.Post, action, [tracer: tracer] ++ opts)} end
      "bulk_update" -> fn -> {:ok, Ash.bulk_update(Ash.Query.sort(Trace.Post, :id), action, op["input"], [tracer: tracer] ++ opts)} end
      "bulk_destroy" -> fn -> {:ok, Ash.bulk_destroy(Ash.Query.sort(Trace.Post, :id), action, op["input"], [tracer: tracer] ++ opts)} end
      "count" -> fn -> Ash.count(Trace.Post, [tracer: tracer] ++ opts) end
      "aggregate" -> fn -> Ash.max(Trace.Post, :score, [tracer: tracer] ++ opts) end
      "calculate" -> fn -> if(record, do: Ash.calculate(record, String.to_atom(op["name"]), [tracer: tracer] ++ opts), else: :ok) end
      "author" -> fn -> Trace.Author |> Ash.Changeset.for_create(:create, op["input"], subject) |> Ash.create(late) end
    end
  end

  defp what(what) do
    what = Encode.term(what)
    if is_map(what), do: Map.to_list(what), else: what
  end
end

{count, file, limit} = Support.arguments()
Support.prepare()
Application.put_env(:ash, :disable_async?, true)
Log.start()
Runner.attach()
Support.write(file, for(id <- 1..count, do: id |> Generator.case() |> Support.recorded(&Runner.run/1)), %{}, limit)
