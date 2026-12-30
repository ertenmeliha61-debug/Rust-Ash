# mix run --no-compile --no-deps-check run.exs <seed> <count> <file.json>
#
# What scopes do in every function that takes options, the texts of invalid loads, `Ash.Test`, `Ash.Signals.Test` and
# `Ash.PlugHelpers`. The same resources are in crates/ash/tests/differential/helpers/mod.rs.
Logger.configure(level: :none)
Application.put_env(:ash, :disable_async?, true)

defmodule H.Tracer do
  defmacro __using__(_) do
    quote do
      @behaviour Ash.Tracer
      def start_span(_, _), do: :ok
      def stop_span, do: :ok
      def get_span_context, do: nil
      def set_span_context(_), do: :ok
      def set_error(_), do: :ok
      def set_metadata(_, _), do: :ok
      def set_handled_error(_, _), do: :ok
      def trace_type?(_), do: true
    end
  end
end

defmodule H.One do
  use H.Tracer
end

defmodule H.Two do
  use H.Tracer
end

defmodule H.Scope do
  defstruct [:user, :org, :check, :context, :tracer]

  defimpl Ash.Scope.ToOpts do
    def get_actor(scope), do: found(scope.user)
    def get_tenant(scope), do: found(scope.org)
    def get_context(scope), do: found(scope.context)
    def get_tracer(scope), do: found(scope.tracer)
    def get_authorize?(scope), do: found(scope.check)
    defp found(nil), do: :error
    defp found(value), do: {:ok, value}
  end
end

defmodule H.Log do
  # What the code of a resource sees
  def seen(who, context) do
    entry = %{
      who: who,
      actor: context.actor,
      tenant: context.tenant,
      authorize: context.authorize?,
      shared: context.source_context[:shared] || %{},
      other: Map.get(context.source_context, :locale),
      tracers: context.tracer |> List.wrap() |> Enum.map(&(&1 |> Module.split() |> List.last())) |> Enum.sort()
    }

    Process.put(:log, [entry | Process.get(:log, [])])
  end

  def take, do: :log |> Process.delete() |> Kernel.||([]) |> Enum.reverse()
end

defmodule H.Change do
  use Ash.Resource.Change

  def change(changeset, _, context) do
    H.Log.seen("change", context)
    changeset
  end

  def atomic(_, _, context) do
    H.Log.seen("atomic", context)
    :ok
  end
end

defmodule H.Prepare do
  use Ash.Resource.Preparation

  def supports(_), do: [Ash.Query, Ash.ActionInput]

  def prepare(query, _, context) do
    H.Log.seen("prepare", context)
    query
  end
end

defmodule H.Seen do
  use Ash.Resource.Calculation

  def calculate(records, _, context) do
    H.Log.seen("calculate", context)
    Enum.map(records, fn _ -> "seen" end)
  end
end

defmodule H.ByHand do
  use Ash.Resource.ManualRelationship

  def load(_, _, _), do: {:ok, %{}}
end

defmodule H.Domain do
  use Ash.Domain, validate_config_inclusion?: false

  resources do
    allow_unregistered? true
  end
end

defmodule H.Signals do
  use Ash.Signals

  signals do
    signal :made do
      argument :id, :integer, allow_nil?: false
      argument :name, :string
    end

    signal :gone do
      argument :id, :integer
    end
  end
end

defmodule H.Note do
  use Ash.Resource, domain: H.Domain, data_layer: Ash.DataLayer.Ets

  ets do
    private? true
  end

  attributes do
    attribute :id, :integer, primary_key?: true, allow_nil?: false, public?: true
    attribute :text, :string, public?: true
  end

  relationships do
    belongs_to :thing, H.Thing, public?: true, attribute_type: :integer
  end

  actions do
    default_accept :*
    defaults [:read, create: :*]
  end
end

defmodule H.Thing do
  use Ash.Resource, domain: H.Domain, data_layer: Ash.DataLayer.Ets

  ets do
    private? true
  end

  multitenancy do
    strategy :attribute
    attribute :org
    global? true
  end

  attributes do
    attribute :id, :integer, primary_key?: true, allow_nil?: false, public?: true
    attribute :name, :string, public?: true, constraints: [max_length: 5]
    attribute :size, :integer, public?: true
    attribute :org, :integer, public?: true
  end

  relationships do
    belongs_to :parent, H.Thing, public?: true, attribute_type: :integer
    has_many :notes, H.Note, public?: true

    has_many :by_hand, H.Note do
      public? true
      manual H.ByHand
    end
  end

  calculations do
    calculate :seen, :string, H.Seen, public?: true
  end

  code_interface do
    define :create_thing, action: :create, args: [:id]
    define :read_things, action: :read
    define :get_thing, action: :read, get_by: [:id]
    define :resize_thing, action: :update, args: [:size]
    define :remove_thing, action: :destroy
    define :run_thing, action: :run
  end

  changes do
    change H.Change, on: [:create, :update, :destroy]
  end

  preparations do
    prepare H.Prepare, on: [:read, :action]
  end

  actions do
    default_accept :*
    defaults create: :*

    read :read do
      primary? true
      pagination keyset?: true, required?: false
    end

    update :update do
      primary? true
    end

    update :slow do
      require_atomic? false
    end

    destroy :destroy do
      primary? true
    end

    create :make do
      argument :secret, :string, allow_nil?: false
      emit H.Signals, :made, fields: [id: :id, name: :name]
    end

    action :run, :string do
      run fn _, context ->
        H.Log.seen("run", context)
        {:ok, "ran"}
      end
    end
  end
end

defmodule H.Json do
  def out(nil), do: nil
  def out(value) when is_boolean(value) or is_number(value) or is_binary(value), do: value
  def out(value) when is_atom(value), do: inspect(value)
  def out(value) when is_list(value), do: Enum.map(value, &out/1)
  def out(value) when is_tuple(value), do: value |> Tuple.to_list() |> out()
  def out(%_{} = value), do: inspect(value)
  def out(value) when is_map(value), do: Map.new(value, fn {key, value} -> {to_string(key), out(value)} end)

  # `":name"` is an atom, and `%{..}` a map with atoms as keys
  def term(":" <> name), do: String.to_atom(name)
  def term(list) when is_list(list), do: Enum.map(list, &term/1)
  def term(map) when is_map(map), do: Map.new(map, fn {key, value} -> {String.to_atom(key), term(value)} end)
  def term(value), do: value
end

defmodule H.Scopes do
  import H.Json, only: [term: 1]

  @tracers %{"One" => H.One, "Two" => H.Two}
  @functions ~w(read read_query read_one read_one_query get stream load count sum list first exists aggregate calculate create create_changeset
    update update_changeset update_slow destroy destroy_changeset bulk_create bulk_update bulk_update_stream bulk_destroy bulk_destroy_stream update_many run
    run_input can can_scope reload define_create define_read define_get define_update define_destroy define_run define_can
    with_tenant changeset_with_tenant read_first max avg for_action can_do_all can_do_all_scope can_see can_see_scope)
  defp pick(list), do: Enum.random(list)
  defp chance(percent), do: :rand.uniform(100) <= percent
  defp maybe(map, percent, key, value), do: if(chance(percent), do: Map.put(map, key, pick(value)), else: map)

  def case do
    kind = pick(~w(map map struct context))

    scope =
      %{}
      |> maybe(70, "actor", ["sally", "sam", nil])
      |> maybe(60, "tenant", [1, 2, nil])
      |> maybe(40, "authorize?", [true, false, nil])
      |> maybe(60, "context", [%{"shared" => %{"a" => 1}}, %{"shared" => %{"a" => 1, "b" => %{"c" => 1}}, "locale" => "en"}, %{"locale" => "de"}])
      |> maybe(50, "tracer", [["One"], ["One", "Two"], ["Two"]])
      |> then(&if(kind == "map", do: maybe(&1, 30, "shared", [%{"a" => 5}, %{"z" => 5}]), else: &1))

    opts =
      %{}
      |> maybe(35, "actor", ["bob", nil])
      |> maybe(30, "tenant", [3, nil])
      |> maybe(30, "authorize?", [true, false, nil])
      |> maybe(40, "context", [%{"shared" => %{"a" => 9}}, %{"shared" => %{"b" => %{"d" => 4}}, "locale" => "fr"}, %{}])
      |> maybe(30, "tracer", [["One"], ["Two"]])

    function = pick(@functions)
    # Checks take fewer options
    opts = if function =~ "can", do: Map.take(opts, ["tenant", "context"]), else: opts
    returns = if function =~ "bulk" or function == "update_many", do: Enum.take_random(["return_records?", "notify?"], Enum.random(0..2)), else: []
    %{"returns" => returns, "function" => function, "kind" => kind, "scope" => scope, "opts" => opts, "to_opts" => chance(20) and not (function =~ "can")}
  end

  defp tracers(names), do: Enum.map(names, &@tracers[&1])

  defp scope("map", scope) do
    for {key, value} <- scope, into: %{}, do: {String.to_atom(key), if(key == "tracer", do: tracers(value), else: term(value))}
  end

  defp scope("struct", scope) do
    %H.Scope{user: scope["actor"], org: scope["tenant"], check: scope["authorize?"], context: term(scope["context"]), tracer: scope["tracer"] && tracers(scope["tracer"])}
  end

  defp scope("context", scope) do
    %Ash.Resource.Change.Context{
      actor: scope["actor"], tenant: scope["tenant"], authorize?: scope["authorize?"], source_context: term(scope["context"] || %{}),
      tracer: tracers(scope["tracer"] || [])
    }
  end

  def run(%{"function" => function} = spec) do
    things = for id <- 1..2, do: Ash.Seed.seed!(H.Thing, %{id: id, name: "t#{id}", size: id, org: id})
    H.Log.take()
    scope = scope(spec["kind"], spec["scope"])
    opts = for {key, value} <- spec["opts"], do: {String.to_atom(key), if(key == "tracer", do: tracers(value), else: term(value))}
    opts = if spec["to_opts"], do: Ash.Scope.to_opts(scope, opts), else: [scope: scope] ++ opts
    opts = Enum.map(spec["returns"], &{String.to_atom(&1), true}) ++ opts
    result = call(function, hd(things), scope, opts)
    %{seen: H.Log.take(), error: error(result), bulk: bulk(result)}
  rescue
    error -> %{seen: H.Log.take(), error: inspect(error.__struct__), bulk: nil}
  end

  defp bulk(%Ash.BulkResult{} = result) do
    [result.status, result.error_count, result.records && Enum.map(result.records, &[&1.id, &1.size])]
  end

  defp bulk(_), do: nil

  defp error({:error, error}), do: inspect(error.__struct__)
  defp error(%Ash.BulkResult{status: :error, errors: errors}), do: errors |> Ash.Error.to_error_class() |> Map.fetch!(:__struct__) |> inspect()
  defp error(_), do: nil

  defp call("read", _, _, opts), do: Ash.read(H.Thing, opts)
  defp call("read_query", _, _, opts), do: H.Thing |> Ash.Query.for_read(:read, %{}, opts) |> Ash.Query.load(:seen) |> Ash.read()
  defp call("read_one", _, _, opts), do: H.Thing |> Ash.Query.limit(1) |> Ash.read_one(opts)
  defp call("read_one_query", _, _, opts), do: H.Thing |> Ash.Query.for_read(:read, %{}, opts) |> Ash.Query.limit(1) |> Ash.read_one()
  defp call("get", _, _, opts), do: Ash.get(H.Thing, 1, opts)
  defp call("stream", _, _, opts), do: H.Thing |> Ash.stream!(opts) |> Enum.to_list()
  defp call("load", thing, _, opts), do: Ash.load(thing, [:seen], opts)
  defp call("reload", thing, _, opts), do: Ash.reload(thing, opts)
  defp call("count", _, _, opts), do: Ash.count(H.Thing, opts)
  defp call("sum", _, _, opts), do: Ash.sum(H.Thing, :size, opts)
  defp call("list", _, _, opts), do: Ash.list(H.Thing, :size, opts)
  defp call("first", _, _, opts), do: Ash.first(H.Thing, :size, opts)
  defp call("exists", _, _, opts), do: Ash.exists(H.Thing, opts)
  defp call("aggregate", _, _, opts), do: Ash.aggregate(H.Thing, {:n, :count}, opts)
  defp call("calculate", thing, _, opts), do: Ash.calculate(thing, :seen, opts)
  defp call("create", _, _, opts), do: Ash.create(H.Thing, %{id: 7}, opts)
  defp call("create_changeset", _, _, opts), do: H.Thing |> Ash.Changeset.for_create(:create, %{id: 7}, opts) |> Ash.create()
  defp call("update", thing, _, opts), do: Ash.update(thing, %{size: 7}, opts)
  defp call("update_changeset", thing, _, opts), do: thing |> Ash.Changeset.for_update(:update, %{size: 7}, opts) |> Ash.update()
  defp call("update_slow", thing, _, opts), do: Ash.update(thing, %{size: 7}, [action: :slow] ++ opts)
  defp call("destroy", thing, _, opts), do: Ash.destroy(thing, opts)
  defp call("destroy_changeset", thing, _, opts), do: thing |> Ash.Changeset.for_destroy(:destroy, %{}, opts) |> Ash.destroy()
  defp call("bulk_create", _, _, opts), do: Ash.bulk_create([%{id: 7}], H.Thing, :create, opts)
  defp call("bulk_update", _, _, opts), do: Ash.bulk_update(H.Thing, :update, %{size: 7}, [strategy: :atomic] ++ opts)
  defp call("bulk_update_stream", thing, _, opts), do: Ash.bulk_update([thing], :slow, %{size: 7}, [strategy: :stream] ++ opts)
  defp call("bulk_destroy", _, _, opts), do: Ash.bulk_destroy(H.Thing, :destroy, %{}, [strategy: :atomic] ++ opts)
  defp call("bulk_destroy_stream", thing, _, opts), do: Ash.bulk_destroy([thing], :destroy, %{}, [strategy: :stream] ++ opts)
  defp call("update_many", thing, _, opts), do: Ash.update_many([{thing, %{size: 7}}], H.Thing, :slow, [strategy: :stream] ++ opts)
  defp call("run", _, _, opts), do: H.Thing |> Ash.ActionInput.for_action(:run, %{}) |> Ash.run_action(opts)
  defp call("run_input", _, _, opts), do: H.Thing |> Ash.ActionInput.for_action(:run, %{}, opts) |> Ash.run_action()
  defp call("read_first", _, _, opts), do: Ash.read_first(H.Thing, opts)
  defp call("max", _, _, opts), do: Ash.max(H.Thing, :size, opts)
  defp call("avg", _, _, opts), do: Ash.avg(H.Thing, :size, opts)
  defp call("for_action", thing, _, opts), do: thing |> Ash.Changeset.for_action(:slow, %{size: 7}, opts) |> Ash.update()
  defp call("can_do_all", _, _, opts), do: Ash.can_do_all([{H.Thing, :create, %{id: 7}}, {H.Thing, :read}], "ann", opts)
  defp call("can_do_all_scope", _, scope, opts), do: Ash.can_do_all([{H.Thing, :create, %{id: 7}}, {H.Thing, :read}], scope, Keyword.delete(opts, :scope))
  defp call("can_see", _, _, opts), do: Ash.can_see_fields(H.Thing, "ann", [:name], opts)
  defp call("can_see_scope", _, scope, opts), do: Ash.can_see_fields(H.Thing, scope, [:name], Keyword.delete(opts, :scope))
  defp call("can", _, _, opts), do: Ash.can({H.Thing, :create, %{id: 7}}, "ann", opts)
  defp call("define_create", _, _, opts), do: H.Thing.create_thing(7, opts)
  defp call("define_read", _, _, opts), do: H.Thing.read_things(opts)
  defp call("define_get", _, _, opts), do: H.Thing.get_thing(1, opts)
  defp call("define_update", thing, _, opts), do: H.Thing.resize_thing(thing, 7, opts)
  defp call("define_destroy", thing, _, opts), do: H.Thing.remove_thing(thing, opts)
  defp call("define_run", _, _, opts), do: H.Thing.run_thing(opts)
  defp call("define_can", _, _, opts), do: H.Thing.can_create_thing("ann", 7, %{}, opts)
  defp call("with_tenant", _, _, opts), do: H.Thing |> Ash.Query.set_tenant(2) |> Ash.Query.set_context(%{shared: %{q: 1}}) |> Ash.read(opts)
  defp call("changeset_with_tenant", _, _, opts), do: H.Thing |> Ash.Changeset.new() |> Ash.Changeset.set_tenant(2) |> Ash.Changeset.for_create(:create, %{id: 7}, opts) |> Ash.create()
  defp call("can_scope", _, scope, opts), do: Ash.can({H.Thing, :create, %{id: 7}}, scope, Keyword.delete(opts, :scope))
end

defmodule H.Loads do
  # Queries with mistakes, also in what they load
  @mistakes %{
    "Thing" => ["filter", "sort", "load", "limit", "argument"],
    "Note" => ["filter", "sort", "load", "limit"]
  }
  @related %{"Thing" => %{"parent" => "Thing", "notes" => "Note", "by_hand" => "Note"}, "Note" => %{"thing" => "Thing"}}
  defp chance(percent), do: :rand.uniform(100) <= percent

  def case, do: %{"query" => query("Thing", 3, true), "validate" => chance(40)}

  defp query(resource, depth, first?) do
    mistakes = if first?, do: [], else: Enum.take_random(@mistakes[resource], Enum.random([0, 1, 1, 2, 3]))
    nested = if depth > 0, do: Enum.take_random(Map.keys(@related[resource]), if(first?, do: 1, else: Enum.random([0, 1]))), else: []
    loads = for name <- nested, into: %{}, do: {name, query(destination(@related[resource][name]), depth - 1, false)}
    %{"resource" => resource, "mistakes" => mistakes, "load" => loads, "last" => chance(50), "limited" => not first? and chance(30)}
  end

  # Sometimes a query for another resource
  defp destination(resource), do: if(chance(8), do: %{"Thing" => "Note", "Note" => "Thing"}[resource], else: resource)

  def build(%{"resource" => resource} = spec) do
    load = fn query -> Enum.reduce(spec["load"], query, fn {name, nested}, query -> Ash.Query.load(query, [{String.to_atom(name), build(nested)}]) end) end
    query = Ash.Query.new(Module.concat([H, resource]))
    query = if spec["last"], do: query, else: load.(query)

    query =
      Enum.reduce(spec["mistakes"], query, fn
        "filter", query -> Ash.Query.do_filter(query, %{nothing: 1})
        "sort", query -> Ash.Query.sort(query, :nowhere)
        "load", query -> Ash.Query.load(query, :nobody)
        "limit", query -> Ash.Query.limit(query, "x")
        "argument", query -> Ash.Query.for_read(query, :read, %{what: 1})
      end)

    query = if spec["limited"], do: Ash.Query.limit(query, 1), else: query
    if spec["last"], do: load.(query), else: query
  end

  def run(%{"query" => spec, "validate" => true}) do
    case Ash.Query.validate_load(H.Thing, plain(spec["load"])) do
      :ok -> "ok"
      {:error, errors} -> Enum.map(errors, &error/1)
    end
  end

  def run(%{"query" => spec}) do
    query = build(spec)
    %{errors: Enum.map(query.errors, &error/1), read: read(query)}
  end

  # Lists where there are no mistakes
  defp plain(loads) do
    for {name, nested} <- loads do
      plain? = nested["last"] and nested["mistakes"] == [] and not nested["limited"]
      {String.to_atom(name), if(plain?, do: plain(nested["load"]), else: build(nested))}
    end
  end

  defp error(error), do: %{kind: inspect(error.__struct__), text: Exception.message(error), path: H.Json.out(error.path)}

  defp read(query) do
    case Ash.read(query) do
      {:ok, _} -> "ok"
      # Without the lines of the stack
      {:error, error} -> error |> Exception.message() |> String.replace(~r/^  \S.*:\d+: .*\n?/m, "") |> String.trim()
    end
  end
end

defmodule H.Asserts do
  # Subjects with errors, and callbacks that look for some
  @subjects ~w(changeset query input error ok plain_ok valid_changeset valid_query)
  @classes [nil, nil, "Invalid", "Unknown", "Forbidden", "Framework"]
  @matches ["Ash.Error.Changes.Required", "Ash.Error.Changes.InvalidAttribute", "Ash.Error.Query.InvalidLimit", "Ash.Error.Unknown.UnknownError", "any"]

  def case do
    %{"subject" => Enum.random(@subjects), "class" => Enum.random(@classes), "match" => Enum.random(@matches), "refute" => Enum.random([true, false])}
  end

  defp subject("changeset"), do: Ash.Changeset.for_create(H.Thing, :make, %{name: "too long"})
  defp subject("valid_changeset"), do: Ash.Changeset.for_create(H.Thing, :make, %{id: 1, secret: "x"})
  defp subject("query"), do: H.Thing |> Ash.Query.limit("x") |> Ash.Query.add_error("oops")
  defp subject("valid_query"), do: Ash.Query.new(H.Thing)
  defp subject("input"), do: H.Thing |> Ash.ActionInput.for_action(:run, %{}) |> Ash.ActionInput.add_error("oops")
  defp subject("error"), do: Ash.create(subject("changeset"))
  defp subject("ok"), do: {:ok, 1}
  defp subject("plain_ok"), do: :ok

  def run(%{"refute" => refute?} = spec) do
    subject = subject(spec["subject"])
    matches = fn error -> spec["match"] == "any" or inspect(error.__struct__) == spec["match"] end
    class = spec["class"] && Module.concat([Ash.Error, spec["class"]])

    result =
      if refute?, do: Ash.Test.refute_has_error(subject, matches), else: Ash.Test.assert_has_error(subject, class, matches)

    if refute?, do: "ok", else: inspect(result.__struct__)
  rescue
    # What errors look like is different
    error in ExUnit.AssertionError -> error.message |> String.split("\n") |> hd()
  end
end

defmodule H.Emits do
  import Ash.Signals.Test

  @patterns ["any", "name", "other"]
  def case do
    %{"names" => Enum.take_random(["a", "b", "a"], Enum.random(0..3)), "signal" => Enum.random(["made", "made", "gone"]), "pattern" => Enum.random(@patterns), "refute" => Enum.random([true, false])}
  end

  def run(spec) do
    emit = fn ->
      for {name, id} <- Enum.with_index(spec["names"]), do: Ash.create!(H.Thing, %{id: id, name: name, secret: "x"}, action: :make)
      length(spec["names"])
    end

    signal = String.to_atom(spec["signal"])

    case {spec["refute"], spec["pattern"]} do
      {true, "any"} -> refute_emits_signal(H.Signals, signal, emit)
      {true, "name"} -> refute_emits_signal(H.Signals, signal, %{name: "a"}, emit)
      {true, "other"} -> refute_emits_signal(H.Signals, signal, %{name: "zz"}, emit)
      {false, "any"} -> assert_emits_signal(H.Signals, signal, emit)
      {false, "name"} -> assert_emits_signal(H.Signals, signal, %{name: "a"}, emit)
      {false, "other"} -> assert_emits_signal(H.Signals, signal, %{name: "zz"}, emit)
    end
  rescue
    error in ExUnit.AssertionError -> error.message
  end
end

defmodule H.Plug do
  alias Ash.PlugHelpers

  @values [nil, "a", %{"id" => 1}, %{"id" => 2, "name" => "x"}]
  def case do
    steps = for _ <- 1..Enum.random(1..6), do: [Enum.random(~w(set_actor update_actor set_tenant set_context update_context)), Enum.random(@values)]
    %{"steps" => steps}
  end

  def run(%{"steps" => steps}) do
    conn =
      Enum.reduce(steps, struct(Elixir.Plug.Conn), fn
        ["set_actor", value], conn -> PlugHelpers.set_actor(conn, value)
        ["update_actor", value], conn -> PlugHelpers.update_actor(conn, fn actor -> [value, actor] end)
        ["set_tenant", value], conn -> PlugHelpers.set_tenant(conn, value)
        ["set_context", value], conn -> PlugHelpers.set_context(conn, context(value))
        ["update_context", value], conn -> PlugHelpers.update_context(conn, fn context -> value && Map.put(context || %{}, "more", value) end)
      end)

    [PlugHelpers.get_actor(conn), PlugHelpers.get_tenant(conn), PlugHelpers.get_context(conn)]
  end

  defp context(value), do: if(is_map(value), do: value, else: %{})
end

[seed, count, file] = System.argv()
:rand.seed(:exsss, {String.to_integer(seed), 2, 3})
count = String.to_integer(count)

cases =
  for {name, module, count} <- [{"scopes", H.Scopes, count}, {"loads", H.Loads, div(count, 4)}, {"asserts", H.Asserts, div(count, 4)}, {"emits", H.Emits, div(count, 8)}, {"plug", H.Plug, div(count, 8)}],
      spec <- 1..count |> Enum.map(fn _ -> module.case() end) |> Enum.uniq() do
    # Private tables belong to a process
    result = fn -> H.Json.out(module.run(spec)) end |> Task.async() |> Task.await(:infinity)
    Map.merge(spec, %{"test" => name, "result" => result})
  end

File.write!(file, ["[\n", cases |> Enum.map(&Jason.encode!/1) |> Enum.intersperse(",\n"), "\n]\n"])
IO.puts("#{length(cases)} cases")
