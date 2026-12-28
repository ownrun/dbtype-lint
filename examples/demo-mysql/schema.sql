CREATE TABLE `tickets` (
  `id` bigint unsigned NOT NULL AUTO_INCREMENT,
  `status` enum('open','closed') NOT NULL DEFAULT 'open',
  `priority` tinyint unsigned NOT NULL,
  PRIMARY KEY (`id`),
  CONSTRAINT `tickets_chk_1` CHECK ((`priority` between 1 and 5))
) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4;
