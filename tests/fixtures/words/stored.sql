-- MySQL takes `NEW` for the enum and stores `new`.
CREATE TABLE tasks (
    state enum('new', 'done') NOT NULL DEFAULT 'NEW',
    year varchar(9) NOT NULL CHECK (year IN ('NONE') OR year REGEXP '^[0-9]{4}$')
);
