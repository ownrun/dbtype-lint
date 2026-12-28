CREATE TABLE bun_rows (
    state text NOT NULL CHECK (state IN ('a', 'b'))
);
CREATE TABLE gorm_rows (
    kind text NOT NULL CHECK (kind IN ('a', 'b')),
    mood text NOT NULL CHECK (mood IN ('a', 'b'))
);
CREATE TABLE boils (
    state text NOT NULL CHECK (state IN ('a', 'b')),
    is_on boolean NOT NULL,
    days smallint NOT NULL CHECK (days IN (1, 2)),
    hidden text NOT NULL CHECK (hidden IN ('a', 'b'))
);
CREATE TABLE typeorm_rows (
    state text NOT NULL CHECK (state IN ('a', 'b')),
    kind text NOT NULL CHECK (kind IN ('a', 'b'))
);
CREATE TABLE mikro_rows (
    state text NOT NULL CHECK (state IN ('a', 'b'))
);
CREATE TABLE kysely_rows (
    state text NOT NULL CHECK (state IN ('a', 'b')),
    kind text NOT NULL CHECK (kind IN ('a', 'b')),
    mood text NOT NULL CHECK (mood IN ('a', 'b')),
    amount bigint NOT NULL CHECK (amount IN (1, 2)),
    is_on boolean NOT NULL
);
CREATE TABLE drizzle_rows (
    state text NOT NULL CHECK (state IN ('a', 'b')),
    kind text NOT NULL CHECK (kind IN ('a', 'b')),
    mood text NOT NULL CHECK (mood IN ('a', 'b')),
    size text NOT NULL CHECK (size IN ('a', 'b'))
);
