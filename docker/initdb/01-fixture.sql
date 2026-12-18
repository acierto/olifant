-- Fixture schema for catalog and connection tests. Runs once per container.
CREATE DATABASE second;

CREATE ROLE limited LOGIN PASSWORD 'limited';
CREATE ROLE readonly_role NOLOGIN;

CREATE EXTENSION IF NOT EXISTS postgres_fdw;

CREATE SCHEMA sales;
CREATE SCHEMA hr;
CREATE SCHEMA secret;
CREATE SCHEMA empty_schema;

CREATE TYPE sales.order_status AS ENUM ('new', 'paid', 'shipped');
CREATE TYPE sales.money_pair AS (amount numeric(12,2), currency text);
CREATE DOMAIN sales.positive_int AS integer CHECK (VALUE > 0);

CREATE SEQUENCE sales.invoice_seq START 1000;

CREATE TABLE sales.customers (
    id          bigint GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    email       text NOT NULL UNIQUE,
    full_name   text NOT NULL,
    created_at  timestamptz NOT NULL DEFAULT now(),
    CONSTRAINT email_has_at CHECK (position('@' in email) > 1)
);
COMMENT ON TABLE sales.customers IS 'People who buy things';

CREATE TABLE sales.user_orders (
    id          bigserial PRIMARY KEY,
    customer_id bigint NOT NULL REFERENCES sales.customers(id) ON DELETE CASCADE,
    status      sales.order_status NOT NULL DEFAULT 'new',
    total       numeric(12,2) NOT NULL DEFAULT 0,
    note        text
);
CREATE INDEX user_orders_customer_idx ON sales.user_orders (customer_id);
CREATE INDEX user_orders_open_idx ON sales.user_orders (status) WHERE status <> 'shipped';

CREATE FUNCTION sales.touch_order() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    NEW.note := coalesce(NEW.note, '') || '';
    RETURN NEW;
END $$;
CREATE TRIGGER user_orders_touch BEFORE UPDATE ON sales.user_orders
    FOR EACH ROW EXECUTE FUNCTION sales.touch_order();

ALTER TABLE sales.user_orders ENABLE ROW LEVEL SECURITY;
CREATE POLICY orders_all ON sales.user_orders FOR ALL USING (true);

CREATE TABLE sales.events (
    id         bigint NOT NULL,
    happened   date   NOT NULL,
    payload    jsonb
) PARTITION BY RANGE (happened);
CREATE TABLE sales.events_2025 PARTITION OF sales.events
    FOR VALUES FROM ('2025-01-01') TO ('2026-01-01');
CREATE TABLE sales.events_2026 PARTITION OF sales.events
    FOR VALUES FROM ('2026-01-01') TO ('2027-01-01');

CREATE VIEW sales.paid_orders AS
    SELECT * FROM sales.user_orders WHERE status = 'paid';
CREATE MATERIALIZED VIEW sales.order_totals AS
    SELECT customer_id, sum(total) AS total FROM sales.user_orders GROUP BY customer_id;

CREATE FUNCTION sales.add_tax(amount numeric) RETURNS numeric
    LANGUAGE sql IMMUTABLE AS $$ SELECT amount * 1.2 $$;
CREATE PROCEDURE sales.archive_orders(older_than interval)
    LANGUAGE plpgsql AS $$ BEGIN NULL; END $$;

CREATE SERVER loopback FOREIGN DATA WRAPPER postgres_fdw
    OPTIONS (host 'localhost', dbname 'olifant');
CREATE FOREIGN TABLE sales.remote_customers (id bigint, email text)
    SERVER loopback OPTIONS (schema_name 'sales', table_name 'customers');

CREATE TABLE hr.employees (id serial PRIMARY KEY, name text NOT NULL);

CREATE TABLE secret.vault (id int PRIMARY KEY, token text);

INSERT INTO sales.customers (email, full_name) VALUES
    ('ann@example.com', 'Ann'), ('bob@example.com', 'Bob');

-- The `limited` role may see public things but not the `secret` schema.
GRANT CONNECT ON DATABASE olifant TO limited;
GRANT USAGE ON SCHEMA sales, hr TO limited;
GRANT SELECT ON ALL TABLES IN SCHEMA sales, hr TO limited;
REVOKE ALL ON SCHEMA secret FROM PUBLIC;

-- Only `olifant` may connect to `second`: opening it as `limited` fails with a privilege error.
REVOKE CONNECT ON DATABASE second FROM PUBLIC;
GRANT CONNECT ON DATABASE second TO olifant;
