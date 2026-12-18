using System;
using System.Collections.Generic;
using System.Globalization;
using System.IO;
using System.Linq;
using System.Text.RegularExpressions;
using System.Threading.Tasks;

namespace Warehouse.Telemetry;

[AttributeUsage(AttributeTargets.Property)]
public sealed class MetricAttribute(string name) : Attribute
{
    public string Name { get; } = name;
}

public readonly record struct Sample(DateTimeOffset At, string Sensor, double Value);

public sealed record MetricSet
{
    [Metric("records")] public required int Count { get; init; }
    [Metric("value.mean")] public required double Average { get; init; }
    [Metric("value.maximum")] public required double Maximum { get; init; }
}

public sealed partial class SampleReader
{
    [GeneratedRegex(@"^(?<date>\d{4}-\d{2}-\d{2}T[^;]+);(?<sensor>[\p{L}\w-]+);(?<value>-?\d+(?:\.\d+)?)$")]
    private static partial Regex RecordPattern();

    public async IAsyncEnumerable<Sample> ReadAsync(TextReader input)
    {
        while (await input.ReadLineAsync() is { } line)
        {
            var match = RecordPattern().Match(line);
            if (!match.Success) continue;
            if (!DateTimeOffset.TryParse(match.Groups["date"].Value, out var date)) continue;
            if (!double.TryParse(match.Groups["value"].Value, NumberStyles.Float,
                    CultureInfo.InvariantCulture, out var value)) continue;
            yield return new Sample(date, match.Groups["sensor"].Value, value);
        }
    }
}

public static class Aggregation
{
    public static Dictionary<string, MetricSet> GroupBySensor(IEnumerable<Sample> samples) =>
        samples.GroupBy(sample => sample.Sensor, StringComparer.OrdinalIgnoreCase)
            .ToDictionary(group => group.Key, group => new MetricSet
            {
                Count = group.Count(),
                Average = group.Average(sample => sample.Value),
                Maximum = group.Max(sample => sample.Value)
            }, StringComparer.OrdinalIgnoreCase);

    public static string Format(string sensor, MetricSet metric) => $"""
        Sensor {sensor}
          samples: {metric.Count}
          mean:    {metric.Average:F2}
          peak:    {metric.Maximum:F2}
        """;
}

public static class Program
{
    public static async Task Main()
    {
        const string source = """
            2026-01-15T10:00:00Z;北区;23.5
            2026-01-15T10:15:00Z;北区;24.1
            2026-01-15T10:20:00Z;office;19.2
            invalid record
            """;
        using var input = new StringReader(source);
        var reader = new SampleReader();
        var samples = new List<Sample>();
        await foreach (var sample in reader.ReadAsync(input)) samples.Add(sample);
        foreach (var (sensor, metric) in Aggregation.GroupBySensor(samples))
            Console.WriteLine(Aggregation.Format(sensor, metric));
    }
}
