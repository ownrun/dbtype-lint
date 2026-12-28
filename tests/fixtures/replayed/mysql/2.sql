RENAME TABLE first_ TO third_, second_ TO first_;
ALTER TABLE base ADD (color varchar(5) COLLATE utf8mb4_bin CHECK (color IN ('red')), depth smallint), ADD INDEX by_size (size);
ALTER TABLE base DROP FOREIGN KEY up, DROP INDEX by_state, ADD COLUMN flag tinyint(1) NOT NULL DEFAULT 0 AFTER size;
ALTER TABLE base RENAME INDEX by_size TO sizes;
ALTER TABLE base DROP CONSTRAINT sized;
ALTER TABLE base ADD CONSTRAINT sized CHECK (size > 5);
ALTER TABLE base MODIFY COLUMN depth bigint unsigned NOT NULL DEFAULT 1;
ALTER TABLE copied DROP CHECK copied_chk_1;
ALTER TABLE copied ALTER CHECK copied_chk_2 NOT ENFORCED;
ALTER TABLE kinds CHANGE `state` `status` enum('a','b','c') COLLATE utf8mb4_bin NOT NULL DEFAULT 'b';
ALTER TABLE kinds ALTER COLUMN `status` SET DEFAULT 'c';
ALTER TABLE kinds DROP COLUMN `data`, COMMENT = 'all of them';
ALTER TABLE third_ RENAME AS fourth_;
ALTER TABLE fourth_ ENGINE = InnoDB, ROW_FORMAT = DYNAMIC;
ALTER TABLE fourth_ ADD CHECK (a <> 'z');
CREATE TABLE days (
  at int NOT NULL,
  kind enum('x','y') COLLATE utf8mb4_bin
) PARTITION BY RANGE (at) (PARTITION p0 VALUES LESS THAN (10), PARTITION p1 VALUES LESS THAN MAXVALUE);
CREATE TABLE gone (a int);
DROP TABLE IF EXISTS gone, nothing;
ALTER TABLE empty_ones MODIFY a varchar(9) NOT NULL, MODIFY b varchar(8), CHANGE c f varchar(9), MODIFY id bigint AUTO_INCREMENT;
ALTER TABLE empty_ones ADD COLUMN g int, ADD COLUMN h int NOT NULL DEFAULT 1;
