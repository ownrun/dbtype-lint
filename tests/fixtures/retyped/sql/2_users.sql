CREATE TYPE mood AS ENUM ('new', 'old');
CREATE TABLE public.users (
    id integer PRIMARY KEY,
    size bigint NOT NULL,
    total bigint NOT NULL,
    same bigint NOT NULL,
    small integer NOT NULL DEFAULT 40000,
    mood mood NOT NULL,
    -- The rule says more than the type.
    status varchar(9) NOT NULL CHECK (status IN ('new', 'old'))
);
ALTER TABLE users ALTER COLUMN size SET DATA TYPE integer;
ALTER TABLE users ALTER COLUMN small SET DEFAULT 1;
ALTER TABLE users ALTER COLUMN small TYPE smallint;
ALTER TABLE users ALTER COLUMN mood TYPE public.mood;
ALTER TABLE users ALTER COLUMN status TYPE varchar(30);
CREATE TABLE notes (id integer PRIMARY KEY, size bigint NOT NULL);
CREATE TABLE app.jobs (id integer PRIMARY KEY, size bigint NOT NULL);
