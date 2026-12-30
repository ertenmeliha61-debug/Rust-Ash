# Runs requests against the original: `mix run --no-compile run.exs seeds.json requests.jsonl results.jsonl`.
# Every line of `requests.jsonl` is a request, see `generate.exs`, and becomes a line of the results.

Code.require_file("codec.exs", __DIR__)

[seeds, requests, results] = System.argv()

if System.get_env("DEFAULT_PAGES") do
  Application.put_env(:ash, :default_page_type, :offset)
  Application.put_env(:ash, :show_keysets_for_all_actions?, true)
end

source = File.read!(Path.join(__DIR__, "resources.ex"))

for layer <- ["Ets", "Mnesia"] do
  source
  |> String.replace("Q.Ets", "Q.#{layer}")
  |> String.replace("LAYER", "Ash.DataLayer.#{layer}")
  |> Code.compile_string("resources.ex")
end

File.rm_rf!("Mnesia.nonode@nohost")
Ash.DataLayer.Mnesia.start(Q.Mnesia.Domain)

for [name, tenant, records] <- JSON.decode!(File.read!(seeds)), layer <- [Ets, Mnesia] do
  resource = Module.concat([Q, layer, name])
  for record <- records, do: Ash.Seed.seed!(resource, Q.Codec.decode(record, layer), tenant: tenant)
end

requests
|> File.stream!()
|> Task.async_stream(
  fn line ->
    request = JSON.decode!(line)
    layer = if request["layer"] == "mnesia", do: Mnesia, else: Ets
    JSON.encode!(Q.Runner.run(request, layer)) <> "\n"
  end,
  timeout: 60_000,
  max_concurrency: 6
)
|> Stream.map(fn {:ok, line} -> line end)
|> Enum.into(File.stream!(results))
