# Random resources and domains, which use every option of the DSL.
#
# Options are taken from the DSL itself, so that new ones are used, too. Most names refer to
# something that exists; the others show how both sides report mistakes.
defmodule Random do
  @world """
  defmodule World.Domain do
    use Ash.Domain, validate_config_inclusion?: false

    resources do
      allow_unregistered? true
    end
  end

  defmodule World.Status do
    use Ash.Type.Enum, values: [:draft, :open, "On hold", closed: "It is over"]
  end

  defmodule World.Email do
    use Ash.Type.NewType, subtype_of: :string, constraints: [max_length: 40, match: ~r/@/]
  end

  defmodule World.Address do
    use Ash.Resource, data_layer: :embedded

    attributes do
      attribute :street, :string, public?: true
      attribute :zip, :string, public?: true, constraints: [max_length: 5]
    end
  end

  defmodule World.Money do
    use Ash.TypedStruct

    typed_struct do
      field :amount, :decimal, allow_nil?: false
      field :currency, :string, default: "EUR"
    end
  end

  defmodule World.Author do
    use Ash.Resource, domain: World.Domain, data_layer: Ash.DataLayer.Ets

    attributes do
      uuid_primary_key :id
      attribute :name, :string, public?: true
      attribute :age, :integer, public?: true
      attribute :secret, :string, sensitive?: true
      attribute :a_id, :uuid, public?: true
      attribute :data, :map
    end

    relationships do
      has_many :comments, World.Comment, public?: true
    end

    calculations do
      calculate :shout, :string, expr(name <> "!"), public?: true
    end

    aggregates do
      count :comment_count, :comments, public?: true
    end

    identities do
      identity :unique_name, [:name], pre_check_with: World.Domain
    end

    actions do
      defaults [:read, :destroy, create: :*, update: :*]

      read :by_age do
        argument :min, :integer
        filter expr(age > ^arg(:min))
      end
    end
  end

  defmodule World.Comment do
    use Ash.Resource, domain: World.Domain, data_layer: Ash.DataLayer.Ets

    attributes do
      uuid_primary_key :id
      attribute :body, :string, public?: true
      attribute :likes, :integer, public?: true, default: 0
      attribute :a_id, :uuid, public?: true
    end

    relationships do
      belongs_to :author, World.Author, public?: true
    end

    actions do
      defaults [:read, :destroy, create: :*, update: :*]
    end
  end

  defmodule World.Link do
    use Ash.Resource, domain: World.Domain, data_layer: Ash.DataLayer.Ets

    attributes do
      uuid_primary_key :id
      attribute :a_id, :uuid, public?: true
    end

    relationships do
      belongs_to :author, World.Author
    end

    actions do
      defaults [:read, :destroy, create: :*, update: :*]
    end
  end

  defmodule World.Signals do
    use Ash.Signals

    signals do
      signal :created do
        argument :id, :uuid
        argument :title, :string
      end

      signal :changed do
        phase :after_transaction
        argument :id, :uuid, allow_nil?: false
        argument :count, :integer, allow_nil?: false, default: 1
      end
    end
  end

  defmodule World.Change do
    use Ash.Resource.Change

    def change(changeset, _, _), do: changeset
  end

  defmodule World.AtomicChange do
    use Ash.Resource.Change

    def change(changeset, _, _), do: changeset
    def atomic(_, _, _), do: :ok
  end

  defmodule World.Validation do
    use Ash.Resource.Validation

    def validate(_, _, _), do: :ok
    def describe(_), do: [message: "must be valid", vars: []]
  end

  defmodule World.Preparation do
    use Ash.Resource.Preparation

    def prepare(query, _, _), do: query
  end

  defmodule World.Calculation do
    use Ash.Resource.Calculation

    def calculate(records, _, _), do: Enum.map(records, fn _ -> nil end)
  end

  defmodule World.Action do
    use Ash.Resource.Actions.Implementation

    def run(_, _, _), do: {:ok, nil}
  end

  defmodule World.Check do
    use Ash.Policy.SimpleCheck

    def describe(_), do: inspect(__MODULE__)
    def match?(_, _, _), do: true
  end

  defmodule World.Notifier do
    use Ash.Notifier

    def notify(_), do: :ok
  end

  defmodule World.ManualCreate do
    use Ash.Resource.ManualCreate

    def create(changeset, _, _), do: {:ok, changeset.data}
  end

  defmodule World.ManualUpdate do
    use Ash.Resource.ManualUpdate

    def update(changeset, _, _), do: {:ok, changeset.data}
  end

  defmodule World.ManualDestroy do
    use Ash.Resource.ManualDestroy

    def destroy(changeset, _, _), do: {:ok, changeset.data}
  end

  defmodule World.ManualRead do
    use Ash.Resource.ManualRead

    def read(_, _, _, _), do: {:ok, []}
  end

  defmodule World.ManualRelationship do
    use Ash.Resource.ManualRelationship

    def load(_, _, _), do: {:ok, %{}}
  end

  defmodule World.Aggregate do
    use Ash.Resource.Aggregate.CustomAggregate
  end

  defmodule World.Endpoint do
    def broadcast(_, _, _), do: :ok
  end
  """

  @doc "The source of `count` resources, after the modules that they refer to"
  def source(count, seed, prefix \\ "Random") do
    :rand.seed(:exsss, {seed, 1, 2})
    resources = for index <- 1..count, do: resource("#{prefix}#{index}")
    Enum.join([@world | resources], "\n") |> Code.format_string!(line_length: 160) |> IO.iodata_to_binary() |> Kernel.<>("\n")
  end

  # ------------------------------------------------------------------------------------- Chance

  defp chance(percent), do: :rand.uniform(100) <= percent
  defp pick(list), do: Enum.random(list)
  defp some([], _), do: []
  defp some(list, max), do: Enum.take_random(list, :rand.uniform(max + 1) - 1)
  defp at_least_one(list, max), do: Enum.take_random(list, :rand.uniform(max))
  defp times(max, function), do: for(index <- 1..max//1, chance(60), do: function.(index))
  # A name that exists, most of the time
  defp name(names, mistakes \\ 1), do: if(names == [] or chance(mistakes), do: ":nothing", else: ":#{pick(names)}")
  defp names(names, max), do: "[" <> (names |> some(max) |> Enum.map_join(", ", &":#{&1}")) <> "]"

  # ----------------------------------------------------------------------------------- Resource

  @attributes ~w(title body score price status tags email born seen meta address money flag count code)

  defp resource(name) do
    attributes = Enum.take_random(@attributes, 1 + :rand.uniform(6))
    relationships = Enum.take_random(~w(author comments first_comment links authors), :rand.uniform(4) - 1)
    calculations = Enum.take_random(~w(calc_a calc_b calc_c?), :rand.uniform(3) - 1)
    aggregates = if Enum.any?(relationships, &(&1 in ~w(comments links))) or chance(30), do: Enum.take_random(~w(agg_a agg_b agg_c), :rand.uniform(3) - 1), else: []
    pipelines = if chance(25), do: Enum.take_random(~w(audit guard), :rand.uniform(2)), else: []
    embedded? = chance(6)

    context = %{
      name: name,
      attributes: attributes,
      fields: ["id" | attributes],
      relationships: relationships,
      calculations: calculations,
      aggregates: aggregates,
      pipelines: pipelines,
      policies?: chance(35),
      pub_sub?: chance(20),
      embedded?: embedded?,
      data_layer: pick(List.duplicate("Ash.DataLayer.Ets", 8) ++ ["Ash.DataLayer.Mnesia", "Ash.DataLayer.Simple"]),
      temporal?: not embedded? and chance(6),
      actions: []
    }

    actions = actions(context)
    context = %{context | actions: Enum.map(actions, &elem(&1, 0))} |> Map.put(:action_types, Map.new(actions, fn {name, type, arguments, _} -> {name, {type, arguments}} end))

    sections =
      [
        if(chance(35), do: section("resource", [], context)),
        if(not embedded? and context.data_layer == "Ash.DataLayer.Ets" and chance(30), do: block("ets", options([:ets], [], context, 30))),
        attributes(context),
        relationships != [] && block("relationships", Enum.map(relationships, &relationship(&1, context))),
        calculations != [] && block("calculations", Enum.map(calculations, &calculation(&1, context))),
        aggregates != [] && block("aggregates", Enum.map(aggregates, &aggregate(&1, context))),
        chance(30) && block("identities", for(index <- 1..:rand.uniform(2), do: identity(index, context))),
        block("actions", [
          if(chance(40), do: "default_accept #{accept(context)}"),
          defaults(actions) | Enum.map(actions, &elem(&1, 3))
        ]),
        chance(15) && block("changes", times(2, fn _ -> "change #{change("update", context)}" <> inline("changes", "change", context) end)),
        chance(15) && block("preparations", times(2, fn _ -> "prepare #{preparation(context)}" <> inline("preparations", "prepare", context) end)),
        chance(15) && block("validations", times(2, fn _ -> "validate #{validation("create", context)}" <> inline("validations", "validate", context) end)),
        pipelines != [] && block("pipelines", Enum.map(pipelines, &pipeline(&1, context))),
        not embedded? and chance(15) && section("multitenancy", [:attribute], context, fn -> if(chance(70), do: "attribute #{name(attributes, 5)}") end),
        context.temporal? && block("temporal", ["strategy :context", "attribute #{pick([":valid_at", ":during"])}", if(chance(40), do: "recorded_at :noted_at")]),
        not embedded? and chance(35) && interfaces(context),
        context.policies? && policies(context),
        context.policies? && chance(40) && field_policies(context),
        context.pub_sub? && pub_sub(context),
        not embedded? and chance(8) && listeners(context)
      ]
      |> Enum.filter(& &1)

    options =
      [
        if(embedded?, do: nil, else: "domain: World.Domain"),
        if(embedded?, do: "data_layer: :embedded", else: "data_layer: #{context.data_layer}"),
        if(context.policies?, do: "authorizers: [Ash.Policy.Authorizer]"),
        case {context.pub_sub?, chance(10)} do
          {true, true} -> "notifiers: [Ash.Notifier.PubSub, World.Notifier]"
          {true, false} -> "notifiers: [Ash.Notifier.PubSub]"
          {false, true} -> "simple_notifiers: [World.Notifier]"
          _ -> nil
        end,
        if(chance(20), do: "primary_read_warning?: false"),
        if(embedded? and chance(30), do: "embed_nil_values?: false")
      ]
      |> Enum.filter(& &1)

    "defmodule #{name} do\n  use Ash.Resource, #{Enum.join(options, ", ")}\n\n#{Enum.join(sections, "\n\n")}\nend\n"
  end

  defp block(name, entries) do
    "#{name} do\n#{entries |> List.flatten() |> Enum.filter(&(is_binary(&1) and &1 != "")) |> Enum.join("\n")}\nend"
  end

  defp section(name, except, context, extra \\ fn -> nil end) do
    block(name, [extra.(), options([String.to_atom(name)], except, context)])
  end

  # ------------------------------------------------------------------------------------- Options

  defp dsl_sections, do: Ash.Resource.Dsl.sections() ++ Ash.Policy.Authorizer.sections() ++ Ash.Notifier.PubSub.sections() ++ Ash.DataLayer.Ets.sections()

  defp schema([section]), do: Enum.find(dsl_sections(), &(&1.name == section)).schema

  defp schema([section, entity]) do
    Enum.find(dsl_sections(), &(&1.name == section)).entities |> Enum.find(&(&1.name == entity)) |> Map.fetch!(:schema)
  end

  defp schema([section, entity, nested]) do
    entity = Enum.find(dsl_sections(), &(&1.name == section)).entities |> Enum.find(&(&1.name == entity))
    entity.entities |> Enum.flat_map(&elem(&1, 1)) |> Enum.find(&(&1.name == nested)) |> Map.fetch!(:schema)
  end

  @doc "Options that no value is known for. Everything else is used."
  def unknown_options do
    context = %{fields: ["id"], attributes: ["title"], actions: ["read"], relationships: ["author"], calculations: [], aggregates: [], pipelines: [], embedded?: false}

    for section <- dsl_sections(), {path, schema} <- [{[section.name], section.schema} | Enum.map(section.entities, &{[section.name, &1.name], &1.schema})], {name, spec} <- schema || [], value(name, spec[:type], path, context) == nil do
      Enum.join(path ++ [name], ".")
    end
  end

  # Random options of an entity, one for each line
  defp options(path, except, context, percent \\ 12) do
    for {name, spec} <- schema(path) || [], name not in except, chance(percent), value = value(name, spec[:type], path, context) do
      "#{name} #{value}"
    end
  end

  defp inline(section, entity, context) do
    case options([String.to_atom(section), String.to_atom(entity)], [String.to_atom(entity), :change, :preparation, :validation, :error_expr], context) do
      [] -> ""
      options -> " do\n" <> Enum.join(options, "\n") <> "\nend"
    end
  end

  @texts ["A text", "with \"quotes\"", "two\nlines", "ünïcödé"]

  defp value(name, type, path, context) do
    case {name, type} do
      {:no_attributes?, _} -> nil
      {:generated?, _} -> pick(["true", "false"])
      {_, :boolean} -> pick(["true", "false"])
      {:description, _} -> inspect(pick(@texts))
      {name, _} when name in [:not_found_message, :violation_message, :message] -> inspect(pick(@texts))
      {name, _} when name in [:trace_name, :prefix, :delimiter] -> inspect(pick(["traced", "a:b", "-"]))
      {name, _} when name in [:short_name, :plural_name, :source, :namespace, :dispatcher] -> pick([":one", ":other"])
      {:table, _} -> ":a_table"
      {:transaction_group, _} -> ":a_group"
      {_, {kind, choices}} when kind in [:in, :one_of] -> inspect(pick(choices))
      {name, {:or, [:boolean, {:in, choices}]}} when name in [:filterable?] -> inspect(pick([true, false | choices]))
      {:on, {:wrap_list, {:in, choices}}} -> inspect(at_least_one(choices, 3))
      {:where, {:wrap_list, _}} -> "[" <> Enum.map_join(1..:rand.uniform(2), ", ", fn _ -> validation("create", context) end) <> "]"
      {:where, _} -> filter(context)
      {name, _} when name in [:hide_inspect_fields, :show_inspect_fields, :action_select, :skip_unknown_inputs] -> names(context.fields, 3)
      {:atomic_validation_default_target_attribute, _} -> name(context.attributes)
      {:base_filter, _} -> filter(context)
      {:default_context, _} -> "%{a: 1, b: %{c: \"d\"}}"
      {:relationship_context, _} -> pick(["%{a: 1}", "%{\"a\" => [1, 2]}"])
      {:read_action_arguments, _} -> "%{min: 5}"
      {:touches_resources, _} -> pick(["[World.Author]", "[World.Author, World.Comment]"])
      {:multitenancy, _} -> pick([":bypass", ":allow_global", ":enforce", ":bypass_all"])
      {:upsert_fields, _} -> pick([":replace_all", "{:replace, #{names(context.attributes, 2)}}", "{:replace_all_except, #{names(context.fields, 2)}}", names(context.attributes, 2)])
      {:upsert_condition, _} -> filter(context)
      {:error_handler, _} -> "fn _, error -> error end"
      {:modify_query, _} -> "fn _, query -> {:ok, query} end"
      {:notifiers, _} -> "[World.Notifier]"
      {:atomic_upgrade_with, _} -> pick(["nil", ":read"])
      {:minimum_bulk_strategy, _} -> pick(["nil", ":atomic", ":atomic_batches", ":stream"])
      {:timeout, _} -> pick(["1", "5000"])
      {name, type} when name in [:offset, :limit, :default_limit, :max_page_size] and type in [:pos_integer, :non_neg_integer, :integer] -> to_string(:rand.uniform(50))
      {:filter, {:fun, 1}} -> "fn _ -> true end"
      {:transform, {:fun, 1}} -> "fn notification -> notification end"
      {:transform, _} -> if context.calculations == [], do: nil, else: name(context.calculations, 5)
      {:parse_attribute, _} -> "{World.Author, :parse, []}"
      {:tenant_from_attribute, _} -> "{World.Author, :tenant, []}"
      {:error_message, _} -> pick([inspect("no"), "fn _, _ -> \"no\" end"])
      {name, _} when name in [:eager_check_with, :pre_check_with, :domain] and hd(path) != :pub_sub -> "World.Domain"
      {:field_names, _} -> names(context.fields, 2)
      {:returns, _} when hd(path) == :pub_sub -> pick([":string", ":map"])
      {:event, _} -> pick(["\"an_event\"", ":an_event"])
      {:load, _} -> pick(["[:id]", "[:id, author: [:name]]"])
      {:except, _} -> names(context.actions, 2)
      {:name, _} when path == [:pub_sub] -> ":a_server"
      {:recorded_at, _} -> ":noted_at"
      {:define?, _} -> nil
      _ -> nil
    end
  end

  # ------------------------------------------------------------------------------------ Entities

  @types %{
    "title" => ":string",
    "body" => ":string",
    "score" => ":integer",
    "price" => ":decimal",
    "status" => "World.Status",
    "tags" => "{:array, :string}",
    "email" => "World.Email",
    "born" => ":date",
    "seen" => ":utc_datetime_usec",
    "meta" => ":map",
    "address" => "World.Address",
    "money" => "World.Money",
    "flag" => ":boolean",
    "count" => ":integer",
    "code" => ":ci_string"
  }
  @defaults %{
    ":string" => ["\"a text\"", "\"\"", "\" x \""],
    ":integer" => ["0", "-5", "\"7\""],
    ":decimal" => ["\"1.50\"", "2"],
    "World.Status" => [":draft", "\"open\"", ":nope"],
    "{:array, :string}" => ["[]", "[\"a\", \"b\"]"],
    "World.Email" => ["\"a@b\"", "\"wrong\""],
    ":date" => ["~D[2024-02-29]", "\"2024-02-29\""],
    ":utc_datetime_usec" => ["&DateTime.utc_now/0"],
    ":map" => ["%{}", "%{\"a\" => 1}"],
    ":boolean" => ["true", "false", "\"true\""],
    ":ci_string" => ["\"Abc\""],
    ":uuid" => ["&Ash.UUID.generate/0"],
    ":atom" => [":a"]
  }
  @constraints %{
    ":string" => ["max_length: 10", "min_length: 1, trim?: false", "match: ~r/^a\\/b$/", "allow_empty?: true", "length_count: :bytes"],
    ":integer" => ["min: 0", "min: -10, max: 100"],
    ":decimal" => ["min: 0", "precision: 5, scale: 2", "greater_than: \"0.5\""],
    "{:array, :string}" => ["items: [max_length: 3]", "min_length: 1, items: [match: ~r/x/]", "nil_items?: true", "remove_nil_items?: true, max_length: 4"],
    ":map" => ["fields: [a: [type: :integer, allow_nil?: false], b: [type: {:array, :string}, constraints: [min_length: 1]]]", "preserve_nil_values?: true"],
    ":ci_string" => ["casing: :upper"],
    ":utc_datetime_usec" => [],
    ":atom" => ["one_of: [:a, :b]"]
  }

  defp typed(type, percent \\ 25) do
    default = if chance(percent) and @defaults[type], do: "default #{pick(@defaults[type])}"
    constraints = if chance(percent) and @constraints[type] not in [nil, []], do: "constraints [#{pick(@constraints[type])}]"
    Enum.filter([default, constraints], & &1)
  end

  @repeatable ~w(filter change prepare validate argument metadata join_filter pipe_through emit authorize_if authorize_unless forbid_if forbid_unless)

  defp entity(head, []), do: head

  defp entity(head, lines) do
    lines = lines |> Enum.with_index() |> Enum.uniq_by(fn {line, index} -> with([word | _] <- String.split(line), true <- word in @repeatable, do: index, else: (_ -> hd(String.split(line)))) end) |> Enum.map(&elem(&1, 0))
    "#{head} do\n#{Enum.join(lines, "\n")}\nend"
  end

  defp attributes(context) do
    except = [:name, :type, :default, :update_default, :constraints, :primary_key?, :generated?, :define_attribute?, :source]

    primary_key =
      pick(
        List.duplicate("uuid_primary_key :id", 6) ++
          ["uuid_v7_primary_key :id", "integer_primary_key :id", "attribute :id, :string, primary_key?: true, allow_nil?: false, public?: true", "uuid_primary_key :id, public?: false", "uuid_primary_key :id do\nwritable? true\nend"]
      )

    attributes =
      for name <- context.attributes do
        type = @types[name]
        public = if chance(75), do: ["public? true"], else: []
        update_default = if chance(6) and type == ":utc_datetime_usec", do: ["update_default &DateTime.utc_now/0", "match_other_defaults? true"], else: []
        entity("attribute :#{name}, #{type}", Enum.uniq_by(public ++ typed(type) ++ update_default ++ options([:attributes, :attribute], except, context, 8), &hd(String.split(&1))))
      end

    extra = [
      if(chance(20), do: "timestamps()"),
      if(chance(5), do: "create_timestamp :made_at, public?: true"),
      if(chance(5), do: "update_timestamp :touched_at, type: :utc_datetime"),
      if(chance(4), do: "attribute :part, :integer, primary_key?: true, allow_nil?: false")
    ]

    block("attributes", if(context.embedded? and chance(70), do: attributes, else: [primary_key | attributes] ++ extra))
  end

  defp relationship("author", context) do
    except = [:name, :destination, :destination_attribute, :source_attribute, :define_attribute?, :attribute_type, :sort, :default_sort, :read_action, :temporal_keys, :filter]
    special = [if(chance(10), do: "attribute_type :string"), if(chance(15), do: "filter #{related_filter()}"), if(chance(5), do: "source_attribute :writer_id"), if(chance(5), do: "read_action :by_age"), if(context.temporal?, do: "temporal_keys {#{pick([":valid_at", ":during"])}, nil}")]
    entity("belongs_to :author, World.Author", Enum.filter(special, & &1) ++ options([:relationships, :belongs_to], except, context, 8))
  end

  defp relationship("comments", context) do
    except = [:name, :destination, :destination_attribute, :source_attribute, :manual, :through, :sort, :default_sort, :read_action, :temporal_keys, :filter, :validate_destination_attribute?]

    special = [
      "destination_attribute #{if chance(96), do: ":a_id", else: ":nothing"}",
      if(chance(20), do: "sort #{pick(["likes: :desc", "[:body]", "[likes: :desc_nils_last, body: :asc]"])}"),
      if(chance(10), do: "default_sort likes: :asc"),
      if(chance(15), do: "filter expr(likes > 0)"),
      if(chance(5), do: "filter expr(body == \"a\")"),
      if(chance(6), do: "manual World.ManualRelationship"),
      if(context.temporal?, do: "temporal_keys {#{pick([":valid_at", ":during"])}, nil}")
    ]

    entity("has_many :comments, World.Comment", Enum.filter(special, & &1) ++ options([:relationships, :has_many], except, context, 8))
  end

  defp relationship("first_comment", context) do
    except = [:name, :destination, :destination_attribute, :source_attribute, :manual, :through, :sort, :default_sort, :read_action, :temporal_keys, :filter, :validate_destination_attribute?]
    special = ["destination_attribute :a_id", if(chance(50), do: "sort :likes"), if(context.temporal?, do: "temporal_keys {#{pick([":valid_at", ":during"])}, nil}")]
    entity("has_one :first_comment, World.Comment", Enum.filter(special, & &1) ++ options([:relationships, :has_one], except, context, 8))
  end

  defp relationship("links", context) do
    if "comments" in context.relationships and chance(40) do
      "has_many :links, World.Author, through: [:comments, :author]"
    else
      entity("has_many :links, World.Link", ["destination_attribute :a_id", if(context.temporal?, do: "temporal_keys {:valid_at, nil}")] |> Enum.filter(& &1))
    end
  end

  defp relationship("authors", context) do
    except = [:name, :destination, :destination_attribute, :source_attribute, :through, :join_relationship, :source_attribute_on_join_resource, :destination_attribute_on_join_resource, :sort, :default_sort, :read_action, :filter]
    join = if "links" in context.relationships and chance(50), do: ["join_relationship :links", "destination_attribute_on_join_resource :author_id"], else: ["through World.Link", "source_attribute_on_join_resource :a_id", "destination_attribute_on_join_resource :author_id"]
    entity("many_to_many :authors, World.Author", join ++ options([:relationships, :many_to_many], except, context, 8))
  end

  defp related_filter, do: pick(["expr(age > 3)", "expr(name == \"x\" or is_nil(age))", "[name: \"x\"]", "expr(age > parent(id))"])

  defp calculation(name, context) do
    {type, expression} =
      pick([
        {":string", "expr(id)"},
        {":string", "World.Calculation"},
        {":integer", "expr(1 + 2)"},
        {":boolean", "expr(is_nil(id) and not is_nil(id))"},
        {":integer", "{World.Calculation, a: 1, b: \"c\"}"},
        {":string", "fn records, _ -> records end"},
        {":string", "expr(if(is_nil(id), do: \"a\", else: \"b\"))"},
        {":auto", "expr(id)"},
        {":auto", "expr(1 + 2)"},
        {":auto", "expr(is_nil(id))"},
        {":string", "expr(id <> ^arg(:suffix))"}
      ])

    arguments =
      if chance(30) or expression =~ "suffix" do
        [entity("argument :suffix, :string", typed(":string") ++ if(chance(20), do: ["allow_expr? true"], else: []) ++ if(chance(20), do: ["allow_nil? false"], else: []))]
      else
        []
      end

    except = [:name, :type, :calculation, :constraints, :load]
    load = if chance(10), do: ["load [:id]"], else: []
    entity("calculate :#{name}, #{type}, #{expression}", arguments ++ load ++ options([:calculations, :calculate], except, context, 8))
  end

  defp aggregate(name, context) do
    unrelated = chance(15)
    path = if unrelated, do: "World.Comment", else: if("comments" in context.relationships, do: pick([":comments", "[:comments]", "[:comments, :author]"]), else: if("links" in context.relationships, do: ":links", else: pick([":comments", "World.Comment"])))
    kind = pick(~w(count exists first sum list max min avg))
    field = if path == "[:comments, :author]", do: pick([":age", ":name", ":shout"]), else: if(path == ":links", do: ":id", else: pick([":likes", ":body", ":a_id"]))
    except = [:name, :kind, :relationship_path, :field, :filter, :sort, :read_action, :default, :type, :constraints, :implementation, :join_filters, :multitenancy, :resource]

    special = [
      if(chance(20), do: "filter #{pick(["expr(not is_nil(id))", "[id: \"x\"]"])}"),
      if(chance(20) and kind in ~w(first list), do: "sort #{pick([":id", "id: :desc", "[id: :asc]"])}"),
      if(chance(10), do: "read_action :read"),
      if(chance(10) and kind in ~w(first sum max min list avg), do: "default #{pick(["0", "\"a\"", "nil"])}"),
      if(chance(10) and not unrelated and path != ":links", do: "join_filter :comments, expr(likes > 1)"),
      if(chance(10) and kind == "count", do: "field #{field}"),
      if(chance(8), do: "multitenancy :bypass")
    ]

    head = if kind in ~w(count exists), do: "#{kind} :#{name}, #{path}", else: "#{kind} :#{name}, #{path}, #{field}"
    entity(head, Enum.filter(special, & &1) ++ options([:aggregates, String.to_atom(kind)], except, context, 10))
  end

  defp identity(index, context) do
    keys = at_least_one(context.fields, 3) |> Enum.map_join(", ", &":#{&1}")
    keys = if chance(3), do: "#{keys}, :nothing", else: keys
    pre_check = if chance(80), do: ["pre_check_with World.Domain"], else: []
    entity("identity :unique#{index}, [#{keys}]", pre_check ++ options([:identities, :identity], [:name, :keys, :pre_check_with], context, 10))
  end

  # -------------------------------------------------------------------------------------- Actions

  defp accept(context), do: pick([":*", names(context.attributes, 4), names(context.attributes, 2)])

  defp defaults(actions) do
    taken = Enum.map(actions, &elem(&1, 0))
    entries = ["{:create, :*}", "{:update, :*}", ":read", ":destroy", ":create", ":update", "{:update, []}"] |> Enum.reject(fn entry -> Enum.any?(taken, &(entry =~ &1)) end)
    if chance(85) and entries != [], do: "defaults [#{entries |> at_least_one(4) |> Enum.uniq_by(&(Regex.run(~r/\w+/, &1) |> hd())) |> Enum.join(", ")}]"
  end

  defp actions(context) do
    for index <- 1..5, chance(55) do
      type = pick(~w(create read update destroy action))
      name = if chance(20), do: if(type == "action", do: "run#{index}", else: type), else: "#{type}#{index}"
      arguments = Enum.take_random(~w(reason limit notes min), :rand.uniform(3) - 1)
      {name, type, arguments}
    end
    |> Enum.uniq_by(&elem(&1, 0))
    |> Enum.map(fn {name, type, arguments} -> {name, type, arguments, action(name, type, arguments, context)} end)
  end

  defp action(name, type, arguments, context) do
    path = [:actions, String.to_atom(type)]
    except = [:name, :accept, :arguments, :changes, :manual, :manual?, :require_attributes, :allow_nil_input, :upsert_identity, :returns, :run, :constraints, :get_by, :pagination, :filter, :metadata, :reject]
    accept = if type in ~w(create update destroy) and chance(60), do: some(context.attributes, 4), else: nil

    lines =
      [
        accept && "accept [#{Enum.map_join(accept, ", ", &":#{&1}")}]",
        accept && accept != [] && chance(10) && "require_attributes [:#{pick(accept)}]",
        accept && accept != [] && chance(10) && "allow_nil_input [:#{pick(accept)}]",
        type == "create" && chance(10) && ["upsert? true", "upsert_identity :unique1"],
        type == "read" && chance(12) && "get_by #{name(context.fields, 3)}",
        type == "read" && chance(30) && "filter #{action_filter(arguments, context)}",
        type == "read" && chance(6) && "filter #{action_filter(arguments, context)}",
        type == "read" && chance(30) && entity("pagination", [pick(["offset? true", "keyset? true", "offset? true\nkeyset? true"]) | options([:actions, :read, :pagination], [:keyset?, :offset?, :stable_sort], context, 15)]),
        type != "action" && chance(5) && "manual #{%{"create" => "World.ManualCreate", "read" => "World.ManualRead", "update" => "World.ManualUpdate", "destroy" => "{World.ManualDestroy, a: 1}"}[type]}",
        type == "action" && "run #{pick(["World.Action", "{World.Action, a: 1}", "fn _, _ -> {:ok, nil} end"])}",
        type == "action" && chance(20) && "allow_nil? true",
        Enum.map(arguments, &argument(&1, type, context)),
        type != "action" && chance(15) && entity("metadata :token, :string", typed(":string") ++ options([:actions, String.to_atom(type), :metadata], [:name, :type, :constraints, :default], context, 20)),
        steps(type, arguments, context),
        options(path, except, context, 6)
      ]
      |> List.flatten()
      |> Enum.filter(&is_binary/1)

    head = if type == "action", do: "action :#{name}, #{pick([":string", ":integer", "{:array, :string}", ":map", "World.Status"])}", else: "#{type} :#{name}"
    if type == "action" and chance(8), do: entity("action :#{name}", lines), else: entity(head, lines)
  end

  defp argument(name, type, context) do
    kind = %{"reason" => ":string", "limit" => ":integer", "notes" => "{:array, :string}", "min" => ":integer"}[name]
    entity("argument :#{name}, #{kind}", typed(kind, 20) ++ options([:actions, String.to_atom(type), :argument], [:name, :type, :constraints, :default], context, 15))
  end

  defp action_filter(arguments, context) do
    if arguments != [] and chance(70), do: "expr(id == ^arg(:#{pick(arguments)}))", else: filter(context)
  end

  defp filter(_), do: pick(["expr(id == \"x\")", "expr(not is_nil(id))", "expr(is_nil(id) or id != \"a\")", "[id: \"x\"]"])

  defp steps(type, arguments, context) do
    context = Map.put(context, :arguments, arguments)

    for _ <- 1..3, chance(35) do
      except = [:change, :preparation, :validation, :error_expr, :names, :signal, :signal_module, :phase, :fields, :values, :dynamic?, :on]
      nested = fn kind -> options([:actions, String.to_atom(type), kind], except, context, 10) end

      case pick(["step", "step", "step", "validate", "pipe", "emit"]) do
        "step" when type in ~w(read action) -> entity("prepare #{preparation(context)}", nested.(:prepare))
        "step" -> entity("change #{change(type, context)}", nested.(:change))
        "validate" -> entity("validate #{validation(type, context)}", nested.(:validate))
        "pipe" when context.pipelines != [] -> entity("pipe_through [#{name(context.pipelines, 3)}]", nested.(:pipe_through))
        "emit" when type != "read" and not context.embedded? -> pick(["emit World.Signals, :created", "emit World.Signals, :changed, phase: :after_transaction, values: [id: \"x\"]", "emit World.Signals, :changed, phase: :after_transaction, dynamic?: true"])
        _ -> nil
      end
    end
  end

  defp change(type, context) do
    attribute = name(context.attributes)
    argument = if context[:arguments] not in [nil, []], do: "arg(:#{pick(context.arguments)})", else: "actor(:id)"

    pick([
      "set_attribute(#{attribute}, nil)",
      "set_attribute(#{attribute}, #{argument})",
      "set_new_attribute(#{attribute}, nil)",
      "World.Change",
      "World.AtomicChange",
      "{World.Change, a: 1, b: [c: :d]}",
      "fn changeset, _ -> changeset end",
      "load([:id])",
      "select([:id])",
      "ensure_selected([:id])",
      "prevent_change(#{attribute})",
      "after_action(fn _, record, _ -> {:ok, record} end)",
      "before_action(fn changeset, _ -> changeset end, prepend?: true)",
      "before_transaction(fn changeset, _ -> changeset end)",
      "after_transaction(fn _, result, _ -> result end, prepend?: true)",
      "set_context(%{a: 1})",
      "debug_log(:here)",
      "filter(expr(not is_nil(id)))",
      if(type == "create", do: "atomic_set(#{attribute}, expr(1 + 1))", else: "atomic_update(#{attribute}, expr(1 + 1))"),
      "optimistic_lock(#{attribute})",
      "relate_actor(#{name(context.relationships, 5)}, allow_nil?: true)",
      "get_and_lock_for_update()",
      "cascade_destroy(#{name(context.relationships, 5)}, after_action?: false)",
      if("notes" in (context[:arguments] || []) and "comments" in context.relationships, do: "manage_relationship(:notes, :comments, type: #{pick([":append", ":direct_control", ":create", ":remove", ":append_and_remove"])})", else: "World.Change")
    ])
  end

  defp preparation(context) do
    pick([
      "World.Preparation",
      "{World.Preparation, a: 1}",
      "build(sort: [id: :desc], limit: 3)",
      "build(load: [:id])",
      "set_context(%{a: 1})",
      "before_action(fn query, _ -> query end)",
      "after_action(fn _, records, _ -> {:ok, records} end)",
      if(context[:embedded?], do: "World.Preparation", else: "World.Preparation")
    ])
  end

  defp validation(_type, context) do
    attribute = name(context.attributes)
    arguments = context[:arguments] || []

    pick([
      "present(#{attribute})",
      "present(#{names(context.attributes, 3)}, at_least: 1)",
      "absent(#{attribute})",
      "attribute_equals(#{attribute}, 1)",
      "attribute_does_not_equal(#{attribute}, \"x\")",
      "attribute_in(#{attribute}, [1, 2])",
      "argument_equals(#{name(arguments, 1)}, 1)",
      "argument_in(#{name(arguments, 1)}, [1])",
      "changing(#{attribute})",
      "string_length(#{attribute}, min: 1, max: 5)",
      "byte_size(#{attribute}, max: 5)",
      "numericality(#{attribute}, greater_than: 0)",
      "compare(#{attribute}, less_than_or_equal_to: 10)",
      "match(#{attribute}, ~r/^a/)",
      "one_of(#{attribute}, [:a, :b])",
      "confirm(#{attribute}, #{name(arguments ++ context.attributes)})",
      "action_is(:create)",
      "negate(attribute_equals(#{attribute}, 1))",
      "any([present(#{attribute}), changing(#{attribute})])",
      "all([present(#{attribute}), World.Validation])",
      "data_one_of(#{attribute}, [1])",
      "World.Validation",
      "{World.Validation, a: :b}"
    ])
  end

  defp pipeline(name, context) do
    entity("pipeline :#{name}", Enum.filter([if(chance(30), do: "description \"Often used\""), "change #{change("update", context)}", if(chance(40), do: "validate #{validation("create", context)}"), if(chance(40), do: "prepare #{shared_preparation(context)}")], & &1))
  end

  # In the port, functions in pipelines are only for reads
  defp shared_preparation(context) do
    preparation = preparation(context)
    if preparation =~ "fn ", do: shared_preparation(context), else: preparation
  end

  # ------------------------------------------------------------------------------------ The rest

  defp interfaces(context) do
    definitions =
      for {name, {type, arguments}} <- context.action_types, chance(60) do
        args = some(arguments, 3) |> Enum.map(fn argument -> if(chance(15), do: "{:optional, :#{argument}}", else: ":#{argument}") end)
        args = if chance(4), do: [":nothing" | args], else: args

        entity(
          "define :#{pick([name, "do_#{name}"])}",
          ["action :#{name}", if(args != [], do: "args [#{Enum.join(args, ", ")}]"), if(type == "read" and chance(30), do: pick(["get? true", "get_by [:id]", "get_by [:id]\nnot_found_error? false"])), if(type in ~w(update destroy) and chance(15), do: "require_reference? false"), if(chance(8), do: "exclude_inputs [#{name(arguments ++ context.attributes)}]"), if(chance(8), do: "custom_input :extra, :string do\nallow_nil? true\ntransform do\nto :reason\nusing fn value -> value end\nend\nend")]
          |> Enum.filter(& &1)
        )
      end

    calculations =
      for name <- context.calculations, chance(50) do
        "define_calculation :#{pick([name, "calculate_#{name}"])}, calculation: :#{name}, args: [#{pick(["", "{:ref, :id}", "{:arg, :suffix}", "{:optional, :suffix}", ":nothing"])}]"
      end

    block("code_interface", [if(chance(15), do: "namespace :admin") | definitions] ++ calculations)
  end

  defp check(context) do
    pick([
      "always()",
      "never()",
      "actor_present()",
      "action(#{name(context.actions, 3)})",
      "action_type([:read, :create])",
      "actor_attribute_equals(:admin, true)",
      "expr(id == ^actor(:id))",
      "World.Check",
      "{World.Check, a: 1}",
      "changing_attributes([#{name(context.attributes)}])",
      "selecting(#{name(context.attributes)})",
      "relates_to_actor_via(#{name(context.relationships, 5)})",
      "context_equals(:a, 1)",
      "accessing_from(World.Author, :comments)"
    ])
  end

  defp policy(kind, context) do
    checks = for _ <- 1..3, chance(60), do: "#{pick(~w(authorize_if forbid_if authorize_unless forbid_unless))} #{check(context)}"
    checks = if checks == [] or kind == "bypass", do: ["authorize_if #{check(context)}" | checks], else: checks
    condition = pick([" always()", " #{check(context)}", " [#{check(context)}, #{check(context)}]", if(kind == "policy", do: "", else: " always()")])
    "#{kind}#{condition} do\n#{Enum.join(options([:policies, :policy], [:condition, :policies, :bypass?], context, 15) ++ checks, "\n")}\nend"
  end

  defp policies(context) do
    policies = for _ <- 1..3, chance(70), do: policy(pick(~w(policy policy bypass)), context)
    group = if chance(20), do: ["policy_group #{check(context)} do\n#{policy("policy", context)}\n#{policy("policy", context)}\nend"], else: []
    block("policies", [if(chance(20), do: "default_access_type #{pick([":strict", ":filter", ":runtime"])}") | policies ++ group])
  end

  defp field_policies(context) do
    some = if chance(50), do: ["field_policy #{names(context.attributes, 2)} do\nauthorize_if #{check(context)}\nend"], else: []
    bypass = if chance(20), do: ["field_policy_bypass :*, actor_present() do\nauthorize_if always()\nend"], else: []
    all = if chance(95), do: ["field_policy :* do\nauthorize_if always()\nend"], else: []
    block("field_policies", [if(chance(20), do: "private_fields #{pick([":show", ":hide", ":include"])}") | Enum.reject(some, &(&1 =~ "[]")) ++ bypass ++ all])
  end

  defp pub_sub(context) do
    writes = for {name, {type, _}} <- context.action_types, type in ~w(create update destroy), do: name

    publications =
      for _ <- 1..3, chance(60) do
        topic = pick(["\"topic\"", "[\"a\", :id]", "[[:id, nil], \"b\"]", "[\"a\", :_tenant]", "[\"x\", [\"y\", :_pkey]]"])
        {head, entity} = if chance(50) and writes != [], do: {"publish #{name(writes, 3)}, #{topic}", :publish}, else: {"publish_all #{pick([":create", ":update", ":destroy"])}, #{topic}", :publish_all}
        entity(head, options([:pub_sub, entity], [:topic, :action, :type, :constraints, :event, :returns], context, 10) ++ if(chance(15), do: ["event #{pick(["\"an_event\"", ":an_event"])}"], else: []))
      end

    block("pub_sub", ["module World.Endpoint", options([:pub_sub], [:module], context, 20) | publications])
  end

  defp listeners(context) do
    listeners =
      for {name, {type, _}} <- context.action_types, type in ~w(create update destroy), chance(60) do
        entity("on :created, :#{name}", Enum.filter([if(chance(30), do: "description \"Listens\""), if(type != "create" and chance(50), do: "get_by [id: :id]")], & &1))
      end

    if listeners == [], do: nil, else: block("signals_in", ["from World.Signals do\n#{Enum.join(listeners, "\n")}\nend"])
  end
end
