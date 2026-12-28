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
CREATE TABLE ${schema}.parcels (
    size bigint NOT NULL,
    id bigint PRIMARY KEY,
    note text,
    weight bigint NOT NULL
);
CREATE TABLE {{ index .Options "Namespace" }}.lines (
    order_id bigint NOT NULL,
    parcel_id bigint,
    FOREIGN KEY (order_id, parcel_id) REFERENCES parcels (order_id, id) ON DELETE SET NULL (parcel_id)
);
CREATE INDEX lost_orders ON orders (id) WHERE (status = ANY (ARRAY['new'::text, 'lost_too'::text]));
CREATE INDEX open_orders ON orders (id) WHERE status = 'open';
CREATE UNIQUE INDEX paid_orders ON orders (id) WHERE status = 'paid';

-- Next to orders and lines
DROP TABLE IF EXISTS old_notes;

CREATE TABLE boxes (
    id bigint PRIMARY KEY,
    kind text NOT NULL CHECK (kind IN ('big', 'small')),
    amount bigint NOT NULL,
    twice integer GENERATED ALWAYS AS (amount * 2) STORED,
    half integer
);
CREATE TABLE other_boxes (id bigint PRIMARY KEY, kind text NOT NULL CHECK (kind IN ('big')), amount bigint NOT NULL);
