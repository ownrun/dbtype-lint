CREATE TABLE users (id bigint PRIMARY KEY, email text NOT NULL);
CREATE TABLE orders (
    id bigint PRIMARY KEY,
    status text NOT NULL CHECK (status IN ('new', 'paid', 'canceled')),
    note text,
    color text DEFAULT 'red',
    nickname text,
    amount bigint NOT NULL,
    small smallint NOT NULL,
    shipped_at timestamptz,
    owner_id bigint NOT NULL REFERENCES users (id) ON DELETE SET NULL,
    filled text CHECK (filled IS NOT NULL),
    CHECK (status <> 'payed' OR shipped_at IS NULL)
);
CREATE TABLE parcels (
    id bigint PRIMARY KEY,
    note text,
    weight bigint NOT NULL
);
CREATE INDEX lost_orders ON orders (id) WHERE (status = ANY (ARRAY['new'::text, 'lost_too'::text]));
CREATE INDEX open_orders ON orders (id) WHERE status = 'open';
CREATE UNIQUE INDEX paid_orders ON orders (id) WHERE status = 'paid';
