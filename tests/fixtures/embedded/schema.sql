CREATE TABLE orders (
  id bigint PRIMARY KEY,
  status text NOT NULL CHECK (status IN ('new', 'paid')),
  -- From an embedded struct, which cannot hold NULL.
  created_by text,
  -- The same through a pointer or an `Option`, where nobody can tell.
  source text,
  origin text NOT NULL CHECK (origin IN ('web', 'app')),
  -- The struct of another table has it too.
  kind text NOT NULL CHECK (kind IN ('big', 'small')),
  -- Two structs have it.
  level text NOT NULL CHECK (level IN ('low', 'high')),
  -- The own field comes first.
  mode text NOT NULL CHECK (mode IN ('slow', 'fast')),
  author_role text NOT NULL CHECK (author_role IN ('admin', 'member'))
);
CREATE TABLE customers (
  id bigint PRIMARY KEY,
  kind text NOT NULL CHECK (kind IN ('big', 'small'))
);
-- Embeds the same struct as `orders`.
CREATE TABLE invoices (
  id bigint PRIMARY KEY,
  created_by text NOT NULL,
  mode text NOT NULL,
  status text NOT NULL CHECK (status IN ('new', 'paid'))
);
-- Each column is in an embedded struct that must not count. All those hold `Wrong`.
CREATE TABLE parcels (
  id bigint PRIMARY KEY,
  joined text NOT NULL CHECK (joined IN ('a', 'b')),
  hidden text NOT NULL CHECK (hidden IN ('a', 'b')),
  foreign_base text NOT NULL CHECK (foreign_base IN ('a', 'b')),
  contact text NOT NULL CHECK (contact IN ('a', 'b')),
  ignored text NOT NULL CHECK (ignored IN ('a', 'b')),
  covered text NOT NULL CHECK (covered IN ('a', 'b')),
  converted text NOT NULL CHECK (converted IN ('a', 'b')),
  profile text NOT NULL CHECK (profile IN ('a', 'b')),
  below text NOT NULL CHECK (below IN ('a', 'b'))
);
CREATE TABLE user_profiles (id bigint PRIMARY KEY, profile text NOT NULL);
-- `OrderItem` embeds `Item`, for a `JOIN` of both.
CREATE TABLE items (
  id bigint PRIMARY KEY,
  state text NOT NULL CHECK (state IN ('active', 'retired'))
);
CREATE TABLE order_items (
  id bigint PRIMARY KEY,
  quantity bigint NOT NULL,
  state text NOT NULL CHECK (state IN ('reserved', 'shipped'))
);
-- The structs name this table, and embed one with a column that it does not have.
CREATE TABLE tickets (
  id bigint PRIMARY KEY,
  status text NOT NULL CHECK (status IN ('new', 'paid')),
  -- An own field without a column hides the one of the embedded struct.
  dropped text NOT NULL CHECK (dropped IN ('a', 'b')),
  -- An embedded type with the name of a column is that column.
  size text NOT NULL CHECK (size IN ('big', 'small')),
  author_id bigint NOT NULL
);
-- `VisitItem` for the result of a query is the only struct that names this table.
CREATE TABLE visits (
  id bigint PRIMARY KEY,
  state text NOT NULL CHECK (state IN ('a', 'b')),
  created_at timestamptz NOT NULL,
  updated_at timestamptz NOT NULL
);
