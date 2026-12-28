CREATE TABLE `kinds` (
  `tiny` tinyint, `tiny_u` tinyint unsigned, `small` smallint, `small_u` smallint unsigned,
  `medium` mediumint, `medium_u` mediumint unsigned, `whole` int, `whole_u` int(10) unsigned,
  `big` bigint, `big_u` bigint unsigned,
  `bin` varbinary(20), `raw` binary(16), `blob_` blob, `long_` longblob,
  `day` date, `amount` decimal(10,2), `data` json,
  `name` varchar(20) CHARACTER SET ascii COLLATE ascii_bin, `exact` varchar(9) CHARACTER SET binary,
  `state` enum('a','b') CHARACTER SET utf8mb4 COLLATE utf8mb4_bin NOT NULL DEFAULT 'a',
  `yes` boolean NOT NULL DEFAULT 1
) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4;
CREATE TABLE base (
  id int PRIMARY KEY AUTO_INCREMENT,
  state varchar(10) COLLATE utf8mb4_bin NOT NULL CHECK (state IN ('new', 'paid')),
  size int CONSTRAINT sized CHECK (size > 0),
  CHECK (size < 100),
  parent int,
  KEY by_state (state),
  CONSTRAINT up FOREIGN KEY (parent) REFERENCES base (id)
) COLLATE = utf8mb4_bin;
CREATE TABLE copied LIKE base;
CREATE TABLE first_ (a varchar(3) COLLATE utf8mb4_bin CHECK (a IN ('x')));
CREATE TABLE second_ (b varchar(3) COLLATE utf8mb4_bin CHECK (b IN ('y')));
DELIMITER //
CREATE PROCEDURE fill_it(IN n INT)
BEGIN
  DECLARE i INT DEFAULT 0;
  WHILE i < n DO
    IF i > 2 THEN SET i = i + 1; END IF;
    SET i = CASE WHEN i > 1 THEN i + 2 ELSE i + 1 END;
  END WHILE;
END//
DELIMITER ;
CREATE TRIGGER lower_it BEFORE INSERT ON base FOR EACH ROW BEGIN
  IF NEW.state = 'NEW' THEN SET NEW.state = 'new'; END IF;
END;
CREATE TABLE empty_ones (id int AUTO_INCREMENT PRIMARY KEY, a varchar(9), b varchar(9) NOT NULL, c varchar(9) NOT NULL, d varchar(9), e varchar(9) NULL);
