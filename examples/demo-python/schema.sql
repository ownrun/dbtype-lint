CREATE TYPE ticket_state AS ENUM ('open', 'closed');

CREATE TABLE tickets (
    id bigint PRIMARY KEY,
    state ticket_state NOT NULL,
    priority text NOT NULL CHECK (priority IN ('low', 'high')),
    source text NOT NULL CHECK (source IN ('web', 'mail')),
    owner text
);
