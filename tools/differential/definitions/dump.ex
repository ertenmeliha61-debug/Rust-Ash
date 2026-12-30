# Everything that introspection says about a definition, as JSON. `support/dump.rs` in the tests of
# the port makes the same document.
defmodule Dump do
  alias Ash.Resource.Info

  # ------------------------------------------------------------------------------------- Values

  @doc "Any term, with its type"
  def term(value) when is_nil(value) or is_boolean(value) or is_integer(value), do: value
  def term(value) when is_atom(value) and value != :_tenant, do: inspect(value)
  def term(value) when is_float(value), do: "float #{inspect(value)}"
  def term(value) when is_binary(value), do: if(String.valid?(value), do: "\"" <> value <> "\"", else: "binary #{Base.encode16(value)}")
  def term(value) when is_function(value), do: function(value)
  def term([]), do: []
  def term({"raw", value}), do: value
  def term({Spark.Regex, :cache, [source | _]}), do: "regex #{source}"

  def term(list) when is_list(list) do
    cond do
      List.improper?(list) -> inspect(list)
      Keyword.keyword?(list) -> %{"keyword" => Enum.map(list, &option/1)}
      true -> Enum.map(list, &term/1)
    end
  end

  def term({name, _} = value) when name in [:_arg, :_actor, :_context, :_atomic_ref, :_combinations, :_previous], do: %{"expr" => expr(value)}
  def term({:_ref, _, _} = value), do: %{"expr" => expr(value)}
  def term(:_tenant), do: %{"expr" => ["tenant"]}
  def term(tuple) when is_tuple(tuple), do: %{"tuple" => tuple |> Tuple.to_list() |> Enum.map(&term/1)}
  def term(%Regex{} = regex), do: "regex #{regex.source}"
  def term(%Decimal{} = value), do: "decimal #{value}"
  def term(%Ash.CiString{} = value), do: "ci #{value}"
  def term(%struct{} = value) when struct in [Ash.Query.Ref, Ash.Query.Call, Ash.Query.BooleanExpression, Ash.Query.Not, Ash.Query.Parent, Ash.Query.Exists], do: %{"expr" => expr(value)}
  def term(%struct{} = value) when struct in [Date, Time, NaiveDateTime, DateTime], do: "#{inspect(struct)} #{value}"
  def term(%struct{} = value), do: "#{inspect(struct)} #{inspect(value)}"
  def term(%{} = map), do: %{"map" => map |> Enum.map(fn {key, value} -> [term(key), term(value)] end) |> Enum.sort()}
  def term(value), do: inspect(value)

  defp option({:expr, value}), do: ["expr", %{"expr" => expr(value)}]
  defp option({key, value}), do: [to_string(key), term(value)]

  defp function(function) do
    info = Function.info(function)
    case info[:type] do
      :external -> "&#{inspect(info[:module])}.#{info[:name]}/#{info[:arity]}"
      :local -> "function/#{info[:arity]}"
    end
    |> String.replace(~r/^&.*_generated_[0-9A-F]+\/(\d)$/, "function/\\1")
  end

  defp names(names), do: Enum.map(names, &to_string/1)
  defp module(nil), do: nil
  defp module({module, _}), do: inspect(module)
  defp module(module), do: inspect(module)

  @doc "An expression as nested lists"
  def expr(%Ash.Query.Ref{attribute: attribute, relationship_path: path}) do
    ["ref", names(path), to_string(if(is_atom(attribute), do: attribute, else: attribute.name))]
  end

  def expr(%Ash.Query.Call{name: :if, args: [condition, [{:do, _} | _] = branches]} = call), do: expr(%{call | args: [condition, branches[:do], branches[:else]]})
  def expr(%Ash.Query.Call{name: :type, args: [value, type | rest]}) when is_atom(type), do: ["call", "type", [expr(value), inspect(Ash.Type.get_type(type)) | Enum.map(rest, &expr/1)], []]
  def expr(%Ash.Query.Function.GetPath{arguments: [value, path]}), do: ["call", "get_path", [expr(value), expr(path)], []]
  def expr(%Ash.Query.Call{name: name, args: args, relationship_path: path}), do: ["call", to_string(name), Enum.map(args, &expr/1), names(path)]
  def expr(%Ash.Query.BooleanExpression{op: op, left: left, right: right}), do: [to_string(op), filter(left), filter(right)]
  def expr(%Ash.Query.Not{expression: expression}), do: ["not", expr(expression)]
  def expr(%Ash.Query.Parent{expr: expression}), do: ["parent", expr(expression)]
  def expr(%Ash.Query.UpsertConflict{attribute: name}) when is_atom(name), do: ["upsert_conflict", ["ref", [], to_string(name)]]
  def expr(%Ash.Query.UpsertConflict{attribute: attribute}), do: ["upsert_conflict", expr(attribute)]

  def expr(%Ash.Query.Exists{} = exists) do
    ["exists", names(exists.path), expr(exists.expr), names(exists.at_path), if(exists.related?, do: nil, else: inspect(exists.resource))]
  end

  def expr(:_tenant), do: ["tenant"]
  def expr({:_arg, name}), do: ["arg", to_string(name)]
  def expr({:_actor, path}), do: ["actor", path |> List.wrap() |> Enum.map(&term/1)]
  def expr({:_context, path}), do: ["context", path |> List.wrap() |> Enum.map(&term/1)]
  def expr({:_atomic_ref, name}), do: ["atomic_ref", to_string(name)]
  def expr({:_ref, path, name}) do
    if is_atom(name) and Enum.all?(path, &is_atom/1), do: ["ref", names(path), to_string(name)], else: ["template_ref", Enum.map(path, &expr/1), expr(name)]
  end

  def expr({:_combinations, name}), do: ["combinations", to_string(name)]
  def expr({:_previous, name}), do: ["previous", to_string(name)]
  def expr({:_parent, path, name}), do: ["parent_ref", term(path), expr(name)]
  def expr(%{__struct__: _} = value), do: term(value)
  def expr(%{} = map), do: ["map" | map |> Enum.map(fn {key, value} -> [expr(key), expr(value)] end) |> Enum.sort_by(&Jason.encode!/1)]

  def expr([_ | _] = list) do
    if Keyword.keyword?(list), do: ["keyword" | Enum.map(list, fn {key, value} -> [to_string(key), expr(value)] end)], else: ["list" | Enum.map(list, &expr/1)]
  end

  def expr(value), do: term(value)

  # A filter can be written as a keyword list, and `[]` is none
  defp filter([]), do: nil

  defp filter(list) when is_list(list) do
    list
    |> Enum.map(fn
      {:is_nil, name} when is_atom(name) -> ["call", "is_nil", [["ref", [], to_string(name)]], []]
      {name, value} when not is_list(value) -> ["call", "==", [["ref", [], to_string(name)], expr(value)], []]
      other -> ["other", inspect(other)]
    end)
    |> Enum.reduce(&["and", &2, &1])
  end

  defp filter(value), do: expr(value)

  # ----------------------------------------------------------------------------------- Entities

  @internal [:__struct__, :__spark_metadata__, :__identifier__]
  # What only exists for the transformers, or repeats something else
  @derived %{
    Ash.Resource.Actions.Create => [:reject],
    Ash.Resource.Actions.Update => [:reject, :atomics, :manual?],
    Ash.Resource.Actions.Destroy => [:reject],
    Ash.Resource.Actions.Read => [:filters],
    Ash.Resource.Relationships.HasOne => [:filters, :allow_orphans?],
    Ash.Resource.Relationships.HasMany => [:filters],
    Ash.Resource.Relationships.BelongsTo => [:filters],
    Ash.Resource.Relationships.ManyToMany => [:filters, :has_many],
    Ash.Resource.Validation => [:validation, :error_expr, :module],
    Ash.Policy.Check => [:check_module, :check_opts]
  }

  @doc "All fields of an entity"
  def entity(nil), do: nil

  def entity(%struct{} = entity) do
    fields =
      entity
      |> Map.from_struct()
      |> Map.drop(@internal ++ Map.get(@derived, struct, []))
      |> Map.new(fn {key, value} -> {to_string(key), field(struct, key, value)} end)

    fields = Map.put(fields, "entity", inspect(struct))

    case entity do
      # The interface has the name of the action by default
      %Ash.Resource.Interface{} -> Map.put(fields, "action", term(entity.action || entity.name))
      %Ash.Resource.Validation{module: module, opts: opts} -> Map.put(fields, "opts", implementation({module, opts}))
      # With how the check is used
      %Ash.Policy.Check{check_module: module, check_opts: opts} -> Map.put(fields, "check", implementation({module, opts}))
      _ -> fields
    end
  end

  defp entities(list), do: Enum.map(list, &entity/1)

  # The order of constraints says nothing, but the one of fields and members of unions does
  defp constraints(list), do: list |> sort_constraints() |> term()

  defp sort_constraints(list) do
    if Keyword.keyword?(list) do
      list
      |> Enum.map(fn
        {key, fields} when key in [:fields, :types] and is_list(fields) -> {key, Enum.map(fields, fn {name, opts} -> {name, sort_constraints(opts)} end)}
        {key, nested} when key in [:items, :constraints] and is_list(nested) -> {key, sort_constraints(nested)}
        other -> other
      end)
      |> Enum.sort_by(&to_string(elem(&1, 0)))
    else
      list
    end
  end

  defp topic(list) when is_list(list), do: Enum.map(list, &topic/1)
  defp topic(part), do: if(is_atom(part) and not is_nil(part), do: inspect(part), else: term(part))

  defp sort(nil), do: nil
  defp sort(value), do: %{"keyword" => value |> List.wrap() |> Enum.map(fn {name, order} -> [sort_field(name), term(order)]; name -> [sort_field(name), ":asc"] end)}
  defp sort_field(name) when is_atom(name) or is_binary(name), do: to_string(name)
  defp sort_field(other), do: term(other)

  # Statements about what to load, with what is nested below
  defp load(list) when is_list(list), do: Enum.flat_map(list, &load/1)
  defp load({name, nested}) when is_atom(name), do: [[term(name), load(nested)]]
  defp load(name), do: [term(name)]

  # Actions have no `on`, except for the default of the option
  defp steps(list), do: Enum.map(list, &(&1 |> entity() |> Map.replace("on", nil)))

  # Options that hold a function, which has no counterpart but its presence
  @functions [:modify_query, :error_handler, :allow]
  @flags [:bypass?, :uniq?, :always_atomic?, :include_nil?]

  defp field(_, key, value) when key in @functions, do: not is_nil(value)
  defp field(_, key, value) when key in @flags, do: value || false
  defp field(_, key, value) when key in [:sort, :default_sort, :stable_sort], do: sort(value)
  defp field(struct, :args, args) when struct in [Ash.Resource.CalculationInterface, Ash.Resource.Interface], do: args |> List.wrap() |> Enum.map(&%{"arg" => inspect(&1)})
  defp field(Ash.Resource.Interface.CustomInput.Transform, :using, value), do: not is_nil(value)
  defp field(Ash.Notifier.PubSub.Publication, :topic, topic), do: topic |> List.wrap() |> Enum.map(&topic/1)
  defp field(_, key, value) when key in [:except, :load], do: if(value in [nil, []], do: [], else: load(value))
  defp field(Ash.Notifier.PubSub.Publication, :returns, type), do: type && type |> Ash.Type.get_type() |> term()
  defp field(Ash.Notifier.PubSub.Publication, :filter, value), do: not is_nil(value)
  defp field(Ash.Notifier.PubSub.Publication, :event, value), do: if(value, do: to_string(value))
  defp field(Ash.Resource.Interface, :default_options, value), do: value not in [nil, []]
  defp field(Ash.Resource.Interface, :get_by, value), do: term(value || [])
  defp field(Ash.Resource.Interface, :get_by_identity, value), do: term(value)
  defp field(_, :skip_unknown_inputs, [:*]), do: ":*"
  defp field(_, :constraints, value) when is_list(value), do: constraints(value)
  defp field(Ash.Resource.Actions.Emit, :values, values), do: Enum.map(values, fn {name, value} -> [to_string(name), expr(value)] end)
  defp field(_, :context, value), do: term(value || %{})
  defp field(Ash.Resource.Aggregate, :constraints, value), do: term(value || [])
  defp field(Ash.Resource.Actions.Read, :pagination, value) when value in [nil, false], do: nil
  defp field(_, _, nil), do: nil
  defp field(_, key, value) when key in [:filter, :upsert_condition, :base_filter], do: filter(value)
  defp field(Ash.Resource.Identity, :where, value), do: filter(value)
  defp field(_, :where, list), do: Enum.map(list, &implementation/1)
  defp field(_, key, value) when key in [:change, :preparation, :validation, :calculation, :check, :implementation, :delivery] and is_tuple(value), do: implementation(value)
  defp field(struct, :run, value) when struct == Ash.Resource.Actions.Action, do: implementation(value)
  defp field(_, :manual, {module, _}), do: inspect(module)
  defp field(_, :condition, value), do: Enum.map(List.wrap(value), &implementation/1)
  defp field(_, :join_filters, list), do: Enum.map(list, fn %{relationship_path: path, filter: filter} -> [names(List.wrap(path)), filter(filter)] end)
  defp field(_, :attribute_type, type), do: term(Ash.Type.get_type(type))

  defp field(_, key, value)
       when key in [:arguments, :metadata, :custom_inputs, :policies, :checks, :emits, :listeners, :definitions] and is_list(value),
       do: entities(value)

  defp field(_, key, value) when key in [:changes, :preparations, :validations], do: steps(value)
  defp field(_, key, %_{} = value) when key in [:pagination, :transform], do: entity(value)
  defp field(_, _, value), do: term(value)

  # Options are completed with their defaults, and sorted. Inline functions are options, but only
  # here.
  defp implementation({module, opts}) when is_list(opts) do
    opts = with([_, kind, _ | _] when kind in ["Resource"] <- Module.split(module), true <- function_exported?(module, :init, 1), {:ok, opts} <- module.init(opts), do: opts, else: (_ -> opts))

    opts =
      case module do
        Ash.Resource.Change.CascadeDestroy -> Keyword.merge([after_action?: true, return_notifications?: false], opts)
        Ash.Resource.Change.Select -> Keyword.merge([ensure?: false], opts)
        Ash.Resource.Change.GetAndLockForUpdate -> Keyword.merge([lock: :for_update, skip_atomic?: false], opts)
        Ash.Resource.Validation.Changing -> Keyword.merge([touching?: false], opts)
        Ash.Resource.Change.GetAndLock -> Keyword.merge([skip_atomic?: false], opts)
        Ash.Resource.Change.CascadeUpdate -> Keyword.merge([copy_inputs: [], return_notifications?: false], opts)
        _ -> opts
      end

    opts =
      opts
      |> Enum.reject(fn {key, value} -> is_nil(value) or (key in [:fun, :callback, :func, :function] and is_function(value)) end)
      |> Enum.map(fn
        {:match, {Spark.Regex, :cache, [source | _]}} -> {:match, Regex.compile!(source)}
        {:message, "must match " <> _} -> {:message, "must match"}
        {:validations, list} -> {:validations, Enum.map(list, &nested/1)}
        {:validation, one} -> {:validation, nested(one)}
        {key, value} when key in [:action, :type] and is_atom(value) and module in [Ash.Resource.Validation.ActionIs, Ash.Policy.Check.Action, Ash.Policy.Check.ActionType] -> {key, [value]}
        {:key, value} when module == Ash.Policy.Check.ContextEquals -> {:key, List.wrap(value)}
        {:target, value} -> {:target, {"raw", load(List.wrap(value))}}
        other -> other
      end)

    # The port has a single change for both
    module = if module == Ash.Resource.Change.GetAndLock and opts[:lock] == :for_update, do: Ash.Resource.Change.GetAndLockForUpdate, else: module
    [inspect(module), opts |> Enum.sort_by(&to_string(elem(&1, 0))) |> term()]
  end

  defp implementation(other), do: term(other)

  defp nested(module) when is_atom(module), do: nested({module, []})
  defp nested({module, opts}), do: {"raw", implementation({module, opts})}

  # ---------------------------------------------------------------------------------- Resources

  def resource(resource) do
    fields = Info.fields(resource)
    names = Enum.map(fields, & &1.name)

    %{
      "name" => inspect(resource),
      "attributes" => entities(Info.attributes(resource)),
      "relationships" => entities(Info.relationships(resource)),
      "calculations" => entities(Info.calculations(resource)),
      "aggregates" => entities(Info.aggregates(resource)),
      "identities" => entities(Info.identities(resource)),
      "actions" => entities(Info.actions(resource)),
      "changes" => entities(Info.changes(resource)),
      "preparations" => entities(Spark.Dsl.Extension.get_entities(resource, [:preparations])),
      "validations" => entities(Info.validations(resource)),
      "pipelines" => entities(Info.pipelines(resource)),
      "interfaces" => entities(Info.interfaces(resource)),
      "calculation_interfaces" => entities(Info.calculation_interfaces(resource)),
      "policies" => policies(resource),
      "pub_sub" => pub_sub(resource),
      "listeners" => entities(Info.signal_listeners(resource)),
      "signals_out" => Enum.map(Info.signals_out(resource), &inspect/1),
      "info" => %{
        "domain" => module(Info.domain(resource)),
        "data_layer" => module(Info.data_layer(resource)),
        "authorizers" => Enum.map(Info.authorizers(resource), &module/1),
        "notifiers" => Enum.map(Info.notifiers(resource), &module/1),
        "embedded?" => Info.embedded?(resource),
        "description" => Info.description(resource),
        "base_filter" => filter(Info.base_filter(resource) || []),
        "default_context" => term(Info.default_context(resource) || %{}),
        "trace_name" => to_string(Info.trace_name(resource)),
        "short_name" => to_string(Info.short_name(resource)),
        "plural_name" => term(Info.plural_name(resource)),
        "inspect_private_fields?" => Info.inspect_private_fields?(resource),
        "hide_inspect_fields" => names(Info.hide_inspect_fields(resource)),
        "show_inspect_fields" => with(list when is_list(list) <- Info.show_inspect_fields(resource), do: names(list)),
        "atomic_validation_default_target_attribute" => term(Info.atomic_validation_default_target_attribute(resource)),
        "define_interface?" => Info.define_interface?(resource),
        "code_interface_domain" => module(Info.code_interface_domain(resource)),
        "code_interface_namespace" => term(Info.code_interface_namespace(resource)),
        "default_actions" => term(Info.default_actions(resource)),
        "primary_key" => names(Info.primary_key(resource)),
        "unique_keys" => Enum.map(Info.unique_keys(resource), &unique_key/1),
        "always_selected" => Info.always_selected_attribute_names(resource) |> names() |> Enum.sort(),
        "selected_by_default" => Info.selected_by_default_attribute_names(resource) |> names() |> Enum.sort(),
        "attributes_to_require" => Enum.map(Info.attributes_to_require(resource), &to_string(&1.name)),
        "primary_key_simple_equality?" => Info.primary_key_simple_equality?(resource),
        "primary_key_simple_equality_comparable?" => Info.primary_key_simple_equality_comparable?(resource),
        "required_belongs_to" => Enum.map(Info.required_belongs_to_relationships(resource), &to_string(&1.name)),
        "protected_fields" => Info.protected_fields(resource) |> names() |> Enum.sort(),
        "fields" => names(names),
        "public_fields" => Enum.map(Info.public_fields(resource), &to_string(&1.name)),
        "primary_actions" => Map.new([:create, :read, :update, :destroy, :action], &{to_string(&1), with(%{name: name} <- Info.primary_action(resource, &1), do: to_string(name))}),
        "multitenancy" => [
          term(Info.multitenancy_strategy(resource)),
          term(Info.multitenancy_attribute(resource)),
          Info.multitenancy_global?(resource) || false
        ],
        "temporal" => [
          Info.temporal?(resource),
          term(Info.temporal_strategy(resource)),
          term(Info.temporal_attribute(resource)),
          term(Info.temporal_recorded_at(resource)),
          term(Info.temporal_inner_type(resource)),
          constraints(Info.temporal_inner_constraints(resource) || [])
        ],
        "sortable" => for(name <- names, sortable?(resource, name, []), do: to_string(name)),
        "publicly_sortable" => for(name <- names, sortable?(resource, name, include_private?: false), do: to_string(name)),
        "keyset_sortable" => for(name <- names, sortable?(resource, name, pagination_type: :keyset), do: to_string(name)),
        "defaults" =>
          for(type <- [:create, :update], into: %{}) do
            {to_string(type),
             for function <- [:static_default_attributes, :lazy_matching_default_attributes, :lazy_non_matching_default_attributes] do
               apply(Info, function, [resource, type]) |> Enum.map(&to_string(&1.name))
             end}
          end,
        "aggregate_types" =>
          for(aggregate <- Info.aggregates(resource), into: %{}) do
            type =
              case attempt(fn -> Info.aggregate_type(resource, aggregate) end) do
                {:ok, type} -> term(Ash.Type.get_type(type))
                {:error, _} -> "error"
                {:raised, _} -> "error"
                other -> term(other)
              end

            {to_string(aggregate.name), type}
          end,
        "reverse_relationships" =>
          for(relationship <- Info.relationships(resource), into: %{}) do
            {to_string(relationship.name), term(attempt(fn -> Info.reverse_relationship(resource, [relationship.name]) end))}
          end
      },
      "action_info" =>
        for(action <- Info.actions(resource), into: %{}) do
          write? = action.type in [:create, :update, :destroy]

          {to_string(action.name),
           %{
             "inputs" => Info.action_inputs(resource, action.name) |> Enum.filter(&is_atom/1) |> names() |> Enum.sort(),
             "attributes_to_require" => if(write?, do: Enum.map(Info.attributes_to_require(resource, action.name), &to_string(&1.name)), else: []),
             "select" => if(write?, do: Info.action_select(resource, action.name) |> names() |> Enum.sort()),
             "changes" => if(write?, do: Enum.count(Info.action_changes(resource, action.name), &is_struct(&1, Ash.Resource.Change)))
           }}
        end
    }
  end

  # Raises for aggregates over relationships that do not exist. For unrelated aggregates it looks for
  # the field on the wrong resource, sometimes for ever
  defp sortable?(resource, name, opts) do
    not match?(%{related?: false}, Info.aggregate(resource, name)) and attempt(fn -> Info.sortable?(resource, name, opts) end) == true
  end

  defp attempt(function) do
    function.()
  rescue
    error -> {:raised, error.__struct__}
  end

  defp unique_key(%{type: type, keys: keys, nils_distinct?: distinct}), do: [to_string(type), names(keys), distinct]

  defp policies(resource) do
    if Ash.Policy.Authorizer in Info.authorizers(resource) do
      %{
        "default_access_type" => term(Ash.Policy.Info.default_access_type(resource)),
        "private_fields" => term(Ash.Policy.Info.private_fields_policy(resource)),
        "policies" => entities(Ash.Policy.Info.policies(resource)),
        "field_policies" => entities(Ash.Policy.Info.field_policies(resource))
      }
    end
  end

  defp pub_sub(resource) do
    if Ash.Notifier.PubSub in Info.notifiers(resource) do
      alias Ash.Notifier.PubSub.Info, as: PubSub

      %{
        "broadcast_type" => term(PubSub.broadcast_type(resource)),
        "delimiter" => PubSub.delimiter(resource),
        "filter" => term(PubSub.filter(resource)),
        "transform" => term(PubSub.transform(resource)),
        "name" => term(PubSub.name(resource)),
        "prefix" => PubSub.prefix(resource),
        "publications" => entities(PubSub.publications(resource))
      }
    end
  end

  @private ~w(attributes calculations aggregates relationships arguments actions)a
  @doc "The manifests of all actions of a resource, as they are written: of what is public, and of everything"
  def manifests(resource) do
    entrypoints = for action <- Info.actions(resource), do: {resource, action.name}

    for {name, options} <- [public: [], all: for(kind <- @private, do: {:"include_private_#{kind}?", true})], into: %{} do
      {:ok, manifest} = Ash.Info.Manifest.generate([otp_app: :ash, action_entrypoints: entrypoints] ++ options)
      {:ok, json} = Ash.Info.Manifest.JsonSerializer.to_json(manifest)
      {to_string(name), json}
    end
  end

  # ------------------------------------------------------------------------------------ Domains

  def domain(domain) do
    alias Ash.Domain.Info

    %{
      "name" => inspect(domain),
      "resources" => Enum.map(Info.resources(domain), &inspect/1),
      "references" => entities(Info.resource_references(domain)),
      "allow" => not is_nil(Info.allow(domain)),
      "allow_unregistered?" => Info.allow_unregistered?(domain),
      "authorize" => term(Info.authorize(domain)),
      "description" => Info.description(domain),
      "require_actor?" => Info.require_actor?(domain),
      "short_name" => to_string(Info.short_name(domain)),
      "trace_name" => to_string(Info.trace_name(domain)),
      "timeout" => with(:infinity <- Info.timeout(domain), do: nil),
      "event" => term(Info.telemetry_event_name(domain, [:a, :b])),
      "policies" => if(Ash.Policy.Authorizer in Spark.extensions(domain), do: entities(Ash.Policy.Info.policies(domain)), else: [])
    }
  end
end
