CREATE SCHEMA app;
CREATE SCHEMA old;
CREATE TYPE app.mood AS ENUM ('sad', 'ok');
CREATE TYPE app.pair AS (a text, b text);
CREATE DOMAIN app.code AS text DEFAULT 'AA' CONSTRAINT two CHECK (VALUE ~ '^[A-Z]{2}$') CHECK (VALUE <> 'ZZ');
CREATE DOMAIN old.level AS int CHECK (VALUE > 0);
CREATE TABLE app.users (
  id bigserial PRIMARY KEY,
  small smallserial,
  mood app.mood NOT NULL DEFAULT 'ok',
  moods app.mood[] NOT NULL DEFAULT '{}',
  code app.code,
  role text NOT NULL CHECK (role IN ('user', 'admin')),
  size varchar(10) CHECK (size <> ''),
  age smallint CONSTRAINT grown CHECK (age >= 18),
  hash bytea CHECK (octet_length(hash) = 32),
  boss bigint REFERENCES app.users (id),
  CONSTRAINT pair_rule CHECK (role <> 'admin' OR age > 20)
);
CREATE TABLE old.things (kind text CHECK (kind IN ('a')));
CREATE TABLE old.levels (level old.level);
CREATE TABLE notes (kind text NOT NULL CHECK (kind IN ('a', 'b')), text text);
CREATE TABLE same_name (kind text CONSTRAINT notes_kind_check1 CHECK (kind IN ('x')));
CREATE TABLE parts (kind text NOT NULL CHECK (kind IN ('p', 'q')), at int) PARTITION BY RANGE (at);
CREATE TABLE parts_1 PARTITION OF parts FOR VALUES FROM (0) TO (10);
CREATE UNLOGGED TABLE fast (state text CHECK (state IN ('on', 'off')));
CREATE TABLE empty_ones (id serial PRIMARY KEY, a text, b text NOT NULL, c text NOT NULL, d int GENERATED ALWAYS AS IDENTITY, e text, f text, g int NOT NULL);
