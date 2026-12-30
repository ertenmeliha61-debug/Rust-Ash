# Random publications of a resource, and what is broadcast when its actions run.
#
#     mix run --no-compile --no-deps-check pub_sub.exs <seed> <count> <file.json> [<bytes>]

Code.require_file("support.exs", __DIR__)
Code.require_file("encode.exs", __DIR__)

defmodule Topics.Domain do
  use Ash.Domain, validate_config_inclusion?: false
  resources do
    allow_unregistered? true
  end
end

defmodule Topics.Note do
  use Ash.Resource, domain: Topics.Domain, data_layer: Ash.DataLayer.Ets

  ets do
    private? true
  end

  attributes do
    attribute :id, :string, primary_key?: true, allow_nil?: false, public?: true
    attribute :post, :string, public?: true
  end

  actions do
    defaults [:read]
  end
end

defmodule Topics.Broker do
  # With the `name` option there is no event, with a dispatcher there is one more argument
  def broadcast(:hub, topic, payload), do: Log.add([":hub", topic, nil, payload(payload), nil])
  def broadcast(topic, event, payload), do: Log.add([nil, topic, event, payload(payload), nil])
  def broadcast(:hub, topic, payload, dispatcher), do: Log.add([":hub", topic, nil, payload(payload), inspect(dispatcher)])
  def broadcast(topic, event, payload, dispatcher), do: Log.add([nil, topic, event, payload(payload), inspect(dispatcher)])

  def payload(%Ash.Notifier.Notification{} = notification), do: notification(notification)
  def payload(%{topic: topic, event: event, payload: payload} = message), do: %{"message" => if(is_map_key(message, :__struct__), do: "phoenix_broadcast", else: "broadcast"), "topic" => topic, "event" => event, "payload" => payload(payload)}
  def payload(value), do: %{"value" => Encode.value(value)}

  def notification(notification) do
    changeset = notification.changeset
    record = notification.data
    named = Map.filter(record.calculations || %{}, fn {key, _} -> is_atom(key) end)

    %{
      "action" => to_string(notification.action.name),
      # Without what is not selected by default, which the ETS data layer of the original can not hide
      "data" => %{record | calculations: named} |> Encode.record() |> Map.delete("secret"),
      "metadata" => Encode.value(notification.metadata),
      "actor" => Encode.value(notification.actor),
      "tenant" => Encode.value(changeset && changeset.tenant),
      "valid" => changeset && changeset.valid?
    }
  end
end

defmodule Topics.Functions do
  def titled(notification), do: to_string(notification.data.title) =~ "o"
  def created(notification), do: notification.action.type == :create
  def brief(notification), do: %{title: notification.data.title, action: notification.action.name}
  def nothing(_), do: nil
end

defmodule Topics.Build do
  # The source of a resource with the publications.
  def source(name, spec) do
    """
    defmodule #{name} do
      use Ash.Resource,
        domain: Topics.Domain,
        data_layer: Ash.DataLayer.Ets,
        validate_domain_inclusion?: false,
        notifiers: [Ash.Notifier.PubSub]#{if spec["guarded"], do: ", authorizers: [Ash.Policy.Authorizer]"}

      ets do
        private? true
      end

      #{if spec["tenants"], do: "multitenancy do\n strategy :attribute\n attribute :org\n global? true\n end"}

      attributes do
        attribute :id, :string, primary_key?: true, allow_nil?: false, public?: true, writable?: true
        attribute :region, :string, #{if spec["composite"], do: "primary_key?: true, allow_nil?: false, default: \"eu\", "}public?: true
        attribute :title, :ci_string, public?: true
        attribute :score, :integer, public?: true
        attribute :tags, {:array, :string}, public?: true
        attribute :kind, :atom, public?: true, constraints: [one_of: [:plain, :rush]]
        attribute :due, :date, public?: true
        attribute :secret, :string, public?: true, select_by_default?: false
        attribute :org, :string, public?: true
      end

      relationships do
        has_many :notes, Topics.Note, destination_attribute: :post, public?: true
      end

      calculations do
        calculate :label, :string, expr(title <> "!"), public?: true
        calculate :double, :integer, expr(score * 2), public?: true
      end

      aggregates do
        count :note_count, :notes, public?: true
      end

      #{if spec["guarded"], do: "policies do\n policy always() do\n authorize_if always()\n end\n end\n field_policies do\n field_policy :score do\n authorize_if actor_attribute_equals(:name, \"Root\")\n end\n field_policy :* do\n authorize_if always()\n end\n end"}

      actions do
        default_accept [:id, :region, :title, :score, :tags, :kind, :due, :secret, :org]
        defaults [:read, create: :*, update: :*]

        create :draft do
          action_select [:id, :title]
        end

        create :put do
          upsert? true
          upsert_fields [:title, :score]
        end

        update :edit do
          require_atomic? false
        end

        update :bump do
          accept []
          change atomic_update(:score, expr(score + 1))
        end

        destroy :destroy do
          primary? true
        end

        destroy :drop do
          require_atomic? false
        end

        destroy :hide do
          soft? true
          change set_attribute(:title, "hidden")
        end
      end

      pub_sub do
        module Topics.Broker
        #{section(spec["section"])}
        #{Enum.map_join(spec["publications"], "\n", &publication/1)}
      end
    end
    """
  end

  defp section(section) do
    for {key, value} <- section, value != nil do
      case key do
        "broadcast_type" -> "broadcast_type #{value}"
        "name" -> "name :hub"
        "filter" -> "filter &Topics.Functions.#{value}/1"
        "transform" -> "transform &Topics.Functions.#{value}/1"
        key -> "#{key} #{inspect(value)}"
      end
    end
    |> Enum.join("\n")
  end

  defp publication(spec) do
    name = if spec["all"], do: "publish_all", else: "publish"

    options =
      for {key, value} <- spec, key in ~w(event previous_values? filter transform load dispatcher except), value != nil do
        value =
          case {key, value} do
            {"filter", name} -> "&Topics.Functions.#{name}/1"
            {"transform", ":" <> name} -> ":#{name}"
            {"transform", name} -> "&Topics.Functions.#{name}/1"
            {_, value} -> inspect(Encode.term(value))
          end

        ", #{key}: #{value}"
      end

    "#{name} #{spec["on"]}, #{inspect(Encode.term(spec["topic"]))}#{options}"
  end
end

defmodule Generator do
  defp pick(list), do: Enum.random(list)
  defp chance(percent), do: :rand.uniform(100) <= percent
  defp maybe(map, percent, key, value), do: if(chance(percent), do: Map.put(map, key, value.()), else: map)

  @fields ~w(:id :region :title :score :tags :kind :due :secret :org :label :double :note_count :_pkey :_tenant :nothing)
  defp part(depth) do
    cond do
      chance(35) -> pick(["updated", "posts", "a", ""])
      depth < 2 and chance(25) -> for(_ <- 1..pick([1, 2, 2, 3]), do: part(depth + 1)) ++ if(chance(40), do: [nil], else: [])
      chance(3) -> nil
      true -> pick(@fields)
    end
  end

  defp topic do
    if chance(15), do: pick(["posts", "", "x:y"]), else: for(_ <- 1..pick([1, 2, 2, 3]), do: part(0))
  end

  defp publication do
    all = chance(70)

    %{"all" => all, "on" => if(all, do: pick(~w(:create :update :destroy)), else: pick(~w(:create :draft :put :update :edit :bump :destroy :drop :hide))), "topic" => topic()}
    |> maybe(35, "event", fn -> pick([":changed", "it changed"]) end)
    |> maybe(50, "previous_values?", fn -> true end)
    |> maybe(20, "filter", fn -> pick(~w(titled created)) end)
    |> maybe(20, "transform", fn -> pick(~w(brief nothing :label :double)) end)
    |> maybe(25, "load", fn -> pick([[":label"], [":note_count"], [":notes"], [":secret"], [":label", ":note_count"], [":double"]]) end)
    |> maybe(10, "dispatcher", fn -> ":courier" end)
    |> then(&if(all and chance(30), do: Map.put(&1, "except", [pick(~w(:update :drop :draft :hide))]), else: &1))
  end

  defp section do
    %{}
    |> maybe(60, "prefix", fn -> pick(["post", ""]) end)
    |> maybe(20, "delimiter", fn -> pick([".", "", "::"]) end)
    |> maybe(50, "broadcast_type", fn -> pick(~w(:notification :broadcast :phoenix_broadcast)) end)
    |> maybe(20, "name", fn -> ":hub" end)
    |> maybe(10, "filter", fn -> pick(~w(titled created)) end)
    |> maybe(10, "transform", fn -> pick(~w(brief nothing)) end)
  end

  defp values(composite) do
    %{}
    |> maybe(70, "title", fn -> pick(["one", "One", "two", "", nil]) end)
    |> maybe(60, "score", fn -> pick([nil, 1, 2, 3]) end)
    |> maybe(30, "tags", fn -> pick([nil, [], ["a"], ["a", "b"]]) end)
    |> maybe(30, "kind", fn -> pick(["plain", "rush", nil]) end)
    |> maybe(20, "due", fn -> pick(["2024-01-02", nil]) end)
    |> maybe(30, "secret", fn -> pick(["hush", nil]) end)
    |> maybe(if(composite, do: 15, else: 30), "region", fn -> if composite, do: "us", else: pick(["eu", "us", nil]) end)
  end

  defp opts(tenants) do
    %{}
    |> maybe(40, "actor", fn -> %{"name" => pick(["Ann", "Root"])} end)
    |> maybe(if(tenants, do: 60, else: 10), "tenant", fn -> pick(["north", "south"]) end)
    |> maybe(20, "authorize?", fn -> pick([true, false]) end)
    |> maybe(15, "notification_metadata", fn -> %{"x" => 1} end)
  end

  defp bulk(opts) do
    opts |> Map.merge(%{"notify?" => chance(90), "return_errors?" => true}) |> maybe(50, "strategy", fn -> pick([[":atomic"], [":atomic_batches"], [":stream"], [":atomic", ":atomic_batches", ":stream"]]) end)
  end

  defp op(spec, ids) do
    composite = spec["composite"]
    opts = opts(spec["tenants"])
    changes = values(composite) |> maybe(10, "id", fn -> "z" end)

    case pick(~w(create create create bulk_create update update update update bulk_update bulk_update destroy bulk_destroy)) do
      "create" -> %{"op" => "create", "action" => pick(~w(create draft put)), "input" => Map.put(values(composite), "id", pick(["n1", "n2", "n3", "p1"])), "opts" => opts}
      "bulk_create" -> %{"op" => "bulk_create", "action" => pick(~w(create draft)), "input" => for(n <- 1..pick([1, 2, 3]), do: Map.put(values(composite), "id", "b#{n}")), "opts" => opts |> bulk() |> Map.delete("strategy")}
      "update" -> %{"op" => "update", "id" => pick(ids), "action" => pick(~w(update update edit edit bump)), "input" => changes, "opts" => opts}
      "bulk_update" -> %{"op" => "bulk_update", "action" => pick(~w(update edit bump)), "input" => Map.delete(changes, "id"), "opts" => bulk(opts)}
      "destroy" -> %{"op" => "destroy", "id" => pick(ids), "action" => pick(~w(destroy drop hide)), "opts" => opts}
      # The original forgets the metadata of notifications of destroys in atomic batches
      "bulk_destroy" -> %{"op" => "bulk_destroy", "action" => pick(~w(destroy drop hide)), "input" => %{}, "opts" => opts |> Map.delete("notification_metadata") |> bulk()}
    end
    |> then(&if(&1["action"] == "bump", do: Map.put(&1, "input", %{}), else: &1))
  end

  def case(id) do
    spec = %{
      "id" => id,
      "guarded" => chance(20),
      "composite" => chance(25),
      "tenants" => chance(35),
      "section" => section(),
      "publications" => for(_ <- 1..pick([2, 3, 4, 5, 6]), do: publication())
    }

    posts = for n <- 1..pick([1, 2, 3]), do: values(spec["composite"]) |> Map.delete("region") |> Map.put("id", "p#{n}") |> maybe(if(spec["tenants"], do: 60, else: 0), "org", fn -> pick(["north", "south"]) end)
    notes = for n <- 1..pick([1, 2, 3]), do: %{"id" => "m#{n}", "post" => pick(["p1", "p2", "n1"])}
    ops = for _ <- 1..pick([2, 3, 4, 5]), do: op(spec, Enum.map(posts, & &1["id"]))
    # The data layer of the original keeps a record under its old primary key, so nothing else is done to it,
    # and nothing is loaded
    {ops, [last]} = Enum.split(ops, -1)
    keys = if spec["composite"], do: ["id", "region"], else: ["id"]
    fixed = &if(&1["op"] in ["update", "bulk_update"], do: Map.update!(&1, "input", fn input -> Map.drop(input, keys) end), else: &1)
    last = if Jason.encode!(spec["publications"]) =~ ~r/load|:note|:label|:double|:secret/, do: fixed.(last), else: last
    ops = Enum.map(ops, fixed) ++ [last]
    %{spec | "publications" => Enum.map(spec["publications"], &known(&1, ops))} |> Map.merge(%{"posts" => posts, "notes" => notes, "ops" => ops})
  end

  defp without_secret(topic) when is_list(topic), do: Enum.map(topic, &without_secret/1)
  defp without_secret(":secret"), do: ":title"
  defp without_secret(part), do: part

  # Without the original record, the original publishes an empty primary key. Its ETS data layer returns all
  # attributes of destroyed records, while others can not load any more then.
  defp known(publication, ops) do
    bulk? = Enum.any?(ops, &(&1["op"] in ["bulk_update", "bulk_destroy"]))
    publication = if bulk? and publication["on"] in [":destroy", ":drop", ":hide"], do: %{publication | "topic" => without_secret(publication["topic"])}, else: publication
    if bulk? and publication["topic"] |> List.wrap() |> List.flatten() |> Enum.member?(":_pkey"), do: Map.delete(publication, "previous_values?"), else: publication
  end
end

defmodule Runner do
  def run(test) do
    name = "Topics.Post#{test["id"]}"
    post = Module.concat([name])
    Code.compile_string(Topics.Build.source(name, test))

    # Private tables belong to a process
    fn ->
      for note <- test["notes"], do: Ash.Seed.seed!(Topics.Note, seeded(Topics.Note, note))
      for record <- test["posts"], do: Ash.Seed.seed!(post, seeded(post, record))
      Log.take()

      for op <- test["ops"] do
        result = Encode.result(fn -> op(post, op) end)
        %{"result" => outcome(result), "sent" => Log.take()}
      end
    end
    |> Task.async()
    |> Task.await(:infinity)
    |> Encode.number_ids()
    |> renamed(name)
  after
    :code.purge(Module.concat(["Topics.Post#{test["id"]}"]))
    :code.delete(Module.concat(["Topics.Post#{test["id"]}"]))
  end

  # Results are part of other comparisons
  defp outcome(%{"ok" => %{"status" => status, "error_count" => count}}), do: "#{status} #{count}"
  defp outcome(%{"ok" => _}), do: "ok"
  defp outcome(other), do: other

  defp renamed(term, name) when is_map(term), do: Map.new(term, fn {key, value} -> {key, renamed(value, name)} end)
  defp renamed(term, name) when is_list(term), do: Enum.map(term, &renamed(&1, name))
  defp renamed(term, name) when is_binary(term), do: String.replace(term, ~r/#{name}\b/, "Post")
  defp renamed(term, _), do: term

  defp seeded(resource, record) do
    Map.new(record, fn {name, value} ->
      attribute = Ash.Resource.Info.attribute(resource, name)
      {:ok, value} = Ash.Type.cast_input(attribute.type, value, attribute.constraints)
      {attribute.name, value}
    end)
  end

  defp opts(op), do: op |> Map.get("opts", %{}) |> Encode.term() |> Map.to_list()
  defp action(op), do: String.to_atom(op["action"])
  defp get(post, op), do: post |> Ash.read!(authorize?: false, tenant: op["opts"]["tenant"]) |> Enum.find(&(&1.id == op["id"])) |> then(&if(&1, do: {:ok, &1}, else: {:error, "gone"}))

  defp op(post, %{"op" => "create"} = op), do: post |> Ash.Changeset.for_create(action(op), op["input"], opts(op)) |> Ash.create()

  defp op(post, %{"op" => "update"} = op) do
    with {:ok, record} <- get(post, op), do: record |> Ash.Changeset.for_update(action(op), op["input"], opts(op)) |> Ash.update()
  end

  defp op(post, %{"op" => "destroy"} = op) do
    with {:ok, record} <- get(post, op), do: Ash.destroy(record, [action: action(op)] ++ opts(op))
  end

  defp op(post, %{"op" => "bulk_create"} = op), do: {:ok, Ash.bulk_create(op["input"], post, action(op), opts(op))}
  defp op(post, %{"op" => "bulk_update"} = op), do: {:ok, Ash.bulk_update(Ash.Query.sort(post, :id), action(op), op["input"], opts(op))}
  defp op(post, %{"op" => "bulk_destroy"} = op), do: {:ok, Ash.bulk_destroy(Ash.Query.sort(post, :id), action(op), op["input"], opts(op))}
end

{count, file, limit} = Support.arguments()
Support.prepare()
Log.start()
Support.write(file, for(id <- 1..count, do: id |> Generator.case() |> Support.recorded(&Runner.run/1)), %{}, limit)
