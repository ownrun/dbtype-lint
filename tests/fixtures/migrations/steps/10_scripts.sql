DO $$ BEGIN
  CREATE TYPE pet AS ENUM ('cat', 'dog');
EXCEPTION WHEN duplicate_object THEN NULL;
END $$;
-- It is there, so nothing happens.
DO $$ BEGIN
  CREATE TYPE pet AS ENUM ('fish');
EXCEPTION WHEN duplicate_object THEN NULL;
END $$;
DO $$ BEGIN
  ALTER TYPE pet ADD VALUE 'bird';
EXCEPTION WHEN OTHERS THEN RAISE NOTICE 'couldn''t add it';
END $$;
DO $$ BEGIN
  IF NOT EXISTS (SELECT 1 FROM pg_type WHERE typname = 'fruit') THEN
    CREATE TYPE fruit AS ENUM ('apple', 'pear');
  END IF;
END $$;
CREATE TABLE shelves (
  height text NOT NULL CHECK (height IN ('low', 'high')),
  depth text NOT NULL CHECK (depth IN ('flat', 'deep')),
  width text NOT NULL CHECK (width IN ('thin', 'wide'))
);
CREATE TABLE boxes (lid text NOT NULL CHECK (lid IN ('on', 'off')));
CREATE TABLE owners (name text PRIMARY KEY);
CREATE TABLE tags (word text NOT NULL CHECK (word IN ('new', 'old')), owner text REFERENCES owners (name));
-- Nobody can tell from the files whether this runs.
DO $$ BEGIN
  IF (SELECT count(*) FROM shelves) = 0 THEN
    ALTER TABLE shelves DROP CONSTRAINT shelves_depth_check;
    ALTER TABLE shelves DROP COLUMN width;
  END IF;
END $$;
DO $$
DECLARE t text;
BEGIN
  FOREACH t IN ARRAY ARRAY['boxes'] LOOP
    EXECUTE format('ALTER TABLE %I DROP CONSTRAINT %I', t, t || '_lid_check');
  END LOOP;
END $$;
-- Foreign keys have no rule for values.
DO $$
DECLARE fk text;
BEGIN
  SELECT conname INTO fk FROM pg_constraint WHERE conrelid = 'tags'::regclass AND contype = 'f';
  EXECUTE format('ALTER TABLE tags DROP CONSTRAINT %I', fk);
END $$;
