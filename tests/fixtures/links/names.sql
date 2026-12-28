CREATE TYPE app.fruit_enum AS ENUM ('apple', 'pear');
CREATE TYPE app.size_enum AS ENUM ('small', 'large');
CREATE TYPE app.lost_enum AS ENUM ('a', 'b');
CREATE TABLE app.jobs (
  state text NOT NULL CHECK (state IN ('ready', 'half_done')),
  label text NOT NULL CHECK (label IN ('ready', 'half_done')),
  alone text NOT NULL CHECK (alone IN ('ready'))
);
-- `Jar` in Rust has other values, but the line names another type.
CREATE TYPE app.jar AS ENUM ('small', 'large');
-- Two lines name a type for it. Each one counts.
CREATE TYPE app.twice_enum AS ENUM ('small', 'large');
CREATE DOMAIN app.code_text AS text CHECK (VALUE ~ '^[a-z]{1,5}$');
CREATE TABLE app.shown (
  rest text NOT NULL CHECK (rest IN ('ready', 'half_done')),
  filled text NOT NULL CHECK (filled IN ('ready', 'half_done')),
  braces text NOT NULL CHECK (braces IN ('ready', 'half_done')),
  both text NOT NULL CHECK (both IN ('ready', 'half_done')),
  stored text NOT NULL CHECK (stored IN ('ready', 'half_done'))
);
