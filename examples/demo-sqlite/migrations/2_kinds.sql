-- SQLite cannot change a rule, so the table is built again.
CREATE TABLE notes_new (
    id INTEGER PRIMARY KEY,
    slug TEXT NOT NULL CHECK (slug <> '' AND slug NOT GLOB '*[^a-z0-9-]*'),
    kind TEXT NOT NULL CHECK (kind IN ('text', 'list', 'image'))
);
INSERT INTO notes_new SELECT id, slug, kind FROM notes;
DROP TABLE notes;
ALTER TABLE notes_new RENAME TO notes;
