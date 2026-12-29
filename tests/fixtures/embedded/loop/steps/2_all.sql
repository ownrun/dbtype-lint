-- Adds a column to every table, without the name of one.
DO $$
DECLARE r record;
BEGIN
  FOR r IN SELECT table_name FROM information_schema.tables WHERE table_schema = 'public' LOOP
    EXECUTE 'ALTER TABLE ' || quote_ident(r.table_name) || ' ADD COLUMN editor text';
  END LOOP;
END $$;
