CREATE TABLE notes (
    id INTEGER PRIMARY KEY,
    slug TEXT NOT NULL CHECK (slug <> '' AND slug NOT GLOB '*[^a-z0-9-]*'),
    kind TEXT NOT NULL CHECK (kind IN ('text', 'list'))
);
