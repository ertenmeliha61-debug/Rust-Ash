# Runs cases with the original: `mix run record.exs cases.jsonl results.jsonl`.
# A line of the input is a case, and a line of the output is the list of the results of its requests.
Code.require_file("support.exs", __DIR__)
Logger.configure(level: :none)
:logger.add_handler(:diff, Diff.Logs, %{})
:logger.remove_handler(:default)
[input, output] = System.argv()
Process.flag(:trap_exit, true)

# Settings are global, so the cases with the same ones run together.
results =
  input
  |> File.stream!()
  |> Stream.map(&Jason.decode!/1)
  |> Enum.with_index()
  |> Enum.group_by(fn {w, _} -> w["config"] || %{} end)
  |> Enum.flat_map(fn {_, cases} ->
    cases
    |> Task.async_stream(
      fn {w, index} ->
        # Some requests make the original run out of memory.
        Process.flag(:max_heap_size, %{size: 100_000_000, kill: true, error_logger: false})
        result =
          try do
            Diff.Case.run(w)
          rescue
            error -> %{"invalid" => Exception.message(error)}
          end
        {index, Jason.encode!(result)}
      end,
      timeout: 60_000, on_timeout: :kill_task, zip_input_on_exit: true
    )
    |> Enum.map(fn
      {:ok, result} -> result
      {:exit, {{_, index}, reason}} -> {index, Jason.encode!(%{"killed" => inspect(reason)})}
    end)
  end)
  |> Enum.sort()

File.write!(output, Enum.map(results, fn {_, line} -> [line, "\n"] end))
