defmodule Scanner.Rules do
  use Some.Mod, async: true
  alias Scanner.{Rules, Helpers}

  defstruct(name: :size, max: 1_000_000)
  @letter ?a

  @spec applies?(struct, String.t()) :: boolean when struct: struct()
  def maybe(x) when is_integer(x)

  test "rules" do
    assert applies?(%__MODULE__{name: :size, max: 1}, "a")
  end

  def build(name, max) do
    %__MODULE__{name: name, max: max}
  end

  def applies?(%__MODULE__{name: :size, max: max}, path) do
    File.stat!(path).size <= max
  end

  def applies?(%__MODULE__{name: :depth, max: max}, path) do
    length(Path.split(path)) <= max
  end

  def evaluate(rules, files) do
    Enum.filter(files, fn file ->
      Enum.all?(rules, fn rule -> applies?(rule, file) end)
    end)
  end
end
