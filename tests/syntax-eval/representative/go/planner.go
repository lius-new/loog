package warehouse

import (
	"cmp"
	"context"
	"errors"
	"fmt"
	"math"
	"runtime"
	"slices"
	"sync"
	"sync/atomic"
	"time"
)

type Integer interface {
	~int | ~int32 | ~int64 | ~uint | ~uint32 | ~uint64
}

func Clamp[T Integer](value, low, high T) T {
	if low > high {
		panic("invalid bounds")
	}
	return min(high, max(low, value))
}

type Pair[K comparable, V any] struct {
	Key   K
	Value V
}

func GroupBy[T any, K comparable](items []T, key func(T) K) map[K][]T {
	groups := make(map[K][]T)
	for _, item := range items {
		category := key(item)
		groups[category] = append(groups[category], item)
	}
	return groups
}

func OrderedPairs[K cmp.Ordered, V any](input map[K]V) []Pair[K, V] {
	pairs := make([]Pair[K, V], 0, len(input))
	for key, value := range input {
		pairs = append(pairs, Pair[K, V]{Key: key, Value: value})
	}
	slices.SortFunc(pairs, func(left, right Pair[K, V]) int {
		return cmp.Compare(left.Key, right.Key)
	})
	return pairs
}

type RetryPolicy struct {
	Attempts  int
	Initial   time.Duration
	Maximum   time.Duration
	Retryable func(error) bool
}

func (p RetryPolicy) delay(attempt int) time.Duration {
	if p.Initial <= 0 {
		return 0
	}
	maximum := p.Maximum
	if maximum <= 0 {
		maximum = time.Second
	}
	multiplier := math.Pow(2, float64(attempt))
	return time.Duration(math.Min(float64(maximum), float64(p.Initial)*multiplier))
}

func Retry[T any](ctx context.Context, policy RetryPolicy, action func(context.Context) (T, error)) (T, error) {
	var zero T
	var last error
	for attempt := 0; attempt < max(1, policy.Attempts); attempt++ {
		if err := ctx.Err(); err != nil {
			return zero, err
		}
		value, err := action(ctx)
		if err == nil {
			return value, nil
		}
		last = err
		if policy.Retryable == nil || !policy.Retryable(err) || attempt+1 >= policy.Attempts {
			break
		}
		timer := time.NewTimer(policy.delay(attempt))
		select {
		case <-ctx.Done():
			if !timer.Stop() {
				select {
				case <-timer.C:
				default:
				}
			}
			return zero, ctx.Err()
		case <-timer.C:
		}
	}
	return zero, last
}

type indexed[T any] struct {
	index int
	value T
}

type outcome[T any] struct {
	index int
	value T
	err   error
}

// ParallelMap preserves source order even though workers may finish out of order.
func ParallelMap[T any, U any](ctx context.Context, input []T, workers int, apply func(context.Context, T) (U, error)) ([]U, error) {
	if len(input) == 0 {
		return []U{}, nil
	}
	workers = Clamp(workers, 1, len(input))
	ctx, cancel := context.WithCancel(ctx)
	defer cancel()
	jobs := make(chan indexed[T])
	results := make(chan outcome[U], workers)
	var active sync.WaitGroup
	active.Add(workers)
	for worker := 0; worker < workers; worker++ {
		go func() {
			defer active.Done()
			for job := range jobs {
				value, err := apply(ctx, job.value)
				select {
				case results <- outcome[U]{index: job.index, value: value, err: err}:
				case <-ctx.Done():
					return
				}
				if err != nil {
					return
				}
			}
		}()
	}
	go func() {
		defer close(jobs)
		for index, item := range input {
			select {
			case jobs <- indexed[T]{index: index, value: item}:
			case <-ctx.Done():
				return
			}
		}
	}()
	go func() {
		active.Wait()
		close(results)
	}()
	output := make([]U, len(input))
	var firstErr error
	for result := range results {
		if result.err != nil && firstErr == nil {
			firstErr = result.err
			cancel()
		}
		output[result.index] = result.value
	}
	if firstErr != nil {
		return nil, firstErr
	}
	if err := ctx.Err(); err != nil {
		return nil, err
	}
	return output, nil
}

type OrderLine struct {
	SKU      SKU
	Units    Quantity
	Priority int
}

type Plan struct {
	Reference string
	Orders    []Reservation
	Failures  map[SKU]error
}

type Planner struct {
	store   *Store
	workers int
	issued  atomic.Uint64
}

func NewPlanner(store *Store, workers int) *Planner {
	if workers < 1 {
		workers = runtime.GOMAXPROCS(0)
	}
	return &Planner{store: store, workers: workers}
}

func (p *Planner) Plan(ctx context.Context, lines []OrderLine, ttl time.Duration) (Plan, error) {
	issued := p.issued.Add(1)
	reference := fmt.Sprintf("PLAN-%06d", issued)
	groups := GroupBy(lines, func(line OrderLine) SKU { return line.SKU })
	requests := make([]OrderLine, 0, len(groups))
	for sku, group := range groups {
		var total Quantity
		priority := 0
		for _, line := range group {
			total += line.Units
			priority = max(priority, line.Priority)
		}
		requests = append(requests, OrderLine{SKU: sku, Units: total, Priority: priority})
	}
	slices.SortFunc(requests, func(left, right OrderLine) int {
		if order := cmp.Compare(right.Priority, left.Priority); order != 0 {
			return order
		}
		return cmp.Compare(left.SKU, right.SKU)
	})
	type attempt struct {
		order Reservation
		err   error
	}
	attempts, err := ParallelMap(ctx, requests, p.workers, func(ctx context.Context, line OrderLine) (attempt, error) {
		order, err := p.store.Reserve(ctx, line.SKU, line.Units, ttl, reference)
		return attempt{order: order, err: err}, nil
	})
	plan := Plan{Reference: reference, Failures: make(map[SKU]error)}
	if err != nil {
		// Preserve the reference for diagnostics when a canceled batch cannot produce a plan.
		return plan, fmt.Errorf("plan %s: %w", reference, err)
	}
	for index, attempt := range attempts {
		if attempt.err != nil {
			plan.Failures[requests[index].SKU] = attempt.err
			continue
		}
		plan.Orders = append(plan.Orders, attempt.order)
	}
	return plan, nil
}

func (p *Planner) CancelAll(ctx context.Context, plan Plan) error {
	var failures []error
	for _, order := range plan.Orders {
		_, err := p.store.Cancel(ctx, order.ID)
		if err != nil && !errors.Is(err, ErrConflict) {
			failures = append(failures, err)
		}
	}
	return errors.Join(failures...)
}
