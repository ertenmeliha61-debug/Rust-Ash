# Random reactors with steps for the actions of resources, with everything they leave behind: tables,
# notifications, results and errors.
#
#     mix run --no-compile --no-deps-check steps.exs <seed> <count> <file.json> [<bytes>]

Code.require_file("support.exs", __DIR__)

defmodule Steps.Log do
  use Agent
  def start, do: Agent.start_link(fn -> [] end, name: __MODULE__)
  def add(entry), do: Agent.update(__MODULE__, &[entry | &1])
  def take, do: Agent.get_and_update(__MODULE__, &{Enum.reverse(&1), []})
end

defmodule Steps.Notifier do
  use Ash.Notifier

  def notify(%{resource: resource, action: action, data: data, metadata: metadata}) do
    Steps.Log.add(["notify", inspect(Module.split(resource) |> List.last()), action && to_string(action.name), data.id, metadata && Map.new(metadata, fn {k, v} -> {to_string(k), v} end)])
    :ok
  end
end

# Logs that an action runs, with the record that it leaves behind.
defmodule Steps.Watch do
  use Ash.Resource.Change

  def change(changeset, _, _) do
    Ash.Changeset.after_action(changeset, fn changeset, record ->
      Steps.Log.add(["action", to_string(changeset.action.name), record.id])
      {:ok, record}
    end)
  end
end

defmodule Steps.Domain do
  use Ash.Domain, validate_config_inclusion?: false
  resources do
    allow_unregistered? true
  end
end

defmodule Steps.Author do
  use Ash.Resource, domain: Steps.Domain, data_layer: Ash.DataLayer.Ets, notifiers: [Steps.Notifier]
  ets do
    private? true
  end

  attributes do
    attribute :id, :string, primary_key?: true, allow_nil?: false, public?: true
    attribute :name, :string, allow_nil?: false, public?: true
  end

  relationships do
    has_many :posts, Steps.Post, public?: true
  end

  aggregates do
    count :post_count, :posts, public?: true
  end

  actions do
    default_accept :*
    defaults [:read, :destroy, create: :*, update: :*]
  end
end

defmodule Steps.Post do
  use Ash.Resource, domain: Steps.Domain, data_layer: Ash.DataLayer.Ets, notifiers: [Steps.Notifier]
  ets do
    private? true
  end

  multitenancy do
    strategy :attribute
    attribute :org
    global? true
  end

  attributes do
    attribute :id, :string, primary_key?: true, allow_nil?: false, public?: true
    attribute :title, :string, allow_nil?: false, public?: true
    attribute :score, :integer, default: 0, public?: true
    attribute :org, :string, public?: true
    attribute :owner, :string, public?: true
    attribute :deleted, :boolean, default: false, public?: true
  end

  relationships do
    belongs_to :author, Steps.Author, attribute_type: :string, public?: true
  end

  identities do
    identity :unique_title, [:title], pre_check_with: Steps.Domain
  end

  calculations do
    calculate :label, :string, expr(title <> "!"), public?: true
  end

  changes do
    change Steps.Watch, on: [:create, :update, :destroy]
  end

  actions do
    default_accept :*
    defaults create: :*

    read :read do
      primary? true
      prepare build(sort: [id: :asc])
    end

    read :by_score do
      argument :min, :integer, allow_nil?: false
      filter expr(score >= ^arg(:min))
      prepare build(sort: [id: :asc])
    end

    create :strict do
      validate compare(:score, greater_than: 0)
    end

    create :as_actor do
      change set_attribute(:owner, actor(:name))
    end

    create :restore do
      accept []
      argument :record, :struct, constraints: [instance_of: __MODULE__]

      change fn changeset, _ ->
        record = Ash.Changeset.get_argument(changeset, :record)
        Enum.reduce([:id, :title, :score, :org, :owner, :deleted, :author_id], changeset, &Ash.Changeset.force_change_attribute(&2, &1, Map.get(record, &1)))
      end
    end

    create :put do
      upsert? true
      upsert_identity :unique_title
      upsert_fields [:score, :author_id]
    end

    update :update do
      primary? true
      require_atomic? false
    end

    update :bump do
      accept []
      require_atomic? false
      argument :by, :integer, default: 1
      change fn changeset, _ -> Ash.Changeset.change_attribute(changeset, :score, (changeset.data.score || 0) + Ash.Changeset.get_argument(changeset, :by)) end
    end

    update :revert do
      accept []
      require_atomic? false
      argument :changeset, :struct, constraints: [instance_of: Ash.Changeset]

      change fn changeset, _ ->
        original = Ash.Changeset.get_argument(changeset, :changeset)
        Enum.reduce([:title, :score, :deleted], changeset, &Ash.Changeset.force_change_attribute(&2, &1, Map.get(original.data, &1)))
      end
    end

    update :retire do
      accept []
      require_atomic? false
      argument :changeset, :struct, constraints: [instance_of: Ash.Changeset]
      change set_attribute(:deleted, true)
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
    end

    destroy :remove do
      require_atomic? false
      argument :changeset, :struct, constraints: [instance_of: Ash.Changeset]
    end

    destroy :refuse do
      require_atomic? false
      validate attribute_equals(:deleted, true)
    end

    action :total, :integer do
      argument :factor, :integer, default: 1
      run fn input, _ ->
        total = Steps.Post |> Ash.read!() |> Enum.map(& &1.score) |> Enum.sum()
        Steps.Log.add(["action", "total", total * input.arguments.factor])
        if input.arguments.factor == 0, do: {:error, "the factor is zero"}, else: {:ok, total * input.arguments.factor}
      end
    end

    action :forget_total do
      argument :result_to_undo, :integer
      argument :input_to_undo, :map
      run fn input, _ ->
        Steps.Log.add(["action", "forget_total", input.arguments.result_to_undo, Steps.Report.value(input.arguments.input_to_undo)])
        :ok
      end
    end

    action :forget_result do
      argument :result_to_undo, :integer
      run fn input, _ ->
        Steps.Log.add(["action", "forget_result", input.arguments.result_to_undo])
        {:error, "it is not forgotten"}
      end
    end

    action :undo_bulk do
      argument :bulk_result, :struct, constraints: [instance_of: Ash.BulkResult]
      run fn input, _ ->
        result = input.arguments.bulk_result
        Steps.Log.add(["action", "undo_bulk", to_string(result.status), result.records && Enum.map(result.records, & &1.id)])
        for record <- result.records || [], do: Ash.destroy(record, action: :destroy, return_notifications?: true)
        :ok
      end
    end
  end
end

defmodule Steps.Report do
  def value(nil), do: nil
  def value(value) when is_struct(value, Steps.Post) do
    fields = Map.take(value, [:id, :title, :score, :org, :owner, :deleted, :author_id])
    loaded = for name <- [:label, :author], loaded = [Map.get(value, name)], not is_struct(hd(loaded), Ash.NotLoaded), into: %{}, do: {name, hd(loaded)}
    value(Map.merge(fields, loaded))
  end

  def value(value) when is_struct(value, Steps.Author) do
    fields = Map.take(value, [:id, :name])
    loaded = for name <- [:post_count], loaded = [Map.get(value, name)], not is_struct(hd(loaded), Ash.NotLoaded), into: %{}, do: {name, hd(loaded)}
    value(Map.merge(fields, loaded))
  end

  def value(%Ash.BulkResult{} = result) do
    %{"status" => to_string(result.status), "error_count" => result.error_count, "records" => value(result.records), "errors" => length(List.wrap(result.errors)), "notifications" => length(result.notifications || [])}
  end

  def value(%Ash.Changeset{} = changeset), do: %{"valid" => changeset.valid?, "attributes" => value(changeset.attributes), "arguments" => value(changeset.arguments), "errors" => length(changeset.errors)}
  def value(map) when is_map(map) and not is_struct(map), do: Map.new(map, fn {k, v} -> {to_string(k), value(v)} end)
  def value(list) when is_list(list), do: Enum.map(list, &value/1)
  def value(value) when is_atom(value) and value not in [true, false], do: ":#{value}"
  def value(value) when is_struct(value), do: "..."
  def value(value), do: value

  def table(resource), do: resource |> Ash.read!(action: :read) |> Enum.map(&value/1) |> Enum.sort_by(& &1["id"])
end

defmodule Steps.Build do
  alias Ash.Reactor.Dsl
  alias Reactor.{Builder, Dsl.WaitFor, Dsl.Where}
  alias Reactor.Template.{Element, Input, Result, Value}

  defp atom(nil), do: nil
  defp atom(name), do: String.to_atom(name)
  def template(["input", name | path]), do: %Input{name: atom(name), sub_path: Enum.map(path, &atom/1)}
  def template(["result", name | path]), do: %Result{name: atom(name), sub_path: Enum.map(path, &atom/1)}
  def template(["element", name | path]), do: %Element{name: atom(name), sub_path: Enum.map(path, &atom/1)}
  def template(["value", value]), do: %Value{value: value(value)}
  def value(map) when is_map(map), do: Map.new(map, fn {k, v} -> {atom(k), value(v)} end)
  def value(list) when is_list(list), do: Enum.map(list, &value/1)
  def value(value), do: value

  def shout(inputs) do
    if inputs[:title] == "raise", do: raise("not that title")
    Map.new(inputs, fn {k, v} -> {k, if(is_binary(v) and k == :title, do: String.upcase(v), else: v)} end)
  end

  defp resource("author"), do: Steps.Author
  defp resource(_), do: Steps.Post

  defp common(spec) do
    %{
      name: atom(spec["name"]),
      resource: resource(spec["resource"]),
      domain: Steps.Domain,
      action: atom(spec["action"]),
      async?: false,
      actor: spec["actor"] && %Dsl.Actor{source: template(spec["actor"])},
      tenant: spec["tenant"] && %Dsl.Tenant{source: template(spec["tenant"])},
      wait_for: Enum.map(spec["wait_for"] || [], &%WaitFor{names: [atom(&1)]}),
      guards: if(spec["where"] == false, do: [%Where{predicate: fn _ -> false end}], else: [])
    }
  end

  defp inputs(spec) do
    for block <- spec["inputs"] || [] do
      %Dsl.Inputs{template: Map.new(block["fields"], fn {k, source} -> {atom(k), template(source)} end), transform: if(block["transform"], do: &__MODULE__.shout/1)}
    end
  end

  defp undo(spec), do: %{undo: atom(spec["undo"] || "never"), undo_action: atom(spec["undo_action"])}
  defp load(spec), do: %{load: spec["load"] && %Dsl.ActionLoad{source: %Value{value: Enum.map(spec["load"], &atom/1)}}}
  defp initial(spec), do: %{initial: spec["initial"] && template(spec["initial"])}

  def entity(%{"kind" => "create"} = spec) do
    struct(Dsl.Create, common(spec)) |> struct(undo(spec)) |> struct(load(spec))
    |> struct(%{inputs: inputs(spec), upsert?: spec["upsert"] || false, upsert_identity: if(spec["upsert"], do: :unique_title)})
    |> struct(if(spec["initial"], do: initial(spec), else: %{}))
  end

  def entity(%{"kind" => "update"} = spec), do: struct(Dsl.Update, common(spec)) |> struct(undo(spec)) |> struct(load(spec)) |> struct(initial(spec)) |> struct(%{inputs: inputs(spec)})
  def entity(%{"kind" => "destroy"} = spec), do: struct(Dsl.Destroy, common(spec)) |> struct(undo(spec)) |> struct(initial(spec)) |> struct(%{inputs: inputs(spec), return_destroyed?: spec["return_destroyed"]})
  def entity(%{"kind" => "read"} = spec), do: struct(Dsl.Read, common(spec)) |> struct(load(spec)) |> struct(%{inputs: inputs(spec)})
  def entity(%{"kind" => "read_one"} = spec), do: struct(Dsl.ReadOne, common(spec)) |> struct(load(spec)) |> struct(%{inputs: inputs(spec), fail_on_not_found?: spec["fail_on_not_found"]})
  def entity(%{"kind" => "get"} = spec), do: struct(Dsl.Get, common(spec)) |> struct(load(spec)) |> struct(%{inputs: inputs(spec), fail_on_not_found?: spec["fail_on_not_found"], by: Map.new(spec["by"], fn {k, source} -> {atom(k), template(source)} end)})
  def entity(%{"kind" => "action"} = spec), do: struct(Dsl.Action, common(spec)) |> struct(undo(spec)) |> struct(%{inputs: inputs(spec)})

  def entity(%{"kind" => "load"} = spec) do
    struct(Dsl.Load, common(spec) |> Map.drop([:resource, :action, :domain])) |> struct(%{records: template(spec["initial"]), load: %Value{value: Enum.map(spec["load"], &atom/1)}})
  end

  def entity(%{"kind" => "change"} = spec) do
    %Dsl.Change{
      name: atom(spec["name"]),
      initial: if(source = spec["initial"], do: template(source), else: Steps.Post),
      arguments: Enum.map(spec["args"], fn {name, source} -> %Reactor.Dsl.Argument{name: atom(name), source: template(source)} end),
      async?: false,
      change: {Ash.Resource.Change.SetAttribute, [attribute: atom(spec["attribute"]), value: if(spec["value"] == "arg", do: {:_arg, :given}, else: spec["value"]), set_when_nil?: true, new?: false]},
      where: if(spec["where_equals"], do: [{Ash.Resource.Validation.Function, [fun: fn changeset, _ -> if(changeset.arguments.given == spec["where_equals"], do: :ok, else: {:error, "it is something else"}) end]}], else: []),
      only_when_valid?: spec["only_when_valid"],
      fail_if_invalid?: spec["fail_if_invalid"]
    }
  end

  def entity(%{"kind" => "bulk_" <> kind} = spec) do
    options = Map.new(spec["options"], fn {k, v} -> {atom(k), if(k in ["success_state", "transaction"], do: v && atom(v), else: if(k in ["strategy", "select"], do: Enum.map(v, &atom/1), else: v))} end)
    module = %{"create" => Dsl.BulkCreate, "update" => Dsl.BulkUpdate, "destroy" => Dsl.BulkDestroy}[kind]
    entity = struct(module, common(spec)) |> struct(undo(spec)) |> struct(load(spec)) |> struct(initial(spec)) |> struct(options)
    if kind == "create", do: entity, else: struct(entity, %{inputs: inputs(spec)})
  end

  def entity(%{"kind" => "step"} = spec) do
    fail = spec["fail"]
    %Reactor.Dsl.Step{
      name: atom(spec["name"]),
      async?: false,
      arguments: Enum.map(spec["args"] || %{}, fn {name, source} -> %Reactor.Dsl.Argument{name: atom(name), source: template(source)} end) ++ Enum.map(spec["wait_for"] || [], &%WaitFor{names: [atom(&1)]}),
      run: fn arguments, _ ->
        Steps.Log.add(["step", spec["name"], Steps.Report.value(arguments)])
        if fail, do: {:error, "changed my mind"}, else: {:ok, arguments}
      end
    }
  end

  def entity(%{"kind" => "map"} = spec) do
    %Reactor.Dsl.Map{name: atom(spec["name"]), source: template(spec["source"]), steps: Enum.map(spec["steps"], &entity/1), return: atom(spec["return"]), batch_size: 100, allow_async?: false}
  end

  def reactor(spec) do
    entities = for(name <- spec["inputs"], do: %Reactor.Dsl.Input{name: atom(name)}) ++ Enum.map(spec["steps"], &entity/1)

    with {:ok, reactor} <- Reactor.Utils.reduce_while_ok(entities, Builder.new(:main), &Reactor.Dsl.Build.build/2) do
      reactor = %{reactor | return: atom(spec["return"])}
      reactor = Enum.reduce([Ash.Reactor.Notifications, Ash.Reactor.Tracer], reactor, &Builder.add_middleware!(&2, &1))
      Reactor.Planner.plan(reactor)
    end
  end
end

defmodule Steps.Generate do
  defp chance(percent), do: :rand.uniform(100) <= percent
  defp pick(list), do: Enum.random(list)
  @titles ["one", "two", "three", "four", "five", "six"]

  def test(index) do
    count = :rand.uniform(7) + 1
    state = %{sources: %{post: [], posts: [], author: [], int: [], changeset: []}, ids: Enum.map(1..40, &"n#{&1}"), all: [], destroyed: false, titles: Enum.shuffle(for(a <- @titles, b <- ["", "ty", "ish"], do: a <> b))}
    {steps, state} = Enum.map_reduce(1..count, state, fn n, state -> step("@#{<<?a + n>>}", state) end)
    referenced = Jason.encode!(steps)

    # Steps whose result somebody uses are not skipped, and the original ignores guards of some steps
    steps = Enum.map(steps, fn step ->
      if step["kind"] not in ["change", "map", "step", "bulk_update", "bulk_destroy"] and not (referenced =~ ~s("result","#{step["name"]}")) and chance(6), do: Map.put(step, "where", false), else: step
    end)

    steps =
      if chance(40) do
        steps ++ [%{"kind" => "step", "name" => "@z", "fail" => true, "wait_for" => Enum.take_random(state.all, pick([0, 1, 2, 3, 5]))}]
      else
        steps
      end

    steps = Enum.shuffle(steps)
    spec = %{"inputs" => ["title", "score"], "steps" => steps, "return" => pick(steps)["name"]}
    # Bulk steps of the original also change given records of another tenant
    bulk? = Enum.any?(steps, &(&1["kind"] in ["bulk_update", "bulk_destroy"]))

    %{
      "id" => index,
      "reactor" => Support.rename(spec, "s"),
      "inputs" => %{"title" => pick(["given", "given", "given", "given", "given", "raise", nil]), "score" => pick([1, 5, 2, 9, -3, 0])},
      "opts" => %{"actor" => if(chance(50), do: %{"name" => "Ada"}), "tenant" => if(chance(25) and not bulk?, do: "org1")},
      "context" => %{}
    }
  end

  defp take_id(%{ids: [id | ids]} = state), do: {id, %{state | ids: ids}}
  defp add(state, name, type), do: %{state | sources: Map.update!(state.sources, type, &[["result", name] | &1]), all: [name | state.all]}
  defp from(state, type, default), do: pick(Enum.map(1..3, fn _ -> default end) ++ state.sources[type] ++ state.sources[type] ++ state.sources[type])

  defp title(state) do
    [title | titles] = state.titles
    posts = for ["result", name] <- state.sources.post, do: ["result", name, "title"]
    source = cond do
      chance(1) -> ["value", nil]
      chance(1) -> ["value", "p1 title"]
      chance(8) -> ["input", "title"]
      chance(10) and posts != [] -> pick(posts)
      true -> ["value", title]
    end
    {source, %{state | titles: titles}}
  end

  defp score, do: if(chance(3), do: pick([["value", -1], ["value", "many"]]), else: pick([["value", :rand.uniform(10)], ["value", :rand.uniform(10)], ["input", "score"], ["value", "7"]]))
  defp waits(state), do: if(state.all != [] and chance(25), do: [pick(state.all)], else: [])

  defp caller(spec) do
    spec = if chance(12), do: Map.put(spec, "actor", ["value", %{"name" => "Bob"}]), else: spec
    if chance(10), do: Map.put(spec, "tenant", ["value", "org2"]), else: spec
  end

  # A record or changeset to start from
  defp record(state), do: pick(List.wrap(state.sources.post) |> Enum.map(& &1))

  defp step(name, state) do
    kinds = ["create", "create", "create", "create", "read", "read_one", "get", "action", "bulk_create", "bulk_update", "bulk_destroy", "load", "change", "map"] ++ if(state.sources.post != [], do: List.duplicate("update", 4) ++ List.duplicate("destroy", 3), else: [])
    make(pick(kinds), name, state)
  end

  defp undo(spec, actions) do
    case pick(["never", "always", "always", "outside_transaction"]) do
      "never" -> spec
      mode -> Map.merge(spec, %{"undo" => mode, "undo_action" => pick(actions)})
    end
  end

  defp make("create", name, state) do
    {id, state} = take_id(state)
    {title, state} = title(state)
    fields = %{"id" => ["value", id], "title" => title}
    fields = if chance(60), do: Map.put(fields, "score", score()), else: fields
    fields = if chance(20), do: Map.put(fields, "author_id", pick([["value", "a1"], ["value", "a2"]])), else: fields
    fields = if chance(3), do: Map.put(fields, "zz_unknown", ["value", 1]), else: fields
    # Unknown inputs are only accepted together with a function
    transform = chance(12) or is_map_key(fields, "zz_unknown")
    blocks =
      if chance(25) and map_size(fields) > 1 do
        {a, b} = Enum.split(Enum.to_list(fields), 1)
        [%{"fields" => Map.new(a), "transform" => is_map_key(fields, "zz_unknown")}, %{"fields" => Map.new(b), "transform" => transform}]
      else
        [%{"fields" => fields, "transform" => transform}]
      end

    initial = if state.sources.changeset != [] and chance(40), do: %{"initial" => pick(state.sources.changeset)}, else: %{}
    spec =
      %{"kind" => "create", "name" => name, "action" => pick(["create", "create", "create", "create", "create", "strict", "as_actor", "as_actor"]), "inputs" => blocks, "wait_for" => waits(state), "upsert" => false, "load" => if(chance(20), do: pick([["label"], ["author"], ["label", "author"]]))}
      |> Map.merge(initial) |> caller() |> undo(["remove", "remove", "retire"])
    # Other fields than these would change the primary key of the existing record
    spec = if chance(12), do: Map.merge(spec, %{"action" => "put", "upsert" => true}), else: spec
    {spec, add(state, name, :post)}
  end

  defp make("update", name, state) do
    {title, state} = title(state)
    {action, inputs} = pick([{"update", [%{"fields" => %{"title" => title}, "transform" => chance(10)}]}, {"update", [%{"fields" => %{"score" => score()}}]}, {"bump", []}, {"bump", [%{"fields" => %{"by" => ["value", 5]}}]}])
    spec = %{"kind" => "update", "name" => name, "action" => action, "initial" => record(state), "inputs" => inputs, "wait_for" => waits(state), "load" => if(chance(15), do: ["label"])} |> caller() |> undo(["revert", "revert", "revert", "revert", "retire", "fail_to_revert"])
    {spec, add(state, name, :post)}
  end

  defp make("destroy", name, state) do
    return = chance(50)
    spec = %{"kind" => "destroy", "name" => name, "action" => if(chance(5), do: "refuse", else: "destroy"), "initial" => record(state), "wait_for" => waits(state), "return_destroyed" => return} |> caller() |> undo(["restore"])
    {spec, %{state | all: [name | state.all]}}
  end

  defp make("read", name, state) do
    {action, inputs} = pick([{"read", []}, {"by_score", [%{"fields" => %{"min" => score()}}]}])
    {%{"kind" => "read", "name" => name, "action" => action, "inputs" => inputs, "wait_for" => waits(state), "load" => if(chance(25), do: ["label", "author"])} |> caller(), add(state, name, :posts)}
  end

  defp make("read_one", name, state) do
    {%{"kind" => "read_one", "name" => name, "action" => "by_score", "inputs" => [%{"fields" => %{"min" => ["value", pick([40, 40, 40, 100, 8])]}}], "wait_for" => waits(state), "fail_on_not_found" => chance(50)} |> caller(), %{state | all: [name | state.all]}}
  end

  defp make("get", name, state) do
    if chance(50) do
      {%{"kind" => "get", "name" => name, "action" => "read", "by" => %{"id" => ["value", if(chance(5), do: "none", else: pick(["p1", "p2", "p3"]))]}, "wait_for" => waits(state), "fail_on_not_found" => true} |> caller(), add(state, name, :post)}
    else
      {%{"kind" => "get", "name" => name, "resource" => "author", "action" => "read", "by" => %{"id" => ["value", pick(["a1", "a2"])], "name" => ["value", if(chance(80), do: "Ann", else: "Bert")]}, "wait_for" => waits(state), "fail_on_not_found" => chance(30), "load" => if(chance(50), do: ["post_count"])}, %{state | all: [name | state.all]}}
    end
  end

  defp make("action", name, state) do
    inputs = pick([[], [%{"fields" => %{"factor" => ["value", if(chance(5), do: 0, else: 2)]}}], [%{"fields" => %{"factor" => ["input", "score"]}}]])
    spec = %{"kind" => "action", "name" => name, "action" => "total", "inputs" => inputs, "wait_for" => waits(state)} |> caller() |> undo(["forget_total", "forget_total", "forget_total", "forget_total", "forget_result"])
    {spec, add(state, name, :int)}
  end

  defp make("load", name, state) do
    {%{"kind" => "load", "name" => name, "initial" => from(state, :posts, ["value", []]), "load" => pick([["label"], ["author"]]), "wait_for" => waits(state)}, add(state, name, :posts)}
  end

  defp make("change", name, state) do
    given = pick(["new", "other"])
    spec = %{"kind" => "change", "name" => name, "initial" => if(state.sources.changeset != [] and chance(40), do: pick(state.sources.changeset)), "args" => %{"given" => ["value", given]}, "attribute" => pick(["owner", "org"]), "value" => pick(["arg", "fixed"]), "where_equals" => pick([nil, nil, "new"]), "only_when_valid" => chance(30), "fail_if_invalid" => chance(30)}
    {spec, add(state, name, :changeset)}
  end

  defp make("map", name, state) do
    {ids, state} = Enum.map_reduce(1..:rand.uniform(3), state, fn _, state -> take_id(state) end)
    {items, state} = Enum.map_reduce(ids, state, fn id, state ->
      {title, state} = title(state)
      {%{"id" => id, "title" => if(hd(title) == "value", do: List.last(title), else: "again")}, state}
    end)
    inner = %{"kind" => "create", "name" => name <> "i", "action" => "create", "inputs" => [%{"fields" => %{"id" => ["element", name, "id"], "title" => ["element", name, "title"]}}]} |> undo(["remove", "retire"])
    {%{"kind" => "map", "name" => name, "source" => ["value", items], "steps" => [inner], "return" => name <> "i"}, add(state, name, :posts)}
  end

  defp make("bulk_create", name, state) do
    {items, state} = Enum.map_reduce(1..:rand.uniform(4), state, fn _, state ->
      {id, state} = take_id(state)
      {title, state} = title(state)
      {%{"id" => id, "title" => if(hd(title) == "value", do: List.last(title), else: "again"), "score" => :rand.uniform(5)}, state}
    end)
    spec = %{"kind" => "bulk_create", "name" => name, "action" => pick(["create", "create", "create", "strict", "as_actor"]), "initial" => ["value", items], "wait_for" => waits(state), "options" => bulk_options()} |> caller() |> undo(["undo_bulk"])
    {spec, %{state | all: [name | state.all]}}
  end

  defp make("bulk_update", name, state) do
    {title, state} = title(state)
    {action, inputs} = pick([{"update", [%{"fields" => %{"score" => score()}}]}, {"update", [%{"fields" => %{"title" => title}}]}, {"bump", []}])
    spec = %{"kind" => "bulk_update", "name" => name, "action" => action, "initial" => from(state, :posts, ["value", []]), "inputs" => inputs, "wait_for" => waits(state), "options" => bulk_options() |> Map.put("strategy", ["stream"])} |> caller() |> Map.delete("tenant") |> undo(["undo_bulk"])
    {spec, %{state | all: [name | state.all]}}
  end

  defp make("bulk_destroy", name, state) when state.destroyed, do: make("read", name, state)

  # Only one of these, because the original destroys the same records again. Records that are given
  # to bulk updates and destroys are not compared with the tenant there.
  defp make("bulk_destroy", name, state) do
    spec = %{"kind" => "bulk_destroy", "name" => name, "action" => if(chance(15), do: "refuse", else: "destroy"), "initial" => from(state, :posts, ["value", []]), "wait_for" => waits(state), "options" => bulk_options() |> Map.put("strategy", ["stream"])} |> caller() |> Map.delete("tenant")
    {spec, %{state | destroyed: true, all: [name | state.all]}}
  end

  defp bulk_options do
    records = chance(60)
    # Without fields to select, the original returns records without fields
    %{"select" => if(records, do: ~w(id title score org owner deleted author_id), else: []), "return_records?" => records, "return_errors?" => chance(60), "notify?" => chance(40), "success_state" => pick(["success", "partial_success"]), "stop_on_error?" => chance(40), "sorted?" => records and chance(40)}
  end
end

defmodule Steps.Run do
  def run(test) do
    for resource <- [Steps.Post, Steps.Author], do: Ash.DataLayer.Ets.stop(resource)
    for {id, name} <- [{"a1", "Ann"}, {"a2", "Bert"}], do: Ash.Seed.seed!(Steps.Author, %{id: id, name: name})
    for {id, score} <- [{"p1", 1}, {"p2", 20}, {"p3", 50}], do: Ash.Seed.seed!(Steps.Post, %{id: id, title: id <> " title", score: score, author_id: if(id != "p3", do: "a1")})
    Steps.Log.take()
    opts = test["opts"]
    context = %{actor: opts["actor"] && Steps.Build.value(opts["actor"]), tenant: opts["tenant"]} |> Map.reject(fn {_, v} -> is_nil(v) end)
    result =
      case Steps.Build.reactor(test["reactor"]) do
        {:ok, reactor} ->
          try do Reactor.run(reactor, Steps.Build.value(test["inputs"]), context, async?: false) rescue error -> {:raised, error} end
        {:error, error} -> {:invalid, error}
      end
    log = Steps.Log.take()
    # As documented, the port sends notifications when a reactor is complete, and never otherwise. The
    # original also sends the ones of actions that undo updates and destroys.
    log = if match?({:ok, _}, result), do: log, else: Enum.reject(log, &(hd(&1) == "notify"))

    report =
      case result do
        {:ok, value} -> %{"ok" => Steps.Report.value(value)}
        {kind, error} -> %{to_string(kind) => Support.error(error)}
      end

    Map.merge(report, %{"log" => log, "posts" => Steps.Report.table(Steps.Post)})
  end
end

{count, file, limit} = Support.arguments()
Support.prepare()
Steps.Log.start()
Support.write(file, for(index <- 1..count, do: Support.recorded(Steps.Generate.test(index), &Steps.Run.run/1)), %{}, limit)
