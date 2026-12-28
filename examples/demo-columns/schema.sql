CREATE TABLE users (
  id bigint PRIMARY KEY,
  username text NOT NULL CHECK (char_length(username) BETWEEN 3 AND 20),
  status text NOT NULL CHECK (status IN ('active', 'banned'))
);
