CREATE TABLE `tickets` (
  `id` bigint unsigned NOT NULL AUTO_INCREMENT,
  `status` enum('open','closed') NOT NULL DEFAULT 'open',
  `priority` tinyint unsigned NOT NULL,
  `code` varchar(6) CHARACTER SET utf8mb4 COLLATE utf8mb4_bin NOT NULL,
  PRIMARY KEY (`id`),
  CONSTRAINT `tickets_chk_1` CHECK ((`priority` between 1 and 5)),
  CONSTRAINT `tickets_chk_2` CHECK (regexp_like(`code`,_utf8mb4'^[A-Z]{3}$'))
) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4;
