CREATE TABLE users (id bigint primary key, username text NOT NULL CHECK (username ~ '^[a-z0-9_]{3,20}$'), status text NOT NULL CHECK (status IN ('active','banned')));
