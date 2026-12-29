DROP TABLE IF EXISTS old_jobs;
ALTER TABLE queue RENAME TO tasks;
-- A view has the old name.
DROP TABLE reports;
CREATE VIEW reports AS SELECT id FROM tasks;
-- As SQLite needs it.
CREATE TABLE new_stock (id bigint PRIMARY KEY, amount bigint);
DROP TABLE stock;
ALTER TABLE new_stock RENAME TO stock;
