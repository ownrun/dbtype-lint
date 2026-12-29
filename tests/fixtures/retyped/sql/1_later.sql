-- This file comes before the one with the table.
ALTER TABLE users ALTER COLUMN total TYPE integer;
ALTER TABLE users ALTER COLUMN same TYPE int8;
ALTER TABLE public.notes ALTER COLUMN size TYPE integer;
ALTER TABLE jobs ALTER COLUMN size TYPE integer;
ALTER TABLE app.teams ALTER COLUMN size TYPE integer;
-- This is another table.
ALTER TABLE IF EXISTS public.crews ALTER COLUMN size TYPE integer;
ALTER TABLE users ALTER COLUMN shade TYPE pg_catalog.text;
