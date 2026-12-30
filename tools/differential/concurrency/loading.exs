# Loading with helpers: `loading.exs <seed> <count> <file>` makes random reads that load calculations and
# relationships at the same time, some of which fail, crash or take a while, and records what they return and
# who was asked for what.
#
# When several things fail, the first one to do so wins. The requests run several times, and all results count.

Code.require_file("worker.exs", __DIR__)

defmodule Loading.State do
  @moduledoc "What the current request wants to happen, and what happened."
  def start, do: :ets.new(:loading, [:named_table, :public, :ordered_set])

  def reset(spec) do
    :ets.delete_all_objects(:loading)
    :ets.insert(:loading, {:spec, spec})
  end

  def spec(name), do: :ets.lookup_element(:loading, :spec, 2)[name]
  def log(entry), do: :ets.insert(:loading, {{:log, System.unique_integer([:monotonic])}, entry})
  def log, do: for([entry] <- :ets.match(:loading, {{:log, :_}, :"$1"}), do: entry)
end

defmodule Loading.Tracer do
  use Ash.Tracer
  def start_span(type, name) do
    stack = Process.get(:spans, [])
    if type in [:action, :calculation], do: Loading.State.log(["span", name, List.first(stack)])
    Process.put(:spans, [name | stack])
    :ok
  end

  def stop_span do
    Process.put(:spans, tl(Process.get(:spans)))
    :ok
  end

  def get_span_context, do: Process.get(:spans, []) |> Enum.take(1)

  def set_span_context(context) do
    Process.put(:spans, context)
    :ok
  end

  def set_error(_), do: :ok
  def set_error(_, _), do: :ok
  def set_handled_error(_, _), do: :ok
  def set_metadata(_, _), do: :ok
end

defmodule Loading.Probe do
  @moduledoc "Does what the request says when it is asked for a value."
  use Ash.Resource.Calculation
  alias Loading.State

  def act(name, ids, context) do
    actor = context.actor
    State.log(["begin", name, Enum.sort(ids), actor, context.source_context[:flag]])

    case State.spec(name) do
      nil -> :ok
      "fail" -> {:error, Ash.Error.Changes.InvalidAttribute.exception(field: name, message: "failed")}
      "raise" -> raise "boom #{name}"
      ms -> Process.sleep(ms)
    end
  after
    State.log(["end", name])
  end

  @impl true
  def load(_, opts, _), do: [:value | opts[:load] || []]

  @impl true
  def calculate(records, opts, context) do
    with :ok <- act(opts[:name], Enum.map(records, & &1.id), context) do
      if opts[:reads] do
        # Another read inside of a calculation
        query = Ash.Query.sort(Loading.Node, :id)
        options = Ash.Context.to_opts(context)
        with {:ok, nodes} <- Ash.read(query, [load: [:c2]] ++ options), do: {:ok, Enum.map(records, &(&1.id + Enum.sum_by(nodes, fn node -> node.c2 end)))}
      else
        {:ok, Enum.map(records, &(&1.value + opts[:add] + Enum.sum(Enum.map(List.wrap(opts[:adds]), fn get -> get.(&1) end))))}
      end
    end
  end
end

defmodule Loading.Manual do
  use Ash.Resource.ManualRelationship

  @impl true
  def load(records, _, context) do
    ids = Enum.map(records, & &1.id)

    with :ok <- Loading.Probe.act("manual", ids, %{actor: context.actor, source_context: context.query.context}) do
      nodes = context.query.resource |> Ash.read!() |> Enum.sort_by(& &1.id)
      {:ok, Map.new(ids, &{&1, Enum.filter(nodes, fn node -> rem(node.id, 2) == rem(&1, 2) end)})}
    end
  end
end

defmodule Loading.Prepare do
  use Ash.Resource.Preparation

  @impl true
  def prepare(query, _, context) do
    Ash.Query.before_action(query, fn query ->
      case Loading.Probe.act("probed", [], %{actor: context.actor, source_context: query.context}) do
        {:error, error} -> Ash.Query.add_error(query, error)
        _ -> query
      end
    end)
  end
end

defmodule Loading.Domain do
  use Ash.Domain, validate_config_inclusion?: false
  resources do
    allow_unregistered? true
  end
end

defmodule Loading.Common do
  @moduledoc false
  defmacro __using__(_) do
    quote do
      attributes do
        attribute :id, :integer, primary_key?: true, allow_nil?: false, public?: true, writable?: true
        attribute :value, :integer, public?: true
        attribute :parent_id, :integer, public?: true
      end

      actions do
        defaults [:read]
        read :probed do
          prepare Loading.Prepare
        end
      end

      relationships do
        belongs_to :parent, __MODULE__, define_attribute?: false, public?: true
        has_many :children, __MODULE__, destination_attribute: :parent_id, public?: true, sort: [id: :asc]
        has_many :probed, __MODULE__, destination_attribute: :parent_id, read_action: :probed, public?: true, sort: [id: :asc]
        has_many :first_child, __MODULE__, destination_attribute: :parent_id, public?: true, sort: [id: :asc], limit: 1
        has_many :manual, __MODULE__, manual: Loading.Manual, public?: true
      end

      calculations do
        calculate :c1, :integer, {Loading.Probe, name: "c1", add: 1}, public?: true, async?: true
        calculate :c2, :integer, {Loading.Probe, name: "c2", add: 2}, public?: true
        calculate :c3, :integer, {Loading.Probe, name: "c3", add: 0, load: [:c1], adds: [&Loading.c1/1]}, public?: true, async?: true
        calculate :c4, :integer, {Loading.Probe, name: "c4", add: 0, load: [:c2, children: [:c2]], adds: [&Loading.c2/1, &Loading.children_c2/1]}, public?: true
        calculate :c5, :integer, {Loading.Probe, name: "c5", add: 0, load: [:e1, parent: [:c1]], adds: [&Loading.e1/1, &Loading.parent_c1/1]}, public?: true, async?: true
        calculate :c6, :integer, {Loading.Probe, name: "c6", add: 0, reads: true}, public?: true
        calculate :e1, :integer, expr(^ref(:value) * 2), public?: true
      end
    end
  end
end

defmodule Loading do
  def c1(record), do: record.c1
  def c2(record), do: record.c2
  def e1(record), do: record.e1
  def children_c2(record), do: Enum.sum_by(record.children, & &1.c2)
  def parent_c1(record), do: if(record.parent, do: record.parent.c1, else: 0)
end

defmodule Loading.Node do
  use Ash.Resource, domain: Loading.Domain, data_layer: Ash.DataLayer.Ets
  use Loading.Common

  ets do
    transaction_group :loading
  end
end

defmodule Loading.Other do
  use Ash.Resource, domain: Loading.Domain, data_layer: Ash.DataLayer.Ets
  use Loading.Common
end

defmodule Loading.Private do
  use Ash.Resource, domain: Loading.Domain, data_layer: Ash.DataLayer.Ets
  use Loading.Common

  ets do
    private? true
  end
end

defmodule Loading.Requests do
  @calculations ~w(c1 c2 c3 c4 c5 c6 e1)
  @relationships ~w(parent children probed first_child manual)

  def random(id) do
    spec =
      for name <- (@calculations ++ ["probed", "manual"]) -- ["e1"], :rand.uniform() < 0.25, into: %{} do
        {name, Enum.random(["fail", "raise", 1, 3, 10])}
      end

    %{
      "id" => id,
      "resource" => Enum.random(~w(Node Node Node Other Private)),
      "load" => load(0),
      "spec" => if(:rand.uniform() < 0.5, do: spec, else: Map.reject(spec, fn {_, what} -> is_binary(what) end)),
      "limit" => Enum.random([nil, nil, 1, 2, 3, 16]),
      "transaction" => :rand.uniform() < 0.2,
      "how" => Enum.random(~w(read read load load_one))
    }
  end

  defp load(depth) do
    calculations = Enum.take_random(@calculations, Enum.random(0..4))
    relationships = if depth < 2, do: for(name <- Enum.take_random(@relationships, Enum.random(0..(2 - depth))), do: [name, load(depth + 1)]), else: []
    if calculations == [] and relationships == [], do: ["c1", "c2"], else: calculations ++ relationships
  end
end

defmodule Loading.Run do
  alias Loading.State

  def seed(resource) do
    Ash.DataLayer.Ets.stop(resource)
    for {id, value, parent} <- [{1, 10, nil}, {2, 20, 1}, {3, 30, 1}, {4, 40, 2}, {5, 50, 9}], do: Ash.Seed.seed!(resource, %{id: id, value: value, parent_id: parent})
  end

  # A crash can take the process with it that reads
  def run(request) do
    task = Task.Supervisor.async_nolink(Loading.Tasks, fn -> try_run(request) end)

    case Task.yield(task, 10_000) do
      {:ok, result} -> result
      {:exit, _} -> %{"error" => "exit"}
    end
  end

  defp try_run(request) do
    resource = Module.concat(Loading, request["resource"])
    seed(resource)
    if resource != Loading.Node, do: seed(Loading.Node)
    State.reset(request["spec"])

    options = [actor: "ada", tracer: [Loading.Tracer], context: %{flag: 7}]
    limit = if request["limit"], do: [max_concurrency: request["limit"]], else: []
    load = statement(request["load"])
    query = Ash.Query.sort(resource, :id)

    call = fn ->
      case request["how"] do
        "read" -> query |> Ash.Query.load(load) |> Ash.read(options ++ limit)
        "load" -> query |> Ash.read!() |> Ash.load(load, options)
        "load_one" -> with {:ok, record} <- query |> Ash.Query.limit(1) |> Ash.read!() |> hd() |> Ash.load(load, options), do: {:ok, [record]}
      end
    end

    result =
      try do
        if request["transaction"], do: Ash.transact(resource, fn -> with {:ok, records} <- call.(), do: records end), else: call.()
      rescue
        error -> {:error, error}
      end

    # Without a transaction there is nothing to roll back
    result = with {:ok, {:error, error}} <- result, do: {:error, error}
    log = State.log()
    pending = Enum.count(log, &(hd(&1) == "begin")) - Enum.count(log, &(hd(&1) == "end"))
    # Leftovers of the original
    Process.sleep(if pending > 0, do: 30, else: 0)

    case result do
      {:ok, records} -> %{"ok" => Enum.map(records, &record/1), "log" => log |> Enum.reject(&(hd(&1) == "end")) |> Enum.sort()}
      # What else was asked for depends on the time of the failure
      {:error, error} -> %{"error" => error |> Locks.Encode.error() |> String.replace("** (RuntimeError) ", "")}
    end
  end

  defp statement(load), do: Enum.map(load, fn [name, nested] -> {String.to_atom(name), statement(nested)}; name -> String.to_atom(name) end)

  defp record(nil), do: nil

  defp record(record) do
    for name <- [:id, :value, :parent_id, :c1, :c2, :c3, :c4, :c5, :c6, :e1, :parent, :children, :probed, :first_child, :manual],
        value <- [Map.get(record, name)],
        not is_struct(value, Ash.NotLoaded),
        into: %{} do
      {name, value(value)}
    end
  end

  defp value(list) when is_list(list), do: Enum.map(list, &record/1)
  defp value(%{id: _} = related), do: record(related)
  defp value(value), do: value
end

Logger.configure(level: :none)
[seed, count, file] = System.argv()
:rand.seed(:exsss, String.to_integer(seed))
Loading.State.start()
{:ok, _} = Task.Supervisor.start_link(name: Loading.Tasks)

File.open!(file, [:write, :utf8], fn file ->
  for id <- 1..String.to_integer(count) do
    request = Loading.Requests.random(id)
    results = for(_ <- 1..if(Enum.any?(request["spec"], &is_binary(elem(&1, 1))), do: 6, else: 2), do: Loading.Run.run(request)) |> Enum.uniq()
    IO.write(file, [request |> Map.put("results", results) |> JSON.encode!(), "\n"])
  end
end)
