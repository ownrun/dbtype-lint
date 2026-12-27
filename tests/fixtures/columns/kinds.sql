CREATE DOMAIN app.name AS text CHECK (VALUE ~ '^[a-z]+$');
CREATE TABLE app.parts (
  stock integer CHECK (stock > 0),
  digest bytea CHECK (octet_length(digest) = 16),
  code varchar(5) CHECK (code <> ''),
  -- The name alone matches. The column refuses one more.
  name app.name CHECK (name <> 'admin'),
  version smallint CHECK (version IN (1, 2)),
  level text CHECK (level IN ('low')),
  tags text[] CHECK (cardinality(tags) < 9),
  owner text REFERENCES users (username) CHECK (owner <> '')
);
