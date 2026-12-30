# What expressions can be made of by an application: composite types, types that overload operators, custom expressions,
# and functions that expressions call. The same is in crates/ash/tests/differential/exprs/special.rs.

defmodule Diff.Functions do
  def upcase(text), do: text && String.upcase(to_string(text))
  def add(left, right), do: left && right && left + right
  def distance(left, right), do: left && right && abs(String.length(left) - String.length(right))
  def five, do: 5
  def nothing, do: nil
  def pair(left, right), do: %{left: left, right: right}
  def big(number), do: is_integer(number) and number > 2
  def boom(_), do: raise(ArgumentError, "boom")
  def one_of(money, list), do: money && list && Enum.any?(list, &(&1.currency == money.currency))
end

defmodule Diff.Money do
  import Ash.Type.Comparable, only: [defcomparable: 3]
  defstruct [:currency, :amount]

  defcomparable left :: __MODULE__, right :: __MODULE__ do
    Comp.compare([left.amount, left.currency], [right.amount, right.currency])
  end
end

defmodule Diff.MoneyType do
  use Ash.Type
  alias Ash.Query.Operator
  alias Diff.Money

  @impl true
  def storage_type(_), do: :money
  @impl true
  def composite?(_), do: true
  @impl true
  def composite_types(_), do: [{:currency, Ash.Type.String, []}, {:amount, :total, Ash.Type.Integer, []}]
  @impl true
  def matches_type?(value, _), do: is_struct(value, Money)

  @impl true
  def cast_input(nil, _), do: {:ok, nil}
  def cast_input(%Money{} = money, _), do: {:ok, money}

  def cast_input({currency, amount}, _) when is_binary(currency) and is_integer(amount),
    do: {:ok, %Money{currency: currency, amount: amount}}

  def cast_input(%{currency: currency, amount: amount}, constraints), do: cast_input({currency, amount}, constraints)
  def cast_input(_, _), do: {:error, "is not money"}
  @impl true
  def cast_stored(value, constraints), do: cast_input(value, constraints)
  @impl true
  def dump_to_native(value, _), do: {:ok, value}

  @impl true
  def operator_overloads do
    %{
      :+ => %{[__MODULE__, __MODULE__] => __MODULE__},
      :- => %{[__MODULE__, __MODULE__] => __MODULE__},
      :* => %{[__MODULE__, :integer] => __MODULE__, [:integer, __MODULE__] => __MODULE__},
      # The type of the result is the one that evaluates the operator.
      :< => %{[__MODULE__, __MODULE__] => __MODULE__, [__MODULE__, :integer] => __MODULE__},
      :> => %{[__MODULE__, __MODULE__] => :boolean},
      :in => %{[__MODULE__, Diff.MoneyList] => __MODULE__}
    }
  end

  @impl true
  def evaluate_operator(%Operator.Basic.Plus{left: %{currency: same} = left, right: %{currency: same} = right}),
    do: {:known, %{left | amount: left.amount + right.amount}}

  def evaluate_operator(%Operator.Basic.Minus{left: %{currency: same} = left, right: %{currency: same} = right}),
    do: {:known, %{left | amount: left.amount - right.amount}}

  def evaluate_operator(%Operator.Basic.Times{left: %Money{} = left, right: right}),
    do: {:known, %{left | amount: left.amount * right}}

  def evaluate_operator(%Operator.Basic.Times{left: left, right: right}), do: {:known, %{right | amount: left * right.amount}}
  def evaluate_operator(%Operator.LessThan{left: left, right: %Money{} = right}), do: {:known, left.amount < right.amount}
  def evaluate_operator(%Operator.LessThan{left: left, right: right}), do: {:known, left.amount < right}
  def evaluate_operator(_), do: :unknown

  @impl true
  def operator_expression(%Operator.In{}), do: {:ok, Diff.Expressions.OneOf}
  def operator_expression(_), do: :unknown
end

defmodule Diff.MoneyList do
  use Ash.Type

  @impl true
  def storage_type(_), do: :money_list
  @impl true
  def matches_type?(value, _),
    do: (is_list(value) or is_struct(value, MapSet)) and Enum.any?(value) and Enum.all?(value, &is_struct(&1, Diff.Money))
  @impl true
  def cast_input(value, constraints), do: if(is_nil(value) or matches_type?(value, constraints), do: {:ok, value}, else: :error)
  @impl true
  def cast_stored(value, constraints), do: cast_input(value, constraints)
  @impl true
  def dump_to_native(value, _), do: {:ok, value}
end

defmodule Diff.Coord do
  use Ash.Type

  @impl true
  def storage_type(_), do: :point
  @impl true
  def composite?(_), do: true
  @impl true
  def composite_types(_), do: [{:x, Ash.Type.Integer, []}, {:y, Ash.Type.Float, []}]
  @impl true
  def cast_input(nil, _), do: {:ok, nil}
  def cast_input({x, y}, _) when is_integer(x) and is_float(y), do: {:ok, %{x: x, y: y}}
  def cast_input(%{x: x, y: y}, constraints), do: cast_input({x, y}, constraints)
  def cast_input(_, _), do: :error
  @impl true
  def cast_stored(value, constraints), do: cast_input(value, constraints)
  @impl true
  def dump_to_native(nil, _), do: {:ok, nil}
  def dump_to_native(%{x: x, y: y}, _), do: {:ok, {x, y}}
end

defmodule Diff.Weight do
  use Ash.Type.NewType, subtype_of: :map

  @impl true
  def cast_input(kg, _) when is_integer(kg), do: {:ok, %{kg: kg}}
  def cast_input(value, _) when (is_map(value) and not is_struct(value)) or is_nil(value), do: {:ok, value}
  def cast_input(_, _), do: :error

  @impl true
  def operator_overloads do
    %{
      :>= => %{[__MODULE__, __MODULE__] => __MODULE__, [__MODULE__, :integer] => {[__MODULE__, __MODULE__], __MODULE__}},
      :<= => %{[__MODULE__, __MODULE__] => :boolean, [:integer, __MODULE__] => :boolean}
    }
  end

  # `:<=` is left to the operator
  @impl true
  def evaluate_operator(%Ash.Query.Operator.GreaterThanOrEqual{left: %{kg: left}, right: %{kg: right}}), do: {:known, left >= right}
  def evaluate_operator(_), do: :unknown
end

defmodule Diff.Expressions do
  defmodule Distance do
    use Ash.CustomExpression, name: :distance, arguments: [[:string, :string]], predicate?: true

    def expression(layer, [left, right]) when layer in [Ash.DataLayer.Ets, Ash.DataLayer.Simple],
      do: {:ok, expr(fragment(&:"Elixir.Diff.Functions".distance/2, ^left, ^right))}

    def expression(_, _), do: :unknown
  end

  defmodule Doubled do
    use Ash.CustomExpression, name: :doubled, arguments: [[:integer], [:float]]
    def expression(_, [value]), do: {:ok, expr(^value * 2)}
  end

  defmodule Inside do
    use Ash.CustomExpression,
      name: :inside,
      arguments: [[:integer, :integer, {:integer, min: 0}], [:date, :date, :date]],
      predicate?: true

    def expression(_, [value, low, high]), do: {:ok, expr(^value >= ^low and ^value <= ^high)}
  end

  defmodule Nowhere do
    use Ash.CustomExpression, name: :nowhere, arguments: [[:term]]
    def expression(_, _), do: :unknown
  end

  defmodule EtsOnly do
    use Ash.CustomExpression, name: :ets_only, arguments: [[:integer]]
    def expression(Ash.DataLayer.Ets, [value]), do: {:ok, expr(^value + 100)}
    def expression(_, _), do: :unknown
  end

  defmodule MemoryOnly do
    use Ash.CustomExpression, name: :memory_only, arguments: [[:integer]]
    def expression(Ash.DataLayer.Simple, [value]), do: {:ok, expr(^value + 200)}
    def expression(_, _), do: :unknown
  end

  defmodule Cheap do
    use Ash.CustomExpression, name: :cheap, arguments: [[Diff.MoneyType, {:integer, min: 0}]]
    def expression(_, [price, limit]), do: {:ok, expr(^price < ^limit)}
  end

  defmodule OneOf do
    use Ash.CustomExpression, name: :one_of, arguments: [[Diff.MoneyType, Diff.MoneyList]]
    def expression(_, [price, list]), do: {:ok, expr(fragment(&:"Elixir.Diff.Functions".one_of/2, ^price, ^list))}
  end
end

Application.put_env(:ash, :known_types, [Diff.MoneyType, Diff.Weight])

Application.put_env(:ash, :custom_expressions, [
  Diff.Expressions.Distance,
  Diff.Expressions.Doubled,
  Diff.Expressions.Inside,
  Diff.Expressions.Nowhere,
  Diff.Expressions.EtsOnly,
  Diff.Expressions.MemoryOnly,
  Diff.Expressions.Cheap,
  Diff.Expressions.OneOf
])

# Custom expressions are read when this module is compiled.
Code.put_compiler_option(:ignore_module_conflict, true)
Code.compile_file("lib/ash/filter/filter.ex")
Code.put_compiler_option(:ignore_module_conflict, false)

defmodule Diff.Special do
  use Ash.Resource, domain: Diff.SpecialDomain, data_layer: Ash.DataLayer.Ets

  ets do
    private? true
  end

  attributes do
    attribute :id, :integer, primary_key?: true, allow_nil?: false, public?: true
    attribute :price, Diff.MoneyType, public?: true
    attribute :cost, Diff.MoneyType, public?: true
    attribute :prices, {:array, Diff.MoneyType}, public?: true
    attribute :pos, Diff.Coord, public?: true
    attribute :weight, Diff.Weight, public?: true
    attribute :n, :integer, public?: true
    attribute :m, :integer, public?: true
    attribute :label, :string, public?: true
    attribute :other, :string, public?: true
    attribute :day, :date, public?: true
    attribute :at, :utc_datetime_usec, public?: true
    attribute :time, :time, public?: true
    attribute :naive, :naive_datetime, public?: true
    attribute :dur, :duration, public?: true
    attribute :dec, :decimal, public?: true
    attribute :ci, :ci_string, public?: true
    attribute :meta, Diff.Meta, public?: true
    attribute :map, :map, public?: true

    attribute :uni, :union,
      public?: true,
      constraints: [types: [n: [type: :integer], day: [type: :date], price: [type: Diff.MoneyType]]]
  end

  relationships do
    belongs_to :parent, Diff.Special, public?: true, attribute_type: :integer
    has_many :children, Diff.Special, destination_attribute: :parent_id, public?: true
  end

  calculations do
    calculate :total, Diff.MoneyType, expr(price + cost), public?: true
    calculate :amount, :integer, expr(price[:amount]), public?: true
    calculate :year, :integer, expr(day[:year]), public?: true
    calculate :far, :integer, expr(distance(label, other)), public?: true
    calculate :loud, :string, expr(fragment(&:"Elixir.Diff.Functions".upcase/1, label)), public?: true
    calculate :sure, :boolean, expr(true), public?: true
    calculate :blank, :boolean, expr(is_nil(label)), public?: true
    calculate :five, :integer, expr(lazy({Diff.Functions, :five, []})), public?: true

    calculate :strict, :integer,
              expr(if n > 3, do: error(Ash.Error.Changes.InvalidAttribute, %{field: :n, message: "too big"}), else: n),
              public?: true

    calculate :pointed, Diff.Coord, expr(composite_type(%{x: n, y: 1.5}, Diff.Coord)), public?: true
  end

  aggregates do
    first :first_price, :children, :price, public?: true
    list :child_prices, :children, :price, public?: true
    sum :far_sum, :children, :far, public?: true
    max :last_year, :children, :year, public?: true
  end

  actions do
    default_accept :*
    defaults [:read, :destroy, create: :*, update: :*]
  end
end

defmodule Diff.SpecialDomain do
  use Ash.Domain

  resources do
    resource Diff.Special
  end
end
