package warehouse

import (
	"context"
	"encoding/json"
	"errors"
	"fmt"
	"net/http"
	"net/http/httptest"
	"reflect"
	"strings"
	"sync"
	"testing"
	"time"
)

type recordingSink struct {
	mu     sync.Mutex
	events []Event
}

func (r *recordingSink) Publish(_ context.Context, event Event) error {
	r.mu.Lock()
	defer r.mu.Unlock()
	r.events = append(r.events, event)
	return nil
}

func fixedStore(t testing.TB) (*Store, *recordingSink) {
	t.Helper()
	sink := &recordingSink{}
	clock := func() time.Time { return time.Date(2025, time.January, 2, 9, 30, 0, 0, time.UTC) }
	store := NewStore(WithClock(clock), WithEventSink(sink))
	if err := store.Upsert(context.Background(), "BOX-01", 20, Location{Building: "北仓", Aisle: 3, Bin: "A-4"}); err != nil {
		t.Fatalf("seed inventory: %v", err)
	}
	return store, sink
}

func TestReservationLifecycle(t *testing.T) {
	ctx := context.Background()
	cases := []struct {
		name       string
		units      Quantity
		finish     func(*Store, context.Context, ReservationID) (Reservation, error)
		wantState  State
		wantOnHand Quantity
	}{
		{name: "commit", units: 3, finish: (*Store).Commit, wantState: Committed, wantOnHand: 17},
		{name: "cancel", units: 5, finish: (*Store).Cancel, wantState: Cancelled, wantOnHand: 20},
	}
	for _, tc := range cases {
		t.Run(tc.name, func(t *testing.T) {
			store, sink := fixedStore(t)
			order, err := store.Reserve(ctx, "BOX-01", tc.units, time.Minute, t.Name())
			if err != nil {
				t.Fatal(err)
			}
			item, err := store.Find(order.SKU)
			if err != nil || item.Reserved != tc.units {
				t.Fatalf("reserved stock = %+v, %v", item, err)
			}
			result, err := tc.finish(store, ctx, order.ID)
			if err != nil || result.State != tc.wantState {
				t.Fatalf("transition = %+v, %v", result, err)
			}
			item, err = store.Find(order.SKU)
			if err != nil || item.OnHand != tc.wantOnHand || item.Reserved != 0 {
				t.Errorf("stock after transition = %+v, %v", item, err)
			}
			if _, err := tc.finish(store, ctx, order.ID); !errors.Is(err, ErrConflict) {
				t.Errorf("duplicate transition = %v", err)
			}
			if got := len(sink.events); got != 3 {
				t.Errorf("published events = %d; want 3", got)
			}
		})
	}
}

func TestInvalidReservations(t *testing.T) {
	store, _ := fixedStore(t)
	for _, tc := range []struct {
		sku   SKU
		units Quantity
		want  error
	}{
		{sku: "MISSING", units: 1, want: ErrNotFound},
		{sku: "BOX-01", units: 0, want: ErrInvalid},
		{sku: "BOX-01", units: MaxReservation + 1, want: ErrInvalid},
	} {
		name := fmt.Sprintf("%s/%d", tc.sku, tc.units)
		t.Run(name, func(t *testing.T) {
			_, err := store.Reserve(context.Background(), tc.sku, tc.units, DefaultTTL, "")
			if !errors.Is(err, tc.want) {
				t.Errorf("error = %v; want %v", err, tc.want)
			}
		})
	}
	_, err := store.Reserve(context.Background(), "BOX-01", 99, time.Minute, "overflow")
	var capacity *CapacityError
	if !errors.As(err, &capacity) || capacity.Available != 20 || capacity.Requested != 99 {
		t.Fatalf("capacity error = %#v", err)
	}
}

func TestParallelMapPreservesOrder(t *testing.T) {
	input := []int{3, 1, 4, 2}
	output, err := ParallelMap(context.Background(), input, 2, func(_ context.Context, item int) (string, error) {
		return fmt.Sprintf("item-%d", item), nil
	})
	if err != nil {
		t.Fatal(err)
	}
	want := []string{"item-3", "item-1", "item-4", "item-2"}
	if !reflect.DeepEqual(output, want) {
		t.Errorf("output = %v; want %v", output, want)
	}
	groups := GroupBy(output, func(value string) byte { return value[len(value)-1] })
	pairs := OrderedPairs(groups)
	if len(pairs) != 4 || pairs[0].Key != '1' {
		t.Fatalf("ordered groups = %+v", pairs)
	}
}

func TestPlannerAndHTTPRoutes(t *testing.T) {
	store, _ := fixedStore(t)
	api := NewAPI(store, nil)
	handler := api.Routes()
	request := httptest.NewRequest(http.MethodPost, "/reservations", strings.NewReader(`{"sku":"BOX-01","units":2,"ttl":"2m","reference":"web"}`))
	request.Header.Set("X-Request-ID", "spec-17")
	res := httptest.NewRecorder()
	handler.ServeHTTP(res, request)
	if res.Code != http.StatusCreated {
		t.Fatalf("reserve status = %d: %s", res.Code, res.Body.String())
	}
	var envelope response[Reservation]
	if err := json.Unmarshal(res.Body.Bytes(), &envelope); err != nil {
		t.Fatal(err)
	}
	if envelope.RequestID != "spec-17" || envelope.Data.ID == 0 || envelope.Data.State != Pending {
		t.Fatalf("reservation response = %+v", envelope)
	}
	request = httptest.NewRequest(http.MethodPost, fmt.Sprintf("/reservations/%d/commit", envelope.Data.ID), nil)
	res = httptest.NewRecorder()
	handler.ServeHTTP(res, request)
	if res.Code != http.StatusOK {
		t.Fatalf("commit status = %d: %s", res.Code, res.Body.String())
	}
	plan, err := api.planner.Plan(context.Background(), []OrderLine{
		{SKU: "BOX-01", Units: 2, Priority: 5},
		{SKU: "BOX-01", Units: 3, Priority: 1},
		{SKU: "MISSING", Units: 1, Priority: 3},
	}, DefaultTTL)
	if err != nil {
		t.Fatal(err)
	}
	if len(plan.Orders) != 1 || plan.Orders[0].Units != 5 || len(plan.Failures) != 1 {
		t.Fatalf("plan = %+v", plan)
	}
	if err := api.planner.CancelAll(context.Background(), plan); err != nil {
		t.Fatal(err)
	}
}

func TestRetryUsesTypedError(t *testing.T) {
	var calls int
	policy := RetryPolicy{Attempts: 3, Retryable: func(err error) bool { return errors.Is(err, ErrConflict) }}
	value, err := Retry(context.Background(), policy, func(_ context.Context) (int, error) {
		calls++
		if calls < 3 {
			return 0, fmt.Errorf("temporary: %w", ErrConflict)
		}
		return 42, nil
	})
	if err != nil || value != 42 || calls != 3 {
		t.Fatalf("retry value=%d calls=%d error=%v", value, calls, err)
	}
}

func FuzzNormalizeSKU(f *testing.F) {
	for _, seed := range []string{"box-7", "  SLOT_42  ", "!", "商品-A", "abc\x00"} {
		f.Add(seed)
	}
	f.Fuzz(func(t *testing.T, input string) {
		sku, err := NormalizeSKU(input)
		if err != nil {
			return
		}
		again, secondErr := NormalizeSKU(string(sku))
		if secondErr != nil || again != sku || !skuPattern.MatchString(string(sku)) {
			t.Fatalf("normalization is not idempotent: %q -> %q", input, sku)
		}
	})
}

func BenchmarkNormalizeSKU(b *testing.B) {
	inputs := []string{"unit-01", "BOX_02", "  bin-31  "}
	b.ReportAllocs()
	for i := 0; i < b.N; i++ {
		if _, err := NormalizeSKU(inputs[i%len(inputs)]); err != nil {
			b.Fatal(err)
		}
	}
}
