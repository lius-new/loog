// Package warehouse implements an in-memory inventory and reservation ledger.
package warehouse

import (
	"context"
	"errors"
	"fmt"
	"regexp"
	"slices"
	"strings"
	"sync"
	"time"
)

const (
	MaxReservation Quantity = 50_000
	DefaultTTL              = 15 * time.Minute
	SchemaVersion           = 0x02
)

var (
	ErrNotFound = errors.New("inventory item not found")
	ErrConflict = errors.New("reservation is no longer pending")
	ErrInvalid  = errors.New("invalid inventory request")
	skuPattern  = regexp.MustCompile(`^[A-Z0-9][A-Z0-9_-]{1,31}$`)
)

type SKU string
type Quantity int64
type ReservationID uint64

type State uint8

const (
	Pending State = iota + 1
	Committed
	Cancelled
	Expired
)

func (s State) String() string {
	switch s {
	case Pending:
		return "pending"
	case Committed:
		return "committed"
	case Cancelled:
		return "cancelled"
	case Expired:
		return "expired"
	default:
		return fmt.Sprintf("State(%d)", s)
	}
}

type Location struct {
	Building string `json:"building"`
	Aisle    uint16 `json:"aisle"`
	Bin      string `json:"bin,omitempty"`
}

type Stock struct {
	SKU      SKU       `json:"sku"`
	OnHand   Quantity  `json:"on_hand"`
	Reserved Quantity  `json:"reserved"`
	Location Location  `json:"location"`
	Updated  time.Time `json:"updated"`
}

func (s Stock) Available() Quantity { return s.OnHand - s.Reserved }

type Reservation struct {
	ID        ReservationID `json:"id"`
	SKU       SKU           `json:"sku"`
	Units     Quantity      `json:"units"`
	State     State         `json:"state"`
	CreatedAt time.Time     `json:"created_at"`
	ExpiresAt time.Time     `json:"expires_at"`
	Reference string        `json:"reference,omitempty"`
}

type Event struct {
	Sequence uint64      `json:"sequence"`
	When     time.Time   `json:"when"`
	Action   string      `json:"action"`
	Stock    Stock       `json:"stock"`
	Order    Reservation `json:"reservation,omitempty"`
}

type EventSink interface {
	Publish(context.Context, Event) error
}

type InventoryReader interface {
	Find(SKU) (Stock, error)
	List() []Stock
}

type CapacityError struct {
	Requested Quantity
	Available Quantity
}

func (e *CapacityError) Error() string {
	return fmt.Sprintf("cannot reserve %d units; only %d available", e.Requested, e.Available)
}

type Store struct {
	mu           sync.RWMutex
	stock        map[SKU]Stock
	reservations map[ReservationID]Reservation
	events       []Event
	next         ReservationID
	sequence     uint64
	clock        func() time.Time
	sink         EventSink
}

type Option func(*Store)

func WithClock(clock func() time.Time) Option {
	return func(store *Store) { store.clock = clock }
}

func WithEventSink(sink EventSink) Option {
	return func(store *Store) { store.sink = sink }
}

func NewStore(options ...Option) *Store {
	store := &Store{
		stock:        make(map[SKU]Stock),
		reservations: make(map[ReservationID]Reservation),
		events:       make([]Event, 0, 64),
		clock:        time.Now,
	}
	for _, option := range options {
		option(store)
	}
	return store
}

// NormalizeSKU validates the identifier after applying the warehouse convention.
func NormalizeSKU(value string) (SKU, error) {
	value = strings.ToUpper(strings.TrimSpace(value))
	if !skuPattern.MatchString(value) {
		return "", fmt.Errorf("%w: SKU %q", ErrInvalid, value)
	}
	return SKU(value), nil
}

func (s *Store) Upsert(ctx context.Context, sku SKU, units Quantity, location Location) error {
	if err := ctx.Err(); err != nil {
		return err
	}
	if normalized, err := NormalizeSKU(string(sku)); err != nil || normalized != sku || units < 0 {
		return fmt.Errorf("%w: stock %q", ErrInvalid, sku)
	}
	s.mu.Lock()
	previous := s.stock[sku]
	if units < previous.Reserved {
		s.mu.Unlock()
		return &CapacityError{Requested: previous.Reserved, Available: units}
	}
	item := Stock{SKU: sku, OnHand: units, Reserved: previous.Reserved, Location: location, Updated: s.clock()}
	s.stock[sku] = item
	event := s.appendEventLocked("upsert", item, Reservation{})
	s.mu.Unlock()
	return s.publish(ctx, event)
}

func (s *Store) Reserve(ctx context.Context, sku SKU, units Quantity, ttl time.Duration, reference string) (Reservation, error) {
	if err := ctx.Err(); err != nil {
		return Reservation{}, err
	}
	if units <= 0 || units > MaxReservation {
		return Reservation{}, fmt.Errorf("%w: quantity %d", ErrInvalid, units)
	}
	if ttl <= 0 {
		ttl = DefaultTTL
	}
	s.mu.Lock()
	item, ok := s.stock[sku]
	if !ok {
		s.mu.Unlock()
		return Reservation{}, fmt.Errorf("%w: %s", ErrNotFound, sku)
	}
	if available := item.Available(); available < units {
		s.mu.Unlock()
		return Reservation{}, &CapacityError{Requested: units, Available: available}
	}
	s.next++
	now := s.clock()
	order := Reservation{
		ID: s.next, SKU: sku, Units: units, State: Pending,
		CreatedAt: now, ExpiresAt: now.Add(ttl), Reference: strings.TrimSpace(reference),
	}
	item.Reserved += units
	item.Updated = now
	s.stock[sku] = item
	s.reservations[order.ID] = order
	event := s.appendEventLocked("reserve", item, order)
	s.mu.Unlock()
	return order, s.publish(ctx, event)
}

func (s *Store) Commit(ctx context.Context, id ReservationID) (Reservation, error) {
	return s.transition(ctx, id, Committed)
}

func (s *Store) Cancel(ctx context.Context, id ReservationID) (Reservation, error) {
	return s.transition(ctx, id, Cancelled)
}

func (s *Store) transition(ctx context.Context, id ReservationID, target State) (Reservation, error) {
	if err := ctx.Err(); err != nil {
		return Reservation{}, err
	}
	s.mu.Lock()
	order, ok := s.reservations[id]
	if !ok {
		s.mu.Unlock()
		return Reservation{}, fmt.Errorf("%w: reservation %d", ErrNotFound, id)
	}
	if order.State != Pending {
		s.mu.Unlock()
		return order, fmt.Errorf("%w: %s", ErrConflict, order.State)
	}
	item := s.stock[order.SKU]
	item.Reserved -= order.Units
	if target == Committed {
		item.OnHand -= order.Units
	}
	item.Updated = s.clock()
	order.State = target
	s.stock[order.SKU] = item
	s.reservations[id] = order
	event := s.appendEventLocked(target.String(), item, order)
	s.mu.Unlock()
	return order, s.publish(ctx, event)
}

func (s *Store) Expire(ctx context.Context) (int, error) {
	now := s.clock()
	s.mu.RLock()
	ids := make([]ReservationID, 0, len(s.reservations))
	for id, order := range s.reservations {
		if order.State == Pending && !now.Before(order.ExpiresAt) {
			ids = append(ids, id)
		}
	}
	s.mu.RUnlock()
	slices.Sort(ids)
	var failures []error
	count := 0
	for _, id := range ids {
		if _, err := s.transition(ctx, id, Expired); err != nil {
			if !errors.Is(err, ErrConflict) {
				failures = append(failures, err)
			}
			continue
		}
		count++
	}
	return count, errors.Join(failures...)
}

func (s *Store) Find(sku SKU) (Stock, error) {
	s.mu.RLock()
	defer s.mu.RUnlock()
	item, ok := s.stock[sku]
	if !ok {
		return Stock{}, ErrNotFound
	}
	return item, nil
}

func (s *Store) List() []Stock {
	s.mu.RLock()
	items := make([]Stock, 0, len(s.stock))
	for _, item := range s.stock {
		items = append(items, item)
	}
	s.mu.RUnlock()
	slices.SortFunc(items, func(left, right Stock) int {
		return strings.Compare(string(left.SKU), string(right.SKU))
	})
	return items
}

func (s *Store) Events(after uint64) []Event {
	s.mu.RLock()
	defer s.mu.RUnlock()
	first, _ := slices.BinarySearchFunc(s.events, after+1, func(event Event, key uint64) int {
		switch {
		case event.Sequence < key:
			return -1
		case event.Sequence > key:
			return 1
		default:
			return 0
		}
	})
	return append([]Event(nil), s.events[first:]...)
}

func (s *Store) appendEventLocked(action string, stock Stock, order Reservation) Event {
	s.sequence++
	event := Event{Sequence: s.sequence, When: s.clock(), Action: action, Stock: stock, Order: order}
	s.events = append(s.events, event)
	return event
}

func (s *Store) publish(ctx context.Context, event Event) error {
	if s.sink == nil {
		return nil
	}
	if err := s.sink.Publish(ctx, event); err != nil {
		return fmt.Errorf("publish event %d: %w", event.Sequence, err)
	}
	return nil
}

// Ensure the concrete implementation satisfies the public read interface.
var _ InventoryReader = (*Store)(nil)
