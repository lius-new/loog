defmodule Telemetry.Event do
  @enforce_keys [:sensor, :time, :value]
  defstruct [:sensor, :time, :value, metadata: %{}]
end

defprotocol Telemetry.Format do
  @spec render(t()) :: String.t()
  def render(value)
end

defimpl Telemetry.Format, for: Telemetry.Event do
  def render(%{sensor: sensor, time: time, value: value}) do
    "#{DateTime.to_iso8601(time)} [#{sensor}] #{Float.round(value, 2)}"
  end
end

defmodule Telemetry.Pipeline do
  alias Telemetry.{Event, Format}

  @event ~r/^([^;]+);([^;]+);(-?\d+(?:\.\d+)?)$/u

  def parse(line) do
    with [_, sensor, date, number] <- Regex.run(@event, String.trim(line)),
         {:ok, time, _offset} <- DateTime.from_iso8601(date),
         {value, ""} <- Float.parse(number) do
      {:ok, %Event{sensor: sensor, time: time, value: value}}
    else
      _ -> {:error, {:invalid_record, line}}
    end
  end

  def process(lines) do
    {good, bad} = Enum.reduce(lines, {[], []}, fn line, {good, bad} ->
      case parse(line) do
        {:ok, event} -> {[event | good], bad}
        {:error, reason} -> {good, [reason | bad]}
      end
    end)

    summary =
      good
      |> Enum.group_by(& &1.sensor)
      |> Map.new(fn {sensor, events} ->
        values = Enum.map(events, & &1.value)
        {sensor, %{count: length(values), mean: Enum.sum(values) / length(values)}}
      end)

    %{summary: summary, formatted: Enum.map(Enum.reverse(good), &Format.render/1),
      rejected: Enum.reverse(bad)}
  end

  def demo do
    source = """
    北区;2026-02-08T12:00:00Z;23.8
    北区;2026-02-08T12:01:00Z;24.2
    dock;2026-02-08T12:00:00Z;-8.0
    missing fields
    """

    report = source |> String.split("\n", trim: true) |> process()
    for {sensor, %{mean: mean, count: count}} <- report.summary do
      IO.puts("#{sensor}: #{mean} (#{count})")
    end

    report
  end
end
