CREATE TABLE users (id bigint PRIMARY KEY, name text, tags jsonb, state text NOT NULL CHECK (state IN ('new', 'old')));
