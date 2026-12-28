CREATE TABLE `kinds` (
  `tiny_u` tinyint unsigned, `medium` mediumint, `whole_u` int(10) unsigned, `big_u` bigint unsigned,
  `bin` varbinary(20), `day` date, `data` json, `key_` uuid,
  `state` enum('a','b') CHARACTER SET utf8mb4 COLLATE utf8mb4_bin NOT NULL DEFAULT 'a',
  `yes` boolean NOT NULL DEFAULT 1
) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4;
CREATE TABLE base (
  id int PRIMARY KEY AUTO_INCREMENT,
  state varchar(10) COLLATE utf8mb4_bin NOT NULL CHECK (state IN ('new', 'paid')),
  size int CHECK (size > 0),
  CONSTRAINT sized CHECK (size > 1),
  CHECK (size < 100),
  code varchar(9) COLLATE utf8mb4_bin,
  CHECK (code REGEXP '^[a-z]+$'),
  CHECK (code <> 'b'),
  parent int,
  KEY by_state (state),
  CONSTRAINT up FOREIGN KEY (parent) REFERENCES base (id)
) COLLATE = utf8mb4_bin;
CREATE TABLE copied LIKE base;
CREATE TABLE empty_ones (id int AUTO_INCREMENT PRIMARY KEY, a varchar(9), b varchar(9) NOT NULL, c varchar(9) NOT NULL);
CREATE TABLE kept (size int, twice int AS (size * 2) PERSISTENT) WITH SYSTEM VERSIONING;
