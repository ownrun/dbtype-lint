CREATE TABLE app.categories (
  state text CHECK (state IN ('on', 'off')),
  kind text CHECK (kind IN ('on', 'off')),
  "type" text NOT NULL CHECK (type IN ('on', 'off')),
  short_name text CHECK (char_length(short_name) <= 9)
);
CREATE TABLE app.boxes (state text CONSTRAINT known CHECK (state IN ('on', 'off')));
CREATE TABLE app.log_entries (
  state text NOT NULL,
  level text NOT NULL CHECK (level IN ('on', 'off'))
);
ALTER TABLE ONLY app.log_entries ADD CONSTRAINT state_check CHECK ((state = ANY (ARRAY['on'::text, 'off'::text])));
CREATE TABLE app.old_logs (state text CHECK (state IN ('on', 'off')));
CREATE TABLE app.words (word text CHECK (char_length(word) <= 9));
