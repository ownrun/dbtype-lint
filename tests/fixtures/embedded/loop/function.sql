-- The function can run for every table.
CREATE FUNCTION add_editor() RETURNS void AS $$
DECLARE r record;
BEGIN
  FOR r IN SELECT tablename FROM pg_tables WHERE schemaname = 'public' LOOP
    EXECUTE format('ALTER TABLE %I ADD COLUMN editor text', r.tablename);
  END LOOP;
END $$ LANGUAGE plpgsql;
CREATE TABLE orders (id bigint PRIMARY KEY, note text NOT NULL);
SELECT add_editor();
