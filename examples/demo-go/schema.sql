CREATE TYPE job_status AS ENUM ('queued', 'running', 'done', 'failed');

CREATE TABLE jobs (
    id bigint PRIMARY KEY,
    status job_status NOT NULL,
    priority integer NOT NULL CHECK (priority IN (0, 1, 2)),
    source text NOT NULL CHECK (source IN ('api', 'cron')),
    slug text NOT NULL CHECK (slug ~ '^[a-z][a-z0-9-]{2,19}$')
);
