defmodule Nested.Alias do
  def convert(date) do
    Calendar.ISO.from_unix(date)
  end

  def range do
    Date.Range.new(Date.utc_today(), Date.utc_today())
  end
end
