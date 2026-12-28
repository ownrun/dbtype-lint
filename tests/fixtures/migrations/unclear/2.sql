-- The new type has lost a value.
ALTER TYPE mood RENAME TO old_mood;
CREATE TYPE mood AS ENUM ('happy', 'sad');
DROP TYPE old_mood;
-- The parser does not know these quotes.
ALTER TABLE people ADD COLUMN `name` text;
-- They say nothing about values.
ALTER TABLE boxes ENABLE ROW LEVEL SECURITY;
ALTER TABLE boxes SET SCHEMA app;
-- No migration made this rule.
ALTER TABLE jobs DROP CONSTRAINT status_rule;
ALTER TABLE elsewhere ADD COLUMN kind text;
ALTER TABLE copies RENAME COLUMN lid TO cover;
CREATE FUNCTION change_all() RETURNS void LANGUAGE plpgsql AS $$
BEGIN
  ALTER TABLE boxes DROP COLUMN lid;
END $$;
-- A condition that only looks like one about the type.
DO $$ BEGIN
  IF NOT EXISTS (SELECT 1 FROM people WHERE role = 'fish') THEN
    ALTER TYPE pet ADD VALUE 'fish';
  END IF;
END $$;
