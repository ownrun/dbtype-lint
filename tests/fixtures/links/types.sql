CREATE TABLE app.letters (
  id bigint PRIMARY KEY,
  reason text NOT NULL CHECK (reason IN ('welcome', 'receipt')),
  size text NOT NULL CHECK (size IN ('small', 'large')),
  title varchar(10) NOT NULL,
  weight integer NOT NULL CHECK (weight > 0),
  stamp text NOT NULL CHECK (stamp IN ('red', 'blue')),
  tone text NOT NULL CHECK (tone IN ('warm', 'cold')),
  note text NOT NULL
);
