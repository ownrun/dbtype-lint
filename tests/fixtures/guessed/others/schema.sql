CREATE TABLE orders (
  id bigint PRIMARY KEY,
  status text NOT NULL CHECK (status IN ('new', 'paid')),
  role text NOT NULL,
  title text NOT NULL,
  body text NOT NULL
);
CREATE TABLE order_payments (
  id bigint PRIMARY KEY,
  status text NOT NULL CHECK (status IN ('open', 'done'))
);
CREATE TABLE supplier_order (
  id bigint PRIMARY KEY,
  status text NOT NULL CHECK (status IN ('new', 'paid'))
);
