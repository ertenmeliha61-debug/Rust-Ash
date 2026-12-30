# What calls the `modify_query` of an action, and what it changes: `modify_query.exs <file>`.
# Every line of the file is the name of an operation, what `modify_query` did, the queries it was called with, and
# the result.

defmodule M.Modify do
  def start(how), do: Application.put_env(:ash, :modify, {how, []})
  def calls, do: Application.get_env(:ash, :modify) |> elem(1) |> Enum.reverse()

  def modify(query, data_layer_query) do
    {how, calls} = Application.get_env(:ash, :modify)
    call = "#{query.action.name} limit #{query.limit || "-"} offset #{query.offset} sort #{length(query.sort)}"
    Application.put_env(:ash, :modify, {how, [call | calls]})

    case how do
      "nothing" -> {:ok, data_layer_query}
      "limits" -> Ash.DataLayer.limit(data_layer_query, 1, query.resource)
      "filters" -> Ash.DataLayer.filter(data_layer_query, Ash.Filter.parse!(query.resource, id: [greater_than: 2]), query.resource)
      "fails" -> {:error, "refused"}
    end
  end
end

defmodule M.Post do
  use Ash.Resource, domain: M.Domain, data_layer: Ash.DataLayer.Ets

  attributes do
    attribute :id, :integer, primary_key?: true, allow_nil?: false, public?: true
    attribute :n, :integer, public?: true
  end

  relationships do
    has_many :comments, M.Comment, read_action: :modified, public?: true

    has_many :two_comments, M.Comment do
      read_action :modified
      destination_attribute :post_id
      sort id: :desc
      limit 2
    end

    has_one :last_comment, M.Comment do
      from_many? true
      read_action :modified
      destination_attribute :post_id
      sort id: :desc
    end
  end

  aggregates do
    count :comment_count, :comments
    sum :comment_sum, :comments, :n
  end

  actions do
    defaults [:read, :destroy, create: :*, update: :*]
  end
end

defmodule M.Comment do
  use Ash.Resource, domain: M.Domain, data_layer: Ash.DataLayer.Ets

  attributes do
    attribute :id, :integer, primary_key?: true, allow_nil?: false, public?: true
    attribute :n, :integer, public?: true
  end

  relationships do
    belongs_to :post, M.Post, attribute_type: :integer, public?: true, attribute_public?: true
  end

  calculations do
    calculate :double, :integer, expr(n * 2), public?: true
  end

  actions do
    defaults [:destroy, create: :*, update: :*]

    read :read do
      primary? true
      pagination keyset?: true, offset?: true, required?: false, countable: true
    end

    read :modified do
      pagination keyset?: true, offset?: true, required?: false, countable: true
      modify_query &M.Modify.modify/2
    end

    update :bump do
      change atomic_update(:n, expr(n + 1))
    end

    update :slow_bump do
      require_atomic? false
      change fn changeset, _ -> Ash.Changeset.force_change_attribute(changeset, :n, 9) end
    end
  end
end

defmodule M.Domain do
  use Ash.Domain, validate_config_inclusion?: false

  resources do
    resource M.Post
    resource M.Comment
  end
end

defmodule M.Run do
  require Ash.Query

  def operations do
    query = M.Comment |> Ash.Query.for_read(:modified) |> Ash.Query.sort(:id)
    plain = Ash.Query.for_read(M.Comment, :modified)

    [
      {"read", fn -> Ash.read(query) end},
      {"read a query without an action", fn -> M.Comment |> Ash.Query.sort(:id) |> Ash.read(action: :modified) end},
      {"limit and offset", fn -> query |> Ash.Query.limit(3) |> Ash.Query.offset(1) |> Ash.read() end},
      {"offset page", fn -> Ash.read(query, page: [limit: 2, offset: 1]) end},
      {"counted offset page", fn -> Ash.read(query, page: [limit: 2, offset: 1, count: true]) end},
      {"counted keyset page", fn -> Ash.read(query, page: [limit: 2, count: true]) end},
      {"read_one", fn -> query |> Ash.Query.filter(id == 3) |> Ash.read_one() end},
      {"read_one of many", fn -> Ash.read_one(query) end},
      {"read_first", fn -> Ash.read_first(query) end},
      {"get", fn -> Ash.get(M.Comment, 3, action: :modified) end},
      {"get another", fn -> Ash.get(M.Comment, 1, action: :modified, not_found_error?: false) end},
      {"count", fn -> Ash.count(query) end},
      {"exists", fn -> Ash.exists(query) end},
      {"sum", fn -> Ash.sum(query, :n) end},
      {"list", fn -> Ash.list(query, :n) end},
      {"first", fn -> Ash.first(query, :id) end},
      {"aggregate", fn -> Ash.aggregate(plain, [{:c, :count}, {:m, :max, field: :n}]) end},
      {"aggregate of a limited query", fn -> plain |> Ash.Query.sort(:id) |> Ash.Query.limit(3) |> Ash.aggregate([{:c, :count}]) end},
      {"stream by keyset", fn -> {:ok, query |> Ash.stream!(stream_with: :keyset, batch_size: 2) |> Enum.to_list()} end},
      {"stream by offset", fn -> {:ok, query |> Ash.stream!(stream_with: :offset, batch_size: 2) |> Enum.to_list()} end},
      {"stream at once", fn -> {:ok, query |> Ash.stream!(stream_with: :full_read, batch_size: 2) |> Enum.to_list()} end},
      {"distinct", fn -> query |> Ash.Query.distinct(:post_id) |> Ash.read() end},
      {"calculation in the filter", fn -> query |> Ash.Query.filter(double > 4) |> Ash.read() end},
      {"load a calculation", fn -> query |> Ash.Query.load(:double) |> Ash.read() end},
      {"load on records", fn -> M.Comment |> Ash.Query.sort(:id) |> Ash.read!() |> Ash.load(Ash.Query.load(plain, :double)) end},
      {"load on records again", fn -> M.Comment |> Ash.Query.sort(:id) |> Ash.read!() |> Ash.load(Ash.Query.load(plain, [:n, post: :comment_count])) end},
      {"load a relationship", fn -> load(:comments) end},
      {"load a limited relationship", fn -> load(:two_comments) end},
      {"load the last one", fn -> load(:last_comment) end},
      {"load with a query", fn -> load(comments: M.Comment |> Ash.Query.sort(id: :desc) |> Ash.Query.limit(1)) end},
      {"load a page", fn -> load(comments: M.Comment |> Ash.Query.sort(:id) |> Ash.Query.page(limit: 1, count: true)) end},
      {"load an aggregate", fn -> load([:comment_count, :comment_sum]) end},
      {"aggregate in a filter", fn -> M.Post |> Ash.Query.filter(comment_count > 0) |> Ash.Query.sort(:id) |> Ash.read() end},
      {"exists in a filter", fn -> M.Post |> Ash.Query.filter(exists(comments, n > 1)) |> Ash.Query.sort(:id) |> Ash.read() end},
      {"relationship in a filter", fn -> M.Post |> Ash.Query.filter(comments.n > 1) |> Ash.Query.sort(:id) |> Ash.read() end},
      {"bulk update", fn -> query |> Ash.bulk_update(:bump, %{}, bulk()) |> bulk_result() end},
      {"bulk update in batches", fn -> query |> Ash.bulk_update(:slow_bump, %{}, [strategy: :stream] ++ bulk()) |> bulk_result() end},
      {"bulk destroy", fn -> query |> Ash.bulk_destroy(:destroy, %{}, bulk()) |> bulk_result() end},
      {"bulk destroy in batches", fn -> query |> Ash.bulk_destroy(:destroy, %{}, [strategy: :stream] ++ bulk()) |> bulk_result() end},
      {"data_layer_query", fn -> run_data_layer_query(Ash.data_layer_query(query)) end},
      {"query for the data layer", fn -> with({:ok, query} <- Ash.Query.data_layer_query(query), do: Ash.DataLayer.run_query(query, M.Comment)) end},
      {"combination", fn -> plain |> Ash.Query.combination_of([Ash.Query.Combination.base(filter: [n: 1]), Ash.Query.Combination.union(filter: [n: 3])]) |> Ash.Query.sort(:id) |> Ash.read() end},
      {"prepared, but not run", fn -> {:ok, Ash.can?(query, nil)} end}
    ]
  end

  defp bulk, do: [return_records?: true, return_errors?: true]
  defp load(what), do: M.Post |> Ash.Query.sort(:id) |> Ash.read!() |> Ash.load(what)
  defp bulk_result(%{status: status, records: records, errors: errors}), do: {:ok, %{status: status, records: records && Enum.sort_by(records, & &1.id), errors: length(errors || [])}}
  defp run_data_layer_query({:ok, %{query: query}}), do: Ash.DataLayer.run_query(query, M.Comment)
  defp run_data_layer_query(other), do: other

  def run(operation, how) do
    for resource <- [M.Post, M.Comment], record <- Ash.read!(resource), do: Ash.destroy!(record)
    for id <- 1..2, do: Ash.create!(M.Post, %{id: id, n: id})
    for id <- 1..5, do: Ash.create!(M.Comment, %{id: id, n: rem(id, 4), post_id: rem(id, 2) + 1})
    M.Modify.start(how)

    result =
      try do
        encode(operation.())
      rescue
        error -> %{raised: errors(error)}
      end

    %{calls: M.Modify.calls(), result: result}
  end

  defp encode({:ok, value}), do: encode(value)
  defp encode({:error, error}), do: %{error: errors(error)}
  defp encode(%{results: results} = page), do: %{results: encode(results), more: page.more?, count: page.count}
  defp encode(%M.Post{} = post), do: "post #{post.id}" <> Enum.map_join([:comments, :two_comments, :last_comment, :comment_count, :comment_sum], &loaded(&1, Map.get(post, &1)))
  defp encode(%M.Comment{} = comment), do: "#{comment.id}:#{comment.n}" <> loaded(:double, comment.double) <> loaded(:post, comment.post)
  defp encode(%{status: status} = result), do: %{status: to_string(status), records: encode(result.records), errors: result.errors}
  defp encode(list) when is_list(list), do: Enum.map(list, &encode/1)
  defp encode(%{} = map), do: Map.new(map, fn {key, value} -> {to_string(key), encode(value)} end)
  defp encode(value), do: value

  defp loaded(_, %Ash.NotLoaded{}), do: ""
  defp loaded(name, value), do: " #{name} " <> JSON.encode!(encode(value))

  defp errors(error) do
    error |> Ash.Error.to_error_class() |> Map.get(:errors) |> Enum.map(fn
      %Ash.Error.Unknown.UnknownError{error: text} when is_binary(text) -> text
      %name{} -> name |> Module.split() |> List.last()
    end)
  end
end

[file] = System.argv()
Logger.configure(level: :error)

for {name, operation} <- M.Run.operations(), how <- ~w(nothing limits filters fails) do
  JSON.encode!([name, how, M.Run.run(operation, how)]) <> "\n"
end
|> then(&File.write!(file, &1))
