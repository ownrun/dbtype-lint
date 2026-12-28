CREATE TYPE mood AS ENUM ('happy', 'calm', 'sad');
CREATE TYPE pet AS ENUM ('cat', 'dog', 'bird');
CREATE TABLE people (role text NOT NULL CHECK (role IN ('user', 'admin', 'guest')));
CREATE TABLE jobs (status text NOT NULL CHECK (status IN ('new', 'done', 'failed', 'late')));
CREATE TABLE shelves (
  height text NOT NULL CHECK (height IN ('low', 'high')),
  depth text NOT NULL CHECK (depth IN ('flat', 'deep'))
);
CREATE TABLE boxes (lid text NOT NULL CHECK (lid IN ('on', 'off')));
CREATE TABLE copies AS SELECT * FROM boxes;
