# Turns requests of `generate.exs` into others that read twice: `again.exs <seed> <requests> <new requests>`.
# Reads also return the query that ran, which is then read again, and records that were found by their primary key are
# reloaded.

defmodule Q.Again do
  defp chance(percent), do: :rand.uniform(100) <= percent
  defp pick(list), do: Enum.random(list)

  def request(%{"op" => "read", "pages" => _}), do: []
  def request(%{"op" => "read"} = request), do: [%{request | "op" => "read_query"}]

  def request(%{"op" => "get"} = request) do
    [Map.merge(request, %{"op" => "reload", "read_opts" => %{}, "missing" => chance(15)}) | if(chance(60), do: [tenant()], else: [])]
  end

  def request(_), do: []

  # The tenant is known from the first read
  defp tenant do
    {resource, tenants} = pick([{"Customer", [1, 2]}, {"Ticket", [1, 2]}, {"Doc", ["acme", "zeta"]}, {"Sheet", ["acme", "zeta", nil]}])
    tenant = pick(tenants)
    opts = %{} |> put(20, "tenant", pick(tenants) || "acme") |> put(20, "not_found_error?", chance(50)) |> put(20, "authorize?", chance(50))
    opts = if resource in ["Ticket", "Sheet"] and chance(40), do: Map.put(opts, "load", [if(resource == "Ticket", do: "customer", else: "doc")]), else: opts
    request = %{"op" => "reload", "r" => resource, "id" => pick(1..5), "read_opts" => %{"tenant" => tenant}, "opts" => opts, "missing" => chance(10)}
    if chance(30), do: Map.put(request, "layer", "mnesia"), else: request
  end

  defp put(map, percent, key, value), do: if(chance(percent), do: Map.put(map, key, value), else: map)
end

[seed, requests, file] = System.argv()
:rand.seed(:exsss, String.to_integer(seed))

requests
|> File.stream!()
|> Stream.flat_map(&(&1 |> JSON.decode!() |> Q.Again.request()))
|> Stream.map(&(JSON.encode!(&1) <> "\n"))
|> Enum.into(File.stream!(file))
