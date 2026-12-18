-- PostgreSQL inventory ledger with transactional reservations and audit events.
BEGIN;

CREATE SCHEMA IF NOT EXISTS inventory;
SET LOCAL search_path = inventory, public;

CREATE TYPE reservation_status AS ENUM ('pending', 'confirmed', 'released', 'expired');

CREATE TABLE warehouse (
    id              bigint GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    code            text NOT NULL UNIQUE CHECK (code ~ '^[A-Z0-9-]+$'),
    label           text NOT NULL,
    settings        jsonb NOT NULL DEFAULT '{}'::jsonb,
    active          boolean NOT NULL DEFAULT true
);

CREATE TABLE stock (
    warehouse_id    bigint NOT NULL REFERENCES warehouse(id),
    sku             text NOT NULL,
    available       integer NOT NULL CHECK (available >= 0),
    reserved        integer NOT NULL DEFAULT 0 CHECK (reserved >= 0),
    revision        bigint NOT NULL DEFAULT 0,
    updated_at      timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (warehouse_id, sku)
);

CREATE TABLE reservation (
    id              bigint GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    warehouse_id    bigint NOT NULL,
    sku             text NOT NULL,
    amount          integer NOT NULL CHECK (amount > 0),
    state           reservation_status NOT NULL DEFAULT 'pending',
    valid_until     timestamptz NOT NULL,
    attributes      jsonb NOT NULL DEFAULT '{}'::jsonb,
    created_at      timestamptz NOT NULL DEFAULT now(),
    FOREIGN KEY (warehouse_id, sku) REFERENCES stock(warehouse_id, sku)
);

CREATE INDEX reservation_active_expiry
ON reservation (valid_until, warehouse_id)
WHERE state IN ('pending', 'confirmed');

CREATE TABLE stock_event (
    id              bigint GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    warehouse_id    bigint NOT NULL,
    sku             text NOT NULL,
    before_count    integer NOT NULL,
    after_count     integer NOT NULL,
    metadata        jsonb NOT NULL DEFAULT '{}'::jsonb,
    occurred_at     timestamptz NOT NULL DEFAULT now()
);

CREATE OR REPLACE FUNCTION audit_stock_change() RETURNS trigger
LANGUAGE plpgsql AS $body$
BEGIN
    IF NEW.available IS DISTINCT FROM OLD.available THEN
        INSERT INTO inventory.stock_event (warehouse_id, sku, before_count, after_count, metadata)
        VALUES (NEW.warehouse_id, NEW.sku, OLD.available, NEW.available,
                jsonb_build_object('revision', NEW.revision, 'changed_by', current_user));
    END IF;
    RETURN NEW;
END;
$body$;

CREATE TRIGGER stock_audit
AFTER UPDATE OF available ON stock
FOR EACH ROW EXECUTE FUNCTION audit_stock_change();

CREATE OR REPLACE FUNCTION reserve_stock(
    p_warehouse_id bigint,
    p_sku text,
    p_amount integer,
    p_expected_revision bigint DEFAULT NULL
) RETURNS reservation
LANGUAGE plpgsql AS $fn$
DECLARE
    current_row inventory.stock%ROWTYPE;
    created_reservation inventory.reservation%ROWTYPE;
BEGIN
    IF p_amount <= 0 THEN
        RAISE EXCEPTION 'Reservation amount must be positive: %', p_amount
            USING ERRCODE = '22023';
    END IF;

    SELECT * INTO STRICT current_row
    FROM inventory.stock
    WHERE warehouse_id = p_warehouse_id AND sku = p_sku
    FOR UPDATE;

    IF p_expected_revision IS NOT NULL AND current_row.revision <> p_expected_revision THEN
        RAISE EXCEPTION 'Revision changed for %', p_sku USING ERRCODE = '40001';
    END IF;
    IF current_row.available < p_amount THEN
        RAISE EXCEPTION 'Insufficient units for %', p_sku USING ERRCODE = '23514';
    END IF;

    UPDATE inventory.stock
    SET available = available - p_amount,
        reserved = reserved + p_amount,
        revision = revision + 1,
        updated_at = now()
    WHERE warehouse_id = p_warehouse_id AND sku = p_sku;

    INSERT INTO inventory.reservation (warehouse_id, sku, amount, valid_until)
    VALUES (p_warehouse_id, p_sku, p_amount, now() + interval '5 minutes')
    RETURNING * INTO created_reservation;
    RETURN created_reservation;
END;
$fn$;

CREATE VIEW active_stock AS
SELECT w.code AS warehouse, s.sku,
       s.available, s.reserved, s.revision,
       s.available + s.reserved AS total
FROM inventory.stock AS s
JOIN inventory.warehouse AS w ON w.id = s.warehouse_id
WHERE w.active;

COMMIT;
