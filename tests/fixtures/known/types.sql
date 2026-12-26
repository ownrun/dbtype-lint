CREATE TABLE app.items (
  code text,
  stock integer CHECK (stock > 0)
);
