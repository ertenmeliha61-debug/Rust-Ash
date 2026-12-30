# Random calls of actions that emit signals, with everything their listeners do.
#
#     mix run --no-compile --no-deps-check signals.exs <seed> <count> <file.json> [<bytes>]

Code.require_file("support.exs", __DIR__)
Code.require_file("encode.exs", __DIR__)
Support.prepare()

defmodule Sig.Domain do
  use Ash.Domain, validate_config_inclusion?: false
  resources do
    resource Sig.Audit
    resource Sig.Guarded
    resource Sig.Order
    resource Sig.Receipt
    resource Sig.Stock
  end
end

defmodule Sig.Shop do
  use Ash.Signals

  signals do
    signal :placed do
      description "An order was placed."
      argument :order, :string, allow_nil?: false
      argument :title, :ci_string
      argument :score, :integer, constraints: [max: 100]
      argument :tags, {:array, :string}, default: ["none"], constraints: [max_length: 3]
      argument :kind, :atom, allow_nil?: false, default: :plain, constraints: [one_of: [:plain, :rush]]
      argument :due, :date
    end

    signal :placing do
      phase :before_action
      argument :title, :string, allow_nil?: false
      argument :score, :integer
    end

    signal :done do
      phase :after_transaction
      argument :order, :string, allow_nil?: false
      argument :note, :string, constraints: [min_length: 2]
    end

    signal :changed do
      argument :order, :string, allow_nil?: false
      argument :title, :string
      argument :was, :string
      argument :by, :string
      argument :note, :string
    end

    signal :ignored
  end
end

defmodule Sig.Stocks do
  use Ash.Signals

  signals do
    signal :taken do
      argument :title, :string
      argument :left, :integer
    end

    signal :checked do
      argument :title, :string
    end

    signal :unchecked do
      argument :title, :string
    end
  end
end

defmodule Sig.Context do
  # What a listener knows about the signal that it runs for.
  def of(subject) do
    private = subject.context[:private] || %{}

    subject.context
    |> Map.take([:signal_path, :shared, :extra])
    |> Map.merge(%{actor: private[:actor], tenant: subject.tenant, authorize?: private[:authorize?]})
    |> Encode.value()
  end
end

defmodule Sig.Queue do
  @behaviour Ash.Signals.Delivery

  def deliver(signals, listeners, opts, context) do
    Log.add(["deliver", opts[:name], Encode.value(signals), Enum.map(listeners, &to_string(&1.name)), described(context)])

    cond do
      opts[:run] ->
        {:ok, dumped} = Ash.Signals.dump(context.signal_module, context.signal.name, signals)
        dumped = dumped |> Jason.encode!() |> Jason.decode!()
        {:ok, signals} = Ash.Signals.load(context.signal_module, context.signal.name, dumped)
        path = context.signal_path |> Ash.Signals.dump_signal_path() |> Jason.encode!() |> Jason.decode!()
        opts = Ash.Scope.to_opts(%{context | signal_path: Ash.Signals.load_signal_path(path)})

        Enum.reduce_while(listeners, :ok, fn listener, :ok ->
          case Ash.Signals.run_listener(listener, signals, opts) do
            :ok -> {:cont, :ok}
            error -> {:halt, error}
          end
        end)

      Enum.any?(signals, &(Map.get(&1, :title) == "undeliverable")) -> {:error, "delivery failed"}
      true -> :ok
    end
  end

  defp described(context) do
    context
    |> Map.take([:signal_module, :resource, :action, :actor, :tenant, :authorize?, :source_context, :signal_path])
    |> Map.put(:signal, context.signal.name)
    |> Encode.value()
  end
end

# Emits what the context of the action says, during the phase that it says.
defmodule Sig.Dynamic do
  def emit(subject, phase) do
    for %{phase: ^phase} = emit <- subject.context[:emits] || [], reduce: :ok do
      :ok ->
        opts = emit.opts |> Map.take([:actor, :tenant, :authorize?, :context, :scope]) |> Map.to_list()
        module = if emit.signal in [:taken, :checked, :unchecked], do: Sig.Stocks, else: Sig.Shop

        try do
          case emit.payloads do
            [payload] -> Ash.Signals.emit(subject, module, emit.signal, payload, opts)
            payloads -> Ash.Signals.emit_many(subject, module, emit.signal, payloads, opts)
          end
        rescue
          error in ArgumentError ->
            Log.add(["refused", String.trim(error.message)])
            :ok
        end

      error ->
        error
    end
  end

  defmodule Change do
    use Ash.Resource.Change

    def change(changeset, _, _) do
      changeset
      |> Ash.Changeset.before_action(fn changeset ->
        case Sig.Dynamic.emit(changeset, :before_action) do
          :ok -> changeset
          {:error, error} -> Ash.Changeset.add_error(changeset, error)
        end
      end)
      |> Ash.Changeset.after_action(fn changeset, record ->
        with :ok <- Sig.Dynamic.emit(changeset, :after_action), do: {:ok, record}
      end)
      |> Ash.Changeset.after_transaction(fn
        changeset, {:ok, record} -> with :ok <- Sig.Dynamic.emit(changeset, :after_transaction), do: {:ok, record}
        _, error -> error
      end)
    end
  end

  defmodule Preparation do
    use Ash.Resource.Preparation

    def supports(_), do: [Ash.ActionInput]

    def prepare(input, _, _) do
      input
      |> Ash.ActionInput.before_action(fn input ->
        case Sig.Dynamic.emit(input, :before_action) do
          :ok -> input
          {:error, error} -> Ash.ActionInput.add_error(input, error)
        end
      end)
      |> Ash.ActionInput.after_action(fn input, result ->
        with :ok <- Sig.Dynamic.emit(input, :after_action), do: {:ok, result}
      end)
      |> Ash.ActionInput.after_transaction(fn
        input, {:ok, result} -> with :ok <- Sig.Dynamic.emit(input, :after_transaction), do: {:ok, result}
        _, error -> error
      end)
    end
  end
end

defmodule Sig.Order do
  use Ash.Resource, domain: Sig.Domain, data_layer: Ash.DataLayer.Ets

  ets do
    private? true
  end

  attributes do
    attribute :id, :string, primary_key?: true, allow_nil?: false, public?: true
    attribute :title, :string, public?: true
    attribute :score, :integer, public?: true
    attribute :tags, {:array, :string}, public?: true
    attribute :kind, :atom, public?: true, default: :rush, constraints: [one_of: [:plain, :rush, :odd]]
    attribute :due, :date, public?: true
    attribute :state, :string, public?: true
  end

  actions do
    default_accept [:id, :title, :score, :tags, :kind, :due, :state]
    defaults [:read, create: :*, update: :*]

    create :place do
      emit Sig.Shop, :placed, fields: [order: :id]
    end

    create :place_high do
      emit Sig.Shop, :placed, fields: [order: :id], where: [compare(:score, greater_than: 5)]
    end

    create :start do
      emit Sig.Shop, :placing, phase: :before_action
    end

    create :finish do
      argument :note, :string

      emit Sig.Shop, :done do
        phase :after_transaction
        fields order: :id
        values note: arg(:note)
        description "Orders that are finished at once."
      end
    end

    create :everything do
      argument :note, :string
      emit Sig.Shop, :done, phase: :after_transaction, fields: [order: :id], values: [note: arg(:note)]
      emit Sig.Shop, :changed, fields: [order: :id], values: [by: actor(:name), note: arg(:note)]
      emit Sig.Shop, :placed, fields: [order: :id, title: :state]
      emit Sig.Shop, :placing, phase: :before_action, values: [score: 1]
    end

    create :several do
      emit Sig.Shop, :done, phase: :after_transaction, fields: [order: :id]
      emit Sig.Shop, :changed, fields: [order: :id], values: [by: actor(:name), note: "renamed"]
      emit Sig.Shop, :placed, fields: [order: :id, title: :state]
      emit Sig.Shop, :placing, phase: :before_action, values: [score: 1]
    end

    create :put do
      upsert? true
      emit Sig.Shop, :placed, fields: [order: :id]
    end

    update :change do
      argument :note, :string
      emit Sig.Shop, :changed, fields: [order: :id], values: [by: actor(:name), note: arg(:note)]
    end

    update :rename do
      require_atomic? false
      emit Sig.Shop, :changed, fields: [order: :id], values: [was: previous(:title), by: actor(:name), note: "renamed"]
    end

    update :restart do
      require_atomic? false
      emit Sig.Shop, :placing, phase: :before_action
    end

    update :complete do
      require_atomic? false
      argument :note, :string
      emit Sig.Shop, :done, phase: :after_transaction, fields: [order: :id], values: [note: arg(:note)]
    end

    destroy :cancel do
      primary? true
      emit Sig.Shop, :changed, fields: [order: :id], values: [by: actor(:name)]
    end

    destroy :close do
      require_atomic? false
      emit Sig.Shop, :done, phase: :after_transaction, fields: [order: :id], values: [note: "closed"]
    end

    destroy :hide do
      soft? true
      change set_attribute(:state, "hidden")
      emit Sig.Shop, :changed, fields: [order: :id, note: :state]
    end

    action :ask, :map do
      argument :title, :string
      argument :score, :integer
      argument :reply, :map
      emit Sig.Shop, :placed, fields: [order: :id, kind: :kind]
      run fn input, _ -> if input.arguments[:title] == "refuse", do: {:error, "refused"}, else: {:ok, input.arguments[:reply]} end
    end

    action :tell do
      argument :order, :string
      argument :title, :string
      argument :note, :string
      emit Sig.Shop, :done, phase: :after_transaction
      emit Sig.Shop, :changed, values: [by: actor(:name)]
      emit Sig.Shop, :placing, phase: :before_action, where: [present(:title)]
      run fn input, _ -> if input.arguments[:title] == "refuse", do: {:error, "refused"}, else: :ok end
    end

    create :dynamic do
      emit Sig.Shop, :placed, dynamic?: true
      emit Sig.Shop, :placing, phase: :before_action, dynamic?: true
      emit Sig.Shop, :done, phase: :after_transaction, dynamic?: true
      emit Sig.Stocks, :checked, dynamic?: true
      emit Sig.Stocks, :unchecked, dynamic?: true
      change Sig.Dynamic.Change
    end

    update :dynamic_update do
      require_atomic? false
      emit Sig.Shop, :changed, dynamic?: true
      emit Sig.Shop, :done, phase: :after_transaction, dynamic?: true
      change Sig.Dynamic.Change
    end

    action :dynamic_action, :string do
      emit Sig.Shop, :placed, dynamic?: true
      emit Sig.Shop, :placing, phase: :before_action, dynamic?: true
      emit Sig.Shop, :done, phase: :after_transaction, dynamic?: true
      emit Sig.Stocks, :checked, dynamic?: true
      prepare Sig.Dynamic.Preparation
      run fn _, _ -> {:ok, "did it"} end
    end
  end
end

defmodule Sig.Audit do
  use Ash.Resource, domain: Sig.Domain

  signals_in do
    from Sig.Shop do
      on :placed, :note_placed
      on :placed, :note_all, batch?: true
      on :changed, :note_changed, delivery: {Sig.Queue, name: "changes"}, description: "Keeps\nchanges."
      on :done, :note_done, delivery: {Sig.Queue, name: "later", run: true}
      on :placing, :check, argument: :order
      on :done, :note_done_again, action: :note_done, delivery: {Sig.Queue, name: "later", run: true}
    end

    from Sig.Stocks do
      on :taken, :note_taken
    end
  end

  actions do
    for {name, argument, type} <- [
          {:note_placed, :signal, Sig.Shop.Placed},
          {:note_all, :signals, {:array, Sig.Shop.Placed}},
          {:note_changed, :signal, Sig.Shop.Changed},
          {:note_done, :signal, Sig.Shop.Done},
          {:check, :order, Sig.Shop.Placing},
          {:note_taken, :signal, Sig.Stocks.Taken}
        ] do
      action name do
        argument argument, type, allow_nil?: false

        run fn input, _ ->
          given = input.arguments |> Map.values() |> hd()
          Log.add(["listen", to_string(input.action.name), Encode.value(given), Sig.Context.of(input)])
          bad = &(given |> List.wrap() |> Enum.any?(fn signal -> to_string(Map.get(signal, :title)) == &1 end))

          cond do
            bad.("fail") and input.action.name != :note_all -> {:error, "failed to listen"}
            bad.("fail all") and input.action.name == :note_all -> {:error, Ash.Error.Changes.InvalidArgument.exception(field: :title, message: "is not good", value: "fail all")}
            bad.("raise") -> raise "it broke"
            true -> :ok
          end
        end
      end
    end
  end
end

defmodule Sig.Written do
  use Ash.Resource.Change

  def change(changeset, _, _), do: Ash.Changeset.after_action(changeset, &log/2)

  defp log(changeset, record) do
    Log.add(["wrote", to_string(changeset.action.name), Encode.value(record), Sig.Context.of(changeset)])
    {:ok, record}
  end
end

defmodule Sig.Receipt do
  use Ash.Resource, domain: Sig.Domain, data_layer: Ash.DataLayer.Ets

  ets do
    private? true
  end

  multitenancy do
    strategy :attribute
    attribute :shop
    global? true
  end

  signals_in do
    from Sig.Shop do
      on :placed, :record
      on :done, :record_done, action: :record, inputs: [:order, label: :note, signal: :signal_id]
    end
  end

  attributes do
    uuid_primary_key :id
    attribute :shop, :string
    attribute :order, :string, public?: true
    attribute :score, :integer, public?: true
    attribute :label, :string, public?: true
    attribute :signal, :uuid, public?: true
  end

  actions do
    defaults [:read]

    create :record do
      accept [:order, :score, :label, :signal]
      validate compare(:score, less_than: 50), message: "is too much"
      change Sig.Written
    end
  end
end

defmodule Sig.Stock do
  use Ash.Resource, domain: Sig.Domain, data_layer: Ash.DataLayer.Ets

  ets do
    private? true
  end

  signals_in do
    from Sig.Shop do
      on :placed, :take, get_by: [:title]
      on :changed, :rename, read_action: :named, args: [name: :was], inputs: [:title, by: :by]
      on :changed, :discard, get_by: [:title, by: :note]
    end
  end

  attributes do
    attribute :id, :string, primary_key?: true, allow_nil?: false, public?: true
    attribute :title, :string, public?: true
    attribute :left, :integer, public?: true
    attribute :by, :string, public?: true
  end

  actions do
    defaults [:read, create: :*]

    read :named do
      argument :name, :string
      filter expr(title == ^arg(:name))
      pagination keyset?: true, required?: false
    end

    update :take do
      accept []
      change atomic_update(:left, expr(left - 1))
      validate compare(:left, greater_than: 0), message: "is empty"
      emit Sig.Stocks, :taken
    end

    update :rename do
      require_atomic? false
      accept [:title, :by]
      change Sig.Written
    end

    destroy :discard do
      require_atomic? false
      change Sig.Written
    end
  end
end

defmodule Sig.Guarded do
  use Ash.Resource, domain: Sig.Domain, authorizers: [Ash.Policy.Authorizer]

  signals_in do
    from Sig.Stocks do
      on :checked, :guarded
      on :unchecked, :guarded_too, action: :guarded_too
    end
  end

  policies do
    policy always() do
      authorize_if signal_in(Sig.Stocks, :checked)
      authorize_if actor_attribute_equals(:name, "Root")
    end
  end

  actions do
    action :guarded do
      argument :signal, Sig.Stocks.Checked
      run fn input, _ -> Log.add(["listen", "guarded", Encode.value(input.arguments.signal), Sig.Context.of(input)]) end
    end

    action :guarded_too do
      argument :signal, Sig.Stocks.Unchecked
      run fn input, _ -> Log.add(["listen", "guarded_too", Encode.value(input.arguments.signal), Sig.Context.of(input)]) end
    end
  end
end

defmodule Generator do
  @titles ["one", "two", "three", "TWO", "", nil, "fail", "fail all", "raise", "undeliverable", "refuse", "  one "]
  @notes ["note", "n", "", nil, "renamed", "closed", "hidden"]
  defp pick(list), do: Enum.random(list)
  defp chance(percent), do: :rand.uniform(100) <= percent
  defp maybe(map, percent, key, value), do: if(chance(percent), do: Map.put(map, key, value.()), else: map)
  # Most titles are harmless
  defp title, do: if(chance(75), do: pick(["one", "two", "three"]), else: pick(@titles))

  defp order(id) do
    %{"id" => id, "title" => title()}
    |> maybe(60, "score", fn -> pick([nil, 1, 4, 7, 20, 49, 60, 101]) end)
    |> maybe(20, "tags", fn -> pick([nil, [], ["a"], ["a", "b", "c", "d"], ["a", "b"]]) end)
    |> maybe(25, "kind", fn -> pick([nil, "plain", "odd", "rush"]) end)
    |> maybe(20, "due", fn -> pick(["2024-01-02", nil]) end)
    |> maybe(20, "state", fn -> pick(["new", nil, "two"]) end)
  end

  defp changes, do: Map.delete(order("o"), "id") |> then(&if(chance(30), do: Map.delete(&1, "title"), else: &1))
  @noted ~w(finish everything change complete)
  defp with_note(input, action), do: maybe(input, if(action in @noted, do: 80, else: 5), "note", fn -> pick(@notes) end)

  defp opts do
    %{}
    |> maybe(50, "actor", fn -> %{"name" => pick(["Ann", "Root", "Bert"])} end)
    |> maybe(20, "tenant", fn -> pick(["north", "south"]) end)
    |> maybe(20, "authorize?", fn -> pick([true, false]) end)
    |> maybe(20, "context", fn -> pick([%{"shared" => %{"x" => 1}}, %{"extra" => 2}, %{"shared" => %{"x" => %{"y" => 1}}, "extra" => 1}]) end)
  end

  defp payload(signal) do
    good =
      case signal do
        ":placed" -> %{"order" => pick(["o1", "x"]), "title" => title(), "score" => pick([1, 5, "7", 101]), "tags" => pick([[], ["a"], "a", ["a", 1]]), "kind" => pick(["rush", "odd", ":plain", nil]), "due" => pick(["2024-02-30", "2024-02-28", nil])}
        ":placing" -> %{"title" => title(), "score" => pick([1, "x", nil])}
        ":done" -> %{"order" => pick(["o1", nil, 5]), "note" => pick(@notes)}
        ":changed" -> %{"order" => pick(["o1", "x"]), "title" => title(), "was" => title(), "note" => pick(@notes)}
        _ -> %{"title" => title(), "left" => pick([1, "x"])}
      end

    payload = Map.filter(good, fn _ -> chance(75) end)
    payload = if chance(80) and signal != ":placing", do: Map.put_new(payload, "order", "o9"), else: payload
    payload = payload |> maybe(20, "signal_id", fn -> pick(["00000000-0000-7000-8000-000000000001", "00000000-0000-7000-8000-00000000000a", "bad", nil]) end) |> maybe(5, "unknown", fn -> 1 end)
    if chance(15), do: %{"strings" => payload}, else: payload
  end

  defp payloads(signal), do: for(_ <- 1..pick([1, 1, 1, 1, 2, 3]), do: payload(signal))

  defp emit do
    signal = pick(~w(:placed :placed :placing :done :changed :checked :unchecked :taken :missing))
    phase = %{":placing" => ":before_action", ":done" => ":after_transaction"} |> Map.get(signal, ":after_action")
    phase = if chance(90), do: phase, else: pick(~w(:before_action :after_action :after_transaction))
    payloads = if chance(3), do: [], else: payloads(signal)
    %{"signal" => signal, "phase" => phase, "payloads" => payloads, "opts" => if(chance(20), do: Map.put(opts(), "scope", opts()), else: opts())}
  end

  defp dynamic(op) do
    opts = Map.get(op, "opts", %{})
    context = opts |> Map.get("context", %{}) |> Map.put("emits", for(_ <- 1..pick([1, 1, 2, 3]), do: emit()))
    Map.put(op, "opts", Map.put(opts, "context", context))
  end

  defp op(ids) do
    case pick(~w(create create create bulk_create bulk_create update update bulk_update bulk_update destroy bulk_destroy run dynamic dynamic react react dump)) do
      "create" ->
        action = pick(~w(place place_high start finish everything everything put))
        %{"op" => "create", "action" => action, "input" => with_note(order(id(ids)), action), "opts" => opts()}

      "bulk_create" ->
        action = pick(~w(place place_high start finish several several))
        inputs = for n <- 1..pick([1, 2, 3, 4]), do: with_note(order("b#{n}"), action)
        %{"op" => "bulk_create", "action" => action, "input" => inputs, "opts" => Map.merge(opts(), Map.delete(bulk_opts(), "strategy"))}

      "update" ->
        action = pick(~w(change rename restart complete))
        %{"op" => "update", "id" => pick(ids), "action" => action, "input" => with_note(changes(), action), "opts" => opts()}

      "bulk_update" ->
        action = pick(~w(change rename restart complete))
        %{"op" => "bulk_update", "action" => action, "from" => pick(~w(query records)), "input" => with_note(changes(), action), "opts" => Map.merge(opts(), bulk_opts())}

      "destroy" ->
        %{"op" => "destroy", "id" => pick(ids), "action" => pick(~w(cancel close hide)), "opts" => opts()}

      "bulk_destroy" ->
        %{"op" => "bulk_destroy", "action" => pick(~w(cancel close hide)), "from" => pick(~w(query records)), "input" => %{}, "opts" => Map.merge(opts(), bulk_opts())}

      "run" ->
        input = %{} |> maybe(80, "title", &title/0)
        if chance(50) do
          reply = %{} |> maybe(80, "id", fn -> pick(["r1", 5, nil]) end) |> maybe(50, "kind", fn -> pick(["plain", ":rush", "odd"]) end)
          input = input |> maybe(50, "score", fn -> pick([1, 200]) end) |> Map.put("reply", reply)
          %{"op" => "run", "action" => "ask", "input" => input, "opts" => opts()}
        else
          input = input |> maybe(80, "order", fn -> "o1" end) |> with_note("complete")
          %{"op" => "run", "action" => "tell", "input" => input, "opts" => opts()}
        end

      "dynamic" ->
        case pick([1, 2, 3]) do
          1 -> dynamic(%{"op" => "create", "action" => "dynamic", "input" => order(id(ids)), "opts" => opts()})
          2 -> dynamic(%{"op" => "update", "action" => "dynamic_update", "id" => pick(ids), "input" => changes(), "opts" => opts()})
          3 -> dynamic(%{"op" => "run", "action" => "dynamic_action", "input" => %{}, "opts" => opts()})
        end

      "react" ->
        signal = pick(~w(:placed :placed :placing :done :changed :checked :unchecked :taken :ignored :missing))
        only = pick([nil, nil, nil, ["Sig.Audit"], ["Sig.Receipt", "Sig.Stock"], [["Sig.Audit", "note_done"]], [["Sig.Audit", "note_changed"], "Sig.Stock"], [["Sig.Stock", "nothing"]]])
        payloads = payloads(signal)
        %{"op" => "react", "signal" => signal, "payloads" => payloads, "only" => only, "inline" => chance(40), "opts" => opts()}

      "dump" ->
        signal = pick(~w(:placed :done :changed))
        put = if chance(30), do: %{"score" => pick([1, "2", "x"]), "due" => pick(["2024-01-01", "x"]), "more" => 1}, else: %{}
        # Of several invalid items, only one is reported
        payloads = if put == %{}, do: payloads(signal), else: [payload(signal)]
        %{"op" => "dump", "signal" => signal, "payloads" => payloads, "drop" => Enum.filter(~w(order title tags kind signal_id), fn _ -> chance(10) end), "put" => put}
    end
  end

  defp id(ids), do: if(chance(10), do: pick(ids), else: "n#{:rand.uniform(9)}")

  defp bulk_opts do
    %{"return_errors?" => chance(80), "return_records?" => chance(50), "stop_on_error?" => chance(30)}
    |> maybe(40, "strategy", fn -> pick([[":atomic"], [":atomic_batches"], [":stream"], [":atomic", ":stream"], [":atomic", ":atomic_batches", ":stream"]]) end)
    |> maybe(30, "batch_size", fn -> pick([1, 2]) end)
  end

  def case(id) do
    orders = for n <- 1..pick([1, 2, 3]), do: order("o#{n}") |> Map.update("kind", "rush", &(&1 || "rush"))
    stocks = for n <- 1..pick([1, 2, 3, 4]), do: %{"id" => "s#{n}", "title" => pick(["one", "two", "three", "One"]), "left" => pick([1, 2, 3, 9]), "by" => pick(["renamed", "note", nil])}
    %{"id" => id, "orders" => orders, "stocks" => stocks, "ops" => for(_ <- 1..pick([1, 1, 2, 3]), do: op(Enum.map(orders, & &1["id"])))}
  end
end

defmodule Runner do
  @modules %{taken: Sig.Stocks, checked: Sig.Stocks, unchecked: Sig.Stocks}
  @stores [Sig.Order, Sig.Receipt, Sig.Stock]

  def run(test) do
    # Private tables belong to a process
    fn ->
      for order <- test["orders"], do: Ash.Seed.seed!(Sig.Order, seeded(Sig.Order, order))
      for stock <- test["stocks"], do: Ash.Seed.seed!(Sig.Stock, seeded(Sig.Stock, stock))
      Log.take()
      results = Enum.map(test["ops"], &Encode.result(fn -> op(&1) end))
      tables = for store <- @stores, into: %{}, do: {inspect(store), store |> Ash.read!(authorize?: false) |> Enum.map(&Encode.value/1)}
      report = Encode.number_ids(%{"results" => Encode.sort_errors(results), "log" => Log.take(), "tables" => tables})
      # The records of a table have no order
      update_in(report["tables"], &Map.new(&1, fn {name, records} -> {name, Enum.sort_by(records, fn record -> record["id"] end)} end))
    end
    |> Task.async()
    |> Task.await(:infinity)
  end

  defp seeded(resource, record) do
    Map.new(record, fn {name, value} ->
      name = String.to_atom(name)
      attribute = Ash.Resource.Info.attribute(resource, name)
      {:ok, value} = Ash.Type.cast_input(attribute.type, value, attribute.constraints)
      {name, value}
    end)
  end

  defp opts(op), do: op |> Map.get("opts", %{}) |> Encode.term() |> Map.to_list()
  defp action(op), do: String.to_atom(op["action"])
  defp get(op), do: Ash.get(Sig.Order, op["id"], authorize?: false)

  defp op(%{"op" => "create"} = op), do: Sig.Order |> Ash.Changeset.for_create(action(op), op["input"], opts(op)) |> Ash.create()

  defp op(%{"op" => "update"} = op) do
    with {:ok, order} <- get(op), do: order |> Ash.Changeset.for_update(action(op), op["input"], opts(op)) |> Ash.update()
  end

  defp op(%{"op" => "destroy"} = op) do
    with {:ok, order} <- get(op), do: Ash.destroy(order, [action: action(op)] ++ opts(op))
  end

  defp op(%{"op" => "run"} = op), do: Sig.Order |> Ash.ActionInput.for_action(action(op), op["input"], opts(op)) |> Ash.run_action()
  defp op(%{"op" => "bulk_create"} = op), do: {:ok, Ash.bulk_create(op["input"], Sig.Order, action(op), opts(op))}
  defp op(%{"op" => "bulk_update"} = op), do: {:ok, Ash.bulk_update(source(op), action(op), op["input"], [resource: Sig.Order] ++ opts(op))}
  defp op(%{"op" => "bulk_destroy"} = op), do: {:ok, Ash.bulk_destroy(source(op), action(op), op["input"], [resource: Sig.Order] ++ opts(op))}

  defp op(%{"op" => "react"} = op) do
    signal = Encode.term(op["signal"])
    payloads = Encode.term(op["payloads"])

    only =
      op["only"] &&
        Enum.map(op["only"], fn
          [resource, name] -> {Module.concat([resource]), String.to_atom(name)}
          resource -> Module.concat([resource])
        end)

    Ash.Signals.Test.react_to_signal(module(signal), signal, payloads, [only: only, inline?: op["inline"]] ++ opts(op))
  end

  defp op(%{"op" => "dump"} = op) do
    signal = Encode.term(op["signal"])
    struct = Ash.Signals.Info.signal(module(signal), signal).struct
    signals = op["payloads"] |> Encode.term() |> Enum.map(&struct.new(Map.put_new(Map.new(&1), :signal_id, "00000000-0000-7000-8000-000000000005")))

    case Enum.find(signals, &(elem(&1, 0) == :error)) do
      nil ->
        {:ok, dumped} = Ash.Signals.dump(module(signal), signal, Enum.map(signals, &elem(&1, 1)))
        Log.add(["dumped", Encode.value(dumped)])
        dumped = dumped |> Jason.encode!() |> Jason.decode!() |> Enum.map(&(&1 |> Map.drop(op["drop"]) |> Map.merge(op["put"])))
        Ash.Signals.load(module(signal), signal, dumped)

      error ->
        error
    end
  end

  defp source(%{"from" => "query"}), do: Ash.Query.sort(Sig.Order, :id)
  defp source(_), do: Sig.Order |> Ash.Query.sort(:id) |> Ash.read!(authorize?: false)
  defp module(signal), do: Map.get(@modules, signal, Sig.Shop)
end

{count, file, limit} = Support.arguments()
Log.start()
:telemetry.attach("signals", [:ash, :signal, :emitted], fn _, _, metadata, _ -> Log.add(["emitted", Encode.value(metadata)]) end, nil)

tests = for id <- 1..count, do: id |> Generator.case() |> Support.recorded(&Runner.run/1)
entries = Ash.Signals.Graph.build(resources: [Sig.Order, Sig.Stock], signal_modules: [Sig.Shop, Sig.Stocks])
Support.write(file, tests, %{"text" => Ash.Signals.Graph.text(entries), "mermaid" => Ash.Signals.Graph.mermaid(entries)}, limit)
