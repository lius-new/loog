package warehouse

import (
	"context"
	"encoding/json"
	"errors"
	"fmt"
	"io"
	"log/slog"
	"net/http"
	"os"
	"strconv"
	"strings"
	"time"
)

const maxBodyBytes = 1 << 20

type API struct {
	store   *Store
	planner *Planner
	logger  *slog.Logger
}

func NewAPI(store *Store, logger *slog.Logger) *API {
	if logger == nil {
		logger = slog.New(slog.NewTextHandler(io.Discard, nil))
	}
	return &API{store: store, planner: NewPlanner(store, 4), logger: logger}
}

type stockRequest struct {
	SKU      string   `json:"sku"`
	Units    Quantity `json:"units"`
	Location Location `json:"location"`
}

type reserveRequest struct {
	SKU       string   `json:"sku"`
	Units     Quantity `json:"units"`
	TTL       string   `json:"ttl,omitempty"`
	Reference string   `json:"reference,omitempty"`
}

type planRequest struct {
	Lines []OrderLine `json:"lines"`
	TTL   string      `json:"ttl,omitempty"`
}

type problem struct {
	Title  string `json:"title"`
	Status int    `json:"status"`
	Detail string `json:"detail,omitempty"`
}

type requestIDKey struct{}

type response[T any] struct {
	Data      T      `json:"data"`
	RequestID string `json:"request_id,omitempty"`
}

func (a *API) Routes() http.Handler {
	mux := http.NewServeMux()
	mux.HandleFunc("GET /health", a.health)
	mux.HandleFunc("GET /stock", a.listStock)
	mux.HandleFunc("GET /stock/{sku}", a.getStock)
	mux.HandleFunc("PUT /stock", a.putStock)
	mux.HandleFunc("POST /reservations", a.reserve)
	mux.HandleFunc("POST /reservations/{id}/commit", a.commit)
	mux.HandleFunc("DELETE /reservations/{id}", a.cancel)
	mux.HandleFunc("POST /plans", a.plan)
	return a.withRequestLogging(mux)
}

func (a *API) withRequestLogging(next http.Handler) http.Handler {
	return http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		started := time.Now()
		requestID := r.Header.Get("X-Request-ID")
		if requestID == "" {
			requestID = strconv.FormatInt(started.UnixNano(), 36)
		}
		ctx := context.WithValue(r.Context(), requestIDKey{}, requestID)
		w.Header().Set("X-Request-ID", requestID)
		defer func() {
			a.logger.InfoContext(ctx, "warehouse request",
				"method", r.Method, "path", r.URL.Path,
				"request_id", requestID, "elapsed", time.Since(started))
		}()
		next.ServeHTTP(w, r.WithContext(ctx))
	})
}

func requestID(ctx context.Context) string {
	value, _ := ctx.Value(requestIDKey{}).(string)
	return value
}

func decodeBody[T any](w http.ResponseWriter, r *http.Request) (T, error) {
	var value T
	decoder := json.NewDecoder(http.MaxBytesReader(w, r.Body, maxBodyBytes))
	decoder.DisallowUnknownFields()
	if err := decoder.Decode(&value); err != nil {
		return value, fmt.Errorf("%w: decode body: %v", ErrInvalid, err)
	}
	if err := decoder.Decode(new(any)); err != io.EOF {
		return value, fmt.Errorf("%w: multiple JSON values", ErrInvalid)
	}
	return value, nil
}

func writeJSON[T any](w http.ResponseWriter, r *http.Request, status int, value T) {
	w.Header().Set("Content-Type", "application/json; charset=utf-8")
	w.WriteHeader(status)
	_ = json.NewEncoder(w).Encode(response[T]{Data: value, RequestID: requestID(r.Context())})
}

func writeProblem(w http.ResponseWriter, err error) {
	var capacity *CapacityError
	var status int
	switch {
	case errors.Is(err, ErrNotFound):
		status = http.StatusNotFound
	case errors.Is(err, ErrConflict), errors.As(err, &capacity):
		status = http.StatusConflict
	case errors.Is(err, ErrInvalid):
		status = http.StatusBadRequest
	case errors.Is(err, context.Canceled), errors.Is(err, context.DeadlineExceeded):
		status = http.StatusServiceUnavailable
	default:
		status = http.StatusInternalServerError
	}
	w.Header().Set("Content-Type", "application/problem+json")
	w.WriteHeader(status)
	_ = json.NewEncoder(w).Encode(problem{Title: http.StatusText(status), Status: status, Detail: err.Error()})
}

func (a *API) health(w http.ResponseWriter, r *http.Request) {
	writeJSON(w, r, http.StatusOK, map[string]any{"service": "warehouse", "schema": SchemaVersion, "ready": true})
}

func (a *API) listStock(w http.ResponseWriter, r *http.Request) {
	items := a.store.List()
	if term := strings.TrimSpace(r.URL.Query().Get("q")); term != "" {
		term = strings.ToUpper(term)
		filtered := make([]Stock, 0, len(items))
		for _, item := range items {
			if strings.Contains(string(item.SKU), term) || strings.Contains(strings.ToUpper(item.Location.Building), term) {
				filtered = append(filtered, item)
			}
		}
		items = filtered
	}
	writeJSON(w, r, http.StatusOK, items)
}

func (a *API) getStock(w http.ResponseWriter, r *http.Request) {
	sku, err := NormalizeSKU(r.PathValue("sku"))
	if err != nil {
		writeProblem(w, err)
		return
	}
	item, err := a.store.Find(sku)
	if err != nil {
		writeProblem(w, err)
		return
	}
	writeJSON(w, r, http.StatusOK, item)
}

func (a *API) putStock(w http.ResponseWriter, r *http.Request) {
	input, err := decodeBody[stockRequest](w, r)
	if err != nil {
		writeProblem(w, err)
		return
	}
	sku, err := NormalizeSKU(input.SKU)
	if err == nil {
		err = a.store.Upsert(r.Context(), sku, input.Units, input.Location)
	}
	if err != nil {
		writeProblem(w, err)
		return
	}
	item, err := a.store.Find(sku)
	if err != nil {
		writeProblem(w, err)
		return
	}
	writeJSON(w, r, http.StatusOK, item)
}

func optionalTTL(value string) (time.Duration, error) {
	if strings.TrimSpace(value) == "" {
		return DefaultTTL, nil
	}
	ttl, err := time.ParseDuration(value)
	if err != nil || ttl <= 0 || ttl > 24*time.Hour {
		return 0, fmt.Errorf("%w: duration %q", ErrInvalid, value)
	}
	return ttl, nil
}

func (a *API) reserve(w http.ResponseWriter, r *http.Request) {
	input, err := decodeBody[reserveRequest](w, r)
	if err != nil {
		writeProblem(w, err)
		return
	}
	sku, err := NormalizeSKU(input.SKU)
	if err != nil {
		writeProblem(w, err)
		return
	}
	ttl, err := optionalTTL(input.TTL)
	if err != nil {
		writeProblem(w, err)
		return
	}
	order, err := a.store.Reserve(r.Context(), sku, input.Units, ttl, input.Reference)
	if err != nil {
		writeProblem(w, err)
		return
	}
	w.Header().Set("Location", fmt.Sprintf("/reservations/%d", order.ID))
	writeJSON(w, r, http.StatusCreated, order)
}

type reservationAction func(context.Context, ReservationID) (Reservation, error)

func (a *API) handleAction(w http.ResponseWriter, r *http.Request, action reservationAction) {
	value, err := strconv.ParseUint(r.PathValue("id"), 10, 64)
	if err != nil || value == 0 {
		writeProblem(w, fmt.Errorf("%w: reservation ID", ErrInvalid))
		return
	}
	order, err := action(r.Context(), ReservationID(value))
	if err != nil {
		writeProblem(w, err)
		return
	}
	writeJSON(w, r, http.StatusOK, order)
}

func (a *API) commit(w http.ResponseWriter, r *http.Request) {
	a.handleAction(w, r, a.store.Commit)
}

func (a *API) cancel(w http.ResponseWriter, r *http.Request) {
	a.handleAction(w, r, a.store.Cancel)
}

func (a *API) plan(w http.ResponseWriter, r *http.Request) {
	input, err := decodeBody[planRequest](w, r)
	if err != nil {
		writeProblem(w, err)
		return
	}
	ttl, err := optionalTTL(input.TTL)
	if err != nil {
		writeProblem(w, err)
		return
	}
	result, err := a.planner.Plan(r.Context(), input.Lines, ttl)
	if err != nil {
		writeProblem(w, err)
		return
	}
	failures := make(map[SKU]string, len(result.Failures))
	for sku, failure := range result.Failures {
		failures[sku] = failure.Error()
	}
	writeJSON(w, r, http.StatusCreated, struct {
		Reference string         `json:"reference"`
		Orders    []Reservation  `json:"orders"`
		Failures  map[SKU]string `json:"failures,omitempty"`
	}{Reference: result.Reference, Orders: result.Orders, Failures: failures})
}

func NewServer(store *Store) *http.Server {
	address := os.Getenv("WAREHOUSE_ADDRESS")
	if address == "" {
		address = "127.0.0.1:8080"
	}
	return &http.Server{
		Addr: address, Handler: NewAPI(store, nil).Routes(),
		ReadHeaderTimeout: 5 * time.Second, WriteTimeout: 30 * time.Second,
	}
}
