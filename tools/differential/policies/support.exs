# Builds the resources of a case from JSON, runs its requests, and turns the results into JSON.
# The Rust side is `crates/ash/tests/differential/policies/`.

defmodule Diff.HasRole do
  use Ash.Policy.SimpleCheck
  def describe(opts), do: "actor has role #{opts[:role]}"
  def match?(actor, _, opts) when is_map(actor), do: Map.get(actor, :role) == opts[:role]
  def match?(_, _, _), do: false
end

defmodule Diff.Where do
  use Ash.Policy.FilterCheck
  def describe(opts), do: opts[:description]
  def filter(_, _, opts), do: opts[:expr]
end

defmodule Diff.WhereReject do
  use Ash.Policy.FilterCheck
  def describe(opts), do: opts[:description]
  def filter(_, _, opts), do: opts[:expr]
  def reject(_, _, opts), do: opts[:reject]
end

defmodule Diff.Sees do
  use Ash.Policy.Check
  def describe(opts), do: "sees #{opts[:field]} >= #{opts[:min]}"
  def strict_check(_, _, opts), do: {:ok, opts[:strict]}
  def check(_, records, _, opts), do: Enum.filter(records, &sees?(&1, opts))
  def sees?(record, opts), do: (Map.get(record, opts[:field]) || 0) >= opts[:min]
end

defmodule Diff.SeesLater do
  use Ash.Policy.Check
  def type, do: :filter
  def describe(opts), do: "later sees #{opts[:field]} >= #{opts[:min]}"
  def strict_check(_, _, _), do: {:ok, :unknown}
  def auto_filter(_, _, _), do: :unknown
  def check(_, records, _, opts), do: Enum.filter(records, &Diff.Sees.sees?(&1, opts))
end

defmodule Diff.Fails do
  use Ash.Policy.Check
  def describe(_), do: "fails"
  def strict_check(_, _, _), do: {:error, "the check failed"}
end

defmodule Diff.ManualRead do
  use Ash.Resource.ManualRead
  def read(query, _, _, _) do
    query.resource |> Ash.Query.new() |> Ash.Query.set_tenant(query.tenant) |> Ash.read(authorize?: false)
  end
end

defmodule Diff.RunAction do
  use Ash.Resource.Actions.Implementation
  def run(input, opts, _), do: {:ok, "ran #{input.arguments[opts[:argument]]}"}
end

defmodule Diff.Upper do
  use Ash.Resource.Calculation
  def load(_, opts, _), do: [opts[:field]]
  def calculate(records, opts, _) do
    Enum.map(records, fn record ->
      case Map.get(record, opts[:field]) do
        text when is_binary(text) -> String.upcase(text)
        %struct{} -> inspect(struct)
        other -> other
      end
    end)
  end
end

# ---------------------------------------------------------------------------------- Manual actions

defmodule Diff.ManualCreate do
  use Ash.Resource.ManualCreate
  def create(changeset, _, _), do: Ash.DataLayer.create(changeset.resource, changeset)
end

defmodule Diff.ManualUpdate do
  use Ash.Resource.ManualUpdate
  def update(changeset, _, _), do: Ash.DataLayer.update(changeset.resource, changeset)
end

defmodule Diff.ManualDestroy do
  use Ash.Resource.ManualDestroy
  def destroy(changeset, _, _) do
    with :ok <- Ash.DataLayer.destroy(changeset.resource, changeset), do: {:ok, changeset.data}
  end
end

# Returns records without asking any policy, so that only the type of the result hides their fields.
defmodule Diff.RunRecords do
  use Ash.Resource.Actions.Implementation
  def run(input, opts, _) do
    records =
      input.resource
      |> Ash.Query.new()
      |> Ash.Query.set_tenant(input.tenant)
      |> Ash.Query.set_context(%{private: %{internal?: true}})
      |> Ash.Query.load(opts[:load] || [])
      |> Ash.Query.sort(:id)
      |> Ash.read!(authorize?: false)
    case opts[:as] do
      :one -> {:ok, List.first(records)}
      :map -> {:ok, %{first: List.first(records), all: records}}
      :many -> {:ok, records}
    end
  end
end

# ------------------------------------------------------------------------------- Other authorizers

# Every callback does what the case says for the resource. The second one has the optional callbacks.
defmodule Diff.Scripted do
  def script(resource, name), do: :persistent_term.get({Diff.Scripted, resource, name}, %{})
  def note(name, event) do
    if is_list(Process.get(:diff_events)), do: Process.put(:diff_events, [[inspect(name), event] | Process.get(:diff_events)])
  end
  def initial_state(name, actor, resource, action, domain) do
    note(name, ["initial_state", to_string(action.name), is_nil(actor), inspect(domain)])
    %{name: name, actor: actor, resource: resource, action: action, step: 0}
  end
  def strict_check(name, state, context) do
    subject = context[:query] || context[:changeset] || context[:action_input]
    note(name, ["strict_check", inspect(subject.__struct__)])
    state = %{state | step: state.step + 1}
    case script(state.resource, name)["strict"][to_string(state.action.type)] || "authorized" do
      "authorized" -> {:authorized, state}
      "continue" -> {:continue, state}
      "forbidden" -> {:error, forbid(name, state)}
      "error" -> {:error, "strict check of #{inspect(name)}"}
      ["filter", expr] -> {:filter, state, expr}
      ["filter_and_continue", expr] -> {:filter_and_continue, expr, state}
    end
  end
  def check(name, state, context) do
    ids = context.data |> Enum.map(&Map.get(&1, :id)) |> Enum.sort()
    note(name, ["check", state.step, ids, not is_nil(context[:query]), not is_nil(context[:changeset])])
    case script(state.resource, name)["check"] || "authorized" do
      "authorized" -> :authorized
      "forbidden" -> {:error, :forbidden, %{state | step: state.step + 10}}
      "error" -> {:error, "check of #{inspect(name)}"}
      ["data", field, min] -> {:data, Enum.filter(context.data, &((Map.get(&1, String.to_atom(field)) || 0) >= min))}
    end
  end
  def exception(name, reason, state) do
    note(name, ["exception", inspect(reason) |> String.slice(0, 30), state.step])
    forbid(name, state)
  end
  defp forbid(name, state) do
    Ash.Error.Forbidden.exception(errors: [Ash.Error.Forbidden.DomainRequiresActor.exception(domain: "#{inspect(name)} forbids #{state.action.name}")])
  end
end

defmodule Diff.First do
  use Ash.Authorizer
  use Spark.Dsl.Extension, sections: []
  def initial_state(actor, resource, action, domain), do: Diff.Scripted.initial_state(__MODULE__, actor, resource, action, domain)
  def strict_check_context(_), do: [:query, :changeset, :action_input, :domain, :resource]
  def check_context(_), do: [:query, :changeset, :action_input, :data, :domain, :resource]
  def strict_check(state, context), do: Diff.Scripted.strict_check(__MODULE__, state, context)
  def check(state, context), do: Diff.Scripted.check(__MODULE__, state, context)
end

defmodule Diff.Second do
  use Ash.Authorizer
  use Spark.Dsl.Extension, sections: []
  require Ash.Query
  @name __MODULE__
  def initial_state(actor, resource, action, domain), do: Diff.Scripted.initial_state(@name, actor, resource, action, domain)
  def strict_check_context(_), do: [:query, :changeset, :action_input, :domain, :resource]
  def check_context(_), do: [:query, :changeset, :action_input, :data, :domain, :resource]
  def strict_check(state, context), do: Diff.Scripted.strict_check(@name, state, context)
  def check(state, context), do: Diff.Scripted.check(@name, state, context)
  def exception(reason, state), do: Diff.Scripted.exception(@name, reason, state)
  defp script(resource), do: Diff.Scripted.script(resource, @name)

  def alter_filter(filter, state, _) do
    Diff.Scripted.note(@name, ["alter_filter", is_nil(filter) or is_nil(filter.expression)])
    case script(state.resource)["alter_filter"] do
      nil -> {:ok, filter}
      "error" -> {:error, "filter of #{inspect(@name)}"}
      expr when is_nil(filter) or is_nil(filter.expression) -> Ash.Filter.parse(state.resource, expr)
      expr -> Ash.Filter.add_to_filter(filter, expr)
    end
  end
  def alter_sort(sort, state, _) do
    Diff.Scripted.note(@name, ["alter_sort", length(List.wrap(sort))])
    case script(state.resource)["alter_sort"] do
      nil -> {:ok, sort}
      "error" -> {:error, "sort of #{inspect(@name)}"}
      "reverse" -> {:ok, Ash.Sort.reverse(sort)}
    end
  end
  def add_calculations(subject, state, _) do
    Diff.Scripted.note(@name, ["add_calculations", inspect(subject.__struct__)])
    case script(state.resource)["add_calculations"] do
      nil -> {:ok, subject, state}
      "error" -> {:error, "calculations of #{inspect(@name)}"}
      name ->
        load = [String.to_atom(name)]
        case subject do
          %Ash.Query{} -> {:ok, Ash.Query.load(subject, load), state}
          %Ash.Changeset{} -> {:ok, Ash.Changeset.load(subject, load), state}
          _ -> {:ok, subject, state}
        end
    end
  end
  def apply_field_level_auth(resource, records, _) do
    Diff.Scripted.note(@name, ["apply_field_level_auth", length(records)])
    case script(resource)["hides"] do
      nil -> {:ok, records}
      "error" -> {:error, "fields of #{inspect(@name)}"}
      field ->
        name = String.to_atom(field)
        {:ok, Enum.map(records, &Map.put(&1, name, %Ash.ForbiddenField{field: name, type: :attribute}))}
    end
  end
  def evaluate_field_policies(subject, fields, _) do
    Diff.Scripted.note(@name, ["evaluate_field_policies", Enum.map(fields, &to_string/1)])
    case script(subject.resource)["hides"] do
      nil -> {:ok, Map.new(fields, &{&1, true})}
      "error" -> {:error, "fields of #{inspect(@name)}"}
      hidden -> {:ok, Map.new(fields, &{&1, to_string(&1) != hidden})}
    end
  end
  def protected_fields(resource) do
    case script(resource)["hides"] do
      name when name not in [nil, "error"] -> [String.to_atom(name)]
      _ -> []
    end
  end
end

defmodule Diff.Scope do
  # Only has what the case gives.
  defstruct [:given]
  defimpl Ash.Scope.ToOpts do
    def get_actor(%{given: given}), do: Map.fetch(given, :actor)
    def get_tenant(%{given: given}), do: Map.fetch(given, :tenant)
    def get_context(%{given: given}), do: Map.fetch(given, :context)
    def get_tracer(_), do: :error
    def get_authorize?(%{given: given}), do: Map.fetch(given, :authorize?)
  end
end

# What the policies log, for the process that writes them.
defmodule Diff.Logs do
  def log(%{level: level, msg: message}, _) do
    with logs when is_list(logs) <- Process.get(:diff_logs),
         {:string, text} <- message,
         text = Diff.Results.plain(IO.chardata_to_string(text)),
         true <- text =~ ~r/Policy Breakdown|No policy conditions applied/ do
      Process.put(:diff_logs, [[to_string(level), text] | logs])
    end
  end
end

defmodule Diff.Signals do
  use Ash.Signals
  signals do
    signal :opened
    signal :closed
  end
end

defmodule Diff.Build do
  require Ash.Expr

  def module(world, name), do: Module.concat([world["name"], name])

  # ------------------------------------------------------------------------------------ Values

  def value(%{"a" => name}, _), do: String.to_atom(name)
  def value(%{"l" => items}, w), do: Enum.map(items, &value(&1, w))
  def value(%{"m" => map}, w), do: Map.new(map, fn {k, v} -> {String.to_atom(k), value(v, w)} end)
  # An embedded record, made without an action.
  def value(%{"embed" => [resource, map]}, w), do: struct(module(w, resource), value(%{"m" => map}, w))
  def value(%{"rec" => [resource, id]}, w), do: record(w, resource, id)
  # With relationships that the actor has loaded, and the day it is from.
  def value(%{"rec" => [resource, id, load | day]}, w) do
    as_of = if day != [], do: at(hd(day))
    Enum.reduce(load, record(w, resource, id, as_of), fn name, record ->
      related = record(w, "User", Map.get(record, String.to_atom(name <> "_id")), as_of)
      Map.put(record, atom(name), related)
    end)
  end
  def value(%{"at" => day}, _), do: at(day)
  def value(%{"period" => [from, to]}, _), do: %Ash.Range{lower: from && at(from), upper: to && at(to)}
  def value(%{"signal" => name}, _), do: [%{signal_module: Diff.Signals, signal: String.to_atom(name)}]
  def value(items, w) when is_list(items), do: Enum.map(items, &value(&1, w))
  def value(other, _), do: other

  @doc "A day of 2020."
  def at(day), do: DateTime.new!(Date.add(~D[2020-01-01], day), ~T[00:00:00.000000])

  def atom(nil), do: nil
  def atom(%{"a" => name}), do: String.to_atom(name)
  def atom(name), do: String.to_atom(name)
  def atoms(names), do: Enum.map(names || [], &atom/1)

  defp seed_of(w, resource, id), do: Enum.find(w["seeds"][resource] || [], &(&1["id"] == id))
  defp temporal?(w, resource), do: !!Enum.find(w["resources"], &(&1["name"] == resource))["temporal"]
  defp tenant_of(w, resource, id) do
    seed = seed_of(w, resource, id) || %{}
    definition = Enum.find(w["resources"], &(&1["name"] == resource))
    if get_in(definition, ["multitenancy", "strategy"]) == "attribute", do: seed["org_id"], else: seed["tenant"]
  end

  def record(w, resource, id, as_of \\ nil)
  def record(_, _, nil, _), do: nil
  def record(w, resource, id, as_of) do
    module = module(w, resource)
    tenant = tenant_of(w, resource, id)
    query = if as_of && temporal?(w, resource), do: Ash.Query.as_of(module, as_of), else: Ash.Query.new(module)
    query
    |> Ash.Query.set_context(%{private: %{internal?: true}})
    |> Ash.Query.set_tenant(tenant)
    |> Ash.Query.do_filter(id: id)
    |> Ash.Query.select(Enum.map(Ash.Resource.Info.attributes(module), & &1.name))
    |> Ash.read!(authorize?: false, tenant: tenant)
    |> List.first()
  end

  # ------------------------------------------------------------------------------- Expressions

  @binary ~w(== != > < >= <= and or in + - * <>)
  def ast(["ref", name], _), do: var(name)
  def ast(["ref", path, name], _), do: dot(path ++ [name])
  def ast(["val", value], w), do: Macro.escape(value(value, w))
  def ast(["actor", path], _), do: quote(do: ^actor(unquote(path(path))))
  def ast(["context", path], _), do: quote(do: ^context(unquote(path(path))))
  def ast(["arg", name], _), do: quote(do: ^arg(unquote(atom(name))))
  def ast(["aref", name], _), do: quote(do: ^atomic_ref(unquote(atom(name))))
  def ast(["tenant"], _), do: quote(do: ^tenant())
  def ast(["parent", expr], w), do: quote(do: parent(unquote(ast(expr, w))))
  def ast(["exists", path, expr], w), do: quote(do: exists(unquote(dot(path)), unquote(ast(expr, w))))
  def ast(["exists_in", resource, expr], w),
    do: quote(do: exists(unquote(module(w, resource)), unquote(ast(expr, w))))
  def ast(["exists_at", at, path, expr], w),
    do: {{:., [], [dot(at), :exists]}, [], [dot(path), ast(expr, w)]}
  def ast(["agg", kind, path, opts], w) do
    query = if opts["filter"], do: [query: [filter: quote(do: expr(unquote(ast(opts["filter"], w))))]], else: []
    field = if opts["field"], do: [field: atom(opts["field"])], else: []
    {atom(kind), [], [dot(path)] ++ if(field ++ query == [], do: [], else: [field ++ query])}
  end
  def ast(["calc", name, args], w),
    do: {atom(name), [], [Enum.map(args, fn {k, v} -> {atom(k), ast(v, w)} end)]}
  def ast(["if", condition, yes, no], w),
    do: quote(do: if(unquote(ast(condition, w)), do: unquote(ast(yes, w)), else: unquote(ast(no, w))))
  def ast(["not", expr], w), do: quote(do: not unquote(ast(expr, w)))
  def ast([op, left, right], w) when op in @binary, do: {atom(op), [], [ast(left, w), ast(right, w)]}
  def ast(["call", name | args], w), do: {atom(name), [], Enum.map(args, &ast(&1, w))}
  def ast(value, w) when not is_list(value), do: Macro.escape(value(value, w))

  defp var(name), do: {atom(name), [], nil}
  defp dot([name]), do: var(name)
  defp dot(names), do: {{:., [], [dot(Enum.drop(names, -1)), atom(List.last(names))]}, [no_parens: true], []}
  defp path(path) when is_list(path), do: atoms(path)
  defp path(name), do: atom(name)

  def expr(json, w) do
    {expr, _} = Code.eval_quoted(quote(do: Ash.Expr.expr(unquote(ast(json, w)))), [], env())
    expr
  end
  def env do
    import Ash.Expr, warn: false
    __ENV__
  end
  defp quoted_expr(json, w), do: quote(do: expr(unquote(ast(json, w))))

  # ------------------------------------------------------------------------------------ Checks

  def check(%{"c" => kind} = c, w), do: check(kind, c, w)
  defp check(kind, _, _) when kind in ~w(always never actor_present actor_absent private_action?),
    do: {atom(kind), [], []}
  defp check("fails", _, _), do: Diff.Fails
  defp check(kind, c, _) when kind in ~w(action_type action), do: {atom(kind), [], [one_or_many(c["v"])]}
  defp check("resource", c, w), do: {:resource, [], [Enum.map(c["v"], &module(w, &1))]}
  defp check(kind, c, _) when kind in ~w(selecting loading just_created_with_action changing_relationship relating_to_actor),
    do: {atom(kind), [], [atom(c["k"])]}
  defp check("changing_relationships", c, _), do: {:changing_relationships, [], [atoms(c["v"])]}
  defp check("actor_attribute_equals", c, w),
    do: {:actor_attribute_equals, [], [atom(c["k"]), Macro.escape(value(c["v"], w))]}
  defp check("context_equals", c, w),
    do: {:context_equals, [], [path(c["k"]), Macro.escape(value(c["v"], w))]}
  defp check("accessing_from", c, w), do: {:accessing_from, [], [module(w, c["r"]), atom(c["k"])]}
  defp check("filtering_on", c, _), do: {:filtering_on, [], [atoms(c["p"]), atom(c["k"])]}
  defp check("signal_in", c, _), do: {:signal_in, [], [Diff.Signals, atom(c["k"])]}
  defp check("changing_attributes", c, w) do
    changing =
      Enum.map(c["v"], fn [name, opts] ->
        {atom(name), Enum.map(opts, fn [k, v] -> {atom(k), value(v, w)} end)}
      end)
    {:changing_attributes, [], [Macro.escape(changing)]}
  end
  defp check("relates_to_actor_via", c, _),
    do: {:relates_to_actor_via, [], [one_or_many(c["p"])] ++ if(c["field"], do: [[field: atom(c["field"])]], else: [])}
  defp check("can_read", c, _),
    do: {:can_read, [], [one_or_many(c["p"])] ++ if(c["action"], do: [[action: atom(c["action"])]], else: [])}
  defp check("matches", c, w) do
    quote do
      matches(unquote(c["d"]), fn actor, _ ->
        is_map(actor) and Map.get(actor, unquote(atom(c["k"]))) == unquote(Macro.escape(value(c["v"], w)))
      end)
    end
  end
  defp check("expr", c, w), do: quoted_expr(c["e"], w)
  defp check("role", c, w), do: {Diff.HasRole, role: Macro.escape(value(c["v"], w))}
  defp check("where", %{"reject" => reject} = c, w) when not is_nil(reject),
    do: {Diff.WhereReject, description: c["d"], expr: quoted_expr(c["e"], w), reject: quoted_expr(reject, w)}
  defp check("where", c, w), do: {Diff.Where, description: c["d"], expr: quoted_expr(c["e"], w)}
  defp check("sees", c, w), do: {Diff.Sees, field: atom(c["k"]), min: c["min"], strict: value(c["strict"], w)}
  defp check("sees_later", c, _), do: {Diff.SeesLater, field: atom(c["k"]), min: c["min"]}

  defp one_or_many([one]), do: atom(one)
  defp one_or_many(many), do: atoms(many)

  # ---------------------------------------------------------------------------------- Policies

  defp conditions(policy, w) do
    case policy["cond"] do
      nil -> []
      conditions -> [Enum.map(conditions, &check(&1, w))]
    end
  end
  defp rules(policy, w) do
    Enum.map(policy["checks"], fn [effect, check | name] ->
      {atom(effect), [], [check(check, w)] ++ Enum.map(name, &[name: &1])}
    end)
  end
  defp option(_, nil), do: []
  defp option(name, value), do: [{name, [], [value]}]

  def policy(%{"t" => "group"} = p, w),
    do: {:policy_group, [], conditions(p, w) ++ [[do: block(Enum.map(p["policies"], &policy(&1, w)))]]}
  def policy(p, w) do
    message =
      case p["msg"] do
        nil -> []
        %{"message" => text} ->
          [quote(do: error_message(fn subject, context -> unquote(text) <> " " <> Diff.Results.message_context(subject, context) end))]
        %{"error" => text} ->
          [quote(do: error_message(fn _, _ -> Ash.Error.Changes.InvalidAttribute.exception(field: :custom, message: unquote(text)) end))]
        text -> [{:error_message, [], [text]}]
      end
    body = option(:description, p["desc"]) ++ option(:access_type, atom(p["access"])) ++ message ++ rules(p, w)
    {atom(p["t"]), [], conditions(p, w) ++ [[do: block(body)]]}
  end
  def field_policy(p, w) do
    fields = if p["fields"] == "*", do: :*, else: atoms(p["fields"])
    body = option(:description, p["desc"]) ++ rules(p, w)
    {if(p["bypass"], do: :field_policy_bypass, else: :field_policy), [], [fields] ++ conditions(p, w) ++ [[do: block(body)]]}
  end
  def block(items), do: {:__block__, [], items}

  defp policies_section(json, w) do
    entries = Enum.map(json["policies"] || [], &policy(&1, w))
    default = option(:default_access_type, atom(json["default_access"]))
    if entries == [], do: [], else: [{:policies, [], [[do: block(default ++ entries)]]}]
  end

  # --------------------------------------------------------------------------------- Resources

  defp entity(name, args, opts), do: {name, [], args ++ [Enum.reject(opts, fn {_, v} -> is_nil(v) end)]}

  defp embedded(["array", type], w), do: ["array", embedded(type, w)]
  defp embedded(["embedded", name], w), do: ["embedded", module(w, name)]
  defp embedded(type, _), do: type
  defp attribute(a, w) do
    entity(:attribute, [atom(a["name"]), type(embedded(a["type"], w))],
      primary_key?: a["pk"], allow_nil?: a["allow_nil"], public?: Map.get(a, "public", true), writable?: true,
      always_select?: a["always_select"], select_by_default?: a["select_by_default"], sensitive?: a["sensitive"],
      default: Macro.escape(value(a["default"], w)))
  end
  defp type(["array", type]), do: {:array, type(type)}
  defp type(["embedded", module]), do: module
  defp type(type), do: atom(type)

  defp relationship(r, w) do
    filter = if r["filter"], do: [{:filter, [], [quoted_expr(r["filter"], w)]}], else: []
    args = [atom(r["name"]), module(w, r["to"])]
    opts =
      [
        source_attribute: atom(r["source"]), destination_attribute: atom(r["destination"]),
        public?: Map.get(r, "public", true), read_action: atom(r["read_action"]),
        authorize_read_with: atom(r["authorize_read_with"]), allow_forbidden_field?: r["allow_forbidden_field"],
        define_attribute?: if(r["type"] == "belongs_to", do: false),
        through: r["through"] && module(w, r["through"]),
        source_attribute_on_join_resource: atom(r["join_source"]),
        destination_attribute_on_join_resource: atom(r["join_destination"])
      ]
      |> Enum.reject(fn {_, v} -> is_nil(v) end)
      |> Enum.map(fn {k, v} -> {k, [], [v]} end)
    {atom(r["type"]), [], args ++ [[do: block(opts ++ filter)]]}
  end

  defp calculation(c, w) do
    implementation = if c["expr"], do: quoted_expr(c["expr"], w), else: {Diff.Upper, field: atom(c["upper"])}
    args = Enum.map(c["args"] || [], &argument(&1, w))
    opts = option(:public?, Map.get(c, "public", true)) ++ option(:authorize?, c["authorize"])
    {:calculate, [], [atom(c["name"]), type(c["type"]), implementation, [do: block(opts ++ args)]]}
  end
  defp argument(a, w) do
    entity(:argument, [atom(a["name"]), type(a["type"])], allow_nil?: a["allow_nil"], default: Macro.escape(value(a["default"], w)))
  end
  defp aggregate(a, w) do
    filter = if a["filter"], do: [{:filter, [], [quoted_expr(a["filter"], w)]}], else: []
    sort = if a["sort"], do: [{:sort, [], [Enum.map(a["sort"], fn [f, d] -> {atom(f), atom(d)} end)]}], else: []
    opts = option(:public?, Map.get(a, "public", true)) ++ option(:authorize?, a["authorize"]) ++ option(:read_action, atom(a["read_action"]))
    args = [atom(a["name"]), atoms(a["path"])] ++ if(a["field"], do: [atom(a["field"])], else: [])
    {atom(a["kind"]), [], args ++ [[do: block(opts ++ filter ++ sort)]]}
  end

  defp action(%{"type" => "defaults"} = a, _), do: {:defaults, [], [Enum.map(a["v"], &default_action/1)]}
  defp action(a, w) do
    body =
      Enum.flat_map(~w(public? primary? transaction? require_atomic? upsert? allow_post_action_authorization? skip_global_validations? get?), fn name ->
        option(atom(name), a[name])
      end) ++
        option(:accept, a["accept"] && atoms(a["accept"])) ++
        option(:multitenancy, atom(a["multitenancy"])) ++
        Enum.map(a["args"] || [], &argument(&1, w)) ++
        Enum.map(a["changes"] || [], &change(&1, w)) ++
        if(a["filter"], do: [{:filter, [], [quoted_expr(a["filter"], w)]}], else: []) ++
        if(a["prepare"], do: [{:prepare, [], [{:build, [], [prepare(a["prepare"], w)]}]}], else: []) ++
        if(a["pagination"], do: [{:pagination, [], [Enum.map(a["pagination"], fn {k, v} -> {atom(k), v} end)]}], else: []) ++
        if(a["manual"], do: [{:manual, [], [manual(a["type"])]}], else: []) ++
        case a["run"] do
          nil -> []
          %{"records" => as, "load" => load} -> [{:run, [], [{Diff.RunRecords, as: atom(as), load: atoms(load)}]}]
          argument -> [{:run, [], [{Diff.RunAction, argument: atom(argument)}]}]
        end ++
        case a["run"] do
          %{"records" => "map"} ->
            struct = [type: :struct, constraints: [instance_of: module(w, a["of"])]]
            all = [type: {:array, :struct}, constraints: [items: [instance_of: module(w, a["of"])]]]
            option(:constraints, [fields: [first: struct, all: all]])
          %{"records" => "one"} -> option(:constraints, [instance_of: module(w, a["of"])])
          %{"records" => "many"} -> option(:constraints, [items: [instance_of: module(w, a["of"])]])
          _ -> []
        end
    returns =
      case a["run"] do
        %{"records" => "one"} -> :struct
        %{"records" => "many"} -> {:array, :struct}
        %{"records" => "map"} -> :map
        _ -> :string
      end
    args = [atom(a["name"])] ++ if(a["type"] == "action", do: [returns], else: [])
    {atom(a["type"]), [], args ++ [[do: block(body)]]}
  end
  defp manual("read"), do: Diff.ManualRead
  defp manual("create"), do: Diff.ManualCreate
  defp manual("update"), do: Diff.ManualUpdate
  defp manual("destroy"), do: Diff.ManualDestroy
  defp default_action([type, accept]), do: {atom(type), atoms(accept)}
  defp default_action(type), do: atom(type)

  defp prepare(json, w) do
    Enum.map(json, fn
      {"sort", sort} -> {:sort, Enum.map(sort, fn [f, d] -> {atom(f), atom(d)} end)}
      {"filter", filter} -> {:filter, quoted_expr(filter, w)}
      {"load", load} -> {:load, atoms(load)}
      {"limit", limit} -> {:limit, limit}
    end)
  end

  defp change([kind | args], w) do
    call =
      case {kind, args} do
        {"set_attribute", [name, value]} -> {:set_attribute, [], [atom(name), Macro.escape(value(value, w))]}
        {"set_from_arg", [name, arg]} -> {:set_attribute, [], [atom(name), {:arg, [], [atom(arg)]}]}
        {"atomic_update", [name, expr]} -> {:atomic_update, [], [atom(name), quoted_expr(expr, w)]}
        {"relate_actor", [name, opts]} -> {:relate_actor, [], [atom(name), Enum.map(opts, fn {k, v} -> {atom(k), v} end)]}
        {"manage", [arg, name, type]} -> {:manage_relationship, [], [atom(arg), atom(name), [type: atom(type)]]}
        {"manage", [arg, name, type, opts]} ->
          {:manage_relationship, [], [atom(arg), atom(name), [type: atom(type)] ++ Enum.map(opts, fn {k, v} -> {atom(k), v} end)]}
        {"filter", [expr]} -> {:filter, [], [quoted_expr(expr, w)]}
        {"before_transaction", []} -> {:before_transaction, [], [quote(do: fn changeset, _ -> changeset end)]}
        {"load", [names]} -> {:load, [], [atoms(names)]}
      end
    {:change, [], [call]}
  end

  defp section(_, []), do: []
  defp section(name, items), do: [{name, [], [[do: block(items)]]}]

  defp authorizers(%{"authorizers" => names}, _) do
    Enum.map(names, &%{"policies" => Ash.Policy.Authorizer, "first" => Diff.First, "second" => Diff.Second}[&1])
  end
  defp authorizers(r, _), do: if(Map.get(r, "authorizer", true), do: [Ash.Policy.Authorizer], else: [])

  # What the other authorizers of a resource do.
  defp scripts(r, w) do
    for {name, script} <- r["scripts"] || %{} do
      strict = Map.new(script["strict"] || %{}, fn
        {type, [kind, expr]} -> {type, [kind, expr(expr, w)]}
        {type, kind} -> {type, kind}
      end)
      alter = case script["alter_filter"] do
        expr when is_list(expr) -> expr(expr, w)
        other -> other
      end
      authorizer = %{"first" => Diff.First, "second" => Diff.Second}[name]
      script = Map.merge(script, %{"strict" => strict, "alter_filter" => alter})
      :persistent_term.put({Diff.Scripted, module(w, r["name"]), authorizer}, script)
    end
  end

  defp identities(r) do
    section(:identities, Enum.map(r["identities"] || [], fn [name, keys] -> {:identity, [], [atom(name), atoms(keys)]} end))
  end
  defp interfaces(r) do
    section(:code_interface, Enum.map(r["interfaces"] || [], fn i ->
      {:define, [], [atom(i["name"]), Enum.reject([action: atom(i["action"]), get_by: i["get_by"] && atoms(i["get_by"]), args: i["args"] && atoms(i["args"]), get?: i["get?"]], fn {_, v} -> is_nil(v) end)]}
    end))
  end

  def resource(%{"embedded" => true} = r, w) do
    body =
      [quote do
        use Ash.Resource, data_layer: :embedded, authorizers: [Ash.Policy.Authorizer]
      end] ++
        section(:attributes, Enum.map(r["attributes"], &attribute(&1, w))) ++
        section(:calculations, Enum.map(r["calculations"] || [], &calculation(&1, w))) ++
        section(:actions, Enum.map(r["actions"], &action(&1, w))) ++
        policies_section(r, w) ++
        section(:field_policies, option(:private_fields, atom(r["private_fields"])) ++ Enum.map(r["field_policies"] || [], &field_policy(&1, w)))
    Module.create(module(w, r["name"]), block(body), Macro.Env.location(__ENV__))
  end
  def resource(r, w) do
    scripts(r, w)
    mnesia? = r["layer"] == "mnesia"
    ets = [private?: true] ++ if(r["transactions"], do: [transaction_group: atom(w["name"])], else: [])
    tenancy =
      case r["multitenancy"] do
        nil -> []
        t -> option(:strategy, atom(t["strategy"])) ++ option(:attribute, atom(t["attribute"])) ++ option(:global?, t["global"])
      end
    field_policies =
      option(:private_fields, atom(r["private_fields"])) ++ Enum.map(r["field_policies"] || [], &field_policy(&1, w))
    body =
      [quote do
        use Ash.Resource,
          domain: unquote(module(w, "Domain")),
          data_layer: unquote(if mnesia?, do: Ash.DataLayer.Mnesia, else: Ash.DataLayer.Ets),
          authorizers: unquote(authorizers(r, w)),
          validate_domain_inclusion?: false
      end] ++
        if(mnesia?,
          do: section(:mnesia, option(:table, atom(w["name"] <> r["name"]))),
          else: section(:ets, Enum.map(ets, fn {k, v} -> {k, [], [v]} end))) ++
        if(r["temporal"], do: section(:temporal, option(:attribute, atom(r["temporal"]))), else: []) ++
        identities(r) ++ interfaces(r) ++
        section(:resource, option(:short_name, atom(r["short_name"])) ++
          if(r["base_filter"], do: [{:base_filter, [], [quoted_expr(r["base_filter"], w)]}], else: [])) ++
        section(:multitenancy, tenancy) ++
        section(:attributes, Enum.map(r["attributes"], &attribute(&1, w))) ++
        section(:relationships, Enum.map(r["relationships"] || [], &relationship(&1, w))) ++
        section(:calculations, Enum.map(r["calculations"] || [], &calculation(&1, w))) ++
        section(:aggregates, Enum.map(r["aggregates"] || [], &aggregate(&1, w))) ++
        section(:actions, Enum.map(r["actions"], &action(&1, w))) ++
        policies_section(r, w) ++
        section(:field_policies, field_policies)
    Module.create(module(w, r["name"]), block(body), Macro.Env.location(__ENV__))
  end

  def domain(w) do
    d = w["domain"] || %{}
    resources = Enum.map(w["resources"], &{:resource, [], [module(w, &1["name"])]})
    authorization = option(:authorize, atom(d["authorize"])) ++ option(:require_actor?, d["require_actor"])
    body =
      [quote do
        use Ash.Domain,
          extensions: unquote(if d["policies"], do: [Ash.Policy.Authorizer], else: []),
          validate_config_inclusion?: false
      end] ++
        section(:authorization, authorization) ++
        section(:resources, resources) ++ policies_section(d, w)
    Module.create(module(w, "Domain"), block(body), Macro.Env.location(__ENV__))
  end

  def build(w) do
    Enum.each((w["embedded"] || []) ++ w["resources"], &resource(&1, w))
    domain(w)
    if mnesia?(w), do: Ash.DataLayer.Mnesia.start(module(w, "Domain"))
  end
  defp mnesia?(w), do: Enum.any?(w["resources"], &(&1["layer"] == "mnesia"))
  def finish(w) do
    for %{"layer" => "mnesia"} = r <- w["resources"], do: :mnesia.delete_table(atom(w["name"] <> r["name"]))
  end

  # ------------------------------------------------------------------------------------- Data

  def reset(w) do
    for %{"layer" => "mnesia"} = r <- w["resources"], do: :mnesia.clear_table(atom(w["name"] <> r["name"]))
    for r <- w["resources"], r["layer"] != "mnesia", tenant <- [nil | w["tenants"] || []] do
      Ash.DataLayer.Ets.stop(module(w, r["name"]), tenant)
    end
    for r <- w["resources"], seed <- w["seeds"][r["name"]] || [] do
      values = seed |> Map.delete("tenant") |> Map.new(fn {k, v} -> {atom(k), value(v, w)} end)
      Ash.Seed.seed!(module(w, r["name"]), values, tenant: seed["tenant"])
    end
  end
  defp first_day(%{"valid_at" => %{"period" => [%{"at" => day}, _]}}), do: day
  defp first_day(_), do: ""
  # Everything that is stored, without the filters of the resource.
  def dump(w) do
    for r <- w["resources"], into: %{} do
      module = module(w, r["name"])
      context? = get_in(r, ["multitenancy", "strategy"]) == "context"
      rows =
        for tenant <- if(context?, do: w["tenants"], else: [nil]) do
          query = Ash.DataLayer.resource_to_query(module, module(w, "Domain"))
          {:ok, query} = if context?, do: Ash.DataLayer.set_tenant(module, query, tenant), else: {:ok, query}
          {:ok, rows} = Ash.DataLayer.run_query(query, module)
          Enum.map(rows, &Diff.Results.record(&1, tenant))
        end
      {r["name"], rows |> List.flatten() |> Enum.sort_by(&[&1["tenant"], Enum.map(~w(id post_id tag_id), fn key -> inspect(&1["v"][key]) end), first_day(&1["v"])])}
    end
  end
end

defmodule Diff.Results do
  # ------------------------------------------------------------------------------------ Values

  def value(value) when is_nil(value) or is_boolean(value) or is_integer(value) or is_binary(value), do: value
  def value(value) when is_float(value), do: %{"f" => to_string(value)}
  def value(value) when is_atom(value), do: %{"a" => atom(value)}
  def value(%Decimal{} = value), do: %{"d" => value |> Decimal.normalize() |> Decimal.to_string(:normal)}
  def value(%Ash.NotLoaded{type: type}), do: %{"nl" => to_string(type)}
  def value(%Ash.ForbiddenField{field: field, type: type}), do: %{"ff" => inspect(field), "t" => to_string(type)}
  def value(%page{results: results} = p) when page in [Ash.Page.Offset, Ash.Page.Keyset] do
    %{"page" => Enum.map(results, &value/1), "more" => p.more?, "limit" => p.limit, "count" => p.count}
  end
  def value(%Ash.Range{lower: lower, upper: upper}), do: %{"period" => Enum.map([lower, upper], &if(&1 != :unbound, do: value(&1)))}
  # The time of the test is not the same on both sides.
  def value(%DateTime{} = at), do: %{"at" => if(at.year > 2024, do: "now", else: Date.to_iso8601(at))}
  def value(%struct{} = value) do
    if Ash.Resource.Info.resource?(struct), do: record(value), else: %{"x" => inspect(value)}
  end
  def value(value) when is_list(value), do: Enum.map(value, &value/1)
  def value(value) when is_map(value) do
    %{"m" => value |> Enum.map(fn {k, v} -> [key(k), value(v)] end) |> Enum.sort()}
  end
  def value(value) when is_tuple(value), do: %{"t" => value |> Tuple.to_list() |> Enum.map(&value/1)}
  def value(value), do: %{"x" => inspect(value)}

  defp key(key) when is_atom(key), do: atom(key)
  defp key(key), do: inspect(key)
  defp atom(atom) do
    case inspect(atom) do
      ":" <> name -> name
      name -> name
    end
  end

  # Fields that are not loaded are left out.
  def record(%resource{} = record, tenant \\ nil) do
    names =
      Enum.map(Ash.Resource.Info.fields(resource, [:attributes, :calculations, :aggregates, :relationships]), & &1.name)
    fields =
      for name <- names, not match?(%Ash.NotLoaded{}, Map.get(record, name)), into: %{}, do: {to_string(name), value(Map.get(record, name))}
    %{"r" => resource |> Module.split() |> List.last(), "v" => fields}
    |> put("calcs", extra(record.calculations))
    |> put("aggs", extra(record.aggregates))
    |> put("tenant", tenant)
  end
  defp extra(values), do: Map.new(values || %{}, fn {k, v} -> {key(k), value(v)} end)
  defp put(map, _, value) when value in [nil, %{}], do: map
  defp put(map, key, value), do: Map.put(map, key, value)

  # ------------------------------------------------------------------------------------ Errors

  def error(error) do
    class = Ash.Error.to_error_class(error)
    %{"class" => to_string(class.class), "errors" => class |> leaves() |> Enum.map(&leaf/1)}
  end
  defp leaves(%{errors: errors} = error) when is_list(errors) do
    if function_exported?(error.__struct__, :error_class?, 0) and error.__struct__.error_class?(),
      do: Enum.flat_map(errors, &leaves/1),
      else: [error]
  end
  defp leaves(error), do: [error]
  defp leaf(error) do
    message = plain(Exception.message(error))
    %{"k" => inspect(error.__struct__), "msg" => message}
    |> put("field", Map.get(error, :field) && inspect(Map.get(error, :field)))
    |> put("path", if(Map.get(error, :path) in [nil, []], do: nil, else: inspect(error.path)))
    |> put("report", report(error, message))
  end
  def plain(text), do: String.replace(text, ~r/\e\[\d+m/, "")
  # The message has the report as well, if the configuration allows that.
  defp report(%Ash.Error.Forbidden.Policy{} = error, message) do
    if message =~ plain(Ash.Error.Forbidden.Policy.report(error, help_text?: false)),
      do: nil,
      else: plain(Ash.Error.Forbidden.Policy.report(error))
  end
  defp report(_, _), do: nil

  def message_context(subject, context) do
    "#{inspect(subject.__struct__)} #{inspect(context.resource)} #{context.action.name} #{inspect(is_nil(context.actor))} #{inspect(context.domain)}"
  end
end

defmodule Diff.Run do
  import Diff.Build, only: [atom: 1, atoms: 1, value: 2, module: 2, expr: 2, record: 3, record: 4]
  import Diff.Results, only: [error: 1]

  # ---------------------------------------------------------------------------------- Requests

  # The result of a request, with the resources that it changed.
  def request(json, w, initial) do
    if json["fresh"], do: Diff.Build.reset(w)
    if w["config"]["logs"], do: Process.put(:diff_logs, [])
    if w["events"], do: Process.put(:diff_events, [])
    result =
      try do
        run(json["op"], json, w)
      rescue
        error ->
          if :persistent_term.get(:diff_trace, false), do: IO.puts(Exception.format(:error, error, __STACKTRACE__))
          %{"raise" => error(error)}
      catch
        kind, reason -> %{"raise" => inspect({kind, reason})}
      end
    logs = Process.delete(:diff_logs)
    result = if logs, do: Map.put(result, "logs", Enum.reverse(logs)), else: result
    events = Process.delete(:diff_events)
    result = if events, do: Map.put(result, "events", Enum.reverse(events)), else: result
    if json["fresh"] do
      stored = w |> Diff.Build.dump() |> Map.reject(fn {name, records} -> initial[name] == records end)
      Diff.Build.reset(w)
      Map.put(result, "stored", stored)
    else
      result
    end
  end

  defp actor(json, w), do: value(json["actor"], w)
  defp scope(json, w) do
    given = for {name, value} <- json, into: %{} do
      case name do
        "context" -> {:context, value(%{"m" => value}, w)}
        "authorize" -> {:authorize?, value}
        name -> {atom(name), value(value, w)}
      end
    end
    %Diff.Scope{given: given}
  end
  # With a scope, there are only the options that the request gives as well.
  defp common(json, w) do
    given? = &(is_nil(json["scope"]) or Map.has_key?(json, &1))
    if(given?.("actor"), do: [actor: actor(json, w)], else: []) ++
      if(given?.("tenant"), do: [tenant: json["tenant"]], else: []) ++
      if(json["context"], do: [context: value(%{"m" => json["context"]}, w)], else: []) ++
      if(Map.has_key?(json, "authorize"), do: [authorize?: json["authorize"]], else: []) ++
      if(json["as_of"], do: [as_of: Diff.Build.at(json["as_of"])], else: []) ++
      if(json["scope"], do: [scope: scope(json["scope"], w)], else: [])
  end
  # The options for running something that was built before, which knows them already.
  defp again(%{"built" => true}, _), do: []
  defp again(json, w), do: common(json, w)
  @atom_opts ~w(authorize_with read_action authorize_query_with authorize_changeset_with maybe_is filter_with field allow_stream_with stream_with)
  @plain_opts ~w(reuse_values? lazy? strict? return_records? return_errors? stop_on_error? sorted? batch_size authorize_query? validate? pre_flight? run_queries? return_forbidden_error? filter_is atomic_upgrade? transaction uniq? include_nil? authorize_fields? upsert? short_circuit? return_destroyed? log? log_policy_breakdown? return_skipped_upsert?)
  defp opts(json, w) do
    Enum.map(json["opts"] || %{}, fn
      {name, value} when name in @atom_opts -> {atom(name), if(is_boolean(value), do: value, else: atom(value))}
      {name, value} when name in @plain_opts -> {atom(name), if(is_map(value), do: atom(value), else: value)}
      {"strategy", value} -> {:strategy, atoms(value)}
      {"page", page} -> {:page, Enum.map(page, fn {k, v} -> {atom(k), v} end)}
      {"load", load} -> {:load, loads(load, w)}
      {"select", select} -> {:select, atoms(select)}
      {"upsert_identity", name} -> {:upsert_identity, atom(name)}
      {"upsert_fields", fields} -> {:upsert_fields, atoms(fields)}
      {"upsert_condition", expr} -> {:upsert_condition, expr(expr, w)}
      {"data", [resource, ids]} -> {:data, Enum.map(ids, &record(w, resource, &1))}
    end)
  end
  defp input(json, w), do: Map.new(json || %{}, fn {k, v} -> {atom(k), value(v, w)} end)

  # A load is a name, or `[name, query or arguments]`.
  defp loads(load, w) do
    Enum.map(load, fn
      name when is_binary(name) -> atom(name)
      [name, %{"args" => args}] -> {atom(name), input(args, w)}
      [name, %{"r" => _} = query] -> {atom(name), query(query, w)}
      [name, nested] -> {atom(name), loads(nested, w)}
    end)
  end
  defp sort(sort), do: Enum.map(sort, fn [f, d] -> {atom(f), atom(d)} end)

  # A filter for `filter_input`: maps with strings as keys.
  defp filter_input(%{"a" => _} = atom, w), do: value(atom, w)
  defp filter_input(map, w) when is_map(map), do: Map.new(map, fn {k, v} -> {k, filter_input(v, w)} end)
  defp filter_input(list, w) when is_list(list), do: Enum.map(list, &filter_input(&1, w))
  defp filter_input(other, _), do: other

  defp query(json, w) do
    resource = module(w, json["r"])
    query = Ash.Query.new(resource)
    Enum.reduce(json["q"] || [], query, fn
      ["filter", expr], q -> Ash.Query.do_filter(q, expr(expr, w))
      ["filter_input", filter], q -> Ash.Query.filter_input(q, filter_input(filter, w))
      ["filter_input_expr", filter], q -> Ash.Query.filter_input(q, expr(filter, w))
      ["sort", sort], q -> Ash.Query.sort(q, sort(sort))
      ["sort_input", sort], q -> Ash.Query.sort_input(q, sort)
      ["load", load], q -> Ash.Query.load(q, loads(load, w))
      ["select", names], q -> Ash.Query.select(q, atoms(names))
      ["limit", limit], q -> Ash.Query.limit(q, limit)
      ["offset", offset], q -> Ash.Query.offset(q, offset)
      ["distinct", names], q -> Ash.Query.distinct(q, atoms(names))
      ["aggregate", name, kind, path, opts], q ->
        opts = Enum.map(opts, fn
          {"field", field} -> {:field, atom(field)}
          {"filter", filter} -> {:query, [filter: expr(filter, w)]}
          {k, v} -> {atom(k), v}
        end)
        Ash.Query.aggregate(q, atom(name), atom(kind), if(length(path) == 1, do: atom(hd(path)), else: atoms(path)), opts)
      ["calculate", name, type, expr], q -> Ash.Query.calculate(q, atom(name), atom(type), expr(expr, w))
      ["accessing_from", resource, name], q ->
        Ash.Query.set_context(q, %{accessing_from: %{source: module(w, resource), name: atom(name)}})
    end)
  end
  defp for_read(json, w) do
    query = query(json, w)
    if json["action"] do
      Ash.Query.for_read(query, atom(json["action"]), input(json["args"], w), common(json, w))
    else
      query
    end
  end

  defp run("read", json, w), do: json |> for_read(w) |> Ash.read(again(json, w) ++ opts(json, w)) |> ok()
  defp run("read_one", json, w), do: json |> for_read(w) |> Ash.read_one(again(json, w) ++ opts(json, w)) |> ok()
  defp run("get", json, w),
    do: module(w, json["r"]) |> Ash.get(json["id"], common(json, w) ++ opts(json, w)) |> ok()
  defp run("stream", json, w),
    do: json |> for_read(w) |> Ash.stream!(again(json, w) ++ opts(json, w)) |> Enum.to_list() |> then(&ok({:ok, &1}))
  defp run("load", json, w) do
    records = Enum.map(json["ids"], &record(w, json["r"], &1))
    records |> Ash.load(loads(json["load"], w), common(json, w) ++ opts(json, w)) |> ok()
  end
  defp run("calculate", json, w) do
    record = record(w, json["r"], json["id"])
    record |> Ash.calculate(atom(json["name"]), [args: input(json["args"], w)] ++ common(json, w)) |> ok()
  end
  defp run("aggregate", json, w) do
    aggregates =
      Enum.map(json["aggregates"], fn [name, kind, opts] ->
        {atom(name), atom(kind), Enum.map(opts, fn
          {"field", field} -> {:field, atom(field)}
          {"filter", filter} -> {:query, [filter: expr(filter, w)]}
          {k, v} -> {atom(k), v}
        end)}
      end)
    json |> for_read(w) |> Ash.aggregate(aggregates, again(json, w) ++ opts(json, w)) |> ok()
  end
  defp run("count", json, w), do: json |> for_read(w) |> Ash.count(again(json, w) ++ opts(json, w)) |> ok()

  defp run("create", json, w) do
    module(w, json["r"])
    |> Ash.Changeset.for_create(atom(json["action"]), input(json["input"], w), common(json, w))
    |> Ash.create(again(json, w) ++ opts(json, w))
    |> ok()
  end
  defp run("update", json, w) do
    record(w, json["r"], json["id"], json["as_of"] && Diff.Build.at(json["as_of"]))
    |> Ash.Changeset.for_update(atom(json["action"]), input(json["input"], w), common(json, w))
    |> Ash.update(again(json, w) ++ opts(json, w))
    |> ok()
  end
  defp run("destroy", json, w) do
    record(w, json["r"], json["id"], json["as_of"] && Diff.Build.at(json["as_of"]))
    |> Ash.Changeset.for_destroy(atom(json["action"]), input(json["input"], w), common(json, w))
    |> Ash.destroy(again(json, w) ++ opts(json, w))
    |> ok()
  end
  defp run("bulk_create", json, w) do
    json["inputs"] |> Enum.map(&input(&1, w))
    |> Ash.bulk_create(module(w, json["r"]), atom(json["action"]), common(json, w) ++ opts(json, w))
    |> bulk()
  end
  defp run(kind, json, w) when kind in ~w(bulk_update bulk_destroy) do
    target = if json["ids"], do: Enum.map(json["ids"], &record(w, json["r"], &1)), else: query(json, w)
    opts = common(json, w) ++ opts(json, w)
    opts = if json["ids"], do: Keyword.put(opts, :resource, module(w, json["r"])), else: opts
    fun = if kind == "bulk_update", do: &Ash.bulk_update/4, else: &Ash.bulk_destroy/4
    target |> fun.(atom(json["bulk_action"]), input(json["input"], w), opts) |> bulk()
  end
  defp run("action", json, w) do
    module(w, json["r"])
    |> Ash.ActionInput.for_action(atom(json["action"]), input(json["input"], w), common(json, w))
    |> Ash.run_action(again(json, w) ++ opts(json, w))
    |> ok()
  end

  # All pages, each from the keyset of the last record of the one before it.
  defp run("pages", json, w) do
    query = for_read(json, w)
    opts = Keyword.delete(common(json, w), :page) ++ opts(json, w)
    next = fn keyset ->
      try do
        Ash.read(query, opts ++ [page: [limit: json["limit"]] ++ if(keyset, do: [after: keyset], else: [])])
      rescue
        error -> {:error, error}
      end
    end
    pages =
      Stream.unfold(:start, fn
        :done -> nil
        keyset ->
          case next.(if(keyset != :start, do: keyset)) do
            {:ok, %{results: []}} -> nil
            {:ok, page} -> {%{"ok" => Diff.Results.value(page), "keysets" => Enum.map(page.results, &shown(&1.__metadata__[:keyset]))}, List.last(page.results).__metadata__.keyset}
            {:error, error} -> {%{"error" => error(error)}, :done}
          end
      end)
    %{"ok" => Enum.take(pages, 12)}
  end
  defp run("interface", json, w) do
    target =
      case json do
        %{"id" => id} -> [record(w, json["r"], id)]
        %{"q" => _} -> [query(json, w)]
        _ -> []
      end
    params = if json["input"], do: [input(json["input"], w)], else: []
    args = Enum.map(json["args"] || [], &value(&1, w))
    function = atom(json["function"])
    name = atom((json["ask"] || "") <> json["function"] <> if(json["ask"] == "can_" and json["question"], do: "?", else: ""))
    module = module(w, json["r"])
    if json["ask"] do
      {actor, opts} = Keyword.pop(common(json, w), :actor)
      actor = if json["scope"], do: opts[:scope], else: actor
      _ = function
      case apply(module, name, [actor] ++ target ++ args ++ params ++ [Keyword.delete(opts, :scope) ++ opts(json, w)]) do
        answer when is_boolean(answer) -> %{"ok" => answer}
        other -> can(other)
      end
    else
      apply(module, name, target ++ args ++ params ++ [common(json, w) ++ opts(json, w)]) |> ok()
    end
  end
  defp run("can", json, w), do: can(Ash.can(subject(json, w), asking(json, w), can_opts(json, w)))
  # What is left when the query that authorization returns is read without it.
  defp run("altered", json, w) do
    options = [alter_source?: true, run_queries?: false, return_forbidden_error?: true] ++ can_opts(json, w)
    case Ash.can(for_read(json, w), asking(json, w), options) do
      {:ok, true, query} -> query |> Ash.read([authorize?: false] ++ Keyword.drop(common(json, w), [:context, :authorize?])) |> ok()
      other -> can(other)
    end
  end
  defp run("can?", json, w), do: %{"ok" => Ash.can?(subject(json, w), asking(json, w), can_opts(json, w))}
  defp run("strict_check", json, w),
    do: %{"ok" => Diff.Results.value(Ash.Policy.Info.strict_check(actor(Map.merge(json["scope"] || %{}, json), w), subject(json, w), module(w, "Domain")))}
  defp run("can_see_fields", json, w) do
    Ash.can_see_fields(subject(json, w), asking(json, w), atoms(json["fields"]), can_opts(json, w)) |> ok()
  end
  defp run("chart", json, w), do: %{"ok" => Ash.Policy.Chart.Mermaid.chart(module(w, json["r"]))}
  defp run("describe", json, w), do: %{"ok" => Ash.Policy.Info.describe_resource(module(w, "Domain"), module(w, json["r"]))}

  # The scope can be given in place of the actor.
  defp asking(%{"scope" => scope} = json, w) when not is_map_key(json, "actor"), do: scope(scope, w)
  defp asking(json, w), do: actor(json, w)
  defp can_opts(json, w) do
    drop = if json["scope"] && !Map.has_key?(json, "actor"), do: [:actor, :authorize?, :scope], else: [:actor, :authorize?]
    (common(json, w) |> Keyword.drop(drop)) ++ opts(json, w)
  end

  # Without a secret, everybody can see what is in a keyset.
  defp shown(nil), do: nil
  defp shown(keyset) do
    case Base.decode64(keyset) do
      {:ok, <<"AKE1", _::binary>>} -> "encrypted"
      {:ok, json} -> json
    end
  end
  defp subject(%{"on" => "resource"} = json, w), do: module(w, json["r"])
  defp subject(%{"on" => "action"} = json, w), do: {module(w, json["r"]), atom(json["action"]), input(json["input"], w)}
  defp subject(%{"on" => "record"} = json, w), do: {record(w, json["r"], json["id"]), atom(json["action"]), input(json["input"], w)}
  defp subject(%{"on" => "query"} = json, w), do: for_read(json, w)
  defp subject(%{"on" => "changeset"} = json, w) do
    target = if json["id"], do: record(w, json["r"], json["id"]), else: module(w, json["r"])
    Ash.Changeset.for_action(target, atom(json["action"]), input(json["input"], w), common(json, w))
  end

  # The port has one answer for "it depends".
  defp can({:ok, :perhaps}), do: can({:ok, :maybe})
  defp can({:ok, answer}), do: %{"ok" => Diff.Results.value(answer)}
  defp can({:ok, answer, error}), do: %{"ok" => answer, "error" => error(error)}
  defp can({:error, error}), do: %{"error" => error(error)}
  # Which counts as true.
  defp can(:maybe), do: %{"ok" => true}
  defp ok(:ok), do: %{"ok" => %{"a" => "ok"}}
  defp ok({:ok, result}), do: %{"ok" => Diff.Results.value(result)}
  defp ok({:error, error}), do: %{"error" => error(error)}
  defp ok(%Ash.BulkResult{} = result), do: bulk(result)
  defp bulk(result) do
    %{
      "status" => to_string(result.status), "count" => result.error_count,
      # Only bulk creates can sort their records.
      "records" => result.records && result.records |> Enum.map(&Diff.Results.value/1) |> Enum.sort_by(&inspect(&1["v"]["id"])),
      "errors" => result.errors && Enum.map(result.errors, &error/1)
    }
  end
end

defmodule Diff.Case do
  def run(w) do
    for name <- ~w(show_policy_breakdowns? no_filter_static_forbidden_reads?), Map.has_key?(w["config"] || %{}, name) do
      value = w["config"][name]
      policies = Application.get_env(:ash, :policies, [])
      Application.put_env(:ash, :policies, Keyword.put(policies, String.to_atom(name), value))
    end
    logs = Enum.map(~w(log_policy_breakdowns log_successful_policy_breakdowns), &{String.to_atom(&1), (level = w["config"][&1]) && String.to_atom(level)})
    Application.put_env(:ash, :policies, Keyword.merge(Application.get_env(:ash, :policies, []), logs))
    if w["config"]["logs"], do: Logger.configure(level: :debug), else: Logger.configure(level: :none)
    Application.put_env(:ash, :keyset_signing_secret, w["config"]["secret"])
    Diff.Build.build(w)
    Diff.Build.reset(w)
    initial = Diff.Build.dump(w)
    results = Enum.map(w["requests"], &Diff.Run.request(&1, w, initial))
    Diff.Build.finish(w)
    results
  end
end
