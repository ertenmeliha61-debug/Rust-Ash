# Translates definitions in Ash's DSL into the macros of the Rust port, so that both sides are made
# from the same source. Modules that contain code, such as changes, become stubs with the same name.
defmodule ToRust do
  defmodule Unsupported do
    defexception [:message]
  end

  @impls %{
    Ash.DataLayer.Ets => "::ash::data_layer::ets::Ets",
    Ash.DataLayer.Mnesia => "::ash::data_layer::mnesia::Mnesia",
    Ash.DataLayer.Simple => "::ash::data_layer::simple::Simple",
    Ash.Policy.Authorizer => "::ash::policy::PolicyAuthorizer",
    Ash.Notifier.PubSub => "::ash::notifier::pub_sub::PubSub"
  }

  defp unsupported(what), do: raise(Unsupported, message: "unsupported: #{what}")

  # ---------------------------------------------------------------------------------- Modules

  @doc "All modules in a file: `{name, uses, body, aliases}`"
  def modules(ast), do: ast |> collect(nil, %{}) |> elem(0) |> with_imports(ast)

  # What the modules around a module import is available in it
  defp with_imports(modules, ast) do
    {_, imports} = Macro.prewalk(ast, [], fn
      {name, _, [_ | _]} = node, found when name in [:import, :require] -> {node, [node | found]}
      node, found -> {node, found}
    end)

    names = ["Ash.Expr", "Ash.Query", "Ash.Changeset"]
    imports = for {name, _, [module | _]} <- imports, Macro.to_string(module) in names, uniq: true, do: {name, [], [module]}
    tests? = Enum.any?(modules, &List.keymember?(&1.uses, ExUnit.Case, 0))
    imports = if tests?, do: [{:import, [], [ExUnit.Assertions]} | imports], else: imports
    Enum.map(modules, &Map.put(&1, :imports, imports))
  end

  defp collect({:__block__, _, nodes}, prefix, aliases) do
    Enum.reduce(nodes, {[], aliases}, fn node, {found, aliases} ->
      {more, aliases} = collect(node, prefix, aliases)
      {found ++ more, aliases}
    end)
  end

  defp collect({:alias, _, [{:__aliases__, _, _} = name]}, prefix, aliases) do
    full = resolve(name, prefix, aliases)
    {[], Map.put(aliases, last(full), full)}
  end

  defp collect({:alias, _, [{:__MODULE__, _, _}, [as: as]]}, prefix, aliases),
    do: {[], Map.put(aliases, elem(as, 2) |> hd(), prefix)}

  defp collect({:alias, _, [{:__aliases__, _, _} = name, [as: as]]}, prefix, aliases) do
    {[], Map.put(aliases, elem(as, 2) |> hd(), resolve(name, prefix, aliases))}
  end

  defp collect({:alias, _, [{{:., _, [base, :{}]}, _, names}]}, prefix, aliases) do
    base = resolve(base, prefix, aliases)

    {[],
     Enum.reduce(names, aliases, fn {:__aliases__, _, parts}, aliases ->
       full = Module.concat([base | parts])
       Map.put(aliases, last(full), full)
     end)}
  end

  defp collect({:defmodule, _, [name, [do: body]]}, prefix, aliases) do
    {:__aliases__, _, [first | rest] = parts} = name

    full =
      case first do
        {:__MODULE__, _, _} -> Module.concat([prefix | rest])
        :Elixir -> Module.concat(rest)
        _ when rest != [] and is_map_key(aliases, first) -> resolve(name, prefix, aliases)
        _ when is_nil(prefix) -> Module.concat(parts)
        _ -> Module.concat([prefix | parts])
      end

    aliases =
      if prefix && is_atom(first),
        do: Map.put(aliases, first, Module.concat([prefix, first])),
        else: aliases

    {inner, inner_aliases} = collect(body, full, aliases)
    nodes = block(body)
    uses = for {:use, _, [module | opts]} <- nodes, do: {resolve(module, full, inner_aliases), List.first(opts) || []}
    {[%{name: full, uses: uses, body: nodes, aliases: inner_aliases} | inner], aliases}
  end

  # Modules inside of `test`, `describe` and so on
  defp collect({name, _, args}, prefix, aliases) when is_atom(name) and is_list(args) do
    case List.last(args) do
      [do: body] when name in [:test, :describe, :setup] -> {elem(collect(body, prefix, aliases), 0), aliases}
      _ -> {[], aliases}
    end
  end

  defp collect(_, _, aliases), do: {[], aliases}

  def block({:__block__, _, nodes}), do: nodes
  def block(nil), do: []
  def block(node), do: [node]

  defp last(module), do: module |> Module.split() |> List.last() |> String.to_atom()

  defp resolve({:__aliases__, _, [{:__MODULE__, _, _} | rest]}, prefix, _), do: Module.concat([prefix | rest])
  defp resolve({:__aliases__, _, [:Elixir | rest]}, _, _), do: Module.concat(rest)

  defp resolve({:__aliases__, _, [first | rest]}, _, aliases) do
    case aliases do
      %{^first => full} -> Module.concat([full | rest])
      _ -> Module.concat([first | rest])
    end
  end

  defp resolve({:__MODULE__, _, _}, prefix, _), do: prefix
  defp resolve(module, _, _) when is_atom(module), do: module
  defp resolve(_, _, _), do: nil

  def kind(%{uses: uses, body: body}) do
    uses = Map.new(uses)
    behaviours = for {:@, _, [{:behaviour, _, [module]}]} <- body, do: resolve(module, nil, %{})

    Enum.find_value(
      [
        {Ash.Resource, :resource},
        {Ash.Domain, :domain},
        {Ash.Type.Enum, :enum},
        {Ash.Type.NewType, :new_type},
        {Ash.TypedStruct, :typed_struct},
        {Ash.Signals, :signals},
        {Ash.Type, :type},
        {Ash.DataLayer, :data_layer},
        {Ash.Authorizer, :authorizer}
      ],
      if(is_map_key(uses, Spark.Dsl.Fragment), do: :fragment, else: :other),
      fn {module, kind} -> if is_map_key(uses, module) or module in behaviours, do: kind end
    )
  end

  def ident(module) when is_atom(module) do
    module |> Module.split() |> Enum.join() |> String.replace(~r/[^A-Za-z0-9]/, "")
  end

  # ------------------------------------------------------------------------------- Definitions

  @doc "The Rust source of a module, or raises `Unsupported`"
  def definition(module, known, bodies, uses \\ %{}) do
    ctx = %{uses: uses, module: module.name, aliases: module.aliases, known: known, bodies: bodies, at: nil}
    opts = Enum.flat_map(module.uses, fn {_, opts} -> if is_list(opts), do: opts, else: [] end)
    body = Enum.reject(module.body, &skipped?/1)

    case kind(module) do
      :resource -> resource(ctx, opts, body)
      :domain -> domain(ctx, opts, body)
      :enum -> enum(ctx, opts, module.body)
      :new_type -> new_type(ctx, opts, module.body)
      :typed_struct -> typed_struct(ctx, module.body)
      :signals -> signals(ctx, body)
      :type -> custom_type(ctx, module.body)
      :data_layer -> data_layer(ctx, module.body)
      :authorizer ->
        if Enum.any?(functions(module.body), &(elem(&1, 0) == :protected_fields)), do: unsupported("an authorizer with protected fields")
        "support::authorizer!(#{ident(ctx.module)}, #{text(inspect(ctx.module))});\n"
      :fragment -> fragment(ctx, opts, body)
      :other -> unsupported("module #{inspect(module.name)}")
    end
  end

  defp skipped?({name, _, _}) when name in [:use, :alias, :require, :import, :@, :defmodule, :def, :defp, :defdelegate, :defimpl, :defstruct, :defmacro], do: true
  defp skipped?(nil), do: true
  defp skipped?(atom) when is_atom(atom), do: true
  defp skipped?(_), do: false

  defp header(ctx, macro, opts) do
    "#{macro}! {\n    pub #{ident(ctx.module)}, name: #{text(inspect(ctx.module))}#{opts};\n"
  end

  defp resource(ctx, opts, body) do
    if Enum.any?(functions(ctx.bodies[ctx.module]), &(elem(&1, 0) == :testing_identities)), do: unsupported("a function that turns off a verifier")

    opts =
      Enum.map(opts, fn
        {:domain, nil} -> ""
        {:domain, module} -> ", domain: #{term(module, ctx)}"
        {:data_layer, :embedded} -> ", data_layer: :embedded"
        # These sections are always available
        {:extensions, [{:__aliases__, _, _} = module]} when module |> elem(2) |> hd() == :Ash -> ""
        {name, value} when name in [:data_layer, :authorizers, :notifiers, :simple_notifiers, :extensions, :fragments] ->
          if value in [[], nil], do: "", else: ", #{name}: #{modules_list(value, name, ctx)}"
        {name, value} when name in [:validate_domain_inclusion?, :primary_read_warning?, :embed_nil_values?] ->
          ", #{name}: #{term(value, ctx)}"
        {name, _} -> unsupported("option #{name} of a resource")
      end)

    header(ctx, "resource", opts) <> sections(body, ctx) <> "}\n"
  end

  defp modules_list(list, name, ctx) when is_list(list), do: "[" <> Enum.map_join(list, ", ", &implementation_path(&1, name, ctx)) <> "]"
  defp modules_list(value, :data_layer, ctx), do: implementation_path(value, :data_layer, ctx)
  defp modules_list(value, name, ctx), do: modules_list([value], name, ctx)

  defp implementation_path(ast, name, ctx) do
    module = resolve(ast, ctx.module, ctx.aliases)

    case @impls do
      %{^module => path} -> path
      _ when name in [:data_layer, :authorizers, :fragments] and is_map_key(ctx.known, module) -> ident(module)
      _ when name in [:notifiers, :simple_notifiers] -> "(support::NamedNotifier(#{text(inspect(module))}))"
      _ -> unsupported("#{name} #{inspect(module)}")
    end
  end

  defp domain(ctx, opts, body) do
    opts =
      Enum.map(opts, fn
        {:validate_config_inclusion?, value} -> ", validate_config_inclusion?: #{term(value, ctx)}"
        {:extensions, []} -> ""
        {:otp_app, _} -> ""
        {:extensions, [ast]} ->
          if resolve(ast, ctx.module, ctx.aliases) == Ash.Policy.Authorizer,
            do: ", authorizers: [#{@impls[Ash.Policy.Authorizer]}]",
            else: unsupported("extension of a domain")
        {:fragments, list} -> ", fragments: #{modules_list(list, :fragments, ctx)}"
        {name, _} -> unsupported("option #{name} of a domain")
      end)

    header(ctx, "domain", opts) <> sections(body, ctx) <> "}\n"
  end

  defp enum(ctx, opts, _) do
    values = opts[:values] || unsupported("enum without values")

    values =
      Enum.map_join(values, ", ", fn
        {name, value} when is_atom(name) -> "#{atom_key(name)}: #{term(value, ctx)}"
        {name, value} -> "#{inspect(name)}: #{term(value, ctx)}"
        name when is_binary(name) -> inspect(name)
        name -> term(name, ctx)
      end)

    header(ctx, "enum_type", "") |> String.trim_trailing(";\n") |> Kernel.<>(" { #{values} }\n}\n")
  end

  defp new_type(ctx, opts, body) do
    # What the functions do does not matter for definitions, except for constraints
    if Enum.any?(functions(body), fn {name, _, _} -> name in [:constraints, :init, :storage_stability] end), do: unsupported("new type with its own constraints")
    opts = Enum.map(opts, fn {name, value} -> ", #{name}: #{value(name, value, ctx)}" end)
    header(ctx, "new_type", opts) |> String.trim_trailing(";\n") |> Kernel.<>("\n}\n")
  end

  # `{name, arguments, rest}` of the functions that a module defines
  defp functions(body) do
    for {:def, _, [head | rest]} <- body do
      {name, _, args} = with {:when, _, [head, _]} <- head, do: head
      {name, args, rest}
    end
  end

  # A data layer that supports the same, and can do nothing. The names of features are those of Rust.
  defp data_layer(ctx, body) do
    clauses =
      for {:def, _, [head, [do: result]]} <- body, {:can?, _, [_, feature]} <- [with({:when, _, [head, _]} <- head, do: head)] do
        names =
          case {feature, head} do
            {_, {:when, _, [_, {:in, _, [_, list]}]}} -> Enum.map(list, &feature/1)
            {{name, _, context}, _} when is_atom(name) and is_atom(context) -> []
            {feature, _} -> [feature(feature)]
          end

        supported = if is_boolean(result), do: "Some(#{result})", else: "None"
        "(&[#{Enum.map_join(names, ", ", &text/1)}], #{supported})"
      end

    if clauses == [], do: unsupported("a data layer that does not say what it can do")
    "support::data_layer!(#{ident(ctx.module)}, #{text(inspect(ctx.module))}, [#{Enum.join(clauses, ", ")}]);\n"
  end

  @features %{filter_expr: "NestedExpressions Filter", atomic: "Atomic", sort: "SortType", bulk_create: "BulkCreate"}
  defp feature({:atomic, type}), do: "Atomic" <> Macro.camelize(to_string(type))
  defp feature({:filter_expr, _}), do: "FilterExpr"
  defp feature({name, _}) when is_map_key(@features, name), do: @features[name]
  defp feature({name, _}), do: Macro.camelize(to_string(name))
  defp feature(name) when is_atom(name), do: Macro.camelize(to_string(name))

  defp fragment(ctx, opts, body) do
    of = resolve(opts[:of], ctx.module, ctx.aliases)
    macro = if of == Ash.Domain, do: "domain_fragment", else: "resource_fragment"
    # Interfaces need to know what the fragment belongs to
    user =
      Enum.find_value(ctx.uses, fn {module, uses} ->
        fragments = for {_, opts} <- uses, is_list(opts), ast <- List.wrap(opts[:fragments]), do: resolve(ast, module, ctx.aliases)
        if ctx.module in fragments, do: module
      end)

    header(ctx, macro, if(user, do: ", of: #{ident(user)}", else: "")) |> String.replace(", name: #{text(inspect(ctx.module))}", "") |> Kernel.<>(sections(body, ctx) <> "}\n")
  end

  # Types with nothing but casts, which keep the value here
  @irrelevant ~w(matches_type? composite? composite_types acts_as cast_input_array apply_constraints_array cast_from_embedded
    dump_to_embedded operator_overloads evaluate_operator operator_expression equal? generator coerce)a
  @casts ~w(storage_type cast_input cast_stored dump_to_native apply_constraints)a
  defp custom_type(ctx, body) do
    functions = functions(body)
    other = Enum.reject(functions, &(elem(&1, 0) in (@casts ++ @irrelevant ++ [:constraints])))
    if other != [], do: unsupported("type with #{inspect(Enum.uniq(Enum.map(other, &elem(&1, 0))))}")

    storage =
      case List.keyfind(functions, :storage_type, 0) do
        {_, _, [[do: storage]]} when is_atom(storage) -> storage |> to_string() |> Macro.camelize()
        _ -> unsupported("storage type")
      end

    constraints =
      case List.keyfind(functions, :constraints, 0) do
        nil -> ""
        {_, _, [[do: {:@, _, [{name, _, _}]}]]} -> for({:@, _, [{^name, _, [value]}]} <- body, do: value) |> hd() |> specs(ctx)
        {_, _, [[do: list]]} -> specs(list, ctx)
      end

    "support::custom_type!(#{ident(ctx.module)}, #{text(inspect(ctx.module))}, #{storage}#{constraints});\n"
  end

  # The constraints of a type
  defp specs(list, ctx) when is_list(list) do
    specs =
      for {name, opts} <- list do
        kind =
          case opts[:type] do
            :string -> "String"
            :boolean -> "Bool"
            :pos_integer -> "PosInteger"
            {:in, values} -> "OneOf(::std::vec![#{Enum.map_join(values, ", ", &rust(&1, ctx))}])"
            other -> unsupported("constraint #{inspect(other)}")
          end

        spec = "::ash::types::ConstraintSpec::new(#{text(to_string(name))}, ::ash::types::ConstraintKind::#{kind}, #{text(opts[:doc] || "")})"
        spec = if opts[:default] != nil, do: spec <> ".default(#{rust(opts[:default], ctx)})", else: spec
        if opts[:required], do: spec <> ".required()", else: spec
      end

    ", [#{Enum.join(specs, ", ")}]"
  end

  defp specs(other, _), do: unsupported("constraints #{Macro.to_string(other)}")

  defp typed_struct(ctx, body) do
    if Enum.any?(body, &match?({:def, _, _}, &1)), do: unsupported("typed struct with functions")

    fields =
      Enum.find_value(body, [], fn
        {:typed_struct, _, [[do: body]]} -> block(body)
        _ -> nil
      end)

    header(ctx, "typed_struct", "") |> String.trim_trailing(";\n") |> Kernel.<>(" {\n#{entries(fields, ctx, 2)}    }\n}\n")
  end

  defp signals(ctx, body) do
    body = Enum.flat_map(body, fn {:signals, _, [[do: body]]} -> block(body); other -> [other] end)
    header(ctx, "signals", "") |> String.trim_trailing(";\n") |> Kernel.<>(" {\n#{entries(body, ctx, 2)}    }\n}\n")
  end

  # ------------------------------------------------------------------------------------ Entries

  defp sections(body, ctx) do
    # A section can be given twice
    body =
      body
      |> Enum.reduce([], fn
        {name, meta, [[do: more]]} = node, found ->
          case List.keyfind(found, name, 0) do
            {_, _, [[do: before]]} ->
              List.keyreplace(found, name, 0, {name, meta, [[do: {:__block__, [], block(before) ++ block(more)}]]})
            nil -> found ++ [node]
          end

        node, found ->
          found ++ [node]
      end)

    Enum.map_join(body, "", fn
      {name, _, [[do: body]]} -> "    #{name} {\n#{entries(body |> block() |> last_accept(), %{ctx | at: [name]}, 2)}    }\n"
      {name, _, _} -> unsupported("section #{inspect(name)}")
      other -> unsupported("section #{Macro.to_string(other)}")
    end)
  end

  # The last value of an option counts
  defp last_accept(entries) do
    last = entries |> Enum.filter(&match?({:default_accept, _, _}, &1)) |> List.last()
    Enum.reject(entries, &(match?({:default_accept, _, _}, &1) and &1 != last))
  end

  defp actions(body), do: Enum.flat_map(body || [], fn {:actions, _, [[do: body]]} -> block(body); _ -> [] end)

  defp entries(nodes, ctx, depth) do
    Enum.map_join(nodes, "", fn node -> String.duplicate("    ", depth) <> entry(node, ctx, depth) <> "\n" end)
  end

  # The change `filter/1`, without `change` in front of it: nothing uses the result
  defp entry({:filter, _, [_]}, %{at: [action | _]}, _) when action in [:create, :update, :destroy], do: ""

  # The macros of domains do not see the actions of resources
  defp entry({:define, meta, [name | rest]}, %{at: [:resource, :resources | _]} = ctx, depth) when not is_map_key(ctx, :typed) do
    {opts, others} = Enum.split_with(rest, &Keyword.keyword?/1)
    opts = Enum.concat(opts)
    action = opts[:action] || Enum.find_value(block(opts[:do]), name, &with({:action, _, [action | _]} <- &1, do: action, else: (_ -> nil)))
    types = for {type, _, [^action | _]} <- actions(ctx.bodies[ctx.resource]), type in [:create, :read, :update, :destroy, :action], do: type
    opts = if types == [] or opts[:type], do: opts, else: Keyword.put(opts, :type, hd(types))
    {body, opts} = Keyword.pop(opts, :do)
    # `do` comes last
    opts = if body, do: opts ++ [do: body], else: opts
    entry({:define, meta, [name | others] ++ if(opts == [], do: [], else: [opts])}, Map.put(ctx, :typed, true), depth)
  end

  defp entry({name, _, args}, ctx, depth) when is_atom(name) do
    if name in [:if, :for, :unless, :unquote, :@, :=, :require, :import, :case], do: unsupported("#{name} in a definition")
    args = args || []
    ctx = %{ctx | at: [name | ctx.at || []]} |> Map.delete(:typed)
    ctx = if name == :resource, do: Map.put(ctx, :resource, resolve(hd(args), ctx.module, ctx.aliases)), else: ctx

    {args, body} =
      case Enum.split(args, -1) do
        {args, [[do: body]]} -> {args, block(body)}
        {init, [last]} when is_list(last) ->
          case Keyword.keyword?(last) && Keyword.pop(last, :do) do
            {body, rest} when not is_nil(body) and body != false -> {init ++ [rest], block(body)}
            _ -> {args, nil}
          end
        _ -> {args, nil}
      end

    {positional, options} =
      case Enum.split(args, -1) do
        {init, [last]} when is_list(last) and last != [] ->
          if Keyword.keyword?(last) and options?(name, init), do: {init, last}, else: {args, []}
        _ -> {args, []}
      end

    positional = Enum.with_index(positional) |> Enum.map(fn {arg, index} -> argument(name, index, arg, ctx) end)
    options = Enum.map(options, fn {key, value} -> "#{key}: #{value(key, value, ctx)}" end)
    args = Enum.join(positional ++ options, ", ")
    # `expression` options and entities look the same in a block, and are told apart by the macro
    body =
      cond do
        is_nil(body) -> ""
        body == [] -> " {}"
        true -> " {\n" <> entries(body, ctx, depth + 1) <> String.duplicate("    ", depth) <> "}"
      end

    case args do
      "" when body == "" -> "#{name}()"
      "" -> "#{name}#{body}"
      _ -> "#{name} #{args}#{body}"
    end
  end

  defp entry(other, _, _), do: unsupported("entry #{Macro.to_string(other)}")

  # Entities have positional arguments. Everything else is an option, whose value can be a list.
  @bare ~w(pagination timestamps transform)a
  @without_options ~w(defaults default_accept filter base_filter accept sort default_sort load constraints where
    default_context args get_by get_by_identity exclude_inputs custom_inputs allow_nil_input require_attributes values
    fields inputs hide_inspect_fields show_inspect_fields upsert_fields default update_default read_action_arguments
    relationship_context temporal_keys through except field_names touches_resources action_select notifiers
    skip_unknown_inputs returns stable_sort default_options functions on types)a
  defp options?(name, []), do: name in @bare
  defp options?(:on, [_, _]), do: true
  defp options?(name, _), do: name not in @without_options

  defp argument(name, index, arg, ctx) do
    case {name, index} do
      {name, 0} when name in [:change, :validate, :prepare] -> implementation(arg, name, ctx)
      {:run, 0} -> run(arg, ctx)
      {:calculate, 2} -> calculation(arg, ctx)
      {:calculation, 0} -> calculation(arg, ctx)
      {:manual, 0} -> manual(arg, ctx)
      {:implementation, 0} -> stub("aggregate", arg, ctx)
      {name, 0} when name in [:authorize_if, :authorize_unless, :forbid_if, :forbid_unless, :policy, :bypass, :policy_group, :condition] -> checks(arg, ctx)
      {name, 1} when name in [:field_policy, :field_policy_bypass] -> checks(arg, ctx)
      {name, 1} when name in [:attribute, :argument, :metadata, :calculate, :field, :action, :custom_input] -> type(arg, ctx)
      {:custom, 2} -> type(arg, ctx)
      {name, 1} when name in [:has_many, :has_one, :belongs_to, :many_to_many] -> term(arg, ctx)
      {:join_filter, 1} -> filter(arg, ctx)
      {:namespace, 0} when elem(arg, 0) == :__aliases__ -> arg |> elem(2) |> Enum.join("::")
      {_, 0} -> value(name, arg, %{ctx | at: tl(ctx.at)})
      _ -> term(arg, ctx)
    end
  end

  # The value of an option
  defp value(name, arg, ctx) do
    parent = List.first(ctx.at || [])
    ctx = %{ctx | at: [name | ctx.at || []]}

    case name do
      name when name in [:type, :subtype_of, :returns, :attribute_type, :inner_type] -> type(arg, ctx)
      :constraints -> constraints(arg, ctx)
      name when name in [:filter, :base_filter] -> filter(arg, ctx)
      :where -> if parent == :identity, do: filter(arg, ctx), else: validations(arg, ctx)
      :manual -> manual(arg, ctx)
      :run -> run(arg, ctx)
      :calculation when parent == :calculate -> calculation(arg, ctx)
      :implementation -> stub("aggregate", arg, ctx)
      :condition -> checks(arg, ctx)
      :notifiers -> modules_list(arg, :notifiers, ctx)
      :namespace when is_tuple(arg) -> arg |> elem(2) |> Enum.join("::")
      :default_options when is_tuple(arg) -> "|| ::ash::Opts::default()"
      :module -> "(support::Broker)"
      name when name in [:default, :update_default, :parse_attribute, :tenant_from_attribute, :error_handler, :modify_query, :allow, :error_message, :transform, :transaction_group, :using] -> function_or_term(arg, name, ctx)
      _ -> term(arg, ctx)
    end
  end

  # --------------------------------------------------------------------------- Implementations

  defp implementation({:fn, _, _}, kind, _), do: closure(kind)
  defp implementation({:&, _, [{:/, _, [_, _]}]}, kind, _), do: closure(kind)
  defp implementation({:expr, _, _} = expr, _, ctx), do: term(expr, ctx)
  defp implementation({{:., _, _}, _, _} = call, _, _), do: unsupported("call #{Macro.to_string(call)}")
  defp implementation({:__aliases__, _, _} = module, kind, ctx), do: stub(kind, module, ctx)
  defp implementation({{:__aliases__, _, _}, _} = module, kind, ctx), do: stub(kind, module, ctx)
  defp implementation({:{}, _, _} = tuple, _, _), do: unsupported("implementation #{Macro.to_string(tuple)}")

  defp implementation({name, _, args}, kind, ctx) when is_atom(name) do
    args = args || []
    ctx = %{ctx | at: [name | ctx.at]}

    args =
      Enum.map_join(args, ", ", fn
        {:fn, _, _} -> closure({kind, name})
        {:&, _, [{:/, _, _}]} = arg when name == :set_attribute -> function_or_term(arg, :default, ctx)
        {:&, _, [{:/, _, _}]} -> closure({kind, name})
        arg when name in [:any, :all, :negate] -> validations(arg, ctx)
        list when is_list(list) and list != [] ->
          if Keyword.keyword?(list), do: list |> term(ctx) |> unwrap_list(), else: term(list, ctx)
        arg -> term(arg, ctx)
      end)

    "#{name}(#{args})"
  end

  defp implementation(other, _, _), do: unsupported("implementation #{Macro.to_string(other)}")

  defp unwrap_list("[" <> rest), do: String.slice(rest, 0..-2//1)

  defp validations(list, ctx) when is_list(list), do: "[" <> Enum.map_join(list, ", ", &implementation(&1, :validate, ctx)) <> "]"
  defp validations(one, ctx), do: implementation(one, :validate, ctx)

  defp checks(list, ctx) when is_list(list), do: "[" <> Enum.map_join(list, ", ", &check(&1, ctx)) <> "]"
  defp checks(one, ctx), do: check(one, ctx)
  defp check({name, _, args}, _) when name in [:always, :never, :actor_present, :actor_absent] and args in [nil, []], do: "#{name}()"
  defp check(value, _) when is_boolean(value), do: to_string(value)
  # From a module of the tests that is imported
  defp check({:can?, _, [resource]}, ctx), do: check({{:__aliases__, [], [:Ash, :Test, :Support, :PolicyRbac, :Checks, :RoleChecks]}, [resource: resource]}, ctx)
  defp check(ast, ctx), do: implementation(ast, :check, ctx)

  # A stub for a module with an implementation: `Mod` or `{Mod, opts}`
  defp stub(kind, ast, ctx) do
    {ast, opts} = with {{:__aliases__, _, _} = ast, opts} <- ast, do: {ast, opts}, else: (ast -> {ast, []})
    module = resolve(ast, ctx.module, ctx.aliases)
    if kind == :check and Enum.any?(functions(ctx.bodies[module] || []), &(elem(&1, 0) == :init)), do: unsupported("#{kind} with init/1")
    opts = if is_list(opts), do: rust(opts, ctx), else: unsupported("options #{Macro.to_string(opts)}")
    flags = for {fun, arity} <- callbacks(module, ctx), {fun, arity} in [atomic: 3, batch_change: 3, change: 3, validate: 3, calculate: 3, expression: 2], do: text(to_string(fun))
    known = "support::stub(#{text(to_string(kind))}, #{text(inspect(module))}, support::keyword(#{opts}), &[#{Enum.join(flags, ", ")}])"
    case kind do
      "aggregate" -> "(#{known})"
      :check -> "(#{known}.check())"
      _ -> "(#{known})"
    end
  end

  # Which functions a module defines itself
  defp callbacks(module, ctx) do
    for {name, _, [head | _]} <- Map.get(ctx.bodies, module, []), name == :def do
      head = with {:when, _, [head, _]} <- head, do: head
      {name, _, args} = head
      {name, length(args || [])}
    end
    |> Enum.uniq()
  end

  defp calculation({:expr, _, _} = expr, ctx), do: term(expr, ctx)
  defp calculation({:fn, _, _}, _), do: closure(:calculate)
  defp calculation({:&, _, _}, _), do: closure(:calculate)
  defp calculation({:concat, _, args}, ctx), do: "concat(#{Enum.map_join(args, ", ", &term(&1, ctx))})"
  defp calculation({:__aliases__, _, _} = module, ctx), do: stub(:calculate, module, ctx)
  defp calculation({{:__aliases__, _, _}, _} = module, ctx), do: stub(:calculate, module, ctx)
  defp calculation(other, _), do: unsupported("calculation #{Macro.to_string(other)}")

  defp run({:__aliases__, _, _} = module, ctx) do
    if Enum.any?(ctx.uses[resolve(module, ctx.module, ctx.aliases)] || [], &(elem(&1, 0) in [Reactor, Ash.Reactor])), do: unsupported("a reactor")
    stub(:run, module, ctx)
  end

  defp run({:fn, _, _}, _), do: closure(:run)
  defp run({:&, _, _}, _), do: closure(:run)
  defp run(module, ctx), do: stub(:run, module, ctx)

  defp manual({:fn, _, _}, ctx), do: closure({:manual, Enum.find(ctx.at, & &1 in [:create, :update, :destroy, :read, :has_many, :has_one])})
  defp manual({:&, _, _}, ctx), do: manual({:fn, [], []}, ctx)
  defp manual(nil, _), do: unsupported("manual nil")
  defp manual(module, ctx), do: stub(:manual, module, ctx)

  @closures %{
    change: "|changeset, _| changeset",
    validate: "|_, _| Ok(())",
    prepare: "|query, _| query",
    calculate: "|records, _| Ok(::std::vec![::ash::Value::Nil; records.len()])",
    run: "|_, _| Ok(::ash::Value::Nil)",
    default: "|| ::ash::Value::Nil",
    update_default: "|| ::ash::Value::Nil",
    parse_attribute: "|value| value.clone()",
    tenant_from_attribute: "|value| value.clone()",
    allow: "|_| true",
    error_handler: "|_, error| error",
    modify_query: "|_, query| Ok(query)",
    error_message: "|_, _| ::std::string::String::new()",
    transform: "|notification| ::ash::Value::Nil",
    filter: "|notification| true",
    using: "|value| Ok(value)"
  }
  @callbacks %{
    {:change, :after_action} => "|_, record, _| Ok(record)",
    {:change, :before_action} => "|changeset, _| changeset",
    {:change, :after_transaction} => "|_, result, _| result",
    {:change, :before_transaction} => "|changeset, _| Ok(changeset)",
    {:change, :update_change} => "|value| value",
    {:change, :set_context} => "|_| Ok(::ash::Map::new())",
    {:prepare, :after_action} => "|_, records, _| Ok(records)",
    {:prepare, :before_action} => "|query, _| query",
    {:prepare, :set_context} => "|_| Ok(::ash::Map::new())",
    {:manual, :create} => "|changeset, _| Ok(::ash::Record::new(changeset.resource))",
    {:manual, :update} => "|changeset, _| Ok(::ash::Record::new(changeset.resource))",
    {:manual, :destroy} => "|changeset, _| Ok(::ash::Record::new(changeset.resource))",
    {:manual, :read} => "|_, _, _| Ok(::std::vec::Vec::<::ash::Record>::new())",
    {:manual, :has_many} => "|records, _| Ok(::std::vec![::std::vec::Vec::<::ash::Record>::new(); records.len()])",
    {:manual, :has_one} => "|records, _| Ok(::std::vec![None::<::ash::Record>; records.len()])",
    {:change, :set_attribute} => "|| ::ash::Value::Nil",
    {:check, :matches} => "|_, _| Ok(true)"
  }
  defp closure(kind) do
    @closures[kind] || @callbacks[kind] || unsupported("closure #{inspect(kind)}")
  end

  defp function_or_term({:fn, _, _}, name, _), do: closure(name)

  defp function_or_term({:&, _, [{:/, _, [{{:., _, [module, function]}, _, _}, arity]}]}, name, ctx) do
    case {resolve(module, ctx.module, ctx.aliases), function, arity} do
      {DateTime, :utc_now, 0} -> "::ash::Value::now"
      {Ash.UUID, :generate, 0} -> "::ash::uuid::generate"
      {Ash.UUIDv7, :generate, 0} -> "::ash::uuid::generate_v7"
      _ -> closure(name)
    end
  end

  defp function_or_term({:&, _, _}, name, _), do: closure(name)
  defp function_or_term({:{}, _, [_, _, args]}, name, _)
       when name in [:error_handler, :parse_attribute, :tenant_from_attribute, :modify_query, :default, :update_default] and is_list(args),
       do: closure(name)

  defp function_or_term(other, _, ctx), do: term(other, ctx)

  # ------------------------------------------------------------------------------------- Values

  defp type({:array, inner}, ctx), do: "{:array, #{type(inner, ctx)}}"

  defp type({:__aliases__, _, _} = ast, ctx) do
    module = resolve(ast, ctx.module, ctx.aliases)
    short = Enum.find_value(Ash.Type.short_names(), fn {name, type} -> if type == module, do: name end)
    if short, do: ":#{short}", else: term(ast, ctx)
  end

  defp type(other, ctx), do: term(other, ctx)

  defp constraints(list, ctx) when is_list(list) do
    if list == [] or not Keyword.keyword?(list), do: term(list, ctx), else: term(list, ctx)
  end

  defp constraints(other, ctx), do: term(other, ctx)

  defp filter({:expr, _, _} = expr, ctx), do: term(expr, ctx)
  defp filter(list, ctx) when is_list(list), do: term(list, ctx)
  defp filter({:fn, _, _}, _), do: closure(:filter)
  defp filter({:&, _, _}, _), do: closure(:filter)
  defp filter(other, ctx), do: term(other, ctx)

  @simple ~r/^[a-z_][a-zA-Z0-9_]*\??$/

  defp atom_key(name) do
    text = to_string(name)
    if text =~ @simple and text != "_", do: text, else: text(text)
  end

  defp text(string) do
    escaped =
      string
      |> String.replace("\\", "\\\\")
      |> String.replace("\"", "\\\"")
      |> String.replace("\n", "\\n")
      |> String.replace("\r", "\\r")
      |> String.replace("\t", "\\t")

    "\"#{escaped}\""
  end

  def term(nil, _), do: "nil"
  def term(value, _) when is_boolean(value), do: to_string(value)

  def term(atom, ctx) when is_atom(atom) do
    text = Atom.to_string(atom)

    cond do
      text == "*" -> ":*"
      String.starts_with?(text, "Elixir.") -> term({:__aliases__, [], [:Elixir | Enum.map(Module.split(atom), &String.to_atom/1)]}, ctx)
      text =~ @simple and text != "_" -> ":#{text}"
      true -> ":#{text(text)}"
    end
  end

  def term(number, _) when is_integer(number) or is_float(number), do: to_string(number)
  def term(string, _) when is_binary(string), do: text(string)

  def term(list, ctx) when is_list(list) do
    "[" <>
      Enum.map_join(list, ", ", fn
        {key, value} when is_atom(key) -> "#{atom_key(key)}: #{nested(key, value, ctx)}"
        item -> term(item, ctx)
      end) <> "]"
  end

  def term({left, right}, ctx), do: "{#{term(left, ctx)}, #{term(right, ctx)}}"
  def term({:{}, _, items}, ctx), do: "{" <> Enum.map_join(items, ", ", &term(&1, ctx)) <> "}"

  def term({:%{}, _, pairs}, ctx) do
    "%{" <>
      Enum.map_join(pairs, ", ", fn
        {key, value} when is_atom(key) -> "#{atom_key(key)}: #{nested(key, value, ctx)}"
        {key, value} -> "#{term(key, ctx)} => #{term(value, ctx)}"
      end) <> "}"
  end

  def term({:-, _, [number]}, _) when is_number(number), do: "-#{number}"
  def term({:expr, _, [expr]}, ctx), do: "expr(#{expr(expr, ctx)})"
  def term({:^, _, [value]}, ctx), do: "^" <> template(value, ctx)
  def term({:sigil_r, _, [{:<<>>, _, [regex]}, _]}, _), do: raw(regex)

  def term({sigil, _, [{:<<>>, _, [body]}, modifiers]}, _) when sigil in [:sigil_D, :sigil_T, :sigil_N, :sigil_U, :sigil_w] do
    "~#{sigil |> to_string() |> String.last()}[#{body}]#{modifiers}"
  end

  def term({:__aliases__, _, _} = ast, ctx) do
    module = resolve(ast, ctx.module, ctx.aliases)

    cond do
      is_map_key(@impls, module) -> @impls[module]
      is_map_key(ctx.known, module) -> ident(module)
      short = Enum.find_value(Ash.Type.short_names(), fn {name, type} -> if type == module, do: name end) -> ":#{short}"
      true -> unsupported("module #{inspect(module)}")
    end
  end

  def term({:__MODULE__, _, _}, ctx), do: ident(ctx.module)

  def term({{:., _, [module, function]}, _, args}, ctx) when is_atom(function) do
    case {resolve(module, ctx.module, ctx.aliases), function, args} do
      {Decimal, :new, [value]} -> "(support::decimal(#{text(to_string(value))}))"
      {Ash.CiString, :new, [value]} when is_binary(value) -> "(support::ci(#{text(value)}))"
      _ -> unsupported("call #{Macro.to_string({{:., [], [module, function]}, [], args})}")
    end
  end

  def term({:&, _, _} = function, ctx), do: function_or_term(function, List.first(ctx.at || []), ctx)
  def term({:fn, _, _} = function, ctx), do: function_or_term(function, List.first(ctx.at || []), ctx)

  def term({:<>, _, [left, right]}, _) when is_binary(left) and is_binary(right), do: text(left <> right)

  def term({name, _, args}, ctx) when is_atom(name) and is_list(args) and name in [:arg, :actor, :context, :tenant, :ref, :previous, :calc, :atomic_ref] do
    "#{name}(#{Enum.map_join(args, ", ", &term(&1, ctx))})"
  end

  def term(other, _), do: unsupported("term #{Macro.to_string(other)}")

  # The same as a Rust expression of type `Value`, for the options of stubs
  defp rust(nil, _), do: "Value::Nil"
  defp rust(value, _) when is_boolean(value), do: "Value::Bool(#{value})"
  defp rust(value, _) when is_integer(value) or is_float(value), do: "Value::from(#{value})"
  defp rust(value, _) when is_binary(value), do: "Value::str(#{text(value)})"
  defp rust(value, _) when is_atom(value), do: "Value::atom(#{value |> inspect() |> String.trim_leading(":") |> text()})"
  defp rust({left, right}, ctx), do: "Value::tuple([#{rust(left, ctx)}, #{rust(right, ctx)}])"
  defp rust({:{}, _, items}, ctx), do: "Value::tuple([#{Enum.map_join(items, ", ", &rust(&1, ctx))}] as [Value; #{length(items)}])"
  defp rust(list, ctx) when is_list(list), do: "Value::list([#{Enum.map_join(list, ", ", &rust(&1, ctx))}] as [Value; #{length(list)}])"
  defp rust({:__aliases__, _, _} = ast, ctx), do: "Value::atom(#{ast |> resolve(ctx.module, ctx.aliases) |> inspect() |> text()})"
  defp rust({:expr, _, _} = ast, ctx), do: "Value::expr(::ash::expr!(#{expr(ast |> elem(2) |> hd(), ctx)}))"
  defp rust({name, _, args}, _) when name in [:fn, :&] and is_list(args), do: "support::function()"
  defp rust({:sigil_U, _, [{:<<>>, _, [text]}, _]}, _), do: "support::datetime(#{text(text)})"
  defp rust({name, _, [value]}, ctx) when name in [:actor, :context, :arg], do: "Value::expr(::ash::expr!(^#{name}(#{term(value, ctx)})))"
  defp rust({{:., _, [{:__aliases__, _, [:Decimal]}, :new]}, _, [value]}, _), do: "support::decimal(#{text(to_string(value))})"
  defp rust(other, _), do: unsupported("option #{Macro.to_string(other)}")

  defp nested(:instance_of, value, ctx) do
    module = resolve(value, ctx.module, ctx.aliases)
    if ctx.known[module] == :resource, do: ident(module), else: ":" <> text(inspect(module))
  end

  # Functions that return keys
  defp nested(key, {:{}, _, [module, name, []]}, ctx) when key in [:key, :keys],
    do: "(support::keys(#{text("#{inspect(resolve(module, ctx.module, ctx.aliases))}.#{name}")}, #{key == :keys}))"

  defp nested(key, value, ctx) when key in [:type, :inner_type, :subtype_of], do: type(value, ctx)
  defp nested(key, {:&, _, _} = value, ctx), do: function_or_term(value, key, ctx)
  defp nested(key, {:fn, _, _} = value, ctx), do: function_or_term(value, key, ctx)
  defp nested(_, value, ctx), do: term(value, ctx)

  defp raw(string) do
    hashes = if String.contains?(string, "\""), do: "#", else: ""
    "r#{hashes}\"#{string}\"#{hashes}"
  end

  # -------------------------------------------------------------------------------- Expressions

  @binary ~w(== != < > <= >= + - * / <> and or in && || |||)a

  @templates ~w(arg actor context tenant ref atomic_ref previous combinations)a
  defp template({name, _, args}, ctx) when name in @templates and is_list(args), do: "#{name}(#{Enum.map_join(args, ", ", &expr(&1, ctx))})"
  defp template({{:., _, [{:__aliases__, _, [:Date]}, :utc_today]}, _, []}, _), do: "(support::today())"
  defp template({:sigil_U, _, _} = value, ctx), do: "(#{rust(value, ctx)})"
  defp template(value, _) when is_number(value), do: "(#{value})"
  # The value of a module attribute
  defp template({:@, _, [{name, _, context}]}, ctx) when is_atom(context) do
    values = for {:@, _, [{^name, _, [value]}]} <- ctx.bodies[ctx.module], do: value
    if values == [], do: unsupported("^@#{name}"), else: template(hd(values), ctx)
  end

  defp template(value, ctx), do: "(#{rust(value, ctx)})"

  def expr({:^, _, [value]}, ctx), do: "^" <> template(value, ctx)
  def expr({:not, _, [{:in, _, [left, right]}]}, ctx), do: "(#{expr(left, ctx)} not in #{expr(right, ctx)})"
  def expr({name, _, [value]}, ctx) when name in [:not, :!], do: "(not #{expr(value, ctx)})"
  def expr({:-, _, [value]}, ctx), do: "(-#{expr(value, ctx)})"

  def expr({op, _, [left, right]}, ctx) when op in @binary do
    "(#{expr(left, ctx)} #{op} #{expr(right, ctx)})"
  end

  def expr({:if, _, [condition, [do: yes]]}, ctx), do: "if(#{expr(condition, ctx)}, do: #{expr(yes, ctx)})"
  def expr({:if, _, [condition, [do: yes, else: no]]}, ctx), do: "if(#{expr(condition, ctx)}, do: #{expr(yes, ctx)}, else: #{expr(no, ctx)})"
  def expr({:if, _, args}, ctx) when length(args) == 3, do: "if(#{Enum.map_join(args, ", ", &expr(&1, ctx))})"

  def expr({:cond, _, [[do: clauses]]}, ctx) do
    "cond { " <> Enum.map_join(clauses, ", ", fn {:->, _, [[left], right]} -> "#{expr(left, ctx)} => #{expr(right, ctx)}" end) <> " }"
  end

  def expr({:sigil_i, _, [{:<<>>, _, [text]}, _]}, _), do: "^(support::ci(#{text(text)}))"

  def expr({:<<>>, _, parts}, ctx) do
    parts =
      Enum.map_join(parts, fn
        text when is_binary(text) -> text |> text() |> String.slice(1..-2//1)
        {:"::", _, [{{:., _, [Kernel, :to_string]}, _, [value]}, _]} -> "\#{" <> expr(value, ctx) <> "}"
      end)

    "\"" <> parts <> "\""
  end
  def expr({:__block__, _, [one]}, ctx), do: expr(one, ctx)
  def expr({{:., _, [Access, :get]}, _, [value, key]}, ctx), do: "#{expr(value, ctx)}[#{expr(key, ctx)}]"

  def expr({{:., _, [{:__aliases__, _, _} = module, function]}, _, args} = call, ctx) do
    _ = {module, function, args, ctx}
    unsupported("call #{Macro.to_string(call)}")
  end

  def expr({{:., _, [left, name]}, meta, args}, ctx) do
    if meta[:no_parens] || args == [], do: "#{expr(left, ctx)}.#{name}", else: "#{expr(left, ctx)}.#{name}(#{expr_args(args, ctx)})"
  end

  def expr({:error, _, [{:__aliases__, _, _} = error, fields]}, ctx) do
    "error(#{error |> resolve(ctx.module, ctx.aliases) |> last()}, #{expr(fields, ctx)})"
  end

  def expr({:expr, _, [inner]}, ctx), do: "expr(#{expr(inner, ctx)})"
  def expr({name, _, context}, _) when is_atom(name) and is_atom(context), do: to_string(name)
  def expr({name, _, args}, ctx) when name in [:type] and length(args) >= 2, do: "type(#{expr(hd(args), ctx)}, #{type(Enum.at(args, 1), ctx)}#{Enum.map_join(Enum.drop(args, 2), "", &(", " <> expr_args([&1], ctx)))})"
  def expr({name, _, args}, ctx) when is_atom(name) and is_list(args) and name not in [:%{}, :{}, :__aliases__, :fn, :&, :%, :sigil_r, :sigil_D, :sigil_T, :sigil_N, :sigil_U, :sigil_w], do: "#{name}(#{expr_args(args, ctx)})"
  def expr(list, ctx) when is_list(list) do
    "[" <> Enum.map_join(list, ", ", fn
      {key, value} when is_atom(key) -> "#{atom_key(key)}: #{expr(value, ctx)}"
      item -> expr(item, ctx)
    end) <> "]"
  end
  def expr({:%{}, _, pairs}, ctx) do
    "%{" <> Enum.map_join(pairs, ", ", fn
      {key, value} when is_atom(key) -> "#{atom_key(key)}: #{expr(value, ctx)}"
      {key, value} -> "#{term(key, ctx)} => #{expr(value, ctx)}"
    end) <> "}"
  end
  def expr(other, ctx), do: term(other, ctx)

  defp expr_args(args, ctx) do
    Enum.map_join(args, ", ", fn arg ->
      if is_list(arg) and arg != [] and Keyword.keyword?(arg), do: arg |> expr(ctx) |> unwrap_list(), else: expr(arg, ctx)
    end)
  end
end
