-- This file comes before the one with the table.
ALTER TABLE users ALTER COLUMN total TYPE integer;
ALTER TABLE users ALTER COLUMN same TYPE int8;
ALTER TABLE public.notes ALTER COLUMN size TYPE integer;
ALTER TABLE jobs ALTER COLUMN size TYPE integer;
ALTER TABLE app.teams ALTER COLUMN size TYPE integer;
