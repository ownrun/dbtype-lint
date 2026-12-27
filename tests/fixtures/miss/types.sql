CREATE DOMAIN app.name AS text CHECK (VALUE ~ '^[a-z][a-z0-9_-]{0,63}$');
CREATE DOMAIN app.color AS text CHECK (VALUE IN ('red', 'green'));
CREATE DOMAIN app.lower AS text CHECK (VALUE = lower(VALUE));
CREATE DOMAIN app.nickname AS text CHECK (VALUE <> '');
CREATE DOMAIN app.changing AS text CHECK (VALUE <> '');
CREATE DOMAIN app.reader AS text CHECK (VALUE <> '');
CREATE DOMAIN app.version AS integer CHECK (VALUE = -1 OR VALUE >= 1);
CREATE DOMAIN app.key_bytes AS bytea CHECK (octet_length(VALUE) IN (16, 32));
CREATE DOMAIN app.marked AS bytea CHECK (substring(VALUE FROM 1 FOR 1) = '\x02');
CREATE DOMAIN app.long_or_marked AS bytea
  CHECK (substring(VALUE FROM 1 FOR 1) = '\x02' OR octet_length(VALUE) = 9);
CREATE DOMAIN app.amount AS bigint CHECK (VALUE > 0);
CREATE DOMAIN app.label AS integer CHECK (VALUE > 0);
CREATE DOMAIN app.checked AS integer CHECK (VALUE > 0);
CREATE TABLE app.items (
  name app.name NOT NULL CHECK (name <> 'admin'),
  note text,
  code text CHECK (code <> ''),
  stock integer CHECK (stock >= 0),
  tags text[] CHECK (cardinality(tags) < 9),
  starts date CHECK (starts > '2000-01-01'),
  ends date,
  CHECK (starts < ends),
  owner text REFERENCES app.people (name)
);
ALTER TABLE app.items ADD COLUMN later text;
