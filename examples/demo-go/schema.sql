CREATE TYPE job_status AS ENUM ('queued', 'running', 'done', 'failed');

CREATE TABLE jobs (
    id bigint PRIMARY KEY,
    status job_status NOT NULL,
    priority integer NOT NULL CHECK (priority IN (0, 1, 2)),
    source text NOT NULL CHECK (source IN ('api', 'cron'))
);
