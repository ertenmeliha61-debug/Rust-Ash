# Diagrams and documents about domains, which are made of the given resources.
defmodule Diagrams do
  @doc "The source of domains with a few resources each."
  def domains(resources) do
    resources
    |> Enum.chunk_every(5)
    |> Enum.with_index(1)
    |> Enum.map_join("\n", fn {resources, index} ->
      """
      defmodule Diagram.Domain#{index} do
        use Ash.Domain, validate_config_inclusion?: false

        resources do
      #{Enum.map_join(resources, "\n", &"    resource #{inspect(&1)}")}
        end
      end
      """
    end)
  end

  @doc """
  The source of resources with random policies, of the kind that the original draws correctly. It is
  wrong about `authorize_unless`, bypasses with several checks, checks after which nothing is decided,
  conditions that are never true, and those of which only a part is `always()`.
  """
  def charts(count, seed) do
    :rand.seed(:exsss, {seed, 3, 3})

    for index <- 1..count, into: "" do
      """
      defmodule Diagram.Chart#{index} do
        use Ash.Resource, domain: World.Domain, authorizers: [Ash.Policy.Authorizer]

        attributes do
          uuid_primary_key :id
          attribute :name, :string, public?: true
        end

        actions do
          defaults [:read, :destroy, create: :*, update: :*]
        end

        policies do
      #{for _ <- 1..:rand.uniform(4), into: "", do: policy()}  end
      end
      """
    end
  end

  @checks ["actor_present()", "action(:read)", "action_type([:create, :read])", "changing_attributes([:name])", "actor_attribute_equals(:admin, true)", "expr(name == \"x\")", "always()", "never()"]
  defp policy do
    kind = Enum.random(["policy", "policy", "bypass"])
    condition = Enum.random(["always()", "[actor_present(), action(:update)]" | @checks -- ["never()"]])
    checks = if kind == "bypass", do: [], else: for(_ <- 1..3//1, :rand.uniform(2) == 1, do: Enum.random(["authorize_if", "forbid_if", "forbid_unless"]) <> " " <> Enum.random(@checks))
    description = if :rand.uniform(3) == 1, do: ["description \"About it\""], else: []
    lines = description ++ checks ++ ["authorize_if " <> Enum.random(@checks)]
    "    #{kind} #{condition} do\n#{Enum.map_join(lines, "\n", &("      " <> &1))}\n    end\n"
  end

  def cases(domains, resources, charts, signals) do
    everything = [show_private?: true, name: :full, indent: "  "]

    texts =
      for domain <- domains do
        %{
          "domain" => inspect(domain),
          "livebook" => text(fn -> Ash.Domain.Info.Livebook.overview([domain]) end),
          "class" => text(fn -> Ash.Domain.Info.Diagram.mermaid_class_diagram([domain], everything) end),
          "er" => text(fn -> Ash.Domain.Info.Diagram.mermaid_er_diagram(domain, everything) end)
        }
      end

    charts = for resource <- charts, do: %{"resource" => inspect(resource), "policies" => text(fn -> Ash.Policy.Chart.Mermaid.chart(resource) end)}

    # Resources that could not be compiled leave this module behind
    for {listeners, _} <- :code.all_loaded(), "Elixir.Ash.Signals.Listeners." <> resource <- [to_string(listeners)], not Ash.Resource.Info.resource?(Module.concat([resource])) do
      :code.delete(listeners)
      :code.purge(listeners)
    end

    entries =
      for entry <- Ash.Signals.Graph.build(resources: resources, signal_modules: signals) do
        %{entry | emitters: Enum.sort_by(entry.emitters, &{inspect(&1.resource), &1.action}), listeners: entry.listeners |> Enum.filter(&(&1.resource in resources)) |> Enum.sort_by(&{inspect(&1.resource), &1.name})}
      end

    graph = %{"signals" => Enum.map(signals, &inspect/1), "text" => Ash.Signals.Graph.text(entries), "mermaid" => Ash.Signals.Graph.mermaid(entries)}
    texts ++ charts ++ [graph]
  end

  # The type of averages is not a module, which raises when only the last part of it is shown
  defp text(function) do
    function.() |> IO.iodata_to_binary() |> String.replace(":float ", "Ash.Type.Float ")
  rescue
    error -> %{"raised" => Exception.message(error)}
  end
end
