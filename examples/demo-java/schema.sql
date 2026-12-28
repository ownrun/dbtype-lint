CREATE TABLE orders (
    id bigint PRIMARY KEY,
    status text NOT NULL CHECK (status IN ('NEW', 'PAID', 'SENT')),
    priority smallint NOT NULL CHECK (priority BETWEEN 0 AND 2),
    code text NOT NULL CHECK (code ~ '^[A-Z]{2}[0-9]{4}$'),
    weight integer
);
