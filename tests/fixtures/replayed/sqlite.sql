CREATE TABLE kinds (
  a INTEGER, b BLOB, c, d REAL, e NUMERIC, f VARCHAR(5), g TEXT COLLATE BINARY CHECK (length(g) BETWEEN 1 AND 5),
  h INT CHECK (h BETWEEN 0 AND 9), i BOOLEAN CHECK (i IN (0, 1)), j TEXT CHECK (typeof(j) = 'text')
);
CREATE TABLE "people" (
  id INTEGER PRIMARY KEY,
  role TEXT NOT NULL CONSTRAINT roles CHECK (role IN ('user', 'admin')),
  "sort" TEXT CHECK ("sort" IN ('a', 'b')),
  boss INTEGER REFERENCES users (id), level INTEGER NOT NULL DEFAULT 1 CHECK (level IN (1, 2, 3)),
  CHECK (role <> 'user' OR boss IS NULL)
);
CREATE INDEX users_role ON "people" (role) WHERE role = 'admin';
CREATE TABLE "plain" (kind TEXT CHECK (kind GLOB '[a-z]*' AND length(kind) < 9), size INT CHECK (size > 0));
CREATE TABLE "empty_ones" (id INTEGER PRIMARY KEY, a TEXT NOT NULL, b TEXT, c TEXT NOT NULL, d TEXT, e TEXT NOT NULL DEFAULT '');
