-- A rebuilt table, as in SQLite. The rule keeps its first name.
CREATE TABLE jobs (status text NOT NULL CHECK (status IN ('new', 'done')), kind text NOT NULL);
CREATE TABLE jobs_new (status text NOT NULL CHECK (status IN ('new', 'done', 'failed')), kind text NOT NULL);
INSERT INTO jobs_new SELECT * FROM jobs;
DROP TABLE jobs;
ALTER TABLE jobs_new RENAME TO jobs;
ALTER TABLE jobs DROP CONSTRAINT jobs_new_status_check;
ALTER TABLE jobs ADD CHECK (status IN ('new', 'done', 'failed', 'late'));
