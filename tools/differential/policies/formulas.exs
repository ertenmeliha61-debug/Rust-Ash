# Random boolean expressions, as Crux simplifies and prints them, for the crate `ash-sat`:
# `mix run formulas.exs <seed> <how many> formulas.jsonl`.
[seed, count, output] = System.argv()
:rand.seed(:exsss, {String.to_integer(seed), 1, 1})

defmodule Formulas do
  import Crux.Expression, only: [b: 1]

  def random(depth, names) do
    if depth == 0 or :rand.uniform(5) == 1 do
      if :rand.uniform(15) == 1, do: Enum.random([true, false]), else: Enum.random(names)
    else
      left = random(depth - 1, names)
      right = random(depth - 1, names)
      case :rand.uniform(9) do
        n when n in 1..3 -> b(left and right)
        n when n in 4..6 -> b(left or right)
        n when n in 7..8 -> b(not left)
        9 -> b(implies(left, right))
      end
    end
  end
  def json({op, left, right}), do: [op, json(left), json(right)]
  def json({:not, inner}), do: [:not, json(inner)]
  def json(other), do: other
end

lines =
  for index <- 1..String.to_integer(count) do
    length = Enum.random([1, 1, 5, 20, 40])
    names = for letter <- Enum.take(?a..?z, Enum.random(1..6)), do: String.duplicate(<<letter>>, length)
    expression = Formulas.random(rem(index, 6) + 1, names)
    text = &Crux.Expression.to_string(&1, fn name -> name end)
    simplified = Crux.Expression.simplify(expression)
    [Jason.encode!(%{e: Formulas.json(expression), text: text.(expression), simplified: text.(simplified)}), "\n"]
  end

File.write!(output, lines)
