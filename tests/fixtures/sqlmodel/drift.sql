-- The same tables, changed by hand.
CREATE TABLE app.kids (
    id serial PRIMARY KEY,
    -- shorter than the 5 of `Child`
    name varchar(3) NOT NULL,
    -- it can be NULL here
    label text
);
CREATE TABLE team (
    id serial PRIMARY KEY,
    -- shorter than the 30 of the base class
    name varchar(10) NOT NULL,
    label text
);
CREATE TYPE state AS ENUM ('new', 'paid');
CREATE TYPE written_state AS ENUM ('new', 'paid', 'gone');
-- Without `free`.
CREATE TABLE shoporder (
    id serial PRIMARY KEY,
    code varchar(6) NOT NULL,
    created timestamptz,
    note varchar(20),
    state state NOT NULL,
    written written_state,
    kind varchar(5) NOT NULL CHECK (kind IN ('WEB', 'SHOP')),
    source varchar(4) NOT NULL CHECK (source IN ('web')),
    new_name varchar(5),
    other varchar,
    asked varchar,
    team_id integer
);
-- `state` fits, and nothing else.
CREATE TABLE label (
    id serial PRIMARY KEY,
    title text,
    state varchar(9) NOT NULL CHECK (state IN ('new', 'paid'))
);
