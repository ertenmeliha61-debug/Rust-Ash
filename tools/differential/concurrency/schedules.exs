# Runs scenarios whose workers take their steps in a given order, and records after each step what happened
# and which workers are blocked: `schedules.exs <scenarios> <results>`.
#
# Which one of several transactions that wait for Mnesia goes on first is random, and workers that go on at
# the same time can overtake each other. Such scenarios run several times, and all outcomes are recorded.
# Those that have `races` may have others.

for file <- ~w(resources worker) |> Enum.reverse(), do: Code.require_file("#{file}.exs", __DIR__)

defmodule Locks.Schedule do
  alias Ash.DataLayer.Ets.LockManager
  alias Locks.{Encode, Worker}

  @ets [Locks.Account, Locks.Entry, Locks.Stock, Locks.Plain]
  @mnesia [Locks.Vault, Locks.Item]

  def resources, do: @ets ++ @mnesia

  def clear do
    Enum.each(@ets, &Ash.DataLayer.Ets.stop/1)
    for resource <- @mnesia, do: {:atomic, :ok} = :mnesia.clear_table(resource)
  end

  def seed(scenario) do
    for [name | values] <- scenario["seed"], into: %{} do
      resource = Module.concat(Locks, name)
      record = Ash.Seed.seed!(resource, [:id, :name, :n, :version, :ref] |> Enum.zip(values) |> Map.new())
      {{resource, record.id}, record}
    end
  end

  def tables do
    for resource <- resources(),
        records = resource |> Ash.Query.sort(:id) |> Ash.read!(),
        records != [],
        into: %{},
        do: {Encode.name(resource), Enum.map(records, &Encode.record/1)}
  end

  def run(scenario) do
    clear()
    records = seed(scenario)

    workers =
      for {ops, index} <- self() |> Worker.share(scenario) |> Enum.with_index(), into: %{} do
        pid = Worker.start(index, ops, records)
        Process.monitor(pid)
        {index, %{pid: pid, state: :running, permit: nil}}
      end

    {workers, steps} = settle(workers) |> steps(scenario["order"], [])
    # Nobody notices a deadlock between a lock of ETS and one of Mnesia
    stuck = for {_, %{state: :running, pid: pid}} <- workers, do: Process.exit(pid, :kill)
    skip = stuck != [] or :ets.member(:locks_state, :skip)
    %{"steps" => Enum.reverse(steps), "tables" => tables(), "left" => left(), "skip" => skip}
  end

  # Whether several workers that were blocked can overtake each other. ETS lets them go on in the order in
  # which they have asked for a lock, so there it matters only when they go on in the same step.
  def races?(%{"steps" => steps}, mnesia?) do
    [[nil, "", []] | steps]
    |> Enum.zip(steps)
    |> Enum.any?(fn {[_, before, _], [_, states, log]} ->
      waiting = for {"b", index} <- before |> String.graphemes() |> Enum.with_index(), do: index
      went_on = Enum.count(waiting, &(String.at(states, &1) != "b" or Enum.any?(log, fn entry -> hd(entry) == &1 end)))
      went_on > 1 or (mnesia? and went_on == 1 and length(waiting) > 1)
    end)
  end

  # The state after each step, and what was written to the log. When nobody is mentioned in the order any more,
  # the first worker that can go on does.
  defp steps(workers, order, steps) do
    steps = if steps == [], do: [entry(workers, nil)], else: steps

    case order do
      [index | order] ->
        if workers[index].state == :ready do
          workers = go(workers, index)
          steps(workers, order, [entry(workers, index) | steps])
        else
          steps(workers, order, steps)
        end

      [] ->
        case Enum.find(Enum.sort(workers), fn {_, worker} -> worker.state == :ready end) do
          {index, _} ->
            workers = go(workers, index)
            steps(workers, [], [entry(workers, index) | steps])

          nil ->
            {workers, steps}
        end
    end
  end

  defp go(workers, index) do
    send(workers[index].permit, :go)
    workers |> Map.put(index, %{workers[index] | state: :running}) |> settle()
  end

  # Workers do not depend on each other within a step. Notifications are sent grouped by resource, but the
  # original has no particular order for the resources.
  defp entry(workers, index) do
    states = workers |> Enum.sort() |> Enum.map_join(fn {_, %{state: state}} -> letter(state) end)

    # Without an order, helpers are not in step with what they help
    log =
      Worker.take_log()
      |> Enum.sort_by(fn [worker, what, _] -> {worker, Worker.free?() and String.ends_with?(what, "'")} end)
      |> Enum.chunk_by(fn [worker, what, _] -> {worker, what} end)
      |> Enum.flat_map(fn
        [[_, "notified" <> _, _] | _] = sent -> Enum.sort_by(sent, fn [_, _, [resource | _]] -> resource end)
        others -> others
      end)

    [index, states, log]
  end

  defp letter(:ready), do: "r"
  defp letter(:running), do: "b"
  defp letter(:done), do: "d"
  defp letter(:dead), do: "x"

  # Waits until everybody asks for permission, is blocked or has ended
  defp settle(workers, stuck \\ nil) do
    running = for {_, %{state: :running, pid: pid}} <- workers, do: pid

    if running == [] do
      Process.delete(:settling)
      workers
    else
      receive do
        message -> workers |> receive_message(message) |> settle()
      after
        1 ->
          note_hang(running)

          case blocked?(running, dead(workers), stuck) do
            true ->
              Process.delete(:settling)
              drain(workers, stuck)

            # Somebody tries again right now, or still has to a few times
            false -> settle(workers, stuck)
            since -> settle(workers, since)
          end
      end
    end
  end

  # For mistakes in this script
  defp note_hang(running) do
    now = System.monotonic_time(:millisecond)

    case Process.get(:settling) do
      {^running, since} when now - since > 20_000 ->
        for pid <- running, do: IO.inspect(Process.info(pid, :current_stacktrace), label: "hangs")
        raise "hangs"

      {^running, _} ->
        :ok

      _ ->
        Process.put(:settling, {running, now})
    end
  end

  # What arrived before the workers were blocked
  defp drain(workers, stuck) do
    receive do
      message -> workers |> receive_message(message) |> settle(stuck)
    after
      0 -> workers
    end
  end

  defp receive_message(workers, {:ready, index, pid}), do: Map.update!(workers, index, &%{&1 | state: :ready, permit: pid})
  defp receive_message(workers, {:done, index}), do: Map.update!(workers, index, &%{&1 | state: :done})

  defp receive_message(workers, {:DOWN, _, :process, pid, reason}) do
    case Enum.find(workers, fn {_, worker} -> worker.pid == pid and worker.state != :done end) do
      nil ->
        workers

      {index, worker} ->
        :ets.insert(:locks_log, {:erlang.unique_integer([:monotonic]), index, "end", ended(reason)})
        Map.put(workers, index, %{worker | state: :dead})
    end
  end

  defp ended(:killed), do: "killed"
  defp ended({error, _} = reason) when is_exception(error), do: if(Worker.boom?(error), do: "boom", else: inspect(reason))
  defp ended(reason), do: reason |> inspect() |> String.slice(0, 200)

  defp dead(workers), do: for({_, %{state: :dead, pid: pid}} <- workers, do: pid)

  defp blocked?(running, dead, stuck) do
    {asking, holding} = ets_locks()
    waiting = asking ++ (for {_, _, tid, _, _} <- :mnesia.system_info(:lock_queue) |> Enum.map(&queued/1), do: tid)
    restarting = Enum.filter(running -- waiting, &restarting?/1)

    cond do
      # The lock managers still have to notice that somebody died
      Enum.any?(dead, &(&1 in holding or &1 in mnesia_holders())) -> false
      running -- (waiting ++ restarting) != [] -> false
      restarting == [] -> true
      true -> stuck?(stuck, length(restarting))
    end
  end

  defp queued(entry) when is_tuple(entry), do: {nil, nil, entry |> Tuple.to_list() |> Enum.find_value(&tid/1), nil, nil}
  defp tid({:tid, _, pid}), do: pid
  defp tid(_), do: nil
  defp mnesia_holders, do: for({_, _, {:tid, _, pid}} <- :mnesia.system_info(:held_locks), do: pid)

  # A transaction that does not get a lock starts again after a while. It is blocked when that happens several
  # times and nothing else does.
  defp stuck?(stuck, count) do
    restarts = :mnesia.system_info(:transaction_restarts)

    case stuck do
      nil -> {:since, restarts}
      {:since, before} when restarts - before >= 4 * count -> true
      since -> since
    end
  end

  defp restarting?(pid) do
    case Process.info(pid, :current_stacktrace) do
      {_, trace} -> Enum.any?(trace, fn {module, name, _, _} -> {module, name} == {:mnesia_tm, :restart} end)
      nil -> false
    end
  end

  defp ets_locks do
    case Process.whereis(LockManager) do
      nil ->
        {[], []}

      manager ->
        state = :sys.get_state(manager)
        asking = for {_, %{queue: queue}} <- state.tables, {{pid, _}, _, _} <- queue, do: pid
        {asking, for({_, transaction} <- state.transactions, do: transaction.pid)}
    end
  end

  # Locks and processes that should be gone
  defp left do
    {asking, holding} = ets_locks()
    length(asking) + length(holding) + length(mnesia_holders())
  end
end

# Transactions that Mnesia starts again wait for a random time, up to half a second. Shorter waits do not
# change anything else.
for path <- [:code.lib_dir(:mnesia)] do
  source = File.read!("#{path}/src/mnesia_lib.erl")
  patched = String.replace(source, "    Dup + rand:uniform(MaxIntv).", "    _ = Dup + MaxIntv, rand:uniform(4).")
  if patched == source, do: raise("nothing to patch")
  file = Path.join(System.tmp_dir!(), "mnesia_lib_#{System.pid()}")
  File.mkdir_p!(file)
  File.write!("#{file}/mnesia_lib.erl", patched)
  {:ok, module, binary} = :compile.file(~c"#{file}/mnesia_lib.erl", [:binary, {:i, ~c"#{path}/src"}])
  File.rm_rf!(file)
  :code.unstick_mod(module)
  {:module, _} = :code.load_binary(module, ~c"mnesia_lib.erl", binary)
end

[scenarios, results | times] = System.argv()
times = if times == [], do: 8, else: String.to_integer(hd(times))
Logger.configure(level: :none)
Application.put_env(:ash, :warn_on_transaction_hooks?, false)
Application.put_env(:mnesia, :dir, ~c"/tmp/none")
:ok = :mnesia.start()
for resource <- [Locks.Vault, Locks.Item], do: {:atomic, :ok} = :mnesia.create_table(resource, attributes: [:_pkey, :val])

uses_mnesia? = fn scenario -> JSON.encode!(scenario) =~ ~r/"(Vault|Item)"/ end

File.open!(results, [:write, :utf8], fn file ->
  for line <- File.stream!(scenarios) do
    scenario = JSON.decode!(line)
    first = Locks.Schedule.run(scenario)
    # Several workers that go on at the same time can overtake each other
    mnesia? = uses_mnesia?.(scenario)
    several? = (mnesia? and length(scenario["workers"]) > 2) or Locks.Schedule.races?(first, mnesia?)
    more = if several?, do: for(_ <- 2..times, do: Locks.Schedule.run(scenario)), else: []
    outcomes = Enum.uniq([first | more])
    races? = Enum.any?(outcomes, &Locks.Schedule.races?(&1, mnesia?))
    skip = Enum.any?(outcomes, & &1["skip"])
    for %{"left" => left} when left > 0 <- outcomes, do: IO.puts("#{scenario["id"]}: #{left} locks are left")
    outcomes = Enum.map(outcomes, &Map.take(&1, ["steps", "tables"]))
    IO.write(file, [JSON.encode!(%{"id" => scenario["id"], "skip" => skip, "races" => races?, "outcomes" => outcomes}), "\n"])
  end
end)
