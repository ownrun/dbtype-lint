CREATE TABLE logs (id bigint PRIMARY KEY, size integer);
-- dbtype-lint: ignore null-comparison
CREATE INDEX empty ON logs (id) WHERE size = NULL;
