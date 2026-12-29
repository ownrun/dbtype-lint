CREATE TABLE public.users (
    id integer PRIMARY KEY,
    size integer NOT NULL,
    age bigint NOT NULL,
    total integer NOT NULL,
    same bigint NOT NULL,
    status varchar(9) NOT NULL CHECK (status IN ('new', 'old'))
);
ALTER TABLE users ALTER COLUMN size TYPE bigint;
ALTER TABLE users ALTER COLUMN age SET DATA TYPE integer;
ALTER TABLE users ALTER COLUMN same TYPE int8;
ALTER TABLE users ALTER COLUMN status TYPE varchar(30);
