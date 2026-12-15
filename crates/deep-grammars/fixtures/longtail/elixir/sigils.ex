defmodule Sigils do
  @pattern ~r/^[a-z]+$/i
  @words ~w(alpha beta gamma)a
  @doc ~S"""
  no #{interpolation} here
  """

  def match?(line) do
    Regex.match?(@pattern, line)
  end
end
