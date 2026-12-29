CREATE TABLE users (id bigint PRIMARY KEY, state text NOT NULL CHECK (state IN ('new', 'old')));
-- dbtype-lint: ignore impossible-value
CREATE INDEX one ON users (id) WHERE state = 'gone';
