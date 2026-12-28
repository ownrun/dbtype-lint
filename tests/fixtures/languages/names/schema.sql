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
CREATE TYPE prisma_size AS ENUM ('S', 'M');
CREATE TABLE "PrismaThing" (id integer NOT NULL,
    state text NOT NULL CHECK (state IN ('a', 'b')),
    "kindName" text NOT NULL CHECK ("kindName" IN ('a', 'b')),
    size prisma_size NOT NULL,
    note text NOT NULL CHECK (note <> ''),
    tags text NOT NULL CHECK (tags IN ('a', 'b')),
    is_on boolean NOT NULL
);
CREATE TABLE prisma_owners (state text NOT NULL CHECK (state IN ('a', 'b')));
CREATE TABLE tagged_orders (
    state TEXT NOT NULL CHECK (state IN ('new', 'done')),
    kind TEXT NOT NULL CHECK (kind IN ('a', 'b')),
    size TEXT NOT NULL CHECK (size IN ('S', 'M')),
    note TEXT NOT NULL
);
CREATE TABLE zod_orders (
    state TEXT NOT NULL CHECK (state IN ('new', 'done')),
    kind TEXT NOT NULL CHECK (kind IN ('a', 'b')),
    size TEXT NOT NULL CHECK (size IN ('S', 'M')),
    note TEXT NOT NULL
);
