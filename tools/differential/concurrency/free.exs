# Many workers at the same time, without any order: `free.exs [<workers> <times>]` prints what is left of
# their work, and which errors there were. `free.rs` next to the test asserts the same about the port.

for file <- ~w(worker resources), do: Code.require_file("#{file}.exs", __DIR__)

defmodule Locks.Free do
  @layers [Locks.Account, Locks.Plain, Locks.Vault]
  @records 4

  def clear(Locks.Vault), do: {:atomic, :ok} = :mnesia.clear_table(Locks.Vault)
  def clear(resource), do: Ash.DataLayer.Ets.stop(resource)

  def run(workers, times) do
    for mode <- ~w(bump slow_bump versioned upsert bulk_atomic bulk_stream transfer crash)a, resource <- @layers do
      clear(resource)
      for id <- 1..@records, do: Ash.Seed.seed!(resource, %{id: id, name: "r#{id}", n: 0, version: 1})

      errors =
        1..workers
        |> Enum.map(fn worker ->
          Task.async(fn ->
            :rand.seed(:exsss, {worker, 1, 1})
            for n <- 1..times, do: operation(mode, resource, worker, n)
          end)
        end)
        |> Task.await_many(300_000)
        |> List.flatten()
        |> Enum.frequencies()

      records = Ash.read!(resource)
      sum = Enum.sum_by(records, &(&1.n || 0))
      IO.puts("#{mode} #{inspect(resource)}: #{length(records)} records, sum #{sum} #{inspect(errors)}")
    end
  end

  defp result({:ok, _}), do: :ok
  defp result(:ok), do: :ok
  defp result(%Ash.BulkResult{status: status, errors: errors}), do: if(errors in [nil, []], do: status, else: result({:error, hd(errors)}))
  defp result({:error, error}), do: error |> Locks.Encode.error() |> String.slice(0, 90)

  # What a program does about a deadlock
  defp again(run) do
    case result(run.()) do
      "unknown | deadlock" <> _ -> [:deadlock | List.wrap(again(run))]
      "unknown | :nomore" -> [:nomore | List.wrap(again(run))]
      other -> other
    end
  end

  defp operation(:bump, resource, _, _), do: result(Ash.update(struct_of(resource, 1), %{by: 1}, action: :bump, notify?: false))
  defp operation(:slow_bump, resource, _, _), do: result(Ash.update(struct_of(resource, 1), %{by: 1}, action: :slow_bump))

  # Reads and tries again until nobody else was faster
  defp operation(:versioned, resource, worker, n) do
    record = Ash.get!(resource, 1)

    case result(Ash.update(record, %{n: record.n + 1}, action: :slow_versioned)) do
      "invalid | StaleRecord" <> _ -> [:stale | List.wrap(operation(:versioned, resource, worker, n))]
      other -> other
    end
  end

  defp operation(:upsert, resource, worker, n) do
    input = %{id: worker * 1000 + n, name: "one", n: 1}
    result(Ash.create(resource, input, upsert?: true, upsert_identity: :by_name, upsert_fields: [:n]))
  end

  defp operation(:bulk_atomic, resource, _, _), do: again(fn -> bulk(resource, [:atomic, :stream]) end)
  defp operation(:bulk_stream, resource, _, _), do: again(fn -> bulk(resource, [:stream]) end)

  defp operation(:transfer, resource, _, _), do: again(fn -> transfer(resource, false) end)

  defp operation(:crash, resource, _, _) do
    crash? = :rand.uniform(3) == 1

    again(fn ->
      try do
        transfer(resource, crash?)
      rescue
        _ -> {:ok, :crashed}
      end
    end)
  end

  defp bulk(resource, strategy), do: Ash.bulk_update(resource, :slow_bump, %{by: 1}, strategy: strategy, transaction: :all, return_errors?: true)

  defp transfer(resource, crash?) do
    [from, to] = Enum.take_random(1..@records, 2)

    Ash.transact(resource, fn ->
      with {:ok, _} <- Ash.update(struct_of(resource, from), %{by: -1}, action: :slow_bump),
           _ = if(crash?, do: raise("boom")),
           {:ok, record} <- Ash.update(struct_of(resource, to), %{by: 1}, action: :slow_bump),
           do: {:ok, record}
    end)
  end

  defp struct_of(resource, id), do: struct(resource, id: id, name: "r#{id}", n: 0, version: 1, __meta__: %Ecto.Schema.Metadata{state: :loaded, schema: resource})
end

Logger.configure(level: :none)
Locks.Worker.share(self(), %{"free" => true, "workers" => []})
Application.put_env(:mnesia, :dir, ~c"/tmp/none")
:ok = :mnesia.start()
{:atomic, :ok} = :mnesia.create_table(Locks.Vault, attributes: [:_pkey, :val])
[workers, times] = if System.argv() == [], do: [8, 50], else: Enum.map(System.argv(), &String.to_integer/1)
Locks.Free.run(workers, times)
