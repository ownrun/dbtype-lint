CREATE TABLE orders (
  id bigint PRIMARY KEY,
  status text NOT NULL CHECK (status IN ('new', 'paid')),
  size text NOT NULL CHECK (size IN ('s', 'm')),
  color text NOT NULL CHECK (color IN ('red', 'blue')),
  unit text NOT NULL CHECK (unit IN ('kg', 'g')),
  phase text NOT NULL,
  note text NOT NULL
);
CREATE TABLE user_orders (
  id bigint PRIMARY KEY,
  status text NOT NULL CHECK (status IN ('open', 'closed'))
);
CREATE TABLE secret_proposals (
  id bigint PRIMARY KEY,
  kind text NOT NULL CHECK (kind IN ('add', 'drop'))
);
