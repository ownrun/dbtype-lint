ALTER TABLE users DROP CONSTRAINT users_email_key;
ALTER TABLE tags DROP CONSTRAINT tags_label;
CREATE UNIQUE INDEX tags_new ON tags (label, kind);
ALTER TABLE tags ADD CONSTRAINT tags_label UNIQUE USING INDEX tags_new;
ALTER INDEX notes_place RENAME TO notes_location;
DROP INDEX notes_location;
ALTER TABLE notes RENAME COLUMN title TO heading;
ALTER TABLE notes RENAME TO pages;
DO $$ BEGIN
    ALTER TABLE prices ADD CONSTRAINT prices_code UNIQUE (code);
END $$;
