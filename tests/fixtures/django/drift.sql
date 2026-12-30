-- The same tables, after somebody changed them by hand.
CREATE TABLE store_customer (
    code integer NOT NULL PRIMARY KEY
);
CREATE TABLE store_order (
    id bigint NOT NULL PRIMARY KEY,
    created timestamp with time zone NOT NULL,
    note varchar(5) NOT NULL,
    state varchar(9) NOT NULL CHECK (state IN ('new', 'paid')),
    size varchar(4) NULL,
    color varchar(4) NOT NULL CHECK (color IN ('red', 'blue', '')),
    kind varchar(5) NOT NULL CHECK (kind IN ('web', 'shop')),
    level smallint NOT NULL CHECK (level IN (1, 2, 3)),
    amount integer NOT NULL CHECK (amount >= 0),
    owner_id varchar(7) NULL,
    sold_by varchar(7) NULL,
    email varchar(100) NOT NULL,
    data bytea NOT NULL,
    tags varchar(4)[] NOT NULL,
    double integer
);
CREATE TABLE store_gift (
    order_ptr_id bigint NOT NULL PRIMARY KEY,
    text text NOT NULL
);
CREATE TABLE archive.shorts (
    created timestamp with time zone NOT NULL
);
CREATE TABLE billing_invoice (
    id bigint NOT NULL PRIMARY KEY,
    state varchar(9) NOT NULL CHECK (state IN ('new', 'paid', 'void')),
    size varchar(5) NOT NULL CHECK (size IN ('small', 'large', 'huge'))
);
