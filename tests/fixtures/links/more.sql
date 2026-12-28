CREATE DOMAIN app.word AS text CHECK (VALUE <> '');
CREATE TABLE app.owners (id text PRIMARY KEY CHECK (id <> ''));
-- Two structs fit this table, and they do not agree.
CREATE TABLE app.parcels (
  size text NOT NULL CHECK (size IN ('small', 'large')),
  -- Two lines name a type for it. Each one counts.
  both text NOT NULL CHECK (both IN ('welcome', 'receipt', 'reminder')),
  hand text NOT NULL CHECK (hand ~ '^[a-z]{1,5}$'),
  site text NOT NULL CHECK (site <> ''),
  count smallint NOT NULL CHECK (count BETWEEN 1 AND 9),
  digest bytea NOT NULL CHECK (octet_length(digest) = 16),
  odd text NOT NULL CHECK (md5(odd) = 'a'),
  word app.word NOT NULL,
  owner text NOT NULL REFERENCES app.owners (id),
  tags text[] NOT NULL
);
-- The type `text` and the function `length` are not the columns of the same name.
CREATE TABLE app.notes (
  text text NOT NULL,
  length integer NOT NULL,
  kind text NOT NULL,
  hand text NOT NULL,
  CONSTRAINT notes_kind CHECK (kind = ANY (ARRAY['small'::text, CAST('large' AS text)])),
  CONSTRAINT notes_hand CHECK (length(hand) >= 1 AND hand ~ '^[a-z]{1,6}$'::text),
  CONSTRAINT notes_length CHECK (length = length(text))
);
