CREATE SCHEMA app;
CREATE TYPE app.status AS ENUM ('new', 'paid');
CREATE TABLE app.orders (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    status app.status NOT NULL,
    kind STRING NOT NULL CHECK (kind IN ('a', 'b')),
    code STRING(5) CHECK (code ~ '^[a-z]+$'),
    amount INT CHECK (amount > 0),
    small INT2,
    whole INT4,
    data BYTES,
    note TEXT,
    CHECK (kind != 'c'),
    INDEX by_kind (kind) STORING (note),
    UNIQUE INDEX by_code (code DESC),
    FAMILY "primary" (id, status, kind),
    FAMILY others (code, amount, small, whole, data, note)
);
CREATE TABLE plain (name VARCHAR(9), size INTEGER NOT NULL DEFAULT 5);
CREATE TABLE empty_ones (id SERIAL PRIMARY KEY, a STRING, b STRING NOT NULL, c STRING);
