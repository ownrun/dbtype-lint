ALTER TYPE mood ADD VALUE IF NOT EXISTS 'calm' BEFORE 'sad';
ALTER TYPE size RENAME VALUE 'big' TO 'large';
ALTER TABLE people DROP CONSTRAINT people_role_check;
ALTER TABLE people ADD CONSTRAINT people_role_check CHECK (role IN ('user', 'admin', 'guest'));
ALTER TABLE public.people RENAME COLUMN plan TO tariff;
ALTER TABLE people ADD COLUMN level_2 text NOT NULL DEFAULT 'one' CHECK (level_2 IN ('one', 'two'));
ALTER TABLE people DROP COLUMN gone, ALTER COLUMN color SET NOT NULL;
ALTER DOMAIN code DROP CONSTRAINT code_check;
ALTER DOMAIN code ADD CHECK (VALUE ~ '^[A-Z]{3}$');
DROP TABLE dropped;
-- Replace a type, as PostgreSQL cannot remove a value.
ALTER TYPE old_state RENAME TO old_state__;
CREATE TYPE old_state AS ENUM ('open', 'closed');
ALTER TABLE people ALTER COLUMN state DROP DEFAULT,
  ALTER COLUMN state TYPE old_state USING 'open'::old_state;
DROP TYPE old_state__;
ALTER TYPE old_state RENAME TO state;
