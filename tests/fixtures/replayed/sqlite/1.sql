CREATE TABLE kinds (
  a INTEGER, b BLOB, c, d REAL, e NUMERIC, f VARCHAR(5), g TEXT COLLATE BINARY CHECK (length(g) BETWEEN 1 AND 5),
  h INT CHECK (h BETWEEN 0 AND 9), i BOOLEAN CHECK (i IN (0, 1)), j TEXT CHECK (typeof(j) = 'text')
);
CREATE TABLE users (
  id INTEGER PRIMARY KEY,
  role TEXT NOT NULL CONSTRAINT roles CHECK (role IN ('user', 'admin')),
  "Kind" TEXT CHECK ("Kind" IN ('a', 'b')),
  boss INTEGER REFERENCES users (id),
  CHECK (role <> 'user' OR boss IS NULL)
);
CREATE TABLE plain (kind TEXT CHECK (kind GLOB '[a-z]*'));
CREATE INDEX users_role ON users (role) WHERE role = 'admin';
CREATE VIEW admins AS SELECT * FROM users WHERE role = 'admin';
CREATE TABLE empty_ones (id INTEGER PRIMARY KEY, a TEXT, b TEXT NOT NULL, c TEXT NOT NULL);
