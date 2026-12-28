CREATE DOMAIN shop.order_code AS text CHECK (VALUE ~ '^[A-Z][0-9]{4}$');
CREATE DOMAIN shop.nickname AS text CHECK (char_length(VALUE) BETWEEN 3 AND 20);
CREATE TYPE shop.color AS ENUM ('red', 'green', 'blue');

CREATE TABLE shop.orders (
  code shop.order_code PRIMARY KEY,
  color shop.color NOT NULL,
  ordered_by shop.nickname NOT NULL
);
