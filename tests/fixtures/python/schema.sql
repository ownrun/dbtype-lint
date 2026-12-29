CREATE TYPE mood AS ENUM ('happy', 'sad');
CREATE TABLE pets (
  id bigint PRIMARY KEY,
  mood mood NOT NULL,
  told text NOT NULL CHECK (told IN ('HAPPY', 'SAD')),
  own text NOT NULL CHECK (own IN ('happy', 'sad')),
  given text NOT NULL CHECK (given IN ('happy', 'sad')),
  listed text NOT NULL CHECK (listed IN ('happy', 'sad')),
  shared text NOT NULL CHECK (shared IN ('happy', 'sad')),
  species text NOT NULL CHECK (species IN ('cat', 'dog')),
  mixed text NOT NULL CHECK (mixed IN ('happy', 'sad')),
  plain text NOT NULL CHECK (plain IN ('HAPPY', 'SAD')),
  unclear text NOT NULL CHECK (unclear IN ('happy', 'sad')),
  hidden text NOT NULL CHECK (hidden IN ('happy', 'sad')),
  created_at bigint,
  lives integer,
  bark text
);
-- Joined to `pets`: it has only its own columns.
CREATE TABLE birds (id bigint PRIMARY KEY, wings text NOT NULL CHECK (wings IN ('happy', 'sad')));
CREATE TABLE order_item (id bigint PRIMARY KEY, state text NOT NULL CHECK (state IN ('HAPPY', 'SAD')));
CREATE TABLE named (id bigint PRIMARY KEY, state text NOT NULL CHECK (state IN ('HAPPY', 'SAD')));
CREATE TABLE unknowns (id bigint PRIMARY KEY, state text NOT NULL CHECK (state IN ('HAPPY', 'SAD')));
