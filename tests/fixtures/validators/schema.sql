CREATE TABLE users (
    id bigint PRIMARY KEY,
    status text NOT NULL CHECK (status IN ('new', 'old')),
    kind text NOT NULL CHECK (kind IN ('a', 'b')),
    code text NOT NULL CHECK (length(code) BETWEEN 2 AND 10),
    name varchar(20),
    slug text NOT NULL CHECK (slug ~ '^[a-z]+$'),
    age integer NOT NULL CHECK (age >= 18),
    level integer NOT NULL CHECK (level BETWEEN 1 AND 5),
    email text NOT NULL CHECK (length(email) <= 50)
);
CREATE TABLE teams (id bigint PRIMARY KEY, code text NOT NULL CHECK (length(code) <= 10));
CREATE TABLE plans (id bigint PRIMARY KEY, code text NOT NULL CHECK (length(code) <= 10));
