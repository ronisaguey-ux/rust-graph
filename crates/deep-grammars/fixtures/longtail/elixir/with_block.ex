defmodule WithBlock do
  def lookup(map, key) do
    with {:ok, value} <- Map.fetch(map, key) do
      value
    end
  end

  def fallback(map, key) do
    with {:ok, value} <- Map.fetch(map, key) do
      value
    else
      :error -> :missing
    end
  end
end
