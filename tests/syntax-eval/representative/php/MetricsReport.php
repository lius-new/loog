<?php
declare(strict_types=1);

namespace Fixture\Metrics;

use DateTimeImmutable;
use Generator;
use InvalidArgumentException;
use IteratorAggregate;
use Traversable;

final class Metric
{
    public function __construct(
        public readonly string $station,
        public readonly DateTimeImmutable $observedAt,
        public readonly ?float $reading,
        public readonly string $unit,
    ) {}
}

final class CsvMetrics implements IteratorAggregate
{
    public function __construct(private string $source) {}

    public function getIterator(): Traversable
    {
        foreach (preg_split('/\R/u', $this->source, -1, PREG_SPLIT_NO_EMPTY) as $line) {
            if (str_starts_with($line, '#')) {
                continue;
            }
            $columns = str_getcsv($line, ';');
            if (count($columns) !== 4) {
                throw new InvalidArgumentException("Invalid metric: $line");
            }
            [$station, $observedAt, $reading, $unit] = $columns;
            yield new Metric(
                station: $station,
                observedAt: new DateTimeImmutable($observedAt),
                reading: $reading === '' ? null : (float)$reading,
                unit: $unit,
            );
        }
    }
}

function normalize(Metric $metric): ?float
{
    if ($metric->reading === null) {
        return null;
    }
    return match ($metric->unit) {
        'C' => $metric->reading,
        'F' => ($metric->reading - 32) / 1.8,
        default => throw new InvalidArgumentException("Unknown unit: {$metric->unit}"),
    };
}

function summarize(iterable $metrics): Generator
{
    $groups = [];
    foreach ($metrics as $metric) {
        $value = normalize($metric);
        if ($value !== null) {
            $groups[$metric->station][] = $value;
        }
    }
    ksort($groups);
    foreach ($groups as $station => $values) {
        yield [
            'station' => $station,
            'observations' => count($values),
            'mean' => round(array_sum($values) / count($values), 2),
            'maximum' => max($values),
        ];
    }
}

$fixture = <<<'CSV'
# station; timestamp; reading; unit
Nord;2025-03-01T10:20:00Z;17.8;C
Nord;2025-03-01T10:23:00Z;64.04;F
南;2025-03-01T10:25:00Z;;C
南;2025-03-01T10:27:00Z;18.7;C
CSV;

foreach (summarize(new CsvMetrics($fixture)) as $summary) {
    echo json_encode($summary, JSON_UNESCAPED_UNICODE | JSON_THROW_ON_ERROR), PHP_EOL;
}
