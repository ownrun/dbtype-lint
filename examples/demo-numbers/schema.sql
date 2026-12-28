CREATE TABLE products (
  id bigint PRIMARY KEY,
  stars smallint NOT NULL CHECK (stars BETWEEN 1 AND 5),
  stock integer NOT NULL CHECK (stock >= 0),
  picture_hash bytea NOT NULL CHECK (octet_length(picture_hash) = 32)
);
