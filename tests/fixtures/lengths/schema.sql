CREATE TABLE users (
    id bigint PRIMARY KEY,
    code varchar(20) NOT NULL,
    name varchar(20) NOT NULL,
    slug varchar(20) NOT NULL,
    status varchar(8) NOT NULL,
    title varchar(20) NOT NULL,
    email varchar(20) NOT NULL,
    nick varchar(20) NOT NULL,
    note text NOT NULL
);
