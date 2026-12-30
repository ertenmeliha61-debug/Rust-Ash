# Resources with random code interfaces, and calls of the functions that are generated from them.
#
#     mix run --no-compile --no-deps-check interfaces.exs <seed> <count> <file.json> [<bytes>]

Code.require_file("support.exs", __DIR__)
Code.require_file("encode.exs", __DIR__)

defmodule Iface.Domain do
  use Ash.Domain, validate_config_inclusion?: false
  resources do
    allow_unregistered? true
  end
end

defmodule Iface.Functions do
  def name_of(%{"name" => name}), do: name
  def name_of(%{name: name}), do: name
  def name_of(_), do: nil
end

defmodule Iface.Build do
  def source(name, spec) do
    """
    defmodule #{name} do
      use Ash.Resource, domain: #{if spec["domain"], do: "Iface.Domain#{spec["id"]}", else: "Iface.Domain"}, data_layer: Ash.DataLayer.Ets, validate_domain_inclusion?: false, authorizers: [Ash.Policy.Authorizer]

      ets do
        private? true
      end

      attributes do
        attribute :id, :string, primary_key?: true, allow_nil?: false, public?: true, writable?: true
        attribute :title, :string, public?: true
        attribute :author, :string, public?: true
        attribute :score, :integer, public?: true, default: 0, constraints: [max: 100]
        attribute :open, :boolean, public?: true, default: true
      end

      identities do
        identity :of_author, [:author, :title], pre_check_with: Iface.Domain
      end

      calculations do
        calculate :label, :string, expr(title <> "!"), public?: true

        calculate :joined, :string, expr(title <> ^arg(:mark) <> author) do
          public? true
          argument :mark, :string, default: "-", allow_nil?: false
        end

        calculate :scaled, :integer, expr(score * ^arg(:by)) do
          public? true
          argument :by, :integer, allow_nil?: false
        end

        calculate :score_of, :integer, expr(score + ^arg(:score)) do
          public? true
          argument :score, :integer, default: 5
        end
      end

      policies do
        policy action_type([:read, :action]) do
          authorize_if always()
        end

        policy action_type(:create) do
          authorize_if actor_present()
        end

        policy action_type([:update, :destroy]) do
          authorize_if expr(author == ^actor(:name))
          authorize_if actor_attribute_equals(:name, "Root")
        end

        policy action(:search) do
          authorize_if expr(open == true or ^actor(:name) == "Root")
        end

        policy action(:total) do
          forbid_if actor_attribute_equals(:name, "Bert")
          authorize_if always()
        end
      end

      actions do
        default_accept [:id, :title, :author, :score, :open]
        defaults create: :*, update: :*

        read :read do
          primary? true
          pagination offset?: true, keyset?: true, countable: true, required?: false
        end

        read :search do
          argument :text, :string, allow_nil?: false
          argument :least, :integer, default: 0
          filter expr(contains(title, ^arg(:text)) and score >= ^arg(:least))
        end

        read :one do
          get? true
          argument :wanted, :string
          filter expr(title == ^arg(:wanted))
        end

        create :write do
          argument :mark, :string, default: "."
          argument :hidden, :string, public?: false
          validate present(:title)

          change fn changeset, _ ->
            title = Ash.Changeset.get_attribute(changeset, :title)
            Ash.Changeset.force_change_attribute(changeset, :title, "\#{title}\#{changeset.arguments[:mark]}\#{changeset.arguments[:hidden]}")
          end
        end

        create :put do
          upsert? true
          upsert_fields [:title, :score]
        end

        update :edit do
          require_atomic? false
          accept [:title, :score]
          argument :mark, :string, allow_nil?: false
          change fn changeset, _ -> Ash.Changeset.force_change_attribute(changeset, :author, changeset.arguments[:mark]) end
        end

        update :raise do
          accept []
          argument :by, :integer
          validate argument_does_not_equal(:by, 13)
          change atomic_update(:score, expr(score + ^arg(:by)))
        end

        destroy :destroy do
          primary? true
        end

        destroy :drop do
          require_atomic? false
          argument :reason, :string, allow_nil?: false
        end

        destroy :hide do
          soft? true
          accept [:score]
          change set_attribute(:open, false)
        end

        action :total, :integer do
          argument :factor, :integer, default: 1
          argument :hidden, :integer, public?: false, default: 0
          run fn input, _ -> {:ok, 10 * (input.arguments.factor || 0) + input.arguments.hidden} end
        end

        action :greet, :string do
          argument :name, :string, allow_nil?: false
          run fn input, context -> if input.arguments.name == "", do: {:error, "nobody"}, else: {:ok, "\#{input.arguments.name} from \#{context.actor && context.actor.name}"} end
        end

        action :touch do
          argument :name, :string
          run fn _, _ -> :ok end
        end
      end

      #{unless spec["domain"], do: "code_interface do\n#{interfaces(spec)}\nend"}
    end
    #{if spec["domain"], do: domain(name, spec)}
    """
  end

  # The interfaces of a domain, instead of those of the resource
  defp domain(name, spec) do
    """
    defmodule Iface.Domain#{spec["id"]} do
      use Ash.Domain, validate_config_inclusion?: false
      resources do
        resource #{name} do
          #{interfaces(spec)}
        end
      end
    end
    """
  end

  defp interfaces(spec) do
    Enum.join([spec["namespace"] && "namespace #{spec["namespace"]}" | Enum.map(spec["interfaces"], &define/1) ++ Enum.map(spec["calculations"], &define_calculation/1)], "\n")
  end

  defp define(spec) do
    options =
      for key <- ~w(get? get_by get_by_identity not_found_error? require_reference? exclude_inputs default_options), value = [spec[key]], value != [nil], into: "" do
        "#{key} #{inspect(Encode.term(hd(value)), charlists: :as_lists) |> default(key)}\n"
      end

    "define :#{spec["name"]} do\naction :#{spec["action"]}\nargs #{args(spec["args"])}\n#{options}#{Enum.map_join(spec["custom_inputs"] || [], "\n", &custom_input/1)}\nend"
  end

  defp default(text, "default_options"), do: if(rem(String.length(text), 2) == 0, do: "fn -> Map.to_list(#{text}) |> Iface.Build.options() end", else: "Iface.Build.options(#{text})")
  defp default(text, _), do: text

  # Options with nested keyword lists
  def options(options) do
    for {key, value} <- options do
      {key, if(key in [:page, :bulk_options] and is_map(value), do: Map.to_list(value), else: value)}
    end
  end

  defp args(args), do: "[" <> Enum.map_join(args, ", ", &arg/1) <> "]"
  defp arg("?" <> name), do: "{:optional, :#{name}}"
  defp arg(name), do: ":#{name}"

  defp define_calculation(spec) do
    "define_calculation :#{spec["name"]} do\ncalculation :#{spec["calculation"]}\nargs [#{Enum.map_join(spec["args"], ", ", &calculation_arg/1)}]\n#{if spec["exclude_inputs"], do: "exclude_inputs #{inspect(Encode.term(spec["exclude_inputs"]))}"}\n#{Enum.map_join(spec["custom_inputs"] || [], "\n", &custom_input/1)}\nend"
  end

  defp calculation_arg(["optional", arg]), do: "{:optional, #{calculation_arg(arg)}}"
  defp calculation_arg(["optional", arg, default]), do: "{:optional, #{calculation_arg(arg)}, #{inspect(default)}}"
  defp calculation_arg([kind, name]), do: "{:#{kind}, :#{name}}"
  defp calculation_arg(name), do: ":#{name}"

  defp custom_input(spec) do
    transform = if spec["to"] || spec["using"], do: "\ntransform do\n#{if spec["to"], do: "to :#{spec["to"]}"}\n#{if spec["using"], do: "using &Iface.Functions.#{spec["using"]}/1"}\nend"
    constraints = if spec["constraints"], do: "\nconstraints #{spec["constraints"] |> Encode.term() |> Map.to_list() |> inspect()}"
    "custom_input :#{spec["name"]}, :#{spec["type"]} do\nallow_nil? #{spec["allow_nil?"] != false}#{constraints}#{transform}\nend"
  end
end

defmodule Generator do
  defp pick(list), do: Enum.random(list)
  defp chance(percent), do: :rand.uniform(100) <= percent
  defp maybe(map, percent, key, value), do: if(chance(percent), do: Map.put(map, key, value.()), else: map)

  @fields ~w(id title author score open)
  @actions %{
    "read" => {:read, []}, "search" => {:read, ~w(text least)}, "one" => {:read, ~w(wanted)},
    "create" => {:create, @fields}, "write" => {:create, @fields ++ ["mark"]}, "put" => {:create, @fields},
    "update" => {:update, @fields -- ["id"]}, "edit" => {:update, ~w(title score mark)}, "raise" => {:update, ~w(by)},
    "destroy" => {:destroy, []}, "drop" => {:destroy, ~w(reason)}, "hide" => {:destroy, ~w(score)},
    "total" => {:action, ~w(factor)}, "greet" => {:action, ~w(name)}, "touch" => {:action, ~w(name)}
  }

  defp interface(n) do
    action = @actions |> Map.keys() |> pick()
    {type, inputs} = @actions[action]
    args = Enum.take_random(inputs, pick([0, 1, 1, 2]))
    {required, optional} = Enum.split(args, if(chance(65), do: length(args), else: pick([0, 1])))
    # Only what may be nil can be optional
    {needed, optional} = Enum.split_with(optional, &(&1 in ["id", "text", "reason"] or {action, &1} in [{"greet", "name"}, {"edit", "mark"}]))
    required = required ++ needed

    %{"name" => "f#{n}", "action" => action, "args" => required ++ Enum.map(optional, &("?" <> &1))}
    |> then(fn spec ->
      if type in [:read, :update, :destroy] do
        case pick([1, 1, 1, 2, 3, 4, 5, 6]) do
          2 -> Map.put(spec, "get?", true)
          3 -> Map.put(spec, "get_by", pick([[":id"], [":title"], [":author", ":title"], [":label"], [":score"]]))
          4 -> Map.put(spec, "get_by_identity", ":of_author")
          5 when type != :read -> Map.put(spec, "require_reference?", false)
          _ -> spec
        end
      else
        spec
      end
    end)
    # An argument can not have the name of a field that the function finds the record by
    |> then(fn spec ->
      taken = Enum.map(List.wrap(spec["get_by"]), &String.trim_leading(&1, ":")) ++ if(spec["get_by_identity"], do: ["author", "title"], else: [])
      %{spec | "args" => Enum.reject(spec["args"], &(String.trim_leading(&1, "?") in taken))}
    end)
    |> then(fn spec -> if type == :read, do: maybe(spec, 30, "not_found_error?", fn -> chance(30) end), else: spec end)
    |> then(fn spec ->
      free = inputs -- Enum.map(spec["args"], &String.trim_leading(&1, "?"))
      if free != [] and chance(20), do: Map.put(spec, "exclude_inputs", [":" <> pick(free)]), else: spec
    end)
    |> then(fn spec -> if chance(20), do: custom(spec, inputs), else: spec end)
    |> maybe(20, "default_options", fn -> defaults(type, action) end)
  end

  # Without constraints: the original fails when a value violates one
  defp custom(spec, inputs) do
    args = Enum.map(spec["args"], &String.trim_leading(&1, "?"))

    custom =
      case pick([1, 2, 3]) do
        1 -> %{"name" => "person", "type" => "map", "using" => "name_of"} |> maybe(80, "to", fn -> pick(["author", "name", "title"]) end)
        2 -> %{"name" => "points", "type" => "integer"} |> maybe(80, "to", fn -> pick(["score", "by", "factor"]) end)
        3 -> %{"name" => pick(["title", "score"]), "type" => "string"}
      end
      |> maybe(30, "allow_nil?", fn -> false end)

    spec = Map.put(spec, "custom_inputs", [custom])
    target = custom["to"]
    if custom["name"] not in args and custom["name"] not in inputs and chance(60) and not Enum.any?(spec["args"], &String.starts_with?(&1, "?")) and keys(spec) == [] and target not in args, do: %{spec | "args" => spec["args"] ++ [custom["name"]]}, else: spec
  end

  defp defaults(type, action) do
    case type do
      :read when action != "read" -> pick([%{"load" => [":label"]}, %{"actor" => %{"name" => "Root"}}, %{"authorize?" => false}])
      :read -> pick([%{"load" => [":label"]}, %{"page" => %{"limit" => 1}}, %{"page" => %{"limit" => 2, "count" => true}, "load" => [":label"]}, %{"actor" => %{"name" => "Root"}}, %{"authorize?" => false}])
      :create -> pick([%{"load" => [":label"]}, %{"actor" => %{"name" => "Root"}}, %{"authorize?" => false}, %{"bulk_options" => %{"return_records?" => true}}])
      # The original ignores `return_records?` of a bulk destroy
      :destroy -> pick([%{"actor" => %{"name" => "Root"}}, %{"authorize?" => false}, %{"load" => [":label"]}, %{"bulk_options" => %{"return_errors?" => true}}])
      :update -> pick([%{"actor" => %{"name" => "Root"}}, %{"authorize?" => false}, %{"load" => [":label"]}, %{"bulk_options" => %{"return_records?" => true}}, %{"bulk_options" => %{"strategy" => [":stream"], "return_errors?" => true}}])
      :action -> pick([%{"actor" => %{"name" => "Root"}}, %{"authorize?" => false}])
    end
  end

  @values %{
    "id" => ["p1", "p2", "n1", "n2", nil], "title" => ["one", "two", "o", "", nil], "author" => ["Ann", "Bert", nil], "score" => [1, "2", 101, "x", nil], "open" => [true, false, "false"],
    "text" => ["o", "one", "", nil], "least" => [0, 5, "x"], "wanted" => ["one", "none", nil], "mark" => ["?", "", nil], "by" => [1, 13, "2", "x", nil], "reason" => ["because", nil],
    "factor" => [2, "3", "x", nil], "name" => ["Cid", "", nil], "person" => [%{"name" => "Ann"}, %{"nam" => 1}, "x", nil], "points" => [3, 11, "4", nil], "label" => ["one!", "none!", nil], "record" => ["p1"], "nothing" => [1]
  }
  # The first ones are valid
  def value(name), do: if(chance(70), do: @values[name] |> Enum.take(2) |> pick(), else: pick(@values[name]))

  defp keys(spec) do
    identity = if spec["get_by_identity"], do: ["author", "title"], else: Enum.map(List.wrap(spec["get_by"]), &String.trim_leading(&1, ":"))
    {type, _} = @actions[spec["action"]]
    if type in [:read, :update, :destroy], do: identity, else: []
  end

  defp call(specs) do
    spec = pick(specs)
    {type, inputs} = @actions[spec["action"]]
    names = Enum.map(spec["args"], &String.trim_leading(&1, "?"))
    optional = Enum.count(spec["args"], &String.starts_with?(&1, "?"))
    # Without the last arguments, there is no way to give more input or options
    omitted = if optional > 0 and chance(30), do: pick(Enum.to_list(1..optional)), else: 0
    customs = Enum.map(spec["custom_inputs"] || [], & &1["name"])
    params = for name <- Enum.uniq((inputs ++ customs) -- names), chance(if(type == :create, do: 65, else: 40)), into: %{}, do: {name, value(name)}
    params = params |> maybe(3, "nothing", fn -> 1 end)
    reference? = type in [:update, :destroy] and spec["require_reference?"] != false and spec["get?"] != true and keys(spec) == []

    %{
      "function" => spec["name"],
      "kind" => pick(~w(action action action action subject can)),
      "args" => names |> Enum.take(length(names) - omitted) |> Enum.map(&value/1),
      # The original only reports one of several invalid ones
      "keys" => spec |> keys() |> Enum.with_index() |> Enum.map(fn {name, index} -> if(index == 0, do: value(name), else: hd(@values[name])) end)
    }
    |> then(&if(reference?, do: Map.put(&1, "reference", reference()), else: &1))
    |> then(&if(omitted > 0, do: &1, else: Map.merge(&1, %{"params" => params, "strings" => chance(50), "opts" => opts(type)})))
    |> then(&if(type == :create and omitted == 0 and customs == [] and "id" not in names and &1["kind"] == "action" and chance(25), do: Map.put(&1, "params", for(n <- 1..pick([1, 2, 3]), do: Map.merge(params, %{"id" => "b#{n}", "title" => "t#{n}"}) |> Map.drop(["nothing" | names]))), else: &1))
    |> then(&if(type == :read and &1["opts"] != nil and (spec["get?"] || keys(spec) != []) and chance(20), do: put_in(&1["opts"]["not_found_error?"], chance(50)), else: &1))
    |> then(&if(type == :read and &1["opts"] != nil and &1["kind"] == "action" and is_nil(&1["opts"]["page"]) and is_nil(spec["default_options"]["page"]) and chance(8), do: put_in(&1["opts"]["stream?"], true), else: &1))
    # Bulk actions of the original only skip names that are given in the same way
    |> then(&if(is_list(&1["opts"]["skip_unknown_inputs"]), do: Map.put(&1, "strings", false), else: &1))
    |> then(&if(spec["action"] != "read" and &1["opts"]["page"] != nil, do: update_in(&1["opts"], fn opts -> Map.delete(opts, "page") end), else: &1))
    |> then(&if(&1["kind"] == "can", do: Map.put(&1, "actor", pick([%{"name" => "Ann"}, %{"name" => "Root"}, %{"name" => "Bert"}, nil])) |> then(fn call -> if call["params"], do: Map.put(call, "opts", %{}), else: call end), else: &1))
  end

  defp reference do
    # Lists of identifiers only work here
    case pick([1, 1, 1, 2, 3, 3, 4, 5, 6]) do
      1 -> ["record", pick(["p1", "p2"])]
      2 -> ["changeset", pick(["p1", "p2"]), %{"open" => false}]
      3 -> ["id", pick(["p1", "p2", "p9"])]
      4 -> ["id", pick([%{"id" => "p1"}, %{"title" => "one", "author" => "Ann"}, %{"id" => "p9"}])]
      5 -> ["query", query()]
      6 -> ["records", Enum.take_random(["p1", "p2", "p3"], pick([0, 1, 2]))]
    end
  end

  defp query, do: %{} |> maybe(70, "filter", fn -> pick([%{"open" => true}, %{"author" => "Ann"}, %{"id" => "p1"}, %{"score" => %{"greater_than" => 2}}]) end) |> maybe(20, "limit", fn -> 1 end)

  defp opts(type) do
    %{}
    |> maybe(60, "actor", fn -> %{"name" => pick(["Ann", "Root", "Bert"])} end)
    |> maybe(40, "authorize?", fn -> chance(30) end)
    |> maybe(10, "scope", fn -> %{"actor" => %{"name" => "Root"}} end)
    |> then(fn opts ->
      case type do
        :read -> opts |> maybe(20, "load", fn -> [":label"] end) |> maybe(20, "page", fn -> pick([%{"limit" => 1}, %{"limit" => 1, "count" => true}, %{"offset" => 1}, false]) end) |> maybe(20, "query", fn -> Map.delete(query(), "limit") end) 
        :create -> opts |> maybe(20, "load", fn -> [":label"] end) |> maybe(20, "bulk_options", fn -> pick([%{"return_records?" => true}, %{"return_errors?" => true}]) end) |> maybe(10, "private_arguments", fn -> %{"hidden" => "h"} end) |> maybe(15, "skip_unknown_inputs", fn -> pick([":*", [":nothing"]]) end)
        :update -> opts |> maybe(20, "load", fn -> [":label"] end) |> maybe(30, "bulk_options", fn -> pick([%{"return_records?" => true}, %{"return_errors?" => true}, %{"strategy" => [":stream"]}, %{"strategy" => [":atomic"], "return_errors?" => true}]) end) |> maybe(15, "skip_unknown_inputs", fn -> pick([":*", [":nothing"]]) end)
        :destroy -> opts |> maybe(40, "return_destroyed?", fn -> chance(80) end) |> maybe(30, "bulk_options", fn -> pick([%{"return_errors?" => true}, %{"strategy" => [":stream"]}, %{"strategy" => [":atomic"], "return_errors?" => true}]) end)
        :action -> opts |> maybe(20, "private_arguments", fn -> %{"hidden" => 1} end)
      end
    end)
  end

  defp calculation(n) do
    {calculation, args} =
      pick([
        {"label", [["ref", "title"]]}, {"label", ["title"]}, {"label", ["_record"]},
        {"joined", ["title", "author", ["optional", "mark"]]}, {"joined", [["ref", "title"], ["ref", "author"], ["arg", "mark"]]}, {"joined", ["_record", ["optional", ["arg", "mark"], "~"]]}, {"joined", ["_record"]},
        {"scaled", ["score", "by"]}, {"scaled", [["ref", "score"], ["optional", ["arg", "by"], 3]]}, {"scaled", ["_record", "by"]},
        {"score_of", ["score"]}, {"score_of", [["ref", "score"]]}, {"score_of", [["arg", "score"], "_record"]}
      ])

    custom = if chance(20), do: [%{"name" => "points", "type" => "integer", "to" => pick(["by", "score"])}]
    %{"name" => "c#{n}", "calculation" => calculation, "args" => args} |> then(&if(custom, do: Map.put(&1, "custom_inputs", custom), else: &1)) |> maybe(10, "exclude_inputs", fn -> [":by"] end)
  end

  defp calculate(specs) do
    spec = pick(specs)

    args =
      Enum.map(spec["args"], fn arg ->
        arg = if match?(["optional" | _], arg), do: Enum.at(arg, 1), else: arg
        case arg do
          "_record" -> %{"record" => pick(["p1", "p2"])}
          # References are not checked
          [_, "score"] -> pick([1, 4])
          "score" -> pick([1, 4])
          [_, name] -> value(name)
          name -> value(name)
        end
      end)

    optional = Enum.count(spec["args"], &match?(["optional" | _], &1))
    omitted = if optional > 0 and chance(50), do: 1, else: 0
    # Given as options, arguments and references replace all of the positional ones
    %{"function" => spec["name"], "kind" => "calculate", "args" => Enum.take(args, length(args) - omitted)}
  end

  def case(id) do
    interfaces = for n <- 1..5, do: interface(n)
    calculations = for n <- 1..2, do: calculation(n)
    posts = [
      %{"id" => "p1", "title" => "one", "author" => "Ann", "score" => pick([1, 5])},
      %{"id" => "p2", "title" => pick(["two", "one"]), "author" => pick(["Bert", nil]), "score" => 3, "open" => chance(50)},
      %{"id" => "p3", "title" => pick(["three", nil]), "author" => pick(["Ann", "Bert"]), "score" => pick([3, 9])}
    ]
    calls = for _ <- 1..pick([4, 5, 6, 7]), do: if(chance(15), do: calculate(calculations), else: call(interfaces))
    %{"id" => id, "interfaces" => interfaces, "calculations" => calculations, "posts" => posts, "calls" => calls}
    |> maybe(35, "domain", fn -> true end)
    |> maybe(15, "namespace", fn -> pick(["Admin", ":back_office"]) end)
  end
end

defmodule Runner do
  @prefix %{read: "query_to_", create: "changeset_to_", update: "changeset_to_", destroy: "changeset_to_", action: "input_to_"}

  def run(test) do
    name = "Iface.Post#{test["id"]}"
    post = Module.concat([name])
    Code.compile_string(Iface.Build.source(name, test))
    host = if test["domain"], do: "Iface.Domain#{test["id"]}", else: name

    # The module with the functions
    test =
      case test["namespace"] do
        nil -> Map.put(test, "host", Module.concat([host]))
        ":" <> namespace -> Map.put(test, "host", Module.concat(host, namespace))
        namespace -> Map.put(test, "host", Module.concat([host, namespace]))
      end

    # Private tables belong to a process
    fn ->
      for record <- test["posts"], do: Ash.Seed.seed!(post, Map.new(record, fn {name, value} -> {String.to_atom(name), value} end))
      results = for call <- test["calls"], do: fn -> call(post, test, call) end |> Encode.result() |> Encode.sort_errors() |> clean()
      %{"results" => results, "posts" => post |> Ash.read!(authorize?: false) |> Enum.map(&Encode.value/1) |> Enum.sort_by(& &1["id"])}
    end
    |> Task.async()
    |> Task.await(:infinity)
    |> renamed(name)
  after
    for name <- ["Post", "Domain"], module <- [Module.concat(["Iface.#{name}#{test["id"]}"])] do
      :code.purge(module)
      :code.delete(module)
    end
  end

  # Errors of custom inputs come in a result without a status, and some others without a class
  defp clean(%{"returned" => %{"status" => "", "errors" => [error]}}), do: %{"error" => error}
  defp clean(%{"error" => %{"error" => "Ash.Error.Invalid.MultipleResults"} = error}), do: %{"error" => %{"error" => "Ash.Error.Invalid", "errors" => [error]}}

  defp clean(%{"raised" => %{"text" => text} = error}) do
    text = if text =~ ~r/^Ash\.can_\w+ does not support/, do: "does not support a list or an identifier as input.", else: text
    %{"raised" => %{error | "text" => text}}
  end

  defp clean(result), do: result

  defp renamed(term, name) when is_map(term), do: Map.new(term, fn {key, value} -> {key, renamed(value, name)} end)
  defp renamed(term, name) when is_list(term), do: Enum.map(term, &renamed(&1, name))
  # The order of conditions and names depends on the order of atoms
  defp renamed(term, name) when is_binary(term) do
    term
    |> String.replace(~r/\e\[\d+m/, "")
    |> String.replace(", filter: #Ash.Filter<true>>", ">")
    |> String.replace(~r/^record with #Ash.Query<.*> not found$/s, "record not found")
    |> sorted(~r/(?<=^#Ash\.Filter<).*(?=>$)/, " and ")
    |> sorted(~r/(?<=filter: #Ash\.Filter<)[^<>]*(?=>)/, " and ")
    |> sorted(~r/(?<=select: \[)[^\]]*/, ", ")
    |> sorted(~r/(?<=^record with ).*(?= not found$)/, " | ")
    |> String.replace( ~r/#{name}\b/, "Post")
  end

  defp renamed(term, _), do: term
  defp sorted(text, pattern, separator), do: Regex.replace(pattern, text, fn found -> found |> String.split(separator) |> Enum.sort() |> Enum.join(separator) end)

  defp call(post, test, %{"kind" => "calculate"} = call) do
    spec = Enum.find(test["calculations"], &(&1["name"] == call["function"]))
    args = Enum.map(call["args"], fn %{"record" => id} -> get(post, id); value -> value end)
    if Enum.any?(args, &match?(%{gone: _}, &1)), do: {:error, "gone"}, else: apply(test["host"], String.to_atom(spec["name"]), args)
  end

  defp call(post, test, call) do
    spec = Enum.find(test["interfaces"], &(&1["name"] == call["function"]))
    action = Ash.Resource.Info.action(post, String.to_atom(spec["action"]))
    args = if(call["reference"], do: [reference(post, call["reference"])], else: []) ++ call["keys"] ++ call["args"]
    more = if call["opts"], do: [params(call["params"], call["strings"]), opts(post, call["opts"])], else: []

    case if(call["opts"]["stream?"], do: "stream", else: call["kind"]) do
      "stream" -> streamed(fn -> apply(test["host"], String.to_atom(spec["name"] <> "!"), args ++ more) end)
      "action" -> apply(test["host"], String.to_atom(spec["name"]), args ++ more)
      "subject" -> {:ok, test["host"] |> apply(String.to_atom(@prefix[action.type] <> spec["name"]), args ++ more) |> subject()}
      "can" -> can(apply(test["host"], String.to_atom("can_" <> spec["name"]), [call["actor"] && Encode.term(call["actor"])] ++ args ++ more))
    end
  end

  defp can({:error, error}), do: {:error, error}
  defp can({:ok, answer}), do: {:ok, answer}
  defp can({:ok, answer, _}), do: {:ok, answer}

  # Only functions with a `!` can stream
  defp streamed(function) do
    case function.() do
      %struct{} = result when struct != Stream -> {:ok, result}
      records -> {:ok, records && Enum.to_list(records)}
    end
  rescue
    error in [ArgumentError] -> reraise error, __STACKTRACE__
    error -> {:error, Ash.Error.to_error_class(error)}
  end

  defp params(list, strings) when is_list(list), do: Enum.map(list, &params(&1, strings))
  defp params(params, true), do: params
  defp params(params, false), do: Map.new(params, fn {key, value} -> {String.to_atom(key), value} end)

  defp get(post, id), do: Ash.get!(post, id, authorize?: false, error?: false) || %{gone: id}

  defp reference(post, ["record", id]), do: with(%{gone: id} <- get(post, id), do: %{id: id})
  defp reference(post, ["changeset", id, values]), do: with(%_{} = record <- reference(post, ["record", id]), do: Ash.Changeset.force_change_attributes(Ash.Changeset.new(record), params(values, false)))
  defp reference(_, ["id", id]) when is_map(id), do: params(id, false)
  defp reference(_, ["id", id]), do: id
  defp reference(post, ["query", query]), do: query(post, query)
  defp reference(post, ["records", ids]), do: ids |> Enum.map(&get(post, &1)) |> Enum.reject(&match?(%{gone: _}, &1))

  defp query(post, query) do
    filter = with %{} = filter <- query["filter"], do: Map.new(filter, fn {key, value} -> {String.to_atom(key), if(is_map(value), do: params(value, false), else: value)} end)
    post |> Ash.Query.sort(:id) |> then(&if(filter, do: Ash.Query.do_filter(&1, filter), else: &1)) |> then(&if(query["limit"], do: Ash.Query.limit(&1, query["limit"]), else: &1))
  end

  defp opts(post, opts) do
    for {key, value} <- opts do
      case key do
        "query" -> {:query, query(post, value)}
        key -> {String.to_atom(key), Encode.term(value)}
      end
    end
    |> Iface.Build.options()
  end

  defp subject(%Ash.Query{} = query) do
    %{query: query.action.name, valid: query.valid?, filter: query.filter && inspect(query.filter), limit: query.limit, arguments: query.arguments, errors: errors(query)}
  end

  defp subject(%Ash.Changeset{} = changeset) do
    %{changeset: changeset.action.name, valid: changeset.valid?, attributes: changeset.attributes, arguments: changeset.arguments, id: Map.get(changeset.data, :id), filter: changeset.filter && inspect(changeset.filter), errors: errors(changeset)}
  end

  defp subject(%Ash.ActionInput{} = input), do: %{input: input.action.name, valid: input.valid?, arguments: input.arguments, errors: errors(input)}
  defp subject({:atomic, :stream, _}), do: raise("needs a record, changeset, query or identifier to build a changeset")
  defp subject({:atomic, _, _}), do: %{atomic: true}

  defp errors(subject), do: subject.errors |> Enum.map(&Exception.message(%{&1 | bread_crumbs: []})) |> Enum.map(&Support.clean/1) |> Enum.sort() |> Enum.uniq()
end

{count, file, limit} = Support.arguments()
Support.prepare()
Log.start()
Support.write(file, for(id <- 1..count, do: id |> Generator.case() |> Support.recorded(&Runner.run/1)), %{}, limit)
