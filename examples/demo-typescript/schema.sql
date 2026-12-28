CREATE TABLE invites (
    id bigint PRIMARY KEY,
    role text NOT NULL CHECK (role IN ('owner', 'editor', 'viewer')),
    state text NOT NULL CHECK (state IN ('sent', 'accepted')),
    code text NOT NULL CHECK (code ~ '^[A-Z0-9]{6}$')
);
