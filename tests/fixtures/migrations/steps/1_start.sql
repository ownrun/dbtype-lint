CREATE TYPE mood AS ENUM ('happy', 'sad');
CREATE TYPE public.size AS ENUM ('small', 'big');
CREATE TYPE old_state AS ENUM ('open', 'shut');
CREATE DOMAIN code AS text CHECK (VALUE ~ '^[A-Z]{2}$');
CREATE TABLE people (
  id serial PRIMARY KEY,
  -- PostgreSQL calls this rule people_role_check.
  role text NOT NULL CHECK (role IN ('user', 'admin')),
  level text NOT NULL DEFAULT 'low',
  state old_state NOT NULL DEFAULT 'open',
  plan text NOT NULL CHECK (plan IN ('free', 'paid')),
  color text NOT NULL,
  gone text CHECK (gone IN ('a', 'b')),
  CONSTRAINT color_rule CHECK (color IN ('red', 'blue')),
  CHECK (level <> 'none' OR color <> 'red')
);
CREATE TABLE dropped (kind text CHECK (kind IN ('x')));
CREATE TEMP TABLE helper (kind text CHECK (kind IN ('x')));
