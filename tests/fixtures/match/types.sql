CREATE DOMAIN app.word AS text CHECK (VALUE ~ '^[a-z][a-z0-9_]*$');
CREATE DOMAIN app.store_name AS app.word
  CHECK (char_length(VALUE) <= 32)
  CHECK (VALUE NOT IN ('inline'));
CREATE DOMAIN app.title AS text
  CHECK (char_length(VALUE) BETWEEN 1 AND 20)
  CHECK (VALUE !~ '[[:cntrl:]]')
  CHECK (VALUE !~ '^[ \u00a0\u1680\u2000-\u200a\u2028\u2029\u202f\u205f\u3000]')
  CHECK (VALUE !~ '[ \u00a0\u1680\u2000-\u200a\u2028\u2029\u202f\u205f\u3000]$');
CREATE DOMAIN app.order_code AS varchar(5) CHECK (VALUE ~ '^[A-Z][0-9]*$');
CREATE DOMAIN app.role AS text CHECK (VALUE IN ('read', 'read_write'));
CREATE TYPE app.mood AS ENUM ('very-happy', 'sad');
-- Without a rule, a type says that the column takes any text. It needs no Rust type.
CREATE DOMAIN app.free_text AS text;
-- Spaces alone are not a key.
CREATE DOMAIN app.field_key AS text
  CHECK (VALUE ~ '[^ \u00a0\u1680\u2000-\u200a\u2028\u2029\u202f\u205f\u3000]')
  CHECK (VALUE !~ '[[:cntrl:]]');
CREATE DOMAIN app.positive AS bigint CHECK (VALUE > 0);
CREATE DOMAIN app.page_no AS integer CHECK (VALUE BETWEEN -1 AND 100);
CREATE DOMAIN app.message_id AS bigint CHECK (VALUE >= 1 AND VALUE <= 4294967295);
CREATE DOMAIN app.digest AS bytea CHECK (octet_length(VALUE) = 32);
CREATE DOMAIN app.sealed AS bytea CHECK (octet_length(VALUE) >= 9) CHECK (substring(VALUE FROM 1 FOR 1) = '\x02');

CREATE TABLE app.items (
  code app.order_code NOT NULL,
  store app.store_name NOT NULL,
  title app.title NOT NULL,
  roles app.role[] NOT NULL CHECK (cardinality(roles) < 5),
  mood app.mood,
  body app.free_text,
  size app.positive,
  page app.page_no,
  message app.message_id,
  digest app.digest,
  stock integer NOT NULL,
  starts timestamptz,
  ends timestamptz CHECK (ends > '-infinity'),
  CHECK (starts < ends),
  parent text REFERENCES app.items (code)
);
CREATE DOMAIN app.sku AS text CHECK (VALUE ~ '^([A-Z]{2}|X)-[0-9]+$');
CREATE DOMAIN app.maybe_word AS text CHECK (VALUE = '' OR VALUE ~ '^[a-z]+$');
CREATE DOMAIN app.link AS text CHECK (VALUE LIKE 'https://%' AND VALUE NOT LIKE '% %');
CREATE DOMAIN app.host AS text
  CHECK (VALUE = lower(VALUE) AND octet_length(VALUE) <= 63) CHECK (VALUE ~ '^[A-Za-z0-9.-]+$');
CREATE DOMAIN app.percent AS smallint CHECK (VALUE NOT IN (13) AND VALUE BETWEEN 0 AND 100);
-- The Rust type parses a URL, which only refuses more.
CREATE DOMAIN app.website AS text CHECK (char_length(VALUE) BETWEEN 1 AND 200);
CREATE TYPE app.follow_state AS ENUM ('Accepted', 'ApprovalRequired');
CREATE TYPE app.sort_type AS ENUM ('most_recent', 'top');
CREATE TYPE app.old_sort AS ENUM ('MOST_RECENT', 'best');
CREATE TYPE app.plain_name AS ENUM ('ReadWrite');
CREATE DOMAIN app.event AS text CHECK (VALUE IN ('log_in', 'log_out'));
CREATE DOMAIN app.media_type AS text
  CHECK (char_length(VALUE) <= 40) CHECK (VALUE ~ '^[a-z][a-z.+-]*/[a-z0-9][a-z0-9.+-]*$');
CREATE DOMAIN app.address AS text
  CHECK (VALUE ~ '^[^@]+@[^@]+$') CHECK (VALUE !~ '[ \u0001-\u001f\u007f-\u009f]');
CREATE DOMAIN app.folder AS text
  CHECK (VALUE ~ '^[^ \u0009-\u000d\u0085\u00a0\u1680\u2000-\u200a\u2028\u2029\u202f\u205f\u3000]')
  CHECK (VALUE ~ '[^ \u0009-\u000d\u0085\u00a0\u1680\u2000-\u200a\u2028\u2029\u202f\u205f\u3000]$')
  CHECK (VALUE = 'INBOX' OR VALUE !~ '^[Ii][Nn][Bb][Oo][Xx]$');
CREATE DOMAIN app.key_version AS smallint CHECK (VALUE IN (1, 2));
