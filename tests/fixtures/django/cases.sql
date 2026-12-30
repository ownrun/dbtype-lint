-- All of these fit the models in the folder `cases`, without `Sale.gone`.
CREATE TABLE labels_label (id bigint PRIMARY KEY, text varchar(20) NOT NULL);
CREATE TABLE sales_team (group_ptr_id integer PRIMARY KEY, created timestamptz NOT NULL);
CREATE TABLE sales_session (
    session_key varchar(40) PRIMARY KEY,
    session_data text NOT NULL,
    expire_date timestamptz NOT NULL,
    account integer NOT NULL
);
CREATE TABLE sales_made (key uuid PRIMARY KEY, text text NOT NULL);
CREATE TABLE sales_keyed (key uuid PRIMARY KEY, created timestamptz NOT NULL, text text NOT NULL);
CREATE TABLE sales_wide (id bigint PRIMARY KEY, text varchar(10) NOT NULL);
CREATE TABLE sales_forked (id bigint PRIMARY KEY, size varchar(10) NOT NULL);
CREATE TABLE sales_order (
    id bigint PRIMARY KEY,
    changed varchar(9) NOT NULL CHECK (changed IN ('new', 'paid')),
    kind varchar(9) NOT NULL CHECK (kind IN ('web', 'phone')),
    "both" varchar(9) CHECK ("both" IN ('new', 'paid', '')),
    usual varchar(9) NOT NULL CHECK (usual IN ('new', 'paid', 'none')),
    number varchar(9) NOT NULL CHECK (number IN ('1', '2')),
    above integer NOT NULL CHECK (above >= 1),
    "column" varchar(9) NOT NULL,
    new_name varchar(9) NOT NULL
);
-- Another label, and another name, so these are other tables.
CREATE TABLE orders_order (id bigint PRIMARY KEY);
CREATE TABLE customerdata (id bigint PRIMARY KEY, note text);
CREATE TABLE result (id bigint PRIMARY KEY, value integer NOT NULL);
CREATE TABLE sales_lead (
    id bigint PRIMARY KEY,
    state varchar(9) NOT NULL CHECK (state IN ('new', 'paid')),
    level integer NOT NULL CHECK (level IN (1, 2))
);
CREATE TABLE sales_sale (
    id bigint PRIMARY KEY,
    listed varchar(9) NOT NULL CHECK (listed IN ('new', 'paid')),
    alias varchar(9) NOT NULL
);
