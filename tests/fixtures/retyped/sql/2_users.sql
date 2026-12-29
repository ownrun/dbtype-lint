CREATE TYPE mood AS ENUM ('new', 'old');
CREATE TABLE public.users (
    id integer PRIMARY KEY,
    size bigint NOT NULL,
    total bigint NOT NULL,
    same bigint NOT NULL,
    small integer NOT NULL DEFAULT 40000,
    mood mood NOT NULL,
    -- The rule says more than the type.
    status varchar(9) NOT NULL CHECK (status IN ('new', 'old')),
    -- Here the first type refuses a text of the rule.
    level varchar(3) NOT NULL CHECK (level IN ('low', 'high')),
    shade text NOT NULL CHECK (shade IN ('low', 'high'))
);
ALTER TABLE users ALTER COLUMN size SET DATA TYPE integer;
ALTER TABLE users ALTER COLUMN small SET DEFAULT 1;
ALTER TABLE users ALTER COLUMN small TYPE smallint;
ALTER TABLE users ALTER COLUMN mood TYPE public.mood;
ALTER TABLE users ALTER COLUMN status TYPE varchar(30);
ALTER TABLE users ALTER COLUMN level TYPE varchar(4);
CREATE TABLE notes (id integer PRIMARY KEY, size bigint NOT NULL);
CREATE TABLE app.jobs (id integer PRIMARY KEY, size bigint NOT NULL);
-- A `search_path` can put it into `app`.
CREATE TABLE teams (id integer PRIMARY KEY, size bigint NOT NULL);
CREATE TABLE app.crews (id integer PRIMARY KEY, size bigint NOT NULL);
CREATE TABLE pets (id integer PRIMARY KEY, age smallint);
ALTER TABLE pets ALTER COLUMN age TYPE integer;
