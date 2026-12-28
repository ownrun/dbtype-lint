CREATE TYPE job_status AS ENUM ('queued', 'running', 'done');

CREATE TABLE jobs (
    id bigint PRIMARY KEY,
    status job_status NOT NULL,
    source varchar(10) NOT NULL CHECK (source IN ('API', 'CRON'))
);
